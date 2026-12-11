"""AI playlist drafts: an LLM picks songs from the listener's own library through grounded tools.

The model never invents songs. It asks tools (artist / genre / year / text search, AudioMuse similarity, the listener's top
artists and songs) and answers with song ids; every id is checked against what the tools returned or against Navidrome
(getSong) before it reaches the draft. The loop is bounded (steps and wall clock). When the model fails or its answer cannot
be used, a deterministic draft (seed similarity + text match + taste) is returned instead. Nothing here writes to Navidrome.
"""

from __future__ import annotations

import asyncio
import json
import logging
import math
from dataclasses import dataclass, field
from typing import Any, ClassVar, Protocol

from . import selection
from .clients.audiomuse import AudioMuseClient
from .clients.llm import LLMClient, LLMError
from .clients.stats import StatsClient
from .clients.subsonic import SubsonicClient
from .models import DraftResponse, DraftSong, SubsonicAuth
from .taste import Taste

logger = logging.getLogger("stereo_radio.playlist")

AVG_SONG_SEC = 210
DEFAULT_SONGS = 25
MAX_SONGS = 100
TOOL_RESULT_CHARS = 5000
CALLS_PER_STEP = 4


class ChatLLM(Protocol):
    async def chat_messages(self, messages: list[dict[str, str]], json_mode: bool = True, temperature: float = 0.6) -> str: ...

    def redact(self, text: str) -> str: ...


class DraftError(Exception):
    """Nothing could be built at all."""


def target_count(songs: int | None, minutes: int | None) -> tuple[int, int | None]:
    """(songs wanted, seconds wanted or None)."""
    if songs:
        return min(songs, MAX_SONGS), None
    if minutes:
        return max(3, min(MAX_SONGS, round(minutes * 60 / AVG_SONG_SEC))), minutes * 60
    return DEFAULT_SONGS, None


def _clean(s: Any, n: int = 80) -> str:
    return " ".join(str(s or "").replace("|", "/").split())[:n]


def song_line(s: dict[str, Any]) -> str:
    parts = [str(s["id"]), _clean(s.get("title")), _clean(s.get("artist")), _clean(s.get("album"), 50)]
    if s.get("year"):
        parts.append(str(s["year"]))
    if s.get("genre"):
        parts.append(_clean(s.get("genre"), 40))
    return " | ".join(parts)


def _int(v: Any, default: int, lo: int, hi: int) -> int:
    try:
        return max(lo, min(hi, int(v)))
    except (TypeError, ValueError):
        return default


