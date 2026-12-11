"""Discover: music he doesn't own yet.

One page, built from what the listener plays (stats service: long-term and recent), starred items, the genre families
of the library, and open data:
- "Artists you might like": ListenBrainz-similar artists that are NOT in the library, each with a "Because you like X"
  reason. Seeds are spread over genre families and no seed fills the shelf.
- "More from artists you have": studio albums (MusicBrainz release groups) missing from the library.
- "New releases": albums and EPs from the last ~90 days by artists he owns and plays.
- "Wishlist": Spotify-history tracks the stats service could not match to the library (empty without stats).

Ownership is judged on normalised titles (``title_key``) against the *whole* library album list, plus the release-group
MBID when Navidrome has it, plus what Lidarr already holds. Anything Lidarr has files for counts as owned; an album or
artist Lidarr merely monitors is shown as "Requested".

Re-rolls: ``build(refresh=True)`` ignores the cached page and samples a different set. What a listener was shown is
remembered for two weeks and de-prioritised; "Not interested" items are hidden for good until undone.

Pure-ish: every upstream is passed in, so tests use fakes. Results are cached in the radio's SQLite store; the
"requested" flag, hidden items and image URLs are overlaid at read time so they are never stale.
"""

from __future__ import annotations

import asyncio
import logging
import math
import random
import re
import time
import unicodedata
from datetime import date, timedelta
from typing import Any, Callable

import httpx

from .selection import artist_key

log = logging.getLogger("stereo_radio.discover")

NEW_RELEASE_DAYS = 90
ARTIST_ITEMS = 24
ALBUM_ITEMS = 24
SEED_QUERIES = 14  # seeds whose similar artists are fetched
RELEASE_SEEDS = 12  # owned artists whose discographies are checked
MB_BUDGET = 8  # uncached MusicBrainz discography fetches per build (1 request a second each)
PER_SEED_CAP = 4  # artist suggestions credited to one seed
PER_ARTIST_ALBUMS = 3  # albums of one artist on the shelf
SEED_FANOUT = 12  # similar artists taken from one seed
SEEN_DAYS = 14
SEEN_FACTOR = 0.12  # weight of something shown in the last SEEN_DAYS
CACHE_SIMILAR = 24 * 3600.0
CACHE_RELEASES = 24 * 3600.0
CACHE_OWNED = 15 * 60.0
CACHE_LIDARR = 10 * 60.0
IMAGE_TTL = 60 * 86400.0
IMAGE_NEG_TTL = 7 * 86400.0
IMAGE_WAIT = 8.0  # seconds a build waits for images and covers; the rest finish in the background

_LOCKS: dict[str, asyncio.Lock] = {}  # one page build per user at a time
_OWNED: dict[str, tuple[float, "Owned"]] = {}
_FILLING: set[str] = set()
_TASKS: set[asyncio.Task] = set()

# --- names ---

_PUNCT_MAP = str.maketrans({"’": "'", "‘": "'", "`": "'", "´": "'", "“": '"', "”": '"',
                            "–": "-", "—": "-", "‐": "-", "‑": "-", "−": "-"})
_EDITION_WORDS = (r"deluxe|expanded|remaster(?:ed)?|anniversary|edition|bonus|version|mono|stereo|explicit|special|"
                  r"collector'?s?|reissue|ep|single|digital|international|japan(?:ese)?")
_BRACKET = re.compile(r"[\(\[][^)\]]*[\)\]]")
_EDI = rf"(?:{_EDITION_WORDS}|\d{{4}}|\d+(?:st|nd|rd|th)|the|and|of|tracks?|super)"
_DASH_TAIL = re.compile(rf"\s[-:]\s*(?:{_EDI}\s*)+$")
_TAIL_WORDS = re.compile(rf"\s(?:{_EDITION_WORDS}|tracks?|super|\d+(?:st|nd|rd|th)|remaster(?:ed)? \d{{4}}|\d{{4}} remaster(?:ed)?)$")
_SPLIT_ARTIST = re.compile(r"\s+(?:feat\.?|featuring|ft\.?|with|vs\.?|x)\s+|\s*[,;/&]\s*|\s+and\s+", re.I)


