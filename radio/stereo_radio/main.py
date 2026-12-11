"""FastAPI application: station lifecycle, /next, call-ins, feedback, DJ clips.

Run with: uvicorn --factory stereo_radio.main:create_app
"""

from __future__ import annotations

import asyncio
import dataclasses
import hmac
import re
import statistics
import logging
import time
import os
import random
from contextlib import asynccontextmanager
from typing import Annotated, Any

from fastapi import Depends, FastAPI, Header, HTTPException
from fastapi.exceptions import RequestValidationError
from fastapi.responses import FileResponse, JSONResponse
from fastapi.encoders import jsonable_encoder

from . import dj, selection
from .clients.audiomuse import AudioMuseClient
from .clients.llm import LLMClient, LLMError, redact_secrets
from . import playlist_draft
from .clients.stats import StatsClient
from .clients.discover import LidarrClient, LidarrError, LidarrOptionError, ListenBrainzClient, MusicBrainzClient
from .discover import Discover, hide_nkey
from .lidarr_requests import RequestError, RequestsService
from .clients.subsonic import SubsonicClient
from .clients.tts import TTSClient
from .taste import Taste
from .config import Settings, load_settings
from .models import (
    SubsonicAuth,
    CallinRequest,
    CallinResponse,
    CreateStationRequest,
    CreateStationResponse,
    DiscoverHide,
    DiscoverRequest,
    RequestAlbumBody,
    RequestArtistBody,
    DraftRequest,
    DraftResponse,
    DjItem,
    FeedbackRequest,
    NextRequest,
    NextResponse,
    SongItem,
    SourceView,
    StationState,
)
from .genres import GenrePipeline
from .knowledge import Knowledge, _norm_name
from . import source_mix
from .store import Store

MBID_RE = r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}"
logger = logging.getLogger("stereo_radio")


class _StripQueryFilter(logging.Filter):
    """Drop query strings from access-log lines: they carry the caller's Navidrome token and salt."""

    def filter(self, record: logging.LogRecord) -> bool:
        args = record.args
        if isinstance(args, tuple) and len(args) >= 3 and isinstance(args[2], str) and "?" in args[2]:
            record.args = args[:2] + (args[2].split("?", 1)[0],) + args[3:]
        return True


_access_logger = logging.getLogger("uvicorn.access")
if not any(isinstance(f, _StripQueryFilter) for f in _access_logger.filters):
    _access_logger.addFilter(_StripQueryFilter())

CAND_N = 30  # candidates fetched per source
ARTIST_GAP = 6  # an artist may not repeat within the previous 6 songs
GENRE_ARTIST_GAP = 3  # ...but only 2 when a genre was requested: staying in the genre matters more
FALLBACK_MULTIPLIER = 3
GENERIC_TAGS = frozenset({"pop", "rock", "indie", "alternative", "other", "unknown"})  # fit everything, so anchor nothing
RULE_KEYS = ("clap_query", "include_artists", "genres", "scene_artists", "exclude_artists", "exclude_genres", "energy")


class Services:
    """Holds the store and upstream clients; one per app."""

    def __init__(self, settings: Settings) -> None:
        self.settings = settings
        os.makedirs(settings.data_dir, exist_ok=True)
        os.makedirs(settings.dj_dir, exist_ok=True)
        self.store = Store(settings.db_path)
        self.audiomuse = AudioMuseClient(
            settings.audiomuse_url, settings.audiomuse_token, settings.audiomuse_timeout
        )
        self.subsonic = SubsonicClient(settings.navidrome_url)
        self.llm = LLMClient(settings.llm_url, settings.llm_model, settings.llm_timeout)
        self.kb = Knowledge(settings.kb_path)
        self.genres = GenrePipeline(self.kb, self.llm)
        self.stats = StatsClient(settings.stats_url, settings.stats_token, settings.stats_user)
        self.mb = MusicBrainzClient(settings.mb_interval)
        self.lb = ListenBrainzClient()
        self.lidarr = LidarrClient(settings.lidarr_url, settings.lidarr_api_key)
        self.popularity_task: asyncio.Task | None = None
        self.requests = RequestsService(store=self.store, subsonic=self.subsonic, mb=self.mb, lidarr=self.lidarr,
                                        poll_seconds=settings.requests_poll)
        self.requests.discover = Discover(store=self.store, kb=self.kb, subsonic=self.subsonic, stats=self.stats, mb=self.mb,
                                          lb=self.lb, lidarr=self.lidarr, genres=self.genres)
        self.tts = TTSClient(settings.tts_url, settings.tts_voice, settings.tts_format, settings.tts_timeout)

    def make_llm(self, base_url: str, model: str, api_key: str | None) -> LLMClient:
        """A one-request client for a user-chosen endpoint (tests replace this with a fake)."""
        return LLMClient(base_url, model, self.settings.llm_timeout, api_key)

    async def aclose(self) -> None:
        if self.popularity_task:
            self.popularity_task.cancel()
        await self.audiomuse.aclose()
        await self.subsonic.aclose()
        await self.llm.aclose()
        await self.tts.aclose()
        await self.kb.aclose()
        await self.stats.aclose()
        await self.mb.aclose()
        await self.lb.aclose()
        await self.requests.aclose()
        await self.lidarr.aclose()
        self.store.close()