@dataclass
class Draft:
    """Per-request working state."""

    sub: SubsonicAuth
    subsonic: SubsonicClient
    audiomuse: AudioMuseClient
    stats: StatsClient
    taste: Taste
    exclude: set[str] = field(default_factory=set)
    pool: dict[str, dict[str, Any]] = field(default_factory=dict)  # id -> Subsonic song row, every song a tool has shown

    def remember(self, rows: list[dict[str, Any]]) -> list[dict[str, Any]]:
        out = []
        for r in rows:
            if isinstance(r, dict) and r.get("id") and r.get("title"):
                self.pool.setdefault(str(r["id"]), r)
                out.append(self.pool[str(r["id"])])
        return out

    async def resolve_ids(self, ids: list[str]) -> list[dict[str, Any]]:
        """Song rows for AudioMuse ids (cached rows first, getSong for the rest, in parallel)."""
        missing = [i for i in ids if i not in self.pool]
        fetched = await asyncio.gather(*(self.subsonic.get_song(self.sub, i) for i in missing[:40]))
        self.remember([r for r in fetched if r])
        return [self.pool[i] for i in ids if i in self.pool]

    # --- tools: each returns songs (rows) or a plain structure; the loop renders them compactly ---

    async def t_list_genres(self, a: dict) -> Any:
        return (await self.subsonic.get_genres(self.sub))[:80]

    async def t_songs_by_artist(self, a: dict) -> Any:
        name = str(a.get("artist") or "").strip()
        if not name:
            return "artist is required"
        hits = await self.subsonic.search_artists(self.sub, name, 3)
        match = next((h for h in hits if selection.artist_key(h["name"]) == selection.artist_key(name)), hits[0] if hits else None)
        if not match or not match.get("id"):
            return f"no artist named {name!r} in the library"
        albums = (await self.subsonic.artist_album_ids(self.sub, match["id"]))[:8]
        per_album = await asyncio.gather(*(self.subsonic.album_songs(self.sub, al) for al in albums))
        songs = [s for chunk in per_album for s in chunk[:5]]
        return self.remember(songs)[: _int(a.get("limit"), 25, 1, 40)]

    async def t_songs_by_genre(self, a: dict) -> Any:
        genre = str(a.get("genre") or "").strip()
        if not genre:
            return "genre is required"
        limit = _int(a.get("limit"), 30, 1, 50)
        rows = await self.subsonic.songs_by_genre(self.sub, genre, limit, _int(a.get("offset"), 0, 0, 5000))
        return self.remember(rows)

    async def t_songs_by_year(self, a: dict) -> Any:
        lo = _int(a.get("from_year"), 0, 1900, 2100)
        hi = _int(a.get("to_year"), lo, 1900, 2100)
        if not lo:
            return "from_year is required"
        albums = (await self.subsonic.albums_by_year(self.sub, min(lo, hi), max(lo, hi), 8))
        per_album = await asyncio.gather(*(self.subsonic.album_songs(self.sub, al["id"]) for al in albums))
        genre = str(a.get("genre") or "").strip().lower()
        songs = [s for chunk in per_album for s in chunk[:4] if not genre or genre in str(s.get("genre") or "").lower()]
        return self.remember(songs)[: _int(a.get("limit"), 30, 1, 50)]

    async def t_search_songs(self, a: dict) -> Any:
        q = str(a.get("query") or "").strip()
        if not q:
            return "query is required"
        return self.remember(await self.subsonic.search_songs(self.sub, q, _int(a.get("limit"), 25, 1, 40)))

    async def t_similar_songs(self, a: dict) -> Any:
        sid = str(a.get("song_id") or "")
        if not sid:
            return "song_id is required"
        rows = await self.audiomuse.similar_tracks(sid, _int(a.get("limit"), 25, 1, 40))
        rows = sorted(rows, key=lambda r: r["distance"]) if rows and all(isinstance(r.get("distance"), (int, float)) for r in rows) else rows
        return await self.resolve_ids([str(r["item_id"]) for r in rows])

    async def t_describe_sound(self, a: dict) -> Any:
        q = str(a.get("description") or "").strip()
        if not q:
            return "description is required"
        rows = await self.audiomuse.clap_search(q, _int(a.get("limit"), 25, 1, 40))
        return await self.resolve_ids([str(r["item_id"]) for r in rows])

    async def t_my_top_artists(self, a: dict) -> Any:
        plays = self.taste.plays
        return [{"artist": k, "plays": v} for k, v in sorted(plays.items(), key=lambda kv: -kv[1])[: _int(a.get("limit"), 15, 1, 40)]] or "no play history"

    async def t_my_top_songs(self, a: dict) -> Any:
        ids = list(self.taste.top_song_ids[: _int(a.get("limit"), 20, 1, 40)])
        return (await self.resolve_ids(ids)) or "no play history"

    TOOLS: ClassVar[dict[str, tuple[str, str]]] = {
        "list_genres": ("t_list_genres", "{} -> the library's genre names"),
        "songs_by_artist": ("t_songs_by_artist", '{"artist": str, "limit"?: int} -> songs by that artist'),
        "songs_by_genre": ("t_songs_by_genre", '{"genre": str, "limit"?: int, "offset"?: int} -> songs tagged with that genre'),
        "songs_by_year": ("t_songs_by_year", '{"from_year": int, "to_year"?: int, "genre"?: str, "limit"?: int} -> songs from albums released in that range'),
        "search_songs": ("t_search_songs", '{"query": str, "limit"?: int} -> songs whose title/artist/album match the text'),
        "similar_songs": ("t_similar_songs", '{"song_id": str, "limit"?: int} -> songs that sound like that song (AudioMuse), nearest first'),
        "describe_sound": ("t_describe_sound", '{"description": str, "limit"?: int} -> songs matching a text description of the sound ("warm acoustic guitar")'),
        "my_top_artists": ("t_my_top_artists", '{"limit"?: int} -> the listener\'s most played artists'),
        "my_top_songs": ("t_my_top_songs", '{"limit"?: int} -> the listener\'s most played songs'),
    }

    async def run_tool(self, name: str, args: Any) -> str:
        spec = self.TOOLS.get(name)
        if not spec:
            return f"unknown tool {name!r}; use one of: {', '.join(self.TOOLS)}"
        if not isinstance(args, dict):
            args = {}
        try:
            result = await getattr(self, spec[0])(args)
        except Exception as exc:  # noqa: BLE001 - a tool failure is information for the model, never a crash
            logger.warning("playlist tool %s failed (%s)", name, type(exc).__name__)
            return f"tool {name} failed"
        if isinstance(result, str):
            return result
        if result and isinstance(result[0], dict) and "id" in result[0]:
            text = "id | title | artist | album | year | genre\n" + "\n".join(song_line(s) for s in result)
        else:
            text = json.dumps(result, ensure_ascii=False)
        return text[:TOOL_RESULT_CHARS] if text else "no results"