def _fold(s: str) -> str:
    s = unicodedata.normalize("NFKD", (s or "").translate(_PUNCT_MAP))
    return "".join(c for c in s if not unicodedata.combining(c)).casefold().replace("&", " and ")


def _plain(s: str) -> str:
    return re.sub(r"[\W_]+", " ", s).strip()


def title_key(title: str) -> str:
    """'Night Signals (Deluxe Edition)', 'night signals - EP', 'Night Signals - Remastered 2011' and 'Night  Signals'
    are one album. Casefolds, drops accents, unifies quotes, dashes and '&', cuts edition/remaster/EP/single
    suffixes and bracketed edition notes (other brackets, such as '(Part 2)', are kept), strips punctuation."""
    t = _fold(title)

    def bracket(m: re.Match) -> str:
        inner = m.group(0)[1:-1]
        return " " if re.search(rf"\b(?:{_EDITION_WORDS}|\d{{4}})\b|\d+(?:st|nd|rd|th)", inner) else m.group(0)

    t = _BRACKET.sub(bracket, t)
    t = _DASH_TAIL.sub("", t)
    out = _plain(t.replace("'", ""))
    while True:
        cut = _TAIL_WORDS.sub("", out)
        if cut == out or not cut:
            break
        out = cut.strip()
    return out or _plain(_fold(title).replace("'", ""))


album_key = title_key  # the older name


def artist_norm(name: str) -> str:
    """'The Glass Orchard', 'Glass Orchard' and 'GLASS ORCHARD' compare equal; accents and '&' are folded."""
    t = _plain(_fold(name).replace("'", ""))
    return re.sub(r"^the\s+", "", t)


def artist_aliases(name: str) -> set[str]:
    """The credit and each of its parts: 'A & B feat. C' -> {a b c, a, b, c} (normalised)."""
    out = {artist_norm(name)}
    for part in _SPLIT_ARTIST.split(name or ""):
        if part and part.strip():
            out.add(artist_norm(part))
    out.discard("")
    return out


def album_nkey(artist: str, title: str) -> str:
    return f"{artist_norm(artist)}|{title_key(title)}"


class Owned:
    """A set of albums judged by release-group MBID or by (artist, normalised title)."""

    def __init__(self) -> None:
        self._titles: dict[str, set[str]] = {}
        self._mbids: set[str] = set()

    def __len__(self) -> int:
        return len(self._titles) + len(self._mbids)

    def add(self, title: str, artists: list[str], mbid: str | None = None) -> None:
        tk = title_key(title)
        if mbid:
            self._mbids.add(mbid.lower())
        if tk:
            bucket = self._titles.setdefault(tk, set())
            for a in artists:
                bucket |= artist_aliases(a)

    def has(self, artist: str, title: str, mbid: str | None = None) -> bool:
        if mbid and mbid.lower() in self._mbids:
            return True
        return bool(artist_aliases(artist) & self._titles.get(title_key(title), set()))


def parse_date(s: str) -> date | None:
    """A full YYYY-MM-DD, or YYYY-MM as its first day; a bare year is too vague to call recent."""
    try:
        parts = [int(p) for p in (s or "").split("-")]
        if len(parts) == 3:
            return date(*parts)
        if len(parts) == 2:
            return date(parts[0], parts[1], 1)
    except ValueError:
        pass
    return None


def cover_url(release_group_mbid: str) -> str:
    return f"https://coverartarchive.org/release-group/{release_group_mbid}/front-250"


def artist_item(row: dict[str, Any], reason: str) -> dict[str, Any]:
    return {"kind": "artist", "name": row["name"], "artist": row["name"], "mbid": row["mbid"], "year": None,
            "reason": reason, "coverUrl": None, "imageUrl": None,
            "listenUrl": f"https://listenbrainz.org/artist/{row['mbid']}/"}