def create_app(settings: Settings | None = None) -> FastAPI:
    settings = settings or load_settings()
    services = Services(settings)
    store = services.store

    @asynccontextmanager
    async def lifespan(_app: FastAPI):
        if settings.kb_enrich:
            services.kb.start()
            if settings.listenbrainz_token:
                async def warm() -> None:
                    while True:
                        try:
                            await services.kb.warm_popularity(settings.listenbrainz_token)
                        except asyncio.CancelledError:
                            raise
                        except Exception:  # noqa: BLE001
                            logger.exception("popularity warm-up failed")
                        await asyncio.sleep(6 * 3600)
                services.popularity_task = asyncio.create_task(warm())
        services.requests.start()
        yield
        await services.aclose()

    app = FastAPI(title="stereo-radio", version="0.1.0", lifespan=lifespan)
    app.state.services = services

    verified: dict[tuple[str, str, str], float] = {}

    async def require_auth(
        authorization: Annotated[str | None, Header()] = None,
        token: str | None = None,
        u: str | None = None,
        t: str | None = None,
        s: str | None = None,
    ) -> None:
        """Station token (Bearer header or ?token=), or the caller's own Navidrome
        sign-in as Subsonic token-auth query params (?u=&t=&s=), checked with a ping.
        The second form means the app needs no extra secret."""
        given = authorization.removeprefix("Bearer ").strip() if authorization and authorization.startswith("Bearer ") else token
        if given:
            if hmac.compare_digest(given.encode(), settings.station_token.encode()):
                return
            raise HTTPException(status_code=401, detail="invalid bearer token")
        if u and t and s:
            key = (u, t, s)
            now = time.monotonic()
            if verified.get(key, 0) > now:
                return
            if await services.subsonic.ping(SubsonicAuth(u=u, t=t, s=s)):
                if len(verified) > 1000:
                    verified.clear()
                verified[key] = now + 600
                return
            raise HTTPException(status_code=401, detail="navidrome rejected these credentials")
        raise HTTPException(status_code=401, detail="missing bearer token")

    Auth = Depends(require_auth)

    # --- helpers ---

    async def ensure_meta(song_id: str, sub: Any, row: dict[str, Any] | None = None) -> bool:
        """Cache metadata for song_id (from a known row, or Navidrome getSong)."""
        if row is None and store.get_meta(song_id):
            return True
        row = row or await services.subsonic.get_song(sub, song_id)
        if not row:
            return False
        # OpenSubsonic lists every genre ("genres": [{"name": ...}]); "genre" is only the first one.
        names = [g.get("name") for g in row.get("genres") or [] if isinstance(g, dict) and g.get("name")]
        store.save_meta(
            song_id,
            row.get("title"),
            row.get("artist"),
            row.get("album"),
            "; ".join(names) if names else row.get("genre"),
            row.get("duration"),
            row.get("coverArt"),
        )
        return True

    def resolve_meta(song_id: str) -> selection.SongInfo | None:
        """Pure selection-side resolver: sqlite metadata cache only."""
        cached = store.get_meta(song_id)
        if cached is None:
            return None
        return selection.SongInfo(
            song_id=cached["song_id"],
            title=cached["title"] or "?",
            artist=cached["artist"] or "?",
            album=cached["album"],
            genre=cached["genre"],
            duration_sec=cached["duration_sec"],
            cover_art=cached["cover_art"],
        )

    def rules_view(rules: dict[str, Any]) -> dict[str, Any]:
        return {k: rules.get(k) for k in RULE_KEYS}

    def require_station(station_id: str) -> dict[str, Any]:
        st = store.get_station(station_id)
        if not st:
            raise HTTPException(status_code=404, detail="station not found")
        return st

    # --- endpoints ---

    @app.get("/healthz")
    async def healthz() -> dict[str, bool]:
        return {"ok": True}

    INTERPRET_SYSTEM = (
        "You tune an AI radio station from what a listener typed (a starting vibe or a call-in). "
        "Reply ONLY with a JSON object with keys: reply (short DJ reply, max 30 words), vibe (one "
        "sentence describing the station's new vibe), clap_query (short description of the SOUND for a "
        'text-to-music search, e.g. "warm mellow indie folk, acoustic guitar"), artists (list: artists '
        "the listener asked to hear; the station also plays artists like them), exclude_artists (list), "
        "genres (list: genres the listener literally named, e.g. \"emo\" from \"midwest emo\"), "
        "mood_genres (list: only when NO genre was named and they describe a mood or scene, the 1-3 "
        "genres that best fit it; empty for a pure tweak like \"pick it up\"), "
        "scene_artists (list: when a genre or scene is named or implied, 25-40 artists who define it, "
        "core names first, e.g. for \"midwest emo\": American Football, Mineral, The Get Up Kids...; empty "
        "for a pure tweak), "
        'exclude_genres (list), energy ("lower"|"same"|"higher"). artists and exclude_artists hold ONLY '
        "artist names the listener literally said (or the now-playing artist when they point at "
        '"this"); never add examples or guesses. Use empty lists or null when the listener did not ask '
        "for something."
    )
    genre_cache: dict[str, Any] = {"at": 0.0, "genres": []}

    async def library_genres(sub: Any) -> list[str]:
        if time.monotonic() - genre_cache["at"] > 3600 or not genre_cache["genres"]:
            genres = await services.subsonic.get_genres(sub)
            if genres:
                genre_cache.update(at=time.monotonic(), genres=genres)
        return genre_cache["genres"]

    async def resolve_genres(names: list[str], sub: Any) -> list[str]:
        """Map asked-for genres onto the library's genre tags ("country" -> "Country", "Alt-Country")."""
        lib = await library_genres(sub)
        out: list[str] = []
        for name in names:
            n = name.strip().lower()
            if not n:
                continue
            exact = [g for g in lib if g.lower() == n]
            loose = [g for g in lib if g not in exact and (n in g.lower() or g.lower() in n)]
            out.extend((exact + loose)[:3])
        return sorted(set(out))

    async def resolve_artists(names: list[str], said: str, now: dict[str, Any] | None, sub: Any) -> list[str]:
        """Artists the listener actually named, spelled as the library has them."""
        # The playing artist only counts when the listener pointed at it ("less like this", "more of this").
        np_key = selection.artist_key(now.get("artist")) if now and "this" in said.split() else ""
        out: list[str] = []
        for name in names:
            name = name.strip()
            if not name:
                continue
            if name.lower() not in said and selection.artist_key(name) != np_key:
                continue  # models pad lists with guesses
            hits = await services.subsonic.search_artists(sub, name)
            match = next((h["name"] for h in hits if selection.artist_key(h["name"]) == selection.artist_key(name)), None)
            out.append(match or (hits[0]["name"] if hits else name))
        return sorted(set(out))

    async def library_artists(names: list[str], sub: Any) -> list[str]:
        """The subset of suggested artists that the library actually has, in its spelling."""
        async def one(name: str) -> str | None:
            hits = await services.subsonic.search_artists(sub, name)
            return next((h["name"] for h in hits if selection.artist_key(h["name"]) == selection.artist_key(name)), None)
        found = await asyncio.gather(*(one(n) for n in names if n.strip()))
        return list(dict.fromkeys(f for f in found if f))

    artist_song_cache: dict[str, tuple[float, list[dict[str, Any]]]] = {}

    async def artist_songs(name: str, sub: Any) -> list[dict[str, Any]]:
        """Every library song by an artist (getArtist -> getAlbum), cached an hour."""
        hit = artist_song_cache.get(name)
        if hit and time.monotonic() - hit[0] < 3600:
            return hit[1]
        artists = await services.subsonic.search_artists(sub, name)
        match = next((a for a in artists if selection.artist_key(a["name"]) == selection.artist_key(name)), None)
        songs: list[dict[str, Any]] = []
        if match and match.get("id"):
            for album_id in (await services.subsonic.artist_album_ids(sub, match["id"]))[:12]:
                songs += await services.subsonic.album_songs(sub, album_id)
        artist_song_cache[name] = (time.monotonic(), songs)
        return songs

    background: set[asyncio.Task] = set()

    def kick_library_sync(sub: Any) -> None:
        """Refresh the knowledge index's artist list (at most daily) with the listener's own sign-in."""
        if services.kb.library_stale():
            task = asyncio.create_task(services.kb.sync_library(lambda: services.subsonic.get_artists(sub)))
            background.add(task)
            task.add_done_callback(background.discard)

    async def add_songs(songs: list[dict[str, Any]], source: str, reason: str, out: list) -> None:
        for song in songs:
            await ensure_meta(song["id"], sub=None, row=song)
            out.append(selection.Candidate(song_id=song["id"], source=source, reason=reason))

    SCENE_SYSTEM = (
        "You judge which artists belong on a radio station. Reply ONLY with a JSON object mapping each artist "
        "name given to a fit score 0-10 for the listener's request: 10 = defines that genre or scene, 7 = a fan "
        "of exactly that would happily hear them, 3 = neighbouring genre, 0 = wrong. Judge the artist's usual "
        "sound, not their fame. Use the names exactly as given."
    )

    async def scene_fit(text: str, names: list[str], keep: int = 7) -> list[str] | None:
        """Library artists that fit the request, scored by the LLM in batches; None when it gave no answer."""
        kept: list[str] = []
        answered = False
        for i in range(0, len(names), 150):
            batch = names[i:i + 150]
            data = await services.llm.chat_json(SCENE_SYSTEM, f"Request: {text!r}\nArtists: " + "; ".join(batch))
            if not data:
                continue
            answered = True
            for name in batch:
                try:
                    if float(data.get(name, 0)) >= keep:
                        kept.append(name)
                except (TypeError, ValueError):
                    pass
        return kept if answered else None

    async def interpret(text: str, current_vibe: str | None, now: dict[str, Any] | None, sub: Any) -> dict[str, Any] | None:
        """LLM read of a vibe or call-in, with artists and genres checked against the library."""
        now_line = (
            f"\nNow playing: {now.get('title') or '?'} by {now.get('artist') or '?'}"
            f" (genre: {now.get('genre') or 'unknown'}). \"this\" means this song."
            if now else ""
        )
        data = await services.llm.chat_json(
            INTERPRET_SYSTEM, f"Listener says: {text!r}\nCurrent vibe: {current_vibe or 'unset'}.{now_line}"
        )
        if not data:
            return None
        said = text.lower()

        def strs(key: str) -> list[str]:
            val = data.get(key)
            return [str(v).strip() for v in val if str(v).strip()] if isinstance(val, list) else []

        data["artists"] = await resolve_artists(strs("artists") or strs("include_artists"), said, now, sub)
        data["exclude_artists"] = await resolve_artists(strs("exclude_artists"), said, now, sub)
        # A genre the listener named wins outright; mood-derived genres are only a fallback. Named means the
        # word is in what they typed, so the model can't widen "midwest emo" into "rock".
        named = [g for g in strs("genres") if g.lower() in said]
        data["genres"] = await resolve_genres(named or strs("mood_genres")[:3] or strs("genres")[:3], sub)
        data["exclude_genres"] = strs("exclude_genres")
        if not data["genres"]:
            data["scene_artists"] = []
        else:
            names = services.kb.library_names()
            fit = await scene_fit(text, names) if names else None
            # Judged against the actual library when we know it; otherwise the model's own list, kept if present.
            data["scene_artists"] = fit if fit is not None else await library_artists(strs("scene_artists")[:40], sub)
        return data

    SOURCE_SONG_CAP = 600
    SOURCE_ALBUM_CAP = 40

    def source_view(source: dict[str, Any]) -> SourceView:
        return SourceView(type=source["type"], id=source["id"], name=source["name"],
                          home_artists=source["home_artists"], song_count=len(source["song_ids"]))

    def popularity_weights(artist: str, songs: list[dict[str, Any]]) -> dict[str, float]:
        """Home weight per song from the cached ListenBrainz top recordings: 1 (unknown) up to 7 (most played)."""
        body = services.kb.cached_popular(artist)
        top = {_norm_name(re.sub(r"[\(\[].*?[\)\]]", "", r.get("name") or "")): int(r.get("listens") or 0)
               for r in (body or {}).get("songs", [])}
        top.pop("", None)
        if not top:
            return {}
        best = max(top.values()) or 1
        out: dict[str, float] = {}
        for song in songs:
            listens = top.get(_norm_name(re.sub(r"[\(\[].*?[\)\]]", "", song.get("title") or "")))
            if listens:
                out[song["id"]] = round(1.0 + 6.0 * (listens / best) ** 0.5, 3)
        return out

    async def resolve_source(kind: str, source_id: str, sub: Any) -> tuple[str, dict[str, Any]] | None:
        """Resolve an artist, album or playlist through Subsonic into (title, source dict); None when not found."""
        songs: list[dict[str, Any]] = []
        name = ""
        album_artist = ""
        similar_names: list[str] = []
        if kind == "artist":
            artist = await services.subsonic.get_artist(sub, source_id)
            if not artist:
                return None
            name = artist.get("name") or ""
            album_ids = [a["id"] for a in artist.get("album") or [] if isinstance(a, dict) and a.get("id")][:SOURCE_ALBUM_CAP]
            for i in range(0, len(album_ids), 8):
                for al in await asyncio.gather(*(services.subsonic.get_album(sub, x) for x in album_ids[i:i + 8])):
                    songs += [x for x in (al or {}).get("song") or [] if isinstance(x, dict) and x.get("id")]
            similar_names = await services.subsonic.similar_artist_names(sub, source_id)
        elif kind == "album":
            album = await services.subsonic.get_album(sub, source_id)
            if not album:
                return None
            name = album.get("name") or ""
            album_artist = album.get("artist") or ""
            songs = [x for x in album.get("song") or [] if isinstance(x, dict) and x.get("id")]
        else:
            pl = await services.subsonic.get_playlist(sub, source_id)
            if not pl:
                return None
            name = pl.get("name") or ""
            songs = [x for x in pl.get("entry") or [] if isinstance(x, dict) and x.get("id")]
        if not songs:
            return None
        songs = list({x["id"]: x for x in songs}.values())[:SOURCE_SONG_CAP]
        for song in songs:
            await ensure_meta(song["id"], sub, row=song)

        # Home artists: the artist itself; the album's artist(s); a playlist's most frequent artists.
        leads: dict[str, list] = {}
        for song in songs:
            lead = selection.lead_artist(song.get("artist"))
            if lead:
                leads.setdefault(selection.artist_key(lead), [lead, 0])[1] += 1
        by_count = [v[0] for v in sorted(leads.values(), key=lambda v: -v[1])]
        if kind == "artist":
            home_artists = [name]
        elif kind == "album":
            various = selection.artist_key(album_artist) in ("", "various artists", "various")
            home_artists = by_count[:3] if various else [selection.lead_artist(album_artist) or album_artist]
        else:
            home_artists = by_count[:5]
        home_artists = list(dict.fromkeys(a for a in home_artists if a))

        weights: dict[str, float] = {}
        if kind in ("artist", "album") and home_artists:
            weights = popularity_weights(home_artists[0], songs)
        rng = random.Random()
        ranked = sorted(songs, key=lambda x: -weights.get(x["id"], 1.0))
        if kind == "artist":
            seed_ids = [x["id"] for x in (ranked[:3] if weights else []) + rng.sample(songs, min(4, len(songs)))]
        elif kind == "album":
            seed_ids = [x["id"] for x in rng.sample(songs, min(6, len(songs)))]
        else:
            seed_ids = [x["id"] for x in rng.sample(songs, min(8, len(songs)))]
        seed_ids = list(dict.fromkeys(seed_ids))

        tag_count: dict[str, int] = {}
        for song in songs:
            names = [g.get("name") for g in song.get("genres") or [] if isinstance(g, dict) and g.get("name")]
            for tag in (names or sorted(selection.genre_tags(song.get("genre")))):
                tag_count[tag] = tag_count.get(tag, 0) + 1
        years = [int(x["year"]) for x in songs if str(x.get("year") or "").isdigit() and int(x["year"]) > 1900]
        decade = int(statistics.median(years)) // 10 * 10 if years else None
        similar = list(dict.fromkeys(similar_names))
        for a in home_artists[:2]:
            for n, _score in services.kb.similar_in_library(a, n=15):
                if n not in similar:
                    similar.append(n)
        home_keys = {selection.artist_key(a) for a in home_artists}
        info = source_mix.SourceInfo(
            type=kind, id=source_id, name=name, home_artists=home_artists,
            song_ids=[x["id"] for x in songs], seed_ids=seed_ids, weights=weights,
            similar_artists=[n for n in similar if selection.artist_key(n) not in home_keys][:30],
            genres=[t for t, _c in sorted(tag_count.items(), key=lambda kv: -kv[1])[:3]], decade=decade,
        )
        return f"{name} Radio", dataclasses.asdict(info)

    @app.post("/v1/stations", dependencies=[Auth])
    async def create_station(req: CreateStationRequest) -> CreateStationResponse:
        if req.seed:
            resolved = await resolve_source(req.seed.type, req.seed.id, req.subsonic)
            if not resolved:
                raise HTTPException(status_code=404, detail=f"{req.seed.type} not found or has no songs")
            title, source = resolved
            station_id = store.create_station(vibe=None, seed_song_id=source["seed_ids"][0] if source["seed_ids"] else None,
                                              title=title, source=source)
            return CreateStationResponse(station_id=station_id, vibe=None, title=title, source=source_view(source))
        seed_song_id = req.seed_song_id
        if not seed_song_id and not req.vibe:
            # No seed and no vibe: seed from a random starred song (a vibe steers via CLAP below).
            starred = await services.subsonic.get_starred2(req.subsonic)
            if starred:
                seed_song_id = random.Random().choice(starred)["id"]
        station_id = store.create_station(vibe=req.vibe, seed_song_id=seed_song_id)
        vibe = (req.vibe or "").strip()
        if vibe:
            data = await interpret(vibe, None, None, req.subsonic)
            rules: dict[str, Any] = {"clap_query": vibe}
            if data:
                if isinstance(data.get("clap_query"), str) and data["clap_query"].strip():
                    rules["clap_query"] = data["clap_query"].strip()
                if data.get("energy") in ("lower", "same", "higher"):
                    rules["energy"] = data["energy"]
                rules["include_artists"] = data["artists"]
                rules["genres"] = data["genres"]
                rules["scene_artists"] = data["scene_artists"]
                rules["exclude_artists"] = data["exclude_artists"]
                rules["exclude_genres"] = data["exclude_genres"]
            store.update_rules(station_id, rules, vibe=vibe)
        if seed_song_id:
            await ensure_meta(seed_song_id, req.subsonic)
            store.add_seed(station_id, seed_song_id)
        return CreateStationResponse(station_id=station_id, vibe=req.vibe)

    @app.get("/v1/knowledge", dependencies=[Auth])
    async def knowledge_status() -> dict[str, Any]:
        return {**services.kb.status(), "genres": services.genres.status()}

    # --- genre pipeline (raw tags -> canonical genres -> album categories + graph) ---

    def kick_genre_sync(u: str | None, t: str | None, s: str | None) -> None:
        """With the listener's own sign-in on the request, check (at most hourly) whether the library's tags changed."""
        if not (u and t and s):
            return

        async def run() -> None:
            if await services.genres.sync_library(services.subsonic, SubsonicAuth(u=u, t=t, s=s)):
                services.kb.poke()

        task = asyncio.create_task(run())
        background.add(task)
        task.add_done_callback(background.discard)

    @app.get("/v1/genres/status", dependencies=[Auth])
    async def genres_status(u: str | None = None, t: str | None = None, s: str | None = None) -> dict[str, Any]:
        """Pipeline progress: state, library snapshot, taxonomy, LLM backlog, timings of the last build."""
        kick_genre_sync(u, t, s)
        return services.genres.status()

    @app.get("/v1/genres/clean", dependencies=[Auth])
    async def genres_clean(u: str | None = None, t: str | None = None, s: str | None = None) -> dict[str, Any]:
        """raw tag -> canonical genres (with the deciding stage), canonical -> parents/family/counts, family totals."""
        kick_genre_sync(u, t, s)
        return services.genres.clean()

    @app.get("/v1/genres/albums", dependencies=[Auth])
    async def genres_albums(since: float = 0.0, limit: int | None = None, offset: int = 0,
                            u: str | None = None, t: str | None = None, s: str | None = None) -> dict[str, Any]:
        """album id -> cleaned genres + families; ``since`` (a ``version`` from an earlier answer) gives only changes."""
        kick_genre_sync(u, t, s)
        return services.genres.albums(since, limit if limit and limit > 0 else None, max(0, offset))

    @app.get("/v1/genres/graph", dependencies=[Auth])
    async def genres_graph(u: str | None = None, t: str | None = None, s: str | None = None) -> dict[str, Any]:
        """Similarity edges between the library's canonical genres (co-occurrence + taxonomy + ListenBrainz)."""
        kick_genre_sync(u, t, s)
        return services.genres.graph()

    @app.post("/v1/genres/rebuild", status_code=202, dependencies=[Auth])
    async def genres_rebuild(u: str | None = None, t: str | None = None, s: str | None = None,
                             force_llm: bool = False, refresh_taxonomy: bool = False) -> dict[str, Any]:
        """Run the pipeline now. With Subsonic u/t/s the library is re-read first; ``force_llm`` forgets cached LLM
        answers; ``refresh_taxonomy`` also asks MusicBrainz for new genre names."""
        if services.genres.status()["state"] == "building":
            return {"started": False, "reason": "already running", "status": services.genres.status()}

        async def run() -> None:
            try:
                if u and t and s:
                    await services.genres.sync_library(services.subsonic, SubsonicAuth(u=u, t=t, s=s), force=True)
                if refresh_taxonomy:
                    await services.genres.refresh_taxonomy_live()
                await services.genres.build(reason="manual", force_llm=force_llm)
            except Exception:  # noqa: BLE001
                logger.exception("genre rebuild failed")

        task = asyncio.create_task(run())
        background.add(task)
        task.add_done_callback(background.discard)
        return {"started": True, "status": services.genres.status()}

    @app.get("/v1/popularity/library", dependencies=[Auth])
    async def library_popularity() -> dict[str, Any]:
        """Cached worldwide listens for library artists and their albums (filled in the background)."""
        return services.kb.library_popularity()

    @app.get("/v1/popularity", dependencies=[Auth])
    async def popularity(artist: str, mbid: str | None = None) -> dict[str, Any]:
        """An artist's albums and songs ranked by ListenBrainz listens; empty lists when unknown."""
        body = await services.kb.popularity(artist, mbid or None, settings.listenbrainz_token)
        return {"artist": artist, "albums": [], "songs": [], **(body or {})}

    @app.get("/v1/stations/{station_id}", dependencies=[Auth])
    async def get_station(station_id: str) -> StationState:
        st = require_station(station_id)
        return StationState(
            station_id=station_id,
            vibe=st["vibe"],
            title=st.get("title"),
            source=source_view(src) if (src := store.get_source(station_id)) else None,
            rules=rules_view(store.get_rules(station_id)),
            recent_history=store.get_history(station_id),
        )

    async def finish_batch(station_id: str, st: dict[str, Any], picked: list[selection.Picked]) -> NextResponse:
        """Persist the picks, add DJ segments by cadence, build the response."""
        # Persist picks (this advances songs_since_dj by len(picked)).
        for p in picked:
            store.add_song_event(station_id, p.song_id, p.info.artist, p.reason)

        song_items = [
            SongItem(
                id=p.song_id,
                title=p.info.title,
                artist=p.info.artist,
                album=p.info.album,
                coverArt=p.info.cover_art,
                durationSec=p.info.duration_sec,
                reason=p.reason,
            ).model_dump()
            for p in picked
        ]

        # 5) DJ cadence: a DJ segment after every DJ_EVERY songs played.
        # Compute where DJs land while walking the batch.
        counter = int(st["songs_since_dj"])
        dj_positions: list[int] = []  # index into song_items after which to insert
        for i in range(len(song_items)):
            counter += 1
            if counter >= settings.dj_every:
                dj_positions.append(i)
                counter -= settings.dj_every
        store.bump_songs_since_dj(station_id, -len(dj_positions) * settings.dj_every)

        items: list[dict[str, Any]] = []
        callin_note = store.get_last_callin(station_id)
        consumed = 0  # songs already placed into `items`
        for pos in dj_positions:
            last = song_items[pos]
            upcoming = song_items[pos + 1] if pos + 1 < len(song_items) else None
            text = await dj.make_dj_text(
                services.llm, last_song=last, next_song=upcoming, recent_callin=callin_note
            )
            clip_id = dj.new_clip_id()
            path = await dj.render_audio(services.tts, text, clip_id, settings.dj_dir)
            dj.record_clip(store, clip_id, station_id, text, path)
            audio_url = f"/v1/dj/{clip_id}.mp3" if path else None
            store.add_dj_event(station_id, clip_id, text, audio_url)
            items.extend(song_items[consumed : pos + 1])
            items.append(DjItem(id=clip_id, text=text, audio_url=audio_url).model_dump())
            consumed = pos + 1
        items.extend(song_items[consumed:])

        return NextResponse.model_validate({"items": items})

    async def source_batch(station_id: str, source: dict[str, Any], rules: dict[str, Any], req: NextRequest) -> list[selection.Picked]:
        """One /next batch for an artist, album or playlist station (rules in source_mix)."""
        sub = req.subsonic
        kind = source["type"]
        home_ids = frozenset(source["song_ids"])
        home_keys = frozenset(selection.artist_key(a) for a in source["home_artists"])
        history = store.get_recent_song_flags(station_id)
        recent_ids = [sid for sid, _a in history]
        recent_artists = [a for _sid, a in history if a]
        for sid in req.recently_played:
            if sid not in recent_ids:
                recent_ids.append(sid)

        def is_home(sid: str, artist: str | None = None) -> bool:
            return sid in home_ids or (kind == "artist" and selection.artist_key(artist) in home_keys)

        flags = [is_home(sid, a) for sid, a in history]
        flags += [is_home(sid) for sid in recent_ids[len(history):]]
        offset = len(history)
        rng = random.Random(f"{station_id}:{offset}")

        negatives = frozenset(store.get_negatives(station_id))
        downweights = store.get_downweights(station_id)
        liked = [sid for sid in store.get_seeds(station_id) if sid not in negatives]
        neg_artists, neg_albums, liked_artists = set(), set(), set()
        for sid in negatives:
            m = store.get_meta(sid) or {}
            neg_artists.add(selection.artist_key(m.get("artist")))
            if sid in home_ids and m.get("album"):
                neg_albums.add(m["album"])
        for sid in liked:
            liked_artists.add(selection.artist_key((store.get_meta(sid) or {}).get("artist")))
        neg_artists.discard("")
        taste = await get_taste(sub)

        def adjust(sid: str, base: float = 1.0) -> float:
            m = store.get_meta(sid) or {}
            w = base
            key = selection.artist_key(m.get("artist"))
            if key in neg_artists and key not in home_keys:
                w *= 0.3  # something by this artist was skipped or disliked
            if key in liked_artists and key not in home_keys:
                w *= 2.0  # something by this artist was liked
            if sid in liked:
                w *= 2.0
            if m.get("album") in neg_albums:
                w *= 0.5  # a skipped song from this album: fewer of its album-mates
            if key not in home_keys and key not in neg_artists and key not in liked_artists:
                w *= taste.bias(key)  # his plays and his skips on other stations, for the neighbours
            return w

        # Home slots: the source's own songs, popular ones weighted up.
        weights = source.get("weights") or {}
        home: list[selection.Candidate] = []
        for sid in source["song_ids"]:
            m = store.get_meta(sid) or {}
            reason = f"by {m.get('artist') or source['name']}" if kind == "artist" else f"from {source['name']}"
            home.append(selection.Candidate(song_id=sid, source="home", reason=reason, weight=adjust(sid, weights.get(sid, 1.0))))

        neighbours: dict[str, list[selection.Candidate]] = {"similar": [], "kin": [], "genre": [], "affinity": []}
        seed_rows: dict[str, dict[str, Any]] = {}

        def add(rows: list[dict[str, Any]], pool: str, reason: str, **kw: Any) -> None:
            for row in rows:
                seed_rows.setdefault(row["item_id"], row)
                neighbours[pool].append(selection.Candidate(song_id=row["item_id"], source=pool, reason=reason, **kw))

        async def add_library_songs(songs: list[dict[str, Any]], pool: str, reason: str) -> None:
            for song in songs:
                await ensure_meta(song["id"], sub, row=song)
                neighbours[pool].append(selection.Candidate(song_id=song["id"], source=pool, reason=reason))

        # 1) Sound-alikes of several seeds, rotating through the station's seeds + liked songs (liked count double).
        seed_pool = [s for s in [*source["seed_ids"], *liked, *liked] if s not in negatives and downweights.get(s, 1.0) > 0.5]
        if not seed_pool:
            seed_pool = rng.sample(source["song_ids"], min(3, len(source["song_ids"])))
        # The newest like always seeds the batch, so a thumbs up is heard at once; the rest rotate.
        chosen = list(dict.fromkeys([*liked[-1:], *(seed_pool[(offset + i) % len(seed_pool)] for i in range(len(seed_pool)))]))[:3]
        for seed_id in chosen:
            title = (store.get_meta(seed_id) or {}).get("title") or seed_id
            add(await services.audiomuse.similar_tracks(seed_id, n=CAND_N), "similar", f"sounds like {title}", seed_id=seed_id)

        # 2) Similar artists (Navidrome getArtistInfo2 at creation, ListenBrainz neighbours, AudioMuse), rotated.
        anchor = source["home_artists"][offset % len(source["home_artists"])] if source["home_artists"] else None
        kin = list(source.get("similar_artists") or [])
        if anchor:
            for row in await services.audiomuse.similar_artists(anchor, n=12):
                if row["artist"] not in kin:
                    kin.append(row["artist"])
        kin_liked = [(store.get_meta(s) or {}).get("artist") for s in liked]
        kin = [lead for lead in dict.fromkeys(selection.lead_artist(k) for k in [*kin_liked, *kin] if k)
               if selection.artist_key(lead) not in home_keys and selection.artist_key(lead) not in neg_artists]
        if kin:
            start = (offset * 3) % len(kin)
            for name in (kin[start:] + kin[:start])[:6]:
                rows = await services.audiomuse.artist_tracks(name)
                if rows:
                    rng.shuffle(rows)
                    add(rows[:3], "kin", f"like {anchor or source['name']}")
                else:
                    songs = await artist_songs(name, sub)
                    await add_library_songs(rng.sample(songs, min(3, len(songs))), "kin", f"like {anchor or source['name']}")

        # 3) Same genre and era, straight from the library tags.
        genres = source.get("genres") or []
        if genres:
            genre = genres[offset % len(genres)]
            decade = source.get("decade")
            songs = await services.subsonic.songs_by_genre(sub, genre, count=200, offset=0)
            if decade:
                dated = [x for x in songs if str(x.get("year") or "").isdigit()]
                songs = [x for x in songs if not str(x.get("year") or "").isdigit() or decade - 3 <= int(x["year"]) <= decade + 12] if dated else songs
            rng.shuffle(songs)
            await add_library_songs(songs[:20], "genre", f"{genre.lower()}" + (f", {decade}s" if decade else ""))

        # 4) Albums and playlists also lean on the artists they contain: other songs by them.
        if kind != "artist":
            for name in source["home_artists"][:3]:
                if selection.artist_key(name) in neg_artists:
                    continue
                songs = [x for x in await artist_songs(name, sub) if x["id"] not in home_ids]
                await add_library_songs(rng.sample(songs, min(4, len(songs))), "affinity", f"more from {name}")

        for sid in seed_rows:
            await ensure_meta(sid, sub)
        for pool in neighbours.values():
            for i, c in enumerate(pool):
                if c.weight == 1.0:
                    pool[i] = dataclasses.replace(c, weight=adjust(c.song_id))

        excluded_artists = frozenset(selection.artist_key(a) for a in rules.get("exclude_artists") or [])
        excluded_genres = frozenset(g.lower() for g in rules.get("exclude_genres") or [])
        state = source_mix.MixState(
            recent_ids=recent_ids, recent_is_home=flags, recent_artists=recent_artists,
            home_ids=home_ids, home_artists=home_keys, negative_ids=negatives,
            excluded_artists=excluded_artists, excluded_genres=excluded_genres,
            artist_gap=ARTIST_GAP, home_artist_gap=0 if kind == "artist" else 2,
        )
        picked = source_mix.mix_source(home, neighbours, resolve_meta, state, req.count, f"{station_id}:{offset}")

        if len(picked) < req.count:  # pools ran dry: random library songs (never home)
            have = {p.song_id for p in picked}
            extra: list[selection.Candidate] = []
            for row in await services.subsonic.get_random_songs(sub, count=req.count * FALLBACK_MULTIPLIER):
                if row["id"] not in have and row["id"] not in home_ids:
                    await ensure_meta(row["id"], sub, row=row)
                    extra.append(selection.Candidate(song_id=row["id"], source="random", reason="exploring the library"))
            picked += selection.select_tracks(
                extra, resolve_meta,
                selection.SelectionState(
                    played_recent=frozenset(recent_ids) | have,
                    recent_artists=[p.info.artist for p in reversed(picked)] + recent_artists[:10],
                    excluded_artists=excluded_artists, excluded_genres=excluded_genres, negative_ids=negatives,
                    artist_gap=ARTIST_GAP,
                ),
                count=req.count - len(picked), seed=f"{station_id}:fallback:{offset}",
            )
        return picked

    async def get_taste(sub: Any) -> Taste:
        """The listener's prior: stats-service plays (optional, asked with the caller's own Subsonic auth) +
        skips/likes across every station."""
        plays, top = await services.stats.profile({"u": sub.u, "t": sub.t, "s": sub.s})
        return Taste(plays=plays, feedback=store.artist_feedback(), top_song_ids=top)

    def ranked(rows: list[dict[str, Any]]) -> list[dict[str, Any]]:
        """AudioMuse rows nearest first (similar_tracks come back unordered; clap results carry a similarity)."""
        if rows and all(isinstance(r.get("distance"), (int, float)) for r in rows):
            return sorted(rows, key=lambda r: r["distance"])
        if rows and all(isinstance(r.get("similarity"), (int, float)) for r in rows):
            return sorted(rows, key=lambda r: -r["similarity"])
        return rows

    @app.post("/v1/stations/{station_id}/next", dependencies=[Auth])
    async def next_items(station_id: str, req: NextRequest) -> NextResponse:
        st = require_station(station_id)
        sub = req.subsonic
        rules = store.get_rules(station_id)
        kick_library_sync(sub)

        # Artist / album / playlist stations mix the source with neighbours, until a call-in steers the station
        # somewhere else (named artists, genres or a vibe), which hands it to the free-form logic below.
        source = store.get_source(station_id)
        if source and not (rules.get("include_artists") or rules.get("genres") or rules.get("clap_query")):
            return await finish_batch(station_id, st, await source_batch(station_id, source, rules, req))

        # Recently played: caller-provided ids first, then our own history.
        recent_ids = list(req.recently_played)
        for sid in store.get_recent_song_ids(station_id, limit=200):
            if sid not in recent_ids:
                recent_ids.append(sid)

        rng = random.Random(f"{station_id}:{len(recent_ids)}")
        asked_artists: list[str] = list(rules.get("include_artists") or [])[:3]
        asked_genres: list[str] = list(rules.get("genres") or [])[:3]
        excluded_keys = {selection.artist_key(a) for a in rules.get("exclude_artists") or []}

        taste = await get_taste(sub)
        negatives = frozenset(store.get_negatives(station_id))

        def usable(sid: str) -> bool:
            """A song worth seeding from: not skipped here, and not by an artist he keeps skipping."""
            artist = selection.artist_key((store.get_meta(sid) or {}).get("artist"))
            return sid not in negatives and not taste.blocked(artist)

        # Seeds for "sounds like": two of the last few songs, not always the newest, so the station doesn't chain
        # sound-alike to sound-alike. A skipped song never seeds anything, and songs by artists he plays seed first
        # (a seed by a stranger drifts away from his taste). Fall back to liked seeds, the station seed, a starred song.
        recent_pool = [sid for sid in recent_ids[:6] if usable(sid)]
        if taste.has_history:
            recent_pool.sort(key=lambda sid: -taste.bias(selection.artist_key((store.get_meta(sid) or {}).get("artist"))))
            recent_pool = recent_pool[:4]
        seeds: list[str] = rng.sample(recent_pool, min(2, len(recent_pool))) if recent_pool else []
        if not seeds:
            seeds = [s_ for s_ in store.get_seeds(station_id) if usable(s_)][:2] or (
                [st["seed_song_id"]] if st["seed_song_id"] and usable(st["seed_song_id"]) else [])
        free_form = not (asked_artists or asked_genres or rules.get("clap_query") or st["seed_song_id"] or store.get_seeds(station_id))
        if free_form and taste.top_song_ids:
            # Plain Stereo FM (no seed, vibe or likes) stays anchored on what he really plays: one of his most played songs seeds every batch.
            fresh = [sid for sid in taste.top_song_ids[:25] if sid not in recent_ids[:30] and sid not in negatives]
            if fresh:
                seeds = [*seeds[:1], rng.choice(fresh)]
        if not seeds and not asked_artists and not asked_genres:
            starred = await services.subsonic.get_starred2(sub)
            if starred:
                seeds = [random.Random().choice(starred)["id"]]

        # The lane: genre tags of the songs this batch is anchored on. A sonic neighbour from another scene
        # (AudioMuse puts pop beside country) is discounted, not banned.
        lane: set[str] = set()
        for sid in [*seeds, *([st["seed_song_id"]] if st["seed_song_id"] else [])]:
            await ensure_meta(sid, sub)
            lane |= selection.genre_tags((store.get_meta(sid) or {}).get("genre"))
        lane -= {"pop", "rock"} if len(lane) > 1 else set()  # the two tags that fit everything say nothing

        downweights = store.get_downweights(station_id)
        candidates: list[selection.Candidate] = []
        seed_rows: dict[str, dict[str, Any]] = {}

        def add(rows: list[dict[str, Any]], source: str, reason: str, rank: bool = False, **kw: Any) -> None:
            if rank:
                rows = ranked(rows)
            for i, row in enumerate(rows):
                seed_rows.setdefault(row["item_id"], row)
                extra = dict(kw)
                if rank and len(rows) > 1:  # the closest neighbours lead, the far tail rarely plays
                    extra["weight"] = kw.get("weight", 1.0) * (1.0 - 0.6 * i / (len(rows) - 1))
                candidates.append(selection.Candidate(song_id=row["item_id"], source=source, reason=reason, **extra))

        # 1) similar_tracks of the seeds: "sounds like".
        for seed_id in seeds:
            rows = await services.audiomuse.similar_tracks(seed_id, n=CAND_N)
            seed_meta = store.get_meta(seed_id) or {}
            add(rows, "similar", f"sounds like {seed_meta.get('title') or seed_id}", rank=True, seed_id=seed_id,
                weight=downweights.get(seed_id, 1.0))

        # 2) CLAP text search on the station's clap_query: "matches the vibe".
        clap_query = rules.get("clap_query")
        if clap_query:
            add(await services.audiomuse.clap_search(clap_query, limit=CAND_N), "clap", f'matches "{clap_query}"', rank=True)

        # 3) Artists like the requested ones (or like whoever just played): different artists, same lane.
        kin_of = asked_artists
        if not kin_of and recent_ids and not asked_genres:
            last_id = next((sid for sid in recent_ids[:6] if usable(sid)), None)
            last = (store.get_meta(last_id) or {}) if last_id else {}
            kin_of = [selection.lead_artist(last.get("artist"))] if last.get("artist") else []
        for artist in kin_of:
            own_key = selection.artist_key(artist)
            kin: list[str] = []
            near = await services.audiomuse.similar_artists(artist, n=25)
            # Artists he plays come first; strangers keep their similarity order behind them.
            near.sort(key=lambda row: -min(taste.bias(selection.artist_key(row["artist"])), 1.5))
            for row in near:
                key = selection.artist_key(row["artist"])
                if key and key != own_key and key not in excluded_keys and not taste.blocked(key) \
                        and key not in {selection.artist_key(k) for k in kin}:
                    kin.append(row["artist"])
                if len(kin) >= 6:
                    break
            for name in kin:
                rows = await services.audiomuse.artist_tracks(name)
                rng.shuffle(rows)
                add(rows[:3], "kin", f"if you like {artist}")
            # ListenBrainz neighbours fill in where AudioMuse hasn't analysed enough yet.
            have = {selection.artist_key(k) for k in kin} | {own_key}
            for name, _score in services.kb.similar_in_library(artist, n=12):
                if len(kin) >= 6:
                    break
                key = selection.artist_key(name)
                if key in have or key in excluded_keys:
                    continue
                have.add(key)
                kin.append(name)
                songs = await artist_songs(name, sub)
                await add_songs(rng.sample(songs, min(3, len(songs))), "kin", f"if you like {artist}", candidates)

        # 4) The requested artists themselves.
        for artist in asked_artists:
            rows = await services.audiomuse.artist_tracks(artist)
            add(rows, "artist", f"you asked for {artist}")
            if len(rows) < 5:  # barely analysed yet: take their songs straight from the library too
                songs = await artist_songs(artist, sub)
                await add_songs(rng.sample(songs, min(CAND_N, len(songs))), "artist", f"you asked for {artist}", candidates)

        # 5) Requested genres, straight from the library's tags. Tags are patchy (most emo bands are tagged
        # "Rock" or "Pop Punk"), so the genre's own artists and their closest relatives also count as in-genre.
        genre_artist_keys: set[str] = set()
        genre_artist_count: dict[str, int] = {}
        genre_artist_name: dict[str, str] = {}
        for genre in asked_genres:
            songs = await services.subsonic.songs_by_genre(sub, genre, count=500)
            rng.shuffle(songs)
            for song in songs:
                key = selection.artist_key(song.get("artist"))
                if key:
                    genre_artist_keys.add(key)
                    genre_artist_count[key] = genre_artist_count.get(key, 0) + 1
                    genre_artist_name.setdefault(key, selection.lead_artist(song.get("artist")))
            for song in songs[:CAND_N]:
                await ensure_meta(song["id"], sub, row=song)
                seed_rows.setdefault(song["id"], {"item_id": song["id"]})
                candidates.append(selection.Candidate(song_id=song["id"], source="genre", reason=genre.lower()))
        if asked_genres and not asked_artists:
            core = sorted(genre_artist_count, key=lambda k: -genre_artist_count[k])[:8]
            for key in core:
                name = genre_artist_name[key]
                close = 0
                for row in await services.audiomuse.similar_artists(name, n=12):
                    kin_key = selection.artist_key(row["artist"])
                    if not kin_key or kin_key == key or kin_key in excluded_keys:
                        continue
                    if kin_key not in genre_artist_keys:
                        genre_artist_keys.add(kin_key)
                        rows = await services.audiomuse.artist_tracks(row["artist"])
                        rng.shuffle(rows)
                        add(rows[:2], "kin", f"{asked_genres[0].lower()}, like {name}")
                    close += 1
                    if close >= 3:
                        break

        # The scene's defining artists (named by the LLM, kept only if in the library) are in-genre whatever
        # their tags say; AudioMuse knows too few artists yet for the kin step above to carry a station.
        if asked_genres and not asked_artists:
            # MusicBrainz tags (votes) say which library artists belong to the genre, whatever the files say.
            tagged = services.kb.artists_in_genres(asked_genres)
            scene = [a for a in rules.get("scene_artists") or [] if selection.artist_key(a) not in excluded_keys]
            scene += [name for key, (name, _w) in tagged.items() if key not in excluded_keys and name not in scene]
            for name in scene:
                genre_artist_keys.add(selection.artist_key(name))
            for name in rng.sample(scene, min(12, len(scene))):
                songs = await artist_songs(name, sub)
                for song in rng.sample(songs, min(2, len(songs))):
                    await ensure_meta(song["id"], sub, row=song)
                    candidates.append(selection.Candidate(song_id=song["id"], source="kin", reason=f"{asked_genres[0].lower()}: {name}"))

        # 5b) The lane itself: songs tagged like the station's anchors, so a seed's scene isn't left to AudioMuse's
        # sonic neighbours alone (they put pop next to country). Generic tags say nothing and are skipped.
        lane_genres = [] if (asked_genres or asked_artists) else sorted(t for t in lane if t not in GENERIC_TAGS)[:2]
        for tag in lane_genres:
            lane_songs = await services.subsonic.songs_by_genre(sub, tag, count=300)
            rng.shuffle(lane_songs)
            for song in lane_songs[:CAND_N]:
                await ensure_meta(song["id"], sub, row=song)
                seed_rows.setdefault(song["id"], {"item_id": song["id"]})
                candidates.append(selection.Candidate(song_id=song["id"], source="genre", reason=tag))

        # A named genre is a hard filter; artists may repeat sooner then, so the station needn't leave the genre.
        required_genres = frozenset(g.lower() for g in asked_genres)
        gap = GENRE_ARTIST_GAP if required_genres else ARTIST_GAP

        # Requests lean the mix toward what was asked for; otherwise sound-alikes lead.
        if asked_artists or asked_genres:
            # Justin 12-05: the vibe matters, sounding alike doesn't; no sound-alike picks on request stations.
            quota = {"artist": 1 if asked_artists else 0, "kin": 2,
                     "genre": 3 if asked_genres else 0, "similar": 0, "clap": 1}
        else:
            quota = {"similar": 1, "clap": 1, "kin": 2, "genre": 1 if lane_genres else 0, "artist": 0}

        # Cache metadata for every candidate (getSong, stored in sqlite).
        for song_id in seed_rows:
            await ensure_meta(song_id, sub)

        excluded_artists = frozenset(selection.artist_key(a) for a in rules.get("exclude_artists") or [])
        excluded_genres = frozenset(g.lower() for g in rules.get("exclude_genres") or [])

        picked = selection.select_tracks(
            candidates,
            resolve_meta,
            selection.SelectionState(
                played_recent=frozenset(recent_ids),
                recent_artists=store.get_recent_artists(station_id, limit=30),
                excluded_artists=excluded_artists,
                excluded_genres=excluded_genres,
                negative_ids=negatives,
                artist_gap=gap,
                quota=quota,
                required_genres=required_genres,
                genre_artists=frozenset(genre_artist_keys),
                taste=taste,
                named_artists=frozenset(selection.artist_key(a) for a in asked_artists),
                lane_tags=frozenset(lane) if not (asked_genres or asked_artists) else frozenset(),
                artist_cap=max(2, req.count // 4),
            ),
            count=req.count,
            seed=f"{station_id}:{len(recent_ids)}",
        )

        # 4) Fallback when candidates run dry: filtered getRandomSongs.
        if len(picked) < req.count:
            have = {p.song_id for p in picked}
            if asked_genres:
                # Never pad a genre station with random songs: dig deeper into the genre instead.
                random_songs = []
                for genre in asked_genres:
                    random_songs += await services.subsonic.songs_by_genre(sub, genre, count=500)
                rng.shuffle(random_songs)
            else:
                random_songs = await services.subsonic.get_random_songs(sub, count=req.count * FALLBACK_MULTIPLIER)
            extra: list[selection.Candidate] = []
            if not asked_genres and taste.has_history:
                # Dry pools: fall back to artists he plays before any random library song.
                lane = taste.anchor_artists(12)
                for key in rng.sample(lane, min(4, len(lane))):
                    songs = await artist_songs(key, sub)
                    for song in rng.sample(songs, min(3, len(songs))):
                        if song["id"] not in have:
                            await ensure_meta(song["id"], sub, row=song)
                            extra.append(selection.Candidate(song_id=song["id"], source="kin", reason="something you play"))
            for row in random_songs:
                if row["id"] in have:
                    continue
                await ensure_meta(row["id"], sub, row=row)
                extra.append(
                    selection.Candidate(song_id=row["id"], source="random", reason="exploring the library")
                )
            more = selection.select_tracks(
                extra,
                resolve_meta,
                selection.SelectionState(
                    played_recent=frozenset(recent_ids) | have,
                    recent_artists=[p.info.artist for p in reversed(picked)]
                    + store.get_recent_artists(station_id, limit=10),
                    excluded_artists=excluded_artists,
                    excluded_genres=excluded_genres,
                    negative_ids=negatives,
                    artist_gap=gap,
                    required_genres=required_genres,
                    genre_artists=frozenset(genre_artist_keys),
                    quota={"kin": 2},
                    taste=taste,
                    named_artists=frozenset(selection.artist_key(a) for a in asked_artists),
                    artist_cap=max(2, req.count // 4),
                ),
                count=req.count - len(picked),
                seed=f"{station_id}:fallback:{len(recent_ids)}",
            )
            picked.extend(more)

        return await finish_batch(station_id, st, picked)

    @app.post("/v1/stations/{station_id}/callin", dependencies=[Auth])
    async def callin(station_id: str, req: CallinRequest) -> CallinResponse:
        st = require_station(station_id)
        rules = store.get_rules(station_id)
        now = None
        if req.now_playing_id:
            await ensure_meta(req.now_playing_id, req.subsonic)
            now = store.get_meta(req.now_playing_id)
        data = await interpret(req.text, st["vibe"], now, req.subsonic)

        if not data:
            # Invalid/failed LLM answer: no change, canned reply.
            reply = "Got it, I'll weave that in. Keep the music coming."
            new_vibe = st["vibe"]
        else:
            reply = data.get("reply") if isinstance(data.get("reply"), str) and data["reply"].strip() else None
            reply = reply or "Got it, I'll weave that in."
            new_vibe = (
                data["vibe"].strip()
                if isinstance(data.get("vibe"), str) and data["vibe"].strip()
                else st["vibe"]
            )
            merged = dict(rules)
            if isinstance(data.get("clap_query"), str) and data["clap_query"].strip():
                merged["clap_query"] = data["clap_query"].strip()
            if data.get("energy") in ("lower", "same", "higher"):
                merged["energy"] = data["energy"]
            # Naming artists or genres steers the station to them; both lists are replaced together, so
            # "now some jazz" drops last call's artists. Exclusions accumulate: "no hip hop" stays.
            if data["artists"] or data["genres"]:
                merged["include_artists"] = data["artists"]
                merged["genres"] = data["genres"]
                merged["scene_artists"] = data["scene_artists"]
            for key in ("exclude_artists", "exclude_genres"):
                merged[key] = sorted(set(merged.get(key) or []) | set(data[key]))
            rules = merged
        # The quick chips act on the current song directly, whatever the LLM made of them.
        if now and req.now_playing_id:
            said = req.text.strip().lower()
            if said.startswith("less like this"):
                store.add_negative(station_id, req.now_playing_id)
                store.add_downweight(station_id, req.now_playing_id, 0.5)
                lead = selection.lead_artist(now.get("artist"))
                if lead:
                    rules = dict(rules)
                    rules["exclude_artists"] = sorted(set(rules.get("exclude_artists") or []) | {lead})
            elif said.startswith("more like this"):
                store.add_seed(station_id, req.now_playing_id)
        store.update_rules(station_id, rules, vibe=new_vibe)
        store.add_callin(station_id, req.text)
        return CallinResponse(reply=reply, vibe=new_vibe, rules=rules_view(rules))


    draft_slots = asyncio.Semaphore(2)  # at most two drafts building at once: each runs a multi-call LLM loop

    @app.exception_handler(RequestValidationError)
    async def validation_error(_request, exc: RequestValidationError) -> JSONResponse:
        # The default handler echoes the request body in "input"; a draft body can carry an API key.
        errors = [{"loc": list(e.get("loc", ())), "msg": e.get("msg", ""), "type": e.get("type", "")} for e in exc.errors()]
        return JSONResponse(status_code=422, content=jsonable_encoder({"detail": errors}))

    @app.post("/v1/playlists/draft", dependencies=[Auth])
    async def playlist_draft_endpoint(req: DraftRequest) -> DraftResponse:
        """A draft playlist from the listener's own library. Writes nothing; the app saves it with createPlaylist."""
        if not req.prompt.strip() and not req.seed:
            raise HTTPException(status_code=422, detail="give a prompt or a seed song")
        key = req.llm.api_key.get_secret_value() if req.llm and req.llm.api_key else None
        if req.llm:
            llm: Any = services.make_llm(req.llm.base_url.rstrip("/"), req.llm.model, key)
        else:
            llm = services.llm
        sub = req.subsonic
        try:
            async with draft_slots:
                work = playlist_draft.Draft(
                    sub=sub, subsonic=services.subsonic, audiomuse=services.audiomuse, stats=services.stats,
                    taste=await get_taste(sub), exclude=set(req.exclude_ids),
                )
                builder = playlist_draft.Builder(work, llm, settings.playlist_max_steps, settings.playlist_timeout)
                length = req.length
                return await builder.build(req.prompt.strip(), length.songs if length else None, length.minutes if length else None,
                                           req.seed.song_id if req.seed else None)
        except playlist_draft.DraftError:
            raise HTTPException(status_code=502, detail="could not build a playlist from the library") from None
        except Exception as exc:  # noqa: BLE001
            logger.warning("playlist draft failed: %s", redact_secrets(f"{type(exc).__name__}: {exc}", key, sub.t, sub.s))
            raise HTTPException(status_code=502, detail="could not build a playlist") from None
        finally:
            if req.llm:
                await llm.aclose()

    @app.get("/v1/discover", dependencies=[Auth])
    async def discover_endpoint(u: str | None = None, t: str | None = None, s: str | None = None, refresh: bool = False,
                                reroll: bool = False) -> dict[str, Any]:
        """Shelves of music the listener doesn't own: artists they might like, missing albums, new releases, a wishlist.

        ``refresh=true`` (or ``reroll=true``) draws a different set instead of the cached page."""
        if not (u and t and s):
            raise HTTPException(status_code=422, detail="Subsonic u, t and s are required")
        sub = {"u": u, "t": t, "s": s}
        if services.kb.library_stale():
            await services.kb.sync_library(lambda: services.subsonic.get_artists(SubsonicAuth(**sub)))
        d = Discover(store=store, kb=services.kb, subsonic=services.subsonic, stats=services.stats, mb=services.mb,
                     lb=services.lb, lidarr=services.lidarr, genres=services.genres, ttl=settings.discover_ttl)
        try:
            page = await d.build(sub, refresh=refresh or reroll)
        except Exception as exc:  # noqa: BLE001
            logger.warning("discover failed: %s", redact_secrets(f"{type(exc).__name__}: {exc}", t, s))
            raise HTTPException(status_code=502, detail="could not build Discover") from None
        return {"canRequest": services.lidarr.enabled, **page}

    def discover_user(u: str | None) -> str:
        if not u:
            raise HTTPException(status_code=422, detail="Subsonic u is required")
        return u

    @app.post("/v1/discover/hide", dependencies=[Auth])
    async def discover_hide(req: DiscoverHide, u: str | None = None) -> dict[str, Any]:
        """Not interested: hide an artist or album for this listener until it is undone."""
        user = discover_user(u)
        store.hide(user, req.kind, hide_nkey(req.kind, req.name, req.artist), req.mbid, req.name, req.artist)
        return {"hidden": True, "hiddenCount": len(store.hidden(user))}

    @app.post("/v1/discover/unhide", dependencies=[Auth])
    async def discover_unhide(req: DiscoverHide, u: str | None = None) -> dict[str, Any]:
        """Undo a Not interested."""
        user = discover_user(u)
        n = store.unhide(user, req.kind, hide_nkey(req.kind, req.name, req.artist), req.mbid)
        return {"removed": n, "hiddenCount": len(store.hidden(user))}

    @app.get("/v1/discover/hidden", dependencies=[Auth])
    async def discover_hidden(u: str | None = None) -> dict[str, Any]:
        """What this listener hid: [{kind, name, artist, mbid, hiddenAt}], newest first."""
        rows = store.hidden(discover_user(u))
        return {"items": [{"kind": r["kind"], "name": r["name"], "artist": r["artist"], "mbid": r["mbid"],
                           "hiddenAt": int(r["hidden_at"])} for r in rows]}

    @app.post("/v1/discover/request", dependencies=[Auth])
    async def discover_request(req: DiscoverRequest, u: str | None = None) -> dict[str, Any]:
        """Send an artist or album to Lidarr (monitored, then searched) and remember it as requested."""
        if not services.lidarr.enabled:
            raise HTTPException(status_code=503, detail="Lidarr not configured")
        try:
            status = await (services.lidarr.add_artist(req.mbid) if req.kind == "artist" else services.lidarr.add_album(req.mbid))
        except LidarrError as exc:
            logger.warning("discover request failed: %s", exc)
            raise HTTPException(status_code=502, detail="Lidarr could not take that request") from None
        store.mark_requested(req.kind, req.mbid, req.name)
        services.requests.record_discover(u or "default", req.kind, req.mbid, req.name)
        return {"status": "requested", "lidarr": status}

    # --- Requests: search for music the library lacks, ask Lidarr for it, follow it until it plays ---

    def requests_sub(u: str | None, t: str | None, s: str | None) -> dict[str, str]:
        if not services.requests.enabled:
            raise HTTPException(status_code=503, detail="Lidarr not configured")
        if not (u and t and s):
            raise HTTPException(status_code=422, detail="Subsonic u, t and s are required")
        sub = {"u": u, "t": t, "s": s}
        services.requests.remember(sub)
        return sub

    def requests_user(u: str | None) -> str:
        if not services.requests.enabled:
            raise HTTPException(status_code=503, detail="Lidarr not configured")
        return discover_user(u)

    @app.get("/v1/requests/search", dependencies=[Auth])
    async def requests_search(q: str = "", u: str | None = None, t: str | None = None, s: str | None = None) -> dict[str, Any]:
        """Artists and albums Lidarr (MusicBrainz) knows for ``q``, each with state library | requested | none."""
        sub = requests_sub(u, t, s)
        return await services.requests.search(sub, q)

    @app.get("/v1/requests/options", dependencies=[Auth])
    async def requests_options(u: str | None = None) -> dict[str, Any]:
        """Root folders and quality / metadata profiles for the add sheet's More options, with the defaults."""
        requests_user(u)
        try:
            return await services.requests.options()
        except LidarrError as exc:
            logger.warning("requests options failed: %s", exc)
            raise HTTPException(status_code=502, detail="Lidarr is not answering") from None

    @app.get("/v1/requests/artist/{mbid}", dependencies=[Auth])
    async def requests_artist(mbid: str, u: str | None = None, t: str | None = None, s: str | None = None) -> dict[str, Any]:
        """An artist before adding: image, overview, discography (Album / EP / Single) with a state on each."""
        sub = requests_sub(u, t, s)
        if not re.fullmatch(MBID_RE, mbid):
            raise HTTPException(status_code=422, detail="not a MusicBrainz id")
        try:
            return await services.requests.artist_preview(sub, mbid)
        except LookupError:
            raise HTTPException(status_code=404, detail="artist not found") from None

    @app.post("/v1/requests/artist", dependencies=[Auth])
    async def requests_add_artist(req: RequestArtistBody, u: str | None = None) -> dict[str, Any]:
        user = requests_user(u)
        opts = req.options.model_dump(exclude_none=True) if req.options else None
        try:
            return await services.requests.add_artist(user, req.mbid, req.name, req.monitor,
                                                      [a.model_dump() for a in req.albums], opts)
        except RequestError as exc:
            raise HTTPException(status_code=422, detail=str(exc)) from None
        except LidarrOptionError as exc:
            raise HTTPException(status_code=422, detail=str(exc)) from None
        except LidarrError as exc:
            logger.warning("request failed: %s", exc)
            raise HTTPException(status_code=502, detail="Lidarr could not take that request") from None

    @app.post("/v1/requests/album", dependencies=[Auth])
    async def requests_add_album(req: RequestAlbumBody, u: str | None = None) -> dict[str, Any]:
        user = requests_user(u)
        opts = req.options.model_dump(exclude_none=True) if req.options else None
        try:
            return await services.requests.add_album(user, req.mbid, req.title, req.artist, req.artistMbid, opts)
        except RequestError as exc:
            raise HTTPException(status_code=422, detail=str(exc)) from None
        except LidarrOptionError as exc:
            raise HTTPException(status_code=422, detail=str(exc)) from None
        except LidarrError as exc:
            logger.warning("request failed: %s", exc)
            raise HTTPException(status_code=502, detail="Lidarr could not take that request") from None

    @app.get("/v1/requests", dependencies=[Auth])
    async def requests_list(u: str | None = None, t: str | None = None, s: str | None = None, refresh: bool = False) -> dict[str, Any]:
        """What was requested from Stereo, newest first, each with a status worked out from Lidarr and Navidrome."""
        sub = requests_sub(u, t, s)
        return await services.requests.list(sub["u"], sub, fresh=refresh)

    @app.post("/v1/requests/{rid}/retry", dependencies=[Auth])
    async def requests_retry(rid: int, u: str | None = None) -> dict[str, Any]:
        user = requests_user(u)
        try:
            return await services.requests.retry(user, rid)
        except LookupError:
            raise HTTPException(status_code=404, detail="request not found") from None
        except LidarrError as exc:
            logger.warning("retry failed: %s", exc)
            raise HTTPException(status_code=502, detail="Lidarr could not search again") from None

    @app.post("/v1/requests/{rid}/dismiss", dependencies=[Auth])
    async def requests_dismiss(rid: int, u: str | None = None) -> dict[str, Any]:
        """Remove a request from the list. Lidarr is not touched: nothing is unmonitored or deleted there."""
        user = discover_user(u)
        if not services.requests.dismiss(user, rid):
            raise HTTPException(status_code=404, detail="request not found")
        return {"dismissed": True}

    @app.post("/v1/stations/{station_id}/feedback", status_code=204, dependencies=[Auth])
    async def feedback(station_id: str, req: FeedbackRequest) -> None:
        require_station(station_id)
        if req.action == "liked":
            store.add_seed(station_id, req.song_id)
        elif req.action in ("skipped", "disliked"):
            store.add_negative(station_id, req.song_id)
            # Down-weight candidates whose seed was this song.
            store.add_downweight(station_id, req.song_id, 0.5)
        elif req.action == "played":
            meta = store.get_meta(req.song_id) or {}
            store.add_played_event(station_id, req.song_id, meta.get("artist"))

    @app.get("/v1/dj/{clip_id}.mp3", dependencies=[Auth])
    async def dj_audio(clip_id: str):
        clip = store.get_clip(clip_id)
        if not clip or not clip["path"] or not os.path.exists(clip["path"]):
            raise HTTPException(status_code=404, detail="clip not found")
        return FileResponse(clip["path"], media_type="audio/mpeg")

    return app


def _previous_song_desc(store: Store, station_id: str) -> dict[str, Any] | None:
    """Metadata of the most recent song played before this batch (DJ context)."""
    for row in store.get_song_events(station_id, limit=20):
        if row["song_id"]:
            meta = store.get_meta(row["song_id"]) or {}
            return {"title": meta.get("title") or row["song_id"], "artist": row["artist"] or "?"}
    return None