def system_prompt(n: int, seconds: int | None) -> str:
    tools = "\n".join(f"- {name}: {desc}" for name, (_f, desc) in Draft.TOOLS.items())
    size = f"about {seconds // 60} minutes (roughly {n} songs)" if seconds else f"{n} songs"
    return (
        "You build a music playlist from the listener's OWN library. You can only use songs that tools return.\n"
        f"Target: {size}. Vary artists (no more than 2-3 songs per artist), fit the request, and put the songs in a good listening order.\n"
        "Each turn, reply with ONE JSON object and nothing else:\n"
        '  {"calls": [{"tool": "<name>", "args": {...}}, ...]}   to look things up (max 4 calls per turn), or\n'
        '  {"final": {"title": "<short playlist title>", "songs": [{"id": "<song id from a tool result>", "reason": "<under 10 words>"}]}}   when done.\n'
        "Tools:\n" + tools + "\n"
        "Never invent ids. Use ids exactly as shown in the first column of tool results."
    )


def parse_turn(text: str) -> dict | None:
    return LLMClient.parse_json(text)


def _norm_title(s: Any) -> str:
    return "".join(ch for ch in str(s or "").lower() if ch.isalnum())


class Builder:
    def __init__(self, draft: Draft, llm: ChatLLM, max_steps: int, timeout: float) -> None:
        self.d = draft
        self.llm = llm
        self.max_steps = max_steps
        self.timeout = timeout

    # --- LLM path ---

    async def _loop(self, prompt: str, n: int, seconds: int | None, seed_row: dict | None) -> dict | None:
        user = [f"Request: {prompt or '(none; build it from the seed song)'}"]
        if seed_row:
            user.append(f"Seed song (id {seed_row['id']}): {seed_row.get('title')} by {seed_row.get('artist')}. Start from songs like it.")
        if self.d.exclude:
            user.append(f"Do not use these ids: {', '.join(sorted(self.d.exclude)[:60])}. Make a fresh selection.")
        messages = [{"role": "system", "content": system_prompt(n, seconds)}, {"role": "user", "content": "\n".join(user)}]
        for step in range(self.max_steps):
            reply = await self.llm.chat_messages(messages)
            turn = parse_turn(reply)
            if turn is None:
                if step == self.max_steps - 1:
                    return None
                messages += [{"role": "assistant", "content": reply[:2000]}, {"role": "user", "content": "That was not valid JSON. Reply with one JSON object as described."}]
                continue
            if isinstance(turn.get("final"), dict):
                return turn["final"]
            calls = turn.get("calls") if isinstance(turn.get("calls"), list) else ([turn] if turn.get("tool") else [])
            if not calls:
                messages += [{"role": "assistant", "content": reply[:2000]}, {"role": "user", "content": 'Reply with {"calls": [...]} or {"final": {...}}.'}]
                continue
            results = []
            for call in calls[:CALLS_PER_STEP]:
                name = str(call.get("tool") or "") if isinstance(call, dict) else ""
                out = await self.d.run_tool(name, call.get("args") if isinstance(call, dict) else None)
                results.append(f"## {name}\n{out}")
            nudge = "\n\nThat was your last lookup: answer with the final playlist now." if step == self.max_steps - 2 else ""
            messages += [{"role": "assistant", "content": json.dumps(turn)[:2000]}, {"role": "user", "content": "Tool results:\n" + "\n\n".join(results) + nudge}]
        return None

    async def validate(self, final: dict) -> tuple[str, list[tuple[dict, str]]]:
        """(title, [(song row, reason)]) with unknown ids dropped, ids confirmed against Navidrome, no duplicates."""
        raw = final.get("songs") if isinstance(final.get("songs"), list) else []
        entries: list[tuple[str, str]] = []
        for e in raw:
            if isinstance(e, dict) and e.get("id") is not None:
                entries.append((str(e["id"]), _clean(e.get("reason"), 90)))
            elif isinstance(e, (str, int)):
                entries.append((str(e), ""))
        unknown = [i for i, _ in entries if i not in self.d.pool and i not in self.d.exclude]
        if unknown:
            await self.d.resolve_ids(list(dict.fromkeys(unknown))[:60])
        out: list[tuple[dict, str]] = []
        seen_ids: set[str] = set()
        seen_titles: set[tuple[str, str]] = set()
        for sid, reason in entries:
            row = self.d.pool.get(sid)
            if not row or sid in self.d.exclude or sid in seen_ids:
                continue
            tkey = (_norm_title(row.get("title")), selection.artist_key(row.get("artist")))
            if tkey in seen_titles:
                continue
            seen_ids.add(sid)
            seen_titles.add(tkey)
            out.append((row, reason))
        title = _clean(final.get("title"), 60)
        return title, out

    # --- deterministic path ---

    async def fallback(self, prompt: str, seed_row: dict | None, n: int) -> list[tuple[dict, str]]:
        d = self.d
        scored: list[tuple[float, str, dict, str]] = []  # (score, id, row, reason)

        def add(rows: list[dict], base: float, reason: str) -> None:
            for rank, row in enumerate(rows):
                sid = str(row["id"])
                if sid in d.exclude:
                    continue
                bias = d.taste.bias(selection.artist_key(row.get("artist")))
                scored.append((base * (1.0 - rank / (len(rows) + 5)) * bias, sid, row, reason))

        if seed_row:
            rows = await d.audiomuse.similar_tracks(str(seed_row["id"]), 60)
            rows = sorted(rows, key=lambda r: r["distance"]) if rows and all(isinstance(r.get("distance"), (int, float)) for r in rows) else rows
            add(await d.resolve_ids([str(r["item_id"]) for r in rows[:40]]), 1.0, f"sounds like {_clean(seed_row.get('title'), 40)}")
            add([seed_row], 1.5, "your starting song")
        if prompt:
            rows = await d.audiomuse.clap_search(prompt, 40)
            add(await d.resolve_ids([str(r["item_id"]) for r in rows]), 0.9, "matches the description")
            add(d.remember(await d.subsonic.search_songs(d.sub, prompt, 20)), 0.6, "matches your search")
        if not seed_row or len(scored) < n:
            add(await d.resolve_ids(list(d.taste.top_song_ids[:20])), 0.7, "one of your most played")
        if len(scored) < n:
            add(d.remember(await d.subsonic.get_starred2(d.sub)), 0.5, "a starred song")
        if len(scored) < n:
            add(d.remember(await d.subsonic.get_random_songs(d.sub, 60)), 0.3, "from your library")
        scored.sort(key=lambda t: (-t[0], t[1]))
        out: list[tuple[dict, str]] = []
        seen_ids, seen_titles = set(), set()
        per_artist: dict[str, int] = {}
        cap = max(2, math.ceil(n / 5))
        for _score, sid, row, reason in scored:
            akey = selection.artist_key(row.get("artist"))
            tkey = (_norm_title(row.get("title")), akey)
            if sid in seen_ids or tkey in seen_titles or per_artist.get(akey, 0) >= cap:
                continue
            seen_ids.add(sid)
            seen_titles.add(tkey)
            per_artist[akey] = per_artist.get(akey, 0) + 1
            out.append((row, reason))
            if len(out) >= n:
                break
        return out

    # --- orchestration ---

    async def build(self, prompt: str, songs: int | None, minutes: int | None, seed_id: str | None) -> DraftResponse:
        n, seconds = target_count(songs, minutes)
        seed_row = None
        if seed_id:
            rows = await self.d.resolve_ids([seed_id])
            seed_row = rows[0] if rows else None
        title, picks, warning, source = "", [], None, "llm"
        try:
            final = await asyncio.wait_for(self._loop(prompt, n, seconds, seed_row), self.timeout)
            if final is not None:
                title, picks = await self.validate(final)
            if len(picks) < min(3, n):
                warning = "The model's answer could not be used, so this draft was built from similarity and your listening."
                picks, source = [], "fallback"
        except asyncio.TimeoutError:
            warning, source = "The model took too long, so this draft was built from similarity and your listening.", "fallback"
        except LLMError as exc:
            warning, source = f"The model is unavailable ({self.llm.redact(str(exc))}); this draft was built from similarity and your listening.", "fallback"
        if source == "fallback":
            try:
                picks = await asyncio.wait_for(self.fallback(prompt, seed_row, n), 40)
            except asyncio.TimeoutError:
                picks = []
        else:
            picks = self._fit(picks, n, seconds)
            if len(picks) < 0.7 * n and (seconds is None or sum(int(r.get("duration") or AVG_SONG_SEC) for r, _ in picks) < 0.7 * seconds):
                have = {str(r["id"]) for r, _ in picks}
                self.d.exclude |= have
                try:
                    extra = await asyncio.wait_for(self.fallback(prompt, seed_row, n - len(picks)), 40)
                except asyncio.TimeoutError:
                    extra = []
                picks = self._fit(picks + extra, n, seconds)
        if not picks:
            raise DraftError("no songs found")
        if source == "fallback":
            picks = self._fit(picks, n, seconds)
            title = ""
        return self._response(title or self._default_title(prompt, seed_row), source, warning, picks)

    @staticmethod
    def _fit(picks: list[tuple[dict, str]], n: int, seconds: int | None) -> list[tuple[dict, str]]:
        if seconds is None:
            return picks[:n]
        out, total = [], 0
        for row, reason in picks:
            if total >= seconds:
                break
            out.append((row, reason))
            total += int(row.get("duration") or AVG_SONG_SEC)
        return out

    @staticmethod
    def _default_title(prompt: str, seed_row: dict | None) -> str:
        if prompt.strip():
            t = " ".join(prompt.split())[:40].rstrip(" ,.;:-")
            return t[:1].upper() + t[1:]
        if seed_row:
            return f"Songs like {_clean(seed_row.get('title'), 40)}"
        return "New playlist"

    @staticmethod
    def _response(title: str, source: str, warning: str | None, picks: list[tuple[dict, str]]) -> DraftResponse:
        songs = []
        for row, reason in picks:
            dur = row.get("duration")
            songs.append(DraftSong(
                id=str(row["id"]), title=str(row.get("title") or "?"), artist=str(row.get("artist") or "?"),
                album=row.get("album"), coverArt=row.get("coverArt"), durationSec=int(dur) if isinstance(dur, (int, float)) else None,
                reason=reason or "fits the request",
            ))
        return DraftResponse(title=title, source=source, warning=warning, songs=songs,  # type: ignore[arg-type]
                             totalSec=sum(s.durationSec or AVG_SONG_SEC for s in songs))