def album_item(g: dict[str, Any], artist: str, reason: str) -> dict[str, Any]:
    d = parse_date(g["date"])
    year = d.year if d else (int(g["date"][:4]) if g["date"][:4].isdigit() else None)
    return {"kind": "album", "name": g["title"], "artist": artist, "mbid": g["id"], "year": year, "reason": reason,
            "coverUrl": cover_url(g["id"]), "listenUrl": f"https://musicbrainz.org/release-group/{g['id']}"}


def item_nkey(it: dict[str, Any]) -> str:
    return artist_norm(it["name"]) if it["kind"] == "artist" else album_nkey(it.get("artist") or "", it["name"])


def hide_nkey(kind: str, name: str, artist: str | None) -> str:
    return artist_norm(name) if kind == "artist" else album_nkey(artist or "", name)


def weighted_sample(rng: random.Random, weights: list[float], k: int) -> list[int]:
    """k distinct indexes, drawn without replacement with probability proportional to the weights (Efraimidis-Spirakis)."""
    keyed = sorted(((rng.random() ** (1.0 / max(w, 1e-9)), i) for i, w in enumerate(weights) if w > 0), reverse=True)
    return [i for _k, i in keyed[:k]]


class Discover:
    def __init__(self, *, store: Any, kb: Any, subsonic: Any, stats: Any, mb: Any, lb: Any, lidarr: Any = None, genres: Any = None,
                 today: Callable[[], date] = date.today, ttl: float = 3 * 3600.0, rng: random.Random | None = None) -> None:
        self.store, self.kb, self.subsonic, self.stats, self.mb, self.lb = store, kb, subsonic, stats, mb, lb
        self.lidarr, self.genres = lidarr, genres
        self._today = today
        self._ttl = ttl
        self._rng = rng or random.Random()

    # --- cached upstream calls (a failure is "no data", never an error page) ---

    async def _similar(self, mbid: str) -> list[dict[str, Any]]:
        key = f"similar:{mbid}"
        hit = self.store.cache_get(key, CACHE_SIMILAR)
        if hit is not None:
            return hit
        try:
            rows = await self.lb.similar_artists(mbid)
        except (httpx.HTTPError, ValueError) as exc:
            log.warning("discover: listenbrainz similar failed (%s)", type(exc).__name__)
            return []
        self.store.cache_put(key, rows)
        return rows

    def _rgs_cached(self, mbid: str) -> list[dict[str, Any]] | None:
        return self.store.cache_get(f"rgs:{mbid}", CACHE_RELEASES)

    async def _release_groups(self, mbid: str) -> list[dict[str, Any]]:
        hit = self._rgs_cached(mbid)
        if hit is not None:
            return hit
        try:
            rows = await self.mb.release_groups(mbid)
        except (httpx.HTTPError, ValueError) as exc:
            log.warning("discover: musicbrainz release groups failed (%s)", type(exc).__name__)
            return []
        self.store.cache_put(f"rgs:{mbid}", rows)
        return rows

    # --- what he owns ---

    async def _owned(self, sub: dict[str, str], fresh: bool) -> Owned | None:
        """Every album in the library, as one index; None when the library can't be asked and no snapshot exists."""
        hit = _OWNED.get(sub["u"])
        if hit and not fresh and time.monotonic() - hit[0] < CACHE_OWNED:
            return hit[1]
        from .models import SubsonicAuth
        rows: list[dict[str, Any]] | None = None
        try:
            rows = await self.subsonic.all_albums(SubsonicAuth(**sub))
        except Exception as exc:  # noqa: BLE001
            log.warning("discover: library album list failed (%s)", type(exc).__name__)
        owned = Owned()
        if rows is None and self.genres is not None:
            rows = self.genres.library_albums() or None  # the last snapshot: a little stale beats showing owned albums
        if rows is None:
            return hit[1] if hit else None
        for a in rows:
            names = [a.get("artist") or ""] + [x.get("name") or "" for x in a.get("artists") or [] if isinstance(x, dict)]
            names += [a.get("displayArtist") or ""]
            owned.add(a.get("name") or a.get("title") or "", [n for n in names if n], a.get("musicBrainzId") or a.get("mbid"))
        _OWNED[sub["u"]] = (time.monotonic(), owned)
        return owned

    async def _lidarr(self) -> tuple[Owned, Owned, set[str]]:
        """(albums Lidarr has files for, albums/artists it only wants, monitored artist MBIDs). Empty when Lidarr is off or down."""
        have, want, artists = Owned(), Owned(), set()
        if self.lidarr is None or not getattr(self.lidarr, "enabled", False):
            return have, want, artists
        data = self.store.cache_get("lidarr:library", CACHE_LIDARR)
        if data is None:
            try:
                data = await self.lidarr.library()
            except Exception as exc:  # noqa: BLE001
                log.warning("discover: lidarr library failed (%s)", type(exc).__name__)
                return have, want, artists
            self.store.cache_put("lidarr:library", data)
        for a in data.get("albums", []):
            if a.get("files", 0) > 0:
                have.add(a["title"], [a["artist"]], a["mbid"])
            elif a.get("monitored"):
                want.add(a["title"], [a["artist"]], a["mbid"])
        artists = {a["mbid"].lower() for a in data.get("artists", []) if a.get("monitored")}
        return have, want, artists

    async def _owns_track(self, sub: dict[str, str], artist: str, title: str) -> bool:
        """A single or EP whose title track is already a song in the library (the song is on an owned album)."""
        from .models import SubsonicAuth
        try:
            songs = await self.subsonic.search_songs(SubsonicAuth(**sub), f"{artist} {title}", 20)
        except Exception:  # noqa: BLE001
            return False
        want = artist_aliases(artist)
        return any(title_key(s.get("title") or "") == title_key(title) and want & artist_aliases(s.get("artist") or "") for s in songs or [])

    # --- seeds ---

    def _families(self) -> dict[str, dict[str, float]]:
        try:
            return self.genres.artist_families() if self.genres is not None else {}
        except Exception:  # noqa: BLE001
            return {}

    async def _seed_pool(self, sub: dict[str, str], library: list[dict[str, Any]]) -> list[dict[str, Any]]:
        """Library artists (with an MBID) he plays or starred, scored from long-term plays, recent plays and stars.

        Plays are log-scaled so a thousand plays is not ten times a hundred; the score is capped at 1 so no single
        artist outweighs the rest."""
        by_key = {a["key"]: a for a in library if a.get("mbid")}
        plays, _ = await self.stats.profile(sub)
        recent: dict[str, float] = {}
        ranges = getattr(self.stats, "artist_plays", None)
        if ranges is not None:
            for rng_name, w in (("30d", 0.65), ("6m", 0.35)):
                try:
                    r = await ranges(sub, rng_name)
                except Exception:  # noqa: BLE001
                    r = {}
                top = max(r.values(), default=0)
                for k, n in r.items():
                    recent[k] = recent.get(k, 0.0) + w * math.log1p(n) / math.log1p(top) if top else 0.0
        starred: set[str] = set()
        try:
            from .models import SubsonicAuth
            artists, album_artists = await self.subsonic.starred_artists_albums(SubsonicAuth(**sub))
            starred = {artist_key(n) for n in artists + album_artists}
        except Exception as exc:  # noqa: BLE001
            log.warning("discover: starred lookup failed (%s)", type(exc).__name__)
        top_long = max(plays.values(), default=0)
        fams = self._families()
        pool = []
        for k, a in by_key.items():
            long_s = math.log1p(plays.get(k, 0)) / math.log1p(top_long) if top_long else 0.0
            score = min(1.0, 0.45 * long_s + 0.4 * recent.get(k, 0.0) + (0.5 if k in starred else 0.0))
            if score <= 0:
                continue
            f = fams.get(k) or {}
            pool.append({**a, "score": score, "family": max(f, key=f.get) if f else ""})
        pool.sort(key=lambda s: -s["score"])
        return pool

    def _pick_seeds(self, pool: list[dict[str, Any]], n: int) -> list[dict[str, Any]]:
        """n seeds drawn by score (so a re-roll starts from other artists), at most ~a third from one genre family."""
        cap = max(3, math.ceil(n * 0.34))
        chosen: list[dict[str, Any]] = []
        left = list(pool[:60])
        per_family: dict[str, int] = {}
        while left and len(chosen) < n:
            weights = [(s["score"] ** 1.5) + 0.01 if not s["family"] or per_family.get(s["family"], 0) < cap else 0.0 for s in left]
            idx = weighted_sample(self._rng, weights, 1)
            if not idx:
                cap += cap  # only a few families to draw from: loosen rather than return too few seeds
                continue
            s = left.pop(idx[0])
            chosen.append(s)
            if s["family"]:
                per_family[s["family"]] = per_family.get(s["family"], 0) + 1
        return chosen

    # --- hidden and seen ---

    def _hidden(self, user: str) -> tuple[set[str], set[str], set[str], set[str]]:
        """(artist nkeys, artist mbids, album nkeys, album mbids) he is not interested in."""
        rows = self.store.hidden(user)
        return ({r["nkey"] for r in rows if r["kind"] == "artist"}, {r["mbid"] for r in rows if r["kind"] == "artist" and r["mbid"]},
                {r["nkey"] for r in rows if r["kind"] == "album"}, {r["mbid"] for r in rows if r["kind"] == "album" and r["mbid"]})

    @staticmethod
    def _is_hidden(it: dict[str, Any], hid: tuple[set[str], set[str], set[str], set[str]]) -> bool:
        a_n, a_m, al_n, al_m = hid
        if it["kind"] == "artist":
            return item_nkey(it) in a_n or (it.get("mbid") or "") in a_m
        if it["kind"] == "album":
            by_artist = any(x in a_n for x in artist_aliases(it.get("artist") or "")) and bool(a_n)
            return item_nkey(it) in al_n or (it.get("mbid") or "") in al_m or by_artist
        return False

    # --- build ---

    async def build(self, sub: dict[str, str], refresh: bool = False) -> dict[str, Any]:
        """The shelves for a listener: cached ``ttl`` seconds per user, rebuilt (a different draw) when ``refresh``.
        Requested flags, hidden items and images are always current."""
        ckey = f"page:{sub['u']}"
        page = None if refresh else self.store.cache_get(ckey, self._ttl)
        if page is None:
            lock = _LOCKS.setdefault(ckey, asyncio.Lock())
            async with lock:
                page = None if refresh else self.store.cache_get(ckey, self._ttl)
                if page is None:
                    page = await self._build(sub, fresh=refresh)
                    self.store.cache_put(ckey, page)
        return self._overlay(sub["u"], page)

    def _overlay(self, user: str, page: dict[str, Any]) -> dict[str, Any]:
        done = self.store.requested()
        hid = self._hidden(user)
        shelves = []
        for sh in page["shelves"]:
            items = []
            for it in sh["items"]:
                if self._is_hidden(it, hid):
                    continue
                it = {**it, "requested": it.get("requested", False) or (it["kind"], it["mbid"]) in done}
                if it["kind"] == "artist" and it.get("mbid"):
                    hit = self.store.cache_age(f"img:{it['mbid']}")
                    if hit and hit[0].get("url"):
                        it["imageUrl"] = hit[0]["url"]
                elif it["kind"] == "album" and it.get("mbid"):
                    hit = self.store.cache_age(f"cov:{it['mbid']}")
                    if hit and "url" in hit[0]:
                        it["coverUrl"] = hit[0]["url"]
                items.append(it)
            if items:
                shelves.append({**sh, "items": items})
        return {**page, "shelves": shelves, "hiddenCount": len(self.store.hidden(user))}

    async def _build(self, sub: dict[str, str], fresh: bool) -> dict[str, Any]:
        user = sub["u"]
        library = self.kb.library_artists()
        lib_keys = {a["key"] for a in library}
        lib_norm = {artist_norm(a["name"]) for a in library}
        lib_mbids = {a["mbid"] for a in library if a.get("mbid")}
        pool = await self._seed_pool(sub, library)
        hid = self._hidden(user)
        seen = self._seen(user)
        owned = await self._owned(sub, fresh)
        lid_have, lid_want, lid_artists = await self._lidarr()
        requested_db = self.store.requested()
        shelves: list[dict[str, Any]] = []

        # Artists you might like
        artists = await self._artist_suggestions(pool, lib_keys, lib_norm, lib_mbids, hid, seen, lid_artists, requested_db)
        if artists:
            shelves.append({"id": "artists", "title": "Artists you might like", "kind": "artist", "items": artists})

        # More from artists you have / New releases
        missing, recent = await self._album_suggestions(sub, pool, owned, lid_have, lid_want, hid, seen, requested_db)
        if missing:
            shelves.append({"id": "missing", "title": "More from artists you have", "kind": "album", "items": missing})
        if recent:
            shelves.append({"id": "new", "title": "New releases", "kind": "album", "items": recent})

        # Wishlist (Spotify-history tracks the library lacks); empty without stats
        wish = []
        for r in await self.stats.unmatched(sub):
            if r.get("title") and r.get("artist"):
                uri = str(r.get("spotify_uri") or "")
                tid = uri.rsplit(":", 1)[-1] if uri.startswith("spotify:track:") else ""
                wish.append({"kind": "song", "name": r["title"], "artist": r["artist"], "mbid": "", "year": None,
                             "reason": f"{int(r.get('plays') or 0)} plays on Spotify, not in your library",
                             "coverUrl": None, "listenUrl": f"https://open.spotify.com/track/{tid}" if tid else None})
        if wish:
            shelves.append({"id": "wishlist", "title": "Wishlist", "kind": "song", "items": wish[:ARTIST_ITEMS]})

        self.store.mark_seen(user, [(it["kind"], item_nkey(it), it.get("mbid")) for sh in shelves for it in sh["items"] if it["kind"] != "song"])
        await self._fill_media(shelves)
        return {"shelves": shelves, "generatedAt": int(time.time())}

    def _seen(self, user: str) -> tuple[set[str], set[str]]:
        rows = self.store.seen_since(user, time.time() - SEEN_DAYS * 86400)
        return {f"{k}:{n}" for k, n, _m in rows}, {m for _k, _n, m in rows if m}

    @staticmethod
    def _was_seen(it: dict[str, Any], seen: tuple[set[str], set[str]]) -> bool:
        return f"{it['kind']}:{item_nkey(it)}" in seen[0] or (it.get("mbid") or "") in seen[1]

    async def _artist_suggestions(self, pool, lib_keys, lib_norm, lib_mbids, hid, seen, lid_artists, requested_db) -> list[dict[str, Any]]:
        seeds = self._pick_seeds(pool, SEED_QUERIES)
        sem = asyncio.Semaphore(4)

        async def one(seed: dict[str, Any]) -> list[dict[str, Any]]:
            async with sem:
                return await self._similar(seed["mbid"])

        results = await asyncio.gather(*(one(s) for s in seeds))
        cands: dict[str, dict[str, Any]] = {}
        for seed, rows in zip(seeds, results):
            top = max((r["score"] for r in rows), default=0) or 1.0
            taken = 0
            for row in rows:
                k = artist_key(row["name"])
                if k in lib_keys or artist_norm(row["name"]) in lib_norm or row["mbid"] in lib_mbids:
                    continue
                item = artist_item(row, "")
                if self._is_hidden(item, hid):
                    continue
                c = cands.setdefault(row["mbid"], {"row": row, "by": {}})
                c["by"][seed["name"]] = max(c["by"].get(seed["name"], 0.0), seed["score"] * (row["score"] / top))
                taken += 1
                if taken >= SEED_FANOUT:
                    break  # one seed brings at most a dozen candidates
        ranked = list(cands.values())
        for c in ranked:
            c["total"] = sum(c["by"].values())
            c["lead"] = max(c["by"], key=c["by"].get)
            c["item"] = artist_item(c["row"], _because(c["by"]))
            if c["row"]["mbid"].lower() in lid_artists or ("artist", c["row"]["mbid"]) in requested_db:
                c["item"]["requested"] = True
        out: list[dict[str, Any]] = []
        per_seed: dict[str, int] = {}
        weights = [(c["total"] ** 2) * (SEEN_FACTOR if self._was_seen(c["item"], seen) else 1.0) for c in ranked]
        while ranked and len(out) < ARTIST_ITEMS:
            idx = weighted_sample(self._rng, weights, 1)
            if not idx:
                break
            i = idx[0]
            c = ranked[i]
            if per_seed.get(c["lead"], 0) >= PER_SEED_CAP:
                weights[i] = 0.0
                continue
            per_seed[c["lead"]] = per_seed.get(c["lead"], 0) + 1
            out.append(c["item"])
            weights[i] = 0.0
            if not any(weights):
                break
        return out

    async def _album_suggestions(self, sub, pool, owned, lid_have, lid_want, hid, seen, requested_db):
        """(missing studio albums, recent releases), both already filtered against everything he owns."""
        if owned is None:  # the library can't be asked: better no album shelves than ones he already has
            return [], []
        seeds = self._pick_seeds(pool, RELEASE_SEEDS)
        since, today = self._today() - timedelta(days=NEW_RELEASE_DAYS), self._today()
        gaps: list[dict[str, Any]] = []
        recent: list[dict[str, Any]] = []
        fetches = 0
        for seed in seeds:
            if self._rgs_cached(seed["mbid"]) is None:
                if fetches >= MB_BUDGET:
                    continue
                fetches += 1
            groups = await self._release_groups(seed["mbid"])
            studio = sorted((g for g in groups if g["primary"] == "Album" and not g["secondary"]), key=lambda g: g["date"], reverse=True)
            for g in studio[:8]:
                if _gone(owned, lid_have, seed["name"], g):
                    continue
                it = album_item(g, seed["name"], f"Not in your library yet, by {seed['name']}")
                it["_w"] = seed["score"]
                gaps.append(it)
            for g in groups:
                d = parse_date(g["date"])
                if g["secondary"] or g["primary"] not in ("Album", "EP") or not d or not (since <= d <= today):
                    continue
                if _gone(owned, lid_have, seed["name"], g):
                    continue
                if await self._owns_track(sub, seed["name"], g["title"]):
                    continue
                recent.append(album_item(g, seed["name"], f"New from {seed['name']}"))
        for it in gaps + recent:
            if lid_want.has(it["artist"], it["name"], it["mbid"]) or ("album", it["mbid"]) in requested_db:
                it["requested"] = True
        gaps = [it for it in gaps if not self._is_hidden(it, hid)]
        recent = [it for it in recent if not self._is_hidden(it, hid)]
        recent.sort(key=lambda it: (it["year"] or 0, it["name"]), reverse=True)
        recent = _dedupe(recent)[:ALBUM_ITEMS]
        taken = {it["mbid"] for it in recent}
        gaps = [it for it in _dedupe(gaps) if it["mbid"] not in taken]
        weights = []
        for it in gaps:
            age = max(0.0, (today.year - (it["year"] or today.year - 10)))
            w = (0.3 + it["_w"]) / (1.0 + age / 8.0)
            weights.append(w * (SEEN_FACTOR if self._was_seen(it, seen) else 1.0))
        out: list[dict[str, Any]] = []
        per_artist: dict[str, int] = {}
        while len(out) < ALBUM_ITEMS and any(weights):
            idx = weighted_sample(self._rng, weights, 1)
            if not idx:
                break
            i = idx[0]
            weights[i] = 0.0
            if per_artist.get(gaps[i]["artist"], 0) >= PER_ARTIST_ALBUMS:
                continue
            per_artist[gaps[i]["artist"]] = per_artist.get(gaps[i]["artist"], 0) + 1
            out.append(gaps[i])
        for it in out:
            it.pop("_w", None)
        return out, recent

    # --- images and covers (cached for a long time; MusicBrainz asks for one request a second) ---

    def _media_todo(self, shelves: list[dict[str, Any]]) -> list[tuple[str, str]]:
        todo: list[tuple[str, str]] = []
        order = {"new": 0, "artists": 1, "missing": 2}
        for sh in sorted((s for s in shelves if s["id"] in order), key=lambda s: order[s["id"]]):
            for it in sh["items"]:
                if not it.get("mbid"):
                    continue
                kind = "img" if it["kind"] == "artist" else "cov"
                hit = self.store.cache_age(f"{kind}:{it['mbid']}")
                ttl = IMAGE_TTL if hit and hit[0].get("url") else IMAGE_NEG_TTL
                if hit is None or hit[1] > ttl:
                    todo.append((kind, it["mbid"]))
        return list(dict.fromkeys(todo))

    async def _fill_media(self, shelves: list[dict[str, Any]]) -> None:
        todo = [t for t in self._media_todo(shelves) if f"{t[0]}:{t[1]}" not in _FILLING]
        if not todo or not hasattr(self.mb, "artist_image"):
            return
        _FILLING.update(f"{k}:{m}" for k, m in todo)
        task = asyncio.ensure_future(self._fill(todo))
        _TASKS.add(task)
        task.add_done_callback(_TASKS.discard)
        await asyncio.wait({task}, timeout=IMAGE_WAIT)

    async def _fill(self, todo: list[tuple[str, str]]) -> None:
        try:
            for kind, mbid in todo:
                try:
                    url = await (self._artist_image(mbid) if kind == "img" else self.mb.release_group_cover(mbid, deep=True))
                except (httpx.HTTPError, ValueError) as exc:
                    log.warning("discover: %s lookup failed (%s)", kind, type(exc).__name__)
                    continue  # not cached: try again next time
                self.store.cache_put(f"{kind}:{mbid}", {"url": url})
        finally:
            _FILLING.difference_update(f"{k}:{m}" for k, m in todo)

    async def _artist_image(self, mbid: str) -> str | None:
        """Wikidata image, else the cover of the artist's first studio album from the Cover Art Archive, else None."""
        url = await self.mb.artist_image(mbid)
        if url:
            return url
        groups = await self._release_groups(mbid)
        for g in sorted((g for g in groups if g["primary"] == "Album" and not g["secondary"]), key=lambda g: g["date"] or "9")[:2]:
            c = await self.mb.release_group_cover(g["id"])
            if c:
                return c
        return None


def _because(by: dict[str, float]) -> str:
    """'Because you like A' (and 'B' when B contributed at least half as much)."""
    ranked = sorted(by.items(), key=lambda kv: -kv[1])
    if len(ranked) > 1 and ranked[1][1] >= 0.5 * ranked[0][1]:
        return f"Because you like {ranked[0][0]} and {ranked[1][0]}"
    return f"Because you like {ranked[0][0]}"


def _gone(owned: Owned, lidarr_have: Owned, artist: str, g: dict[str, Any]) -> bool:
    return owned.has(artist, g["title"], g["id"]) or lidarr_have.has(artist, g["title"], g["id"])


def _dedupe(items: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """One entry per release group, and per (artist, normalised title): a reissue under a second id is the same album."""
    out, ids, keys = [], set(), set()
    for it in items:
        k = album_nkey(it["artist"], it["name"])
        if it["mbid"] in ids or k in keys:
            continue
        ids.add(it["mbid"])
        keys.add(k)
        out.append(it)
    return out
