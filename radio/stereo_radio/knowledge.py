"""Music knowledge index: what each library artist *is*, from open data.

- Library artists come from Navidrome getArtists (crawled with the listener's own sign-in, at most daily).
- MusicBrainz gives each artist an MBID (from the file tags when Navidrome has one, else a name search) and
  its community tags/genres with vote counts -> weighted tags (count / the artist's top count).
- ListenBrainz gives "listeners of X also play Y" from real listening (CC0, no login).

Everything is cached in its own SQLite file and enriched slowly in the background (MusicBrainz asks for
<= 1 request a second), so nothing is looked up while a station is choosing songs.
"""

from __future__ import annotations

import asyncio
import json
import logging
import re
import sqlite3
import threading
import time
from typing import Any, Iterable

import httpx

from .selection import artist_key

log = logging.getLogger("stereo_radio.knowledge")

MB_URL = "https://musicbrainz.org/ws/2"
LB_SIMILAR_URL = "https://labs.api.listenbrainz.org/similar-artists/json"
LB_POPULAR_URL = "https://api.listenbrainz.org/1/popularity"
POPULAR_REFRESH_SEC = 7 * 86400
LB_ALGORITHM = "session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30"
USER_AGENT = "stereo-radio/0.6 (self-hosted personal music radio)"
REFRESH_SEC = 30 * 86400  # re-fetch tags and neighbours monthly
TAG_MIN = 0.3  # an artist "is" a genre when that tag has >= 30% of its top tag's votes

_SCHEMA = """
CREATE TABLE IF NOT EXISTS kb_artists (
    key TEXT PRIMARY KEY,          -- artist_key(name)
    name TEXT NOT NULL,
    mbid TEXT,
    mbid_source TEXT,              -- 'tags' (from the files) | 'search' | 'none'
    tags_at REAL,
    similar_at REAL,
    in_library INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS kb_tags (
    key TEXT NOT NULL,
    tag TEXT NOT NULL,
    weight REAL NOT NULL,
    votes INTEGER NOT NULL,
    source TEXT NOT NULL,          -- 'musicbrainz'
    PRIMARY KEY (key, tag, source)
);
CREATE INDEX IF NOT EXISTS idx_kb_tags_tag ON kb_tags(tag);
CREATE TABLE IF NOT EXISTS kb_similar (
    key TEXT NOT NULL,
    other_key TEXT NOT NULL,
    other_name TEXT NOT NULL,
    score REAL NOT NULL,           -- ListenBrainz score, normalised to the top neighbour = 1
    PRIMARY KEY (key, other_key)
);
CREATE TABLE IF NOT EXISTS kb_popular (
    mbid TEXT PRIMARY KEY,         -- artist MBID
    fetched_at REAL NOT NULL,
    body TEXT NOT NULL             -- JSON {albums: [{name, listens, mbid}], songs: [{name, album, listens}]}
);
CREATE TABLE IF NOT EXISTS kb_artist_pop (
    mbid TEXT PRIMARY KEY,
    listens INTEGER NOT NULL,
    fetched_at REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS kb_meta (k TEXT PRIMARY KEY, v TEXT);
"""


def _norm_name(s: str) -> str:
    return re.sub(r"[^\w]+", " ", (s or "").lower()).strip()


def tag_matches(tag: str, genre: str) -> bool:
    """'midwest emo' is a kind of 'emo' and 'dance pop' of 'pop'; 'pop punk' is not 'pop'."""
    tag, genre = tag.lower().strip(), genre.lower().strip()
    return tag == genre or tag.endswith(" " + genre) or tag.replace("-", " ") == genre.replace("-", " ")


class Knowledge:
    def __init__(self, db_path: str, client: httpx.AsyncClient | None = None, mb_interval: float = 1.1) -> None:
        self._db = sqlite3.connect(db_path, check_same_thread=False)
        self._db.row_factory = sqlite3.Row
        self._db.executescript(_SCHEMA)
        self._lock = threading.Lock()
        self._client = client or httpx.AsyncClient(timeout=20.0, headers={"User-Agent": USER_AGENT})
        self._mb_interval = mb_interval
        self._last_mb = 0.0
        self._mb_down_until = 0.0  # MusicBrainz answered 'busy': do ListenBrainz work meanwhile
        self._syncing = False
        self._task: asyncio.Task | None = None
        self._wake = asyncio.Event()  # poke() ends the idle wait early
        self.idle_hooks: list = []  # async callables run (in order) when artist enrichment has nothing to do; True = did work

    async def aclose(self) -> None:
        if self._task:
            self._task.cancel()
        await self._client.aclose()
        self._db.close()

    def poke(self) -> None:
        """Wake the background loop now (new library snapshot, manual rebuild) instead of at its next 10-minute check."""
        self._wake.set()

    @property
    def db(self) -> sqlite3.Connection:
        return self._db

    @property
    def lock(self) -> threading.Lock:
        return self._lock

    # --- library ---

    def _meta(self, k: str) -> str | None:
        row = self._db.execute("SELECT v FROM kb_meta WHERE k=?", (k,)).fetchone()
        return row["v"] if row else None

    def _set_meta(self, k: str, v: str) -> None:
        with self._lock:
            self._db.execute("INSERT OR REPLACE INTO kb_meta (k, v) VALUES (?, ?)", (k, v))
            self._db.commit()

    def upsert_library(self, artists: Iterable[dict[str, Any]]) -> int:
        """Record Navidrome's artist list; artists no longer in it are kept but marked absent."""
        n = 0
        with self._lock:
            self._db.execute("UPDATE kb_artists SET in_library=0")
            for a in artists:
                name = (a.get("name") or "").strip()
                key = artist_key(name)
                if not key or key in ("various artists", "[unknown artist]"):
                    continue
                mbid = (a.get("musicBrainzId") or "").strip() or None
                self._db.execute(
                    """INSERT INTO kb_artists (key, name, mbid, mbid_source, in_library) VALUES (?, ?, ?, ?, 1)
                       ON CONFLICT(key) DO UPDATE SET in_library=1,
                         mbid=COALESCE(excluded.mbid, kb_artists.mbid),
                         mbid_source=CASE WHEN excluded.mbid IS NOT NULL THEN 'tags' ELSE kb_artists.mbid_source END""",
                    (key, name, mbid, "tags" if mbid else None),
                )
                n += 1
            self._db.commit()
        self._set_meta("library_synced_at", str(time.time()))
        return n

    def library_stale(self, max_age: float = 86400) -> bool:
        at = self._meta("library_synced_at")
        return not at or time.time() - float(at) > max_age

    async def sync_library(self, fetch_artists) -> None:
        """Run ``fetch_artists()`` (-> Navidrome artist rows) and store them; one at a time."""
        if self._syncing:
            return
        self._syncing = True
        try:
            rows = await fetch_artists()
            if rows:
                n = self.upsert_library(rows)
                log.info("knowledge: library has %d artists", n)
        except Exception:  # noqa: BLE001 - background work must never break a station
            log.exception("knowledge: library sync failed")
        finally:
            self._syncing = False

    # --- queries used by the station ---

    def artists_in_genres(self, genres: Iterable[str], min_weight: float = TAG_MIN) -> dict[str, tuple[str, float]]:
        """Library artists whose MusicBrainz tags say they belong to any of ``genres``: key -> (name, weight)."""
        wanted = [g.lower() for g in genres if g]
        out: dict[str, tuple[str, float]] = {}
        if not wanted:
            return out
        rows = self._db.execute(
            """SELECT a.key, a.name, t.tag, t.weight FROM kb_tags t JOIN kb_artists a ON a.key = t.key
               WHERE a.in_library = 1 AND t.weight >= ?""",
            (min_weight,),
        ).fetchall()
        for r in rows:
            if any(tag_matches(r["tag"], g) for g in wanted):
                if r["weight"] > out.get(r["key"], ("", 0.0))[1]:
                    out[r["key"]] = (r["name"], r["weight"])
        return out

    def similar_in_library(self, name: str, n: int = 12) -> list[tuple[str, float]]:
        """ListenBrainz neighbours of ``name`` that are in the library, best first."""
        rows = self._db.execute(
            """SELECT a.name, s.score FROM kb_similar s JOIN kb_artists a ON a.key = s.other_key
               WHERE s.key = ? AND a.in_library = 1 ORDER BY s.score DESC LIMIT ?""",
            (artist_key(name), n),
        ).fetchall()
        return [(r["name"], r["score"]) for r in rows]

    def cached_popular(self, name: str) -> dict[str, Any] | None:
        """The cached ListenBrainz albums/songs of a library artist, without any network call."""
        row = self._db.execute(
            "SELECT p.body FROM kb_artists a JOIN kb_popular p ON p.mbid = a.mbid WHERE a.key = ?", (artist_key(name),)
        ).fetchone()
        return json.loads(row["body"]) if row else None

    def library_artists(self) -> list[dict[str, Any]]:
        """Every library artist the index knows: [{key, name, mbid}] (mbid may be None)."""
        return [dict(r) for r in self._db.execute("SELECT key, name, mbid FROM kb_artists WHERE in_library=1")]

    def library_names(self, limit: int = 600) -> list[str]:
        rows = self._db.execute("SELECT name FROM kb_artists WHERE in_library=1 ORDER BY name LIMIT ?", (limit + 1,)).fetchall()
        return [r["name"] for r in rows] if len(rows) <= limit else []

    def tags_of(self, name: str) -> dict[str, float]:
        rows = self._db.execute("SELECT tag, weight FROM kb_tags WHERE key = ?", (artist_key(name),)).fetchall()
        return {r["tag"]: r["weight"] for r in rows}

    def status(self) -> dict[str, Any]:
        q = lambda sql: self._db.execute(sql).fetchone()[0]  # noqa: E731
        return {
            "artists": q("SELECT COUNT(*) FROM kb_artists WHERE in_library=1"),
            "with_mbid": q("SELECT COUNT(*) FROM kb_artists WHERE in_library=1 AND mbid IS NOT NULL"),
            "mbid_from_tags": q("SELECT COUNT(*) FROM kb_artists WHERE in_library=1 AND mbid_source='tags'"),
            "unmatched": q("SELECT COUNT(*) FROM kb_artists WHERE in_library=1 AND mbid_source='none'"),
            "tagged": q("SELECT COUNT(DISTINCT t.key) FROM kb_tags t JOIN kb_artists a ON a.key=t.key WHERE a.in_library=1"),
            "with_neighbours": q("SELECT COUNT(DISTINCT s.key) FROM kb_similar s JOIN kb_artists a ON a.key=s.key WHERE a.in_library=1"),
            "library_synced_at": self._meta("library_synced_at"),
        }

    # --- popularity (ListenBrainz, needs a user token) ---

    async def popularity(self, name: str, mbid: str | None, token: str | None) -> dict[str, Any] | None:
        """An artist's albums and songs by ListenBrainz listen count, most played first; cached a week.

        None when there's no token or the artist can't be identified."""
        if not token:
            return None
        if not mbid:
            row = self._db.execute("SELECT mbid FROM kb_artists WHERE key=?", (artist_key(name),)).fetchone()
            mbid = row["mbid"] if row and row["mbid"] else None
        if not mbid and time.monotonic() >= self._mb_down_until:
            try:
                mbid = await self.find_mbid(name)
            except RuntimeError:
                mbid = None
        if not mbid:
            return None
        row = self._db.execute("SELECT fetched_at, body FROM kb_popular WHERE mbid=?", (mbid,)).fetchone()
        if row and time.time() - row["fetched_at"] < POPULAR_REFRESH_SEC:
            return json.loads(row["body"])
        headers = {"Authorization": f"Token {token}"}
        try:
            ra = await self._client.get(f"{LB_POPULAR_URL}/top-release-groups-for-artist/{mbid}", headers=headers)
            rs = await self._client.get(f"{LB_POPULAR_URL}/top-recordings-for-artist/{mbid}", headers=headers)
            ra.raise_for_status()
            rs.raise_for_status()
            albums_raw, songs_raw = ra.json(), rs.json()
        except (httpx.HTTPError, ValueError) as e:
            log.warning("knowledge: listenbrainz popularity failed: %s", e)
            return json.loads(row["body"]) if row else None
        body = {
            "albums": [
                {"name": (a.get("release_group") or {}).get("name") or "", "listens": int(a.get("total_listen_count") or 0),
                 "mbid": a.get("release_group_mbid")}
                for a in albums_raw if isinstance(a, dict)
            ],
            "songs": [
                {"name": r.get("recording_name") or "", "album": r.get("release_name"), "listens": int(r.get("total_listen_count") or 0)}
                for r in songs_raw if isinstance(r, dict)
            ],
        }
        with self._lock:
            self._db.execute("INSERT OR REPLACE INTO kb_popular (mbid, fetched_at, body) VALUES (?, ?, ?)",
                             (mbid, time.time(), json.dumps(body)))
            self._db.commit()
        return body

    async def refresh_artist_popularity(self, token: str | None) -> int:
        """Worldwide listen counts for library artists with an MBID, in batches of 100; stale after a week."""
        if not token:
            return 0
        cutoff = time.time() - POPULAR_REFRESH_SEC
        rows = self._db.execute(
            """SELECT a.mbid FROM kb_artists a LEFT JOIN kb_artist_pop p ON p.mbid=a.mbid
               WHERE a.in_library=1 AND a.mbid IS NOT NULL AND (p.fetched_at IS NULL OR p.fetched_at < ?)""",
            (cutoff,),
        ).fetchall()
        mbids = [r["mbid"] for r in rows]
        done = 0
        for i in range(0, len(mbids), 100):
            batch = mbids[i:i + 100]
            try:
                r = await self._client.post(f"{LB_POPULAR_URL}/artist", json={"artist_mbids": batch},
                                            headers={"Authorization": f"Token {token}"})
                r.raise_for_status()
                data = r.json()
            except (httpx.HTTPError, ValueError) as e:
                log.warning("knowledge: listenbrainz artist popularity failed: %s", e)
                break
            now = time.time()
            with self._lock:
                for row in data if isinstance(data, list) else []:
                    if isinstance(row, dict) and row.get("artist_mbid"):
                        self._db.execute("INSERT OR REPLACE INTO kb_artist_pop (mbid, listens, fetched_at) VALUES (?, ?, ?)",
                                         (row["artist_mbid"], int(row.get("total_listen_count") or 0), now))
                        done += 1
                self._db.commit()
        return done

    async def warm_popularity(self, token: str | None, gap: float = 1.0) -> None:
        """Fill the artist and per-artist album popularity caches for the whole library (cached ones are free)."""
        if not token:
            return
        await self.refresh_artist_popularity(token)
        rows = self._db.execute("SELECT name, mbid FROM kb_artists WHERE in_library=1 AND mbid IS NOT NULL").fetchall()
        for r in rows:
            cached = self._db.execute("SELECT fetched_at FROM kb_popular WHERE mbid=?", (r["mbid"],)).fetchone()
            if cached and time.time() - cached["fetched_at"] < POPULAR_REFRESH_SEC:
                continue
            await self.popularity(r["name"], r["mbid"], token)
            await asyncio.sleep(gap)

    def library_popularity(self) -> dict[str, Any]:
        """Everything cached, for library-wide sorting: artist name -> listens, and albums with their artist."""
        artists = {
            r["name"]: r["listens"]
            for r in self._db.execute(
                "SELECT a.name, p.listens FROM kb_artists a JOIN kb_artist_pop p ON p.mbid=a.mbid WHERE a.in_library=1")
        }
        albums: list[dict[str, Any]] = []
        for r in self._db.execute(
                "SELECT a.name, p.body FROM kb_artists a JOIN kb_popular p ON p.mbid=a.mbid WHERE a.in_library=1"):
            # ListenBrainz lists every release group (bootlegs, compilations); the top 60 cover any real library.
            for al in json.loads(r["body"]).get("albums", [])[:60]:
                albums.append({"artist": r["name"], "name": al["name"], "listens": al["listens"]})
        return {"artists": artists, "albums": albums}

    # --- enrichment ---

    async def _mb_get(self, path: str, params: dict[str, str]) -> dict[str, Any] | None:
        wait = self._last_mb + self._mb_interval - time.monotonic()
        if wait > 0:
            await asyncio.sleep(wait)
        self._last_mb = time.monotonic()
        try:
            r = await self._client.get(f"{MB_URL}/{path}", params={**params, "fmt": "json"})
        except httpx.HTTPError as e:
            log.warning("knowledge: musicbrainz %s failed: %s", path, e)
            return None
        if r.status_code == 503:  # busy or rate limited: leave it alone for a few minutes
            self._mb_down_until = time.monotonic() + 300
            log.warning("knowledge: musicbrainz busy, pausing it for 5 minutes")
            return None
        if r.status_code != 200:
            return {}
        try:
            return r.json()
        except ValueError:
            return {}

    async def find_mbid(self, name: str) -> str | None:
        data = await self._mb_get("artist", {"query": f'artist:"{name}"', "limit": "5"})
        if data is None:
            raise RuntimeError("musicbrainz unavailable")
        want = _norm_name(name)
        for a in data.get("artists") or []:
            names = [a.get("name", "")] + [al.get("name", "") for al in a.get("aliases") or []]
            if int(a.get("score") or 0) >= 90 and any(_norm_name(x) == want for x in names):
                return a.get("id")
        return None

    async def fetch_tags(self, key: str, mbid: str) -> bool:
        data = await self._mb_get(f"artist/{mbid}", {"inc": "tags genres"})
        if data is None:
            return False  # busy: retried after the pause
        votes: dict[str, int] = {}
        for t in (data.get("tags") or []) + (data.get("genres") or []):
            name, count = (t.get("name") or "").strip().lower(), int(t.get("count") or 0)
            if name and count > 0:
                votes[name] = max(votes.get(name, 0), count)
        top = max(votes.values(), default=0)
        with self._lock:
            self._db.execute("DELETE FROM kb_tags WHERE key=? AND source='musicbrainz'", (key,))
            for tag, count in votes.items():
                self._db.execute(
                    "INSERT INTO kb_tags (key, tag, weight, votes, source) VALUES (?, ?, ?, ?, 'musicbrainz')",
                    (key, tag, count / top, count),
                )
            self._db.execute("UPDATE kb_artists SET tags_at=? WHERE key=?", (time.time(), key))
            self._db.commit()
        return True

    async def fetch_similar(self, key: str, mbid: str) -> bool:
        try:
            r = await self._client.get(LB_SIMILAR_URL, params={"artist_mbids": mbid, "algorithm": LB_ALGORITHM})
        except httpx.HTTPError as e:
            log.warning("knowledge: listenbrainz failed: %s", e)
            return False
        if r.status_code == 429:
            await asyncio.sleep(30)
            return False
        rows: list[dict[str, Any]] = []
        if r.status_code == 200:
            try:
                body = r.json()
                rows = body if isinstance(body, list) else []
            except ValueError:
                rows = []
        top = max((float(x.get("score") or 0) for x in rows), default=0) or 1.0
        with self._lock:
            self._db.execute("DELETE FROM kb_similar WHERE key=?", (key,))
            for x in rows:
                other = artist_key(x.get("name"))
                if other and other != key:
                    self._db.execute(
                        "INSERT OR REPLACE INTO kb_similar (key, other_key, other_name, score) VALUES (?, ?, ?, ?)",
                        (key, other, x.get("name"), float(x.get("score") or 0) / top),
                    )
            self._db.execute("UPDATE kb_artists SET similar_at=? WHERE key=?", (time.time(), key))
            self._db.commit()
        return True

    async def enrich_one(self) -> bool:
        """Do the next piece of enrichment work; False when there is nothing to do."""
        stale = time.time() - REFRESH_SEC
        if time.monotonic() < self._mb_down_until:
            return await self._enrich_similar(stale)
        row = self._db.execute(
            "SELECT key, name FROM kb_artists WHERE in_library=1 AND mbid IS NULL AND mbid_source IS NULL LIMIT 1"
        ).fetchone()
        if row:
            try:
                mbid = await self.find_mbid(row["name"])
            except RuntimeError:
                return True  # MusicBrainz busy; the next step does ListenBrainz work
            with self._lock:
                self._db.execute(
                    "UPDATE kb_artists SET mbid=?, mbid_source=? WHERE key=?",
                    (mbid, "search" if mbid else "none", row["key"]),
                )
                self._db.commit()
            return True
        row = self._db.execute(
            """SELECT key, mbid FROM kb_artists WHERE in_library=1 AND mbid IS NOT NULL
               AND (tags_at IS NULL OR tags_at < ?) LIMIT 1""",
            (stale,),
        ).fetchone()
        if row:
            await self.fetch_tags(row["key"], row["mbid"])
            return True
        return await self._enrich_similar(stale)

    async def _enrich_similar(self, stale: float) -> bool:
        row = self._db.execute(
            """SELECT key, mbid FROM kb_artists WHERE in_library=1 AND mbid IS NOT NULL
               AND (similar_at IS NULL OR similar_at < ?) LIMIT 1""",
            (stale,),
        ).fetchone()
        if row:
            await self.fetch_similar(row["key"], row["mbid"])
            await asyncio.sleep(1.0)  # be gentle with ListenBrainz too
            return True
        if time.monotonic() < self._mb_down_until:
            await asyncio.sleep(max(1.0, self._mb_down_until - time.monotonic()))
            return True
        return False

    def start(self) -> None:
        async def loop() -> None:
            while True:
                try:
                    busy = await self.enrich_one()
                    for hook in self.idle_hooks:  # after the artist enrichment: the genre pipeline
                        if busy:
                            break
                        busy = await hook()
                except asyncio.CancelledError:
                    raise
                except Exception:  # noqa: BLE001
                    log.exception("knowledge: enrichment step failed")
                    busy = False
                if busy:
                    await asyncio.sleep(0)
                    continue
                try:
                    await asyncio.wait_for(self._wake.wait(), 600)
                except asyncio.TimeoutError:
                    pass
                self._wake.clear()

        self._task = asyncio.create_task(loop())
