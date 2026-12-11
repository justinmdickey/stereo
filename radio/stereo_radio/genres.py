"""The genre cleanup pipeline: raw library tags -> canonical MusicBrainz genres -> per-album categories + a genre graph.

Non-destructive: it only reads (Navidrome through the listener's own sign-in, MusicBrainz, ListenBrainz, the LLM) and
writes to the knowledge database. Nothing in the music files or in Navidrome is ever changed.

Flow (see README "Genre pipeline"):
  1. taxonomy  : vendored MusicBrainz genre tree, cached in sqlite, refreshed monthly
  2. library   : getGenres + every album (getAlbumList2) with its raw genre tags, snapshotted when the listener's
                 credentials pass through (re-checked at most hourly; a changed getGenres fingerprint = dirty)
  3. mapping   : raw tag -> canonical genres in stages (genre_map.py), LLM answers cached per tag
  4. albums    : cleaned genre set per album (own tags, plus the artist's MusicBrainz genres when the album has none
                 or only one-off tags), each rolled up to a top-level family
  5. graph     : similarity edges between canonical genres (library co-occurrence + taxonomy + ListenBrainz)
The background step runs from the knowledge loop once the artist enrichment is idle.
"""

from __future__ import annotations

import asyncio
import hashlib
import json
import logging
import math
import sqlite3
import time
from datetime import datetime, timezone
from collections import Counter, defaultdict
from typing import Any

from .clients.llm import LLMClient, LLMError
from .genre_map import LLM_BATCH, LLM_SYSTEM, STAGES, MapResult, Mapper, llm_user_prompt, validate_llm_answer
from .genre_taxonomy import FAMILY_ORDER, OTHER, Taxonomy, label, load_vendored, taxonomy_from_rows
from .selection import artist_key

log = logging.getLogger("stereo_radio.genres")

TAXONOMY_REFRESH_SEC = 30 * 86400
SYNC_CHECK_SEC = 3600  # how often a request's credentials may trigger a getGenres fingerprint check
LLM_RETRY_SEC = 3600
ONE_OFF = 2  # a raw tag on at most this many albums is a one-off
ARTIST_TOP = 3  # artist genres lent to an album with weak tags
ARTIST_MIN = 0.3
ALBUM_MAX = 5  # genres kept per album
EDGE_MIN = 0.1
EDGE_TOP = 10  # edges kept per genre (an edge survives if it is in the top list of either end)
W_TAX, W_CO, W_LB = 0.40, 0.35, 0.25

_SCHEMA = """
CREATE TABLE IF NOT EXISTS gn_taxonomy (name TEXT PRIMARY KEY, mbid TEXT, parents TEXT, influences TEXT, fusion_of TEXT);
CREATE TABLE IF NOT EXISTS gn_raw (
    raw TEXT PRIMARY KEY, songs INTEGER NOT NULL DEFAULT 0, albums INTEGER NOT NULL DEFAULT 0,
    stage TEXT NOT NULL, conf REAL NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS gn_map (raw TEXT NOT NULL, canonical TEXT NOT NULL, confidence REAL NOT NULL, stage TEXT NOT NULL,
    PRIMARY KEY (raw, canonical));
CREATE TABLE IF NOT EXISTS gn_llm (raw TEXT PRIMARY KEY, genres TEXT NOT NULL, junk INTEGER NOT NULL, at REAL NOT NULL);
CREATE TABLE IF NOT EXISTS gn_albums (id TEXT PRIMARY KEY, name TEXT, artist TEXT, songs INTEGER, raw TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS gn_album_clean (id TEXT PRIMARY KEY, genres TEXT NOT NULL, families TEXT NOT NULL,
    from_artist INTEGER NOT NULL, changed_at REAL NOT NULL);
CREATE TABLE IF NOT EXISTS gn_removed (id TEXT PRIMARY KEY, at REAL NOT NULL);
CREATE TABLE IF NOT EXISTS gn_blob (k TEXT PRIMARY KEY, v TEXT NOT NULL);
"""


def _fingerprint(rows: list[dict[str, Any]]) -> str:
    items = sorted((r["value"], int(r.get("songCount") or 0), int(r.get("albumCount") or 0)) for r in rows)
    return hashlib.sha1(json.dumps(items).encode()).hexdigest()


def album_raw_genres(a: dict[str, Any]) -> list[str]:
    """Raw tags of a Subsonic album: OpenSubsonic ``genres`` list, else the single ``genre`` string."""
    names = [g.get("name") for g in a.get("genres") or [] if isinstance(g, dict) and g.get("name")]
    if not names and a.get("genre"):
        names = [a["genre"]]
    seen: list[str] = []
    for n in names:
        n = str(n).strip()
        if n and n not in seen:
            seen.append(n)
    return seen


class GenrePipeline:
    def __init__(self, kb: Any, llm: LLMClient | None = None, vendored: dict[str, Any] | None = None) -> None:
        self.kb = kb
        self._vendored = vendored  # tests inject a tiny taxonomy; production reads data/mb_genres.json
        self._db: sqlite3.Connection = kb.db
        self._lock = kb.lock
        self.llm = llm
        with self._lock:
            self._db.executescript(_SCHEMA)
            self._db.commit()
        self._tax: Taxonomy | None = None
        self._mapper: Mapper | None = None
        self._syncing = False
        self._building = False
        self.state = "idle"
        kb.idle_hooks.append(self.step)

    # --- small persistent helpers ---

    def _m(self, k: str) -> str | None:
        r = self._db.execute("SELECT v FROM kb_meta WHERE k=?", ("gn_" + k,)).fetchone()
        return r["v"] if r else None

    def _set(self, **kv: Any) -> None:
        with self._lock:
            for k, v in kv.items():
                self._db.execute("INSERT OR REPLACE INTO kb_meta (k, v) VALUES (?, ?)", ("gn_" + k, str(v)))
            self._db.commit()

    def _blob(self, k: str) -> Any:
        r = self._db.execute("SELECT v FROM gn_blob WHERE k=?", (k,)).fetchone()
        return json.loads(r["v"]) if r else None

    # --- 1. taxonomy ---

    def ensure_taxonomy(self) -> Taxonomy:
        """Load the taxonomy from sqlite; (re)seed it from the vendored snapshot when empty or the snapshot is newer."""
        vend = self._vendored or load_vendored()
        have = self._db.execute("SELECT COUNT(*) FROM gn_taxonomy").fetchone()[0]
        if not have or self._m("vendored") != vend.get("fetched"):
            with self._lock:
                for name, g in vend["genres"].items():
                    self._db.execute(
                        "INSERT OR REPLACE INTO gn_taxonomy (name, mbid, parents, influences, fusion_of) VALUES (?,?,?,?,?)",
                        (name, g.get("id"), json.dumps(g.get("parents", [])), json.dumps(g.get("influences", [])),
                         json.dumps(g.get("fusion_of", []))))
                self._db.commit()
            try:  # the snapshot is as fresh as the day it was fetched: the monthly live refresh counts from then
                snap_at = datetime.strptime(str(vend.get("fetched")), "%Y-%m-%d").replace(tzinfo=timezone.utc).timestamp()
            except ValueError:
                snap_at = time.time()
            self._set(vendored=vend.get("fetched"), taxonomy_at=time.time(), taxonomy_live_at=snap_at)
            self._tax = None
        if self._tax is None:
            self._tax = taxonomy_from_rows(self._db.execute("SELECT * FROM gn_taxonomy").fetchall())
            self._mapper = Mapper(self._tax)
        return self._tax

    @property
    def mapper(self) -> Mapper:
        self.ensure_taxonomy()
        assert self._mapper is not None
        return self._mapper

    async def refresh_taxonomy_live(self) -> int:
        """Monthly: add genres MusicBrainz lists now but the snapshot lacks (no relationships, so they sit parentless
        until the snapshot is refreshed). Returns how many were added; 0 when MusicBrainz was busy."""
        tax = self.ensure_taxonomy()
        names: dict[str, str] = {}
        offset, total = 0, None
        while total is None or offset < total:
            data = await self.kb._mb_get("genre/all", {"limit": "100", "offset": str(offset)})
            if not data or "genres" not in data:
                self._set(taxonomy_live_try=time.time())
                return 0
            total = int(data.get("genre-count") or 0)
            for g in data["genres"]:
                if g.get("name"):
                    names[g["name"]] = g.get("id")
            offset += 100
        new = {n: i for n, i in names.items() if n not in tax.names}
        with self._lock:
            for n, i in new.items():
                self._db.execute("INSERT OR IGNORE INTO gn_taxonomy (name, mbid, parents, influences, fusion_of) VALUES (?,?,?,?,?)",
                                 (n, i, "[]", "[]", "[]"))
            self._db.commit()
        self._set(taxonomy_live_at=time.time(), taxonomy_live_try=time.time())
        if new:
            self._set(taxonomy_at=time.time())
        self._tax = None
        return len(new)

    def _taxonomy_due(self) -> bool:
        at = float(self._m("taxonomy_live_at") or 0)
        tried = float(self._m("taxonomy_live_try") or 0)
        return time.time() - at > TAXONOMY_REFRESH_SEC and time.time() - tried > 6 * 3600

    # --- 2. library snapshot ---

    def has_library(self) -> bool:
        return self._db.execute("SELECT 1 FROM gn_albums LIMIT 1").fetchone() is not None

    def ingest_library(self, genre_rows: list[dict[str, Any]], albums: list[dict[str, Any]]) -> None:
        """Replace the snapshot (albums with raw tags, raw tag song counts) and mark the pipeline dirty."""
        old_ids = {r["id"] for r in self._db.execute("SELECT id FROM gn_albums")}
        now = time.time()
        with self._lock:
            self._db.execute("DELETE FROM gn_albums")
            for a in albums:
                if not a.get("id"):
                    continue
                self._db.execute("INSERT OR REPLACE INTO gn_albums (id, name, artist, songs, raw) VALUES (?,?,?,?,?)",
                                 (str(a["id"]), a.get("name") or a.get("title"), a.get("artist"), int(a.get("songCount") or 0),
                                  json.dumps(album_raw_genres(a), ensure_ascii=False)))
            gone = old_ids - {str(a["id"]) for a in albums if a.get("id")}
            for i in gone:
                self._db.execute("INSERT OR REPLACE INTO gn_removed (id, at) VALUES (?, ?)", (i, now))
                self._db.execute("DELETE FROM gn_album_clean WHERE id=?", (i,))
            self._db.execute("DELETE FROM gn_blob WHERE k='raw_songs'")
            self._db.execute("INSERT INTO gn_blob (k, v) VALUES ('raw_songs', ?)",
                             (json.dumps({r["value"]: int(r.get("songCount") or 0) for r in genre_rows}, ensure_ascii=False),))
            self._db.commit()
        self._set(library_fp=_fingerprint(genre_rows), library_synced_at=now, dirty=1)

    async def sync_library(self, subsonic: Any, auth: Any, force: bool = False) -> bool:
        """Check getGenres (one cheap call, at most hourly); when its fingerprint changed re-read every album.
        True when a new snapshot was stored."""
        if self._syncing:
            return False
        if not force and self.has_library() and time.time() - float(self._m("sync_checked_at") or 0) < SYNC_CHECK_SEC:
            return False
        self._syncing = True
        prev = self.state
        try:
            self.state = "syncing"
            self._set(sync_checked_at=time.time())
            rows = await subsonic.genre_rows(auth)
            if rows is None:
                return False
            if not force and self.has_library() and _fingerprint(rows) == self._m("library_fp"):
                return False
            albums = await subsonic.all_albums(auth)
            if albums is None:
                return False
            self.ingest_library(rows, albums)
            log.info("genres: library snapshot %d albums, %d raw tags", len(albums), len(rows))
            return True
        except Exception:  # noqa: BLE001
            log.exception("genres: library sync failed")
            return False
        finally:
            self._syncing = False
            self.state = prev if prev != "syncing" else "idle"

    def mark_dirty(self) -> None:
        self._set(dirty=1)

    # --- background step ---

    def _kb_signature(self) -> str:
        r = self._db.execute("SELECT COUNT(DISTINCT t.key) c, MAX(a.tags_at) m FROM kb_tags t JOIN kb_artists a ON a.key=t.key").fetchone()
        s = self._db.execute("SELECT COUNT(*) FROM kb_similar").fetchone()[0]
        return f"{r['c']}:{r['m']}:{s}"

    def _llm_pending(self) -> list[str]:
        cached = {r["raw"] for r in self._db.execute("SELECT raw FROM gn_llm")}
        return [r["raw"] for r in self._db.execute("SELECT raw FROM gn_raw WHERE stage='unmapped'") if r["raw"] not in cached]

    def needs_build(self) -> str | None:
        if not self.has_library():
            return None
        if self._m("dirty") == "1":
            return "library or settings changed"
        if self._m("built_at") is None:
            return "first build"
        if self._m("built_kb") != self._kb_signature():
            return "artist enrichment changed"
        if self._m("built_taxonomy") != self._m("taxonomy_at"):
            return "taxonomy refreshed"
        if self.llm and self._llm_pending() and time.time() >= float(self._m("llm_retry_at") or 0):
            return "unmapped tags to retry"
        return None

    async def step(self) -> bool:
        """One unit of background work (called by the knowledge loop when artist enrichment is idle)."""
        self.ensure_taxonomy()
        if self._taxonomy_due():
            self.state = "taxonomy"
            try:
                added = await self.refresh_taxonomy_live()
                log.info("genres: taxonomy refreshed live, %d new names", added)
            finally:
                self.state = "idle"
            return True
        reason = self.needs_build()
        if not reason or self._building:
            return False
        await self.build(reason=reason)
        return True

    # --- 3-5. the build ---

    async def _llm_stage(self, tags: list[str]) -> tuple[int, int]:
        """Ask the LLM about ``tags`` (batched, cached). Returns (answered, rejected)."""
        tax = self.ensure_taxonomy()
        answered = rejected = 0
        if not self.llm or not tags:
            return 0, 0
        for i in range(0, len(tags), LLM_BATCH):
            batch = tags[i:i + LLM_BATCH]
            try:
                text = await self.llm.chat_messages(
                    [{"role": "system", "content": LLM_SYSTEM}, {"role": "user", "content": llm_user_prompt(batch, tax)}],
                    json_mode=True, temperature=0.0)
            except LLMError as e:
                log.warning("genres: llm batch failed: %s", e)
                self._set(llm_retry_at=time.time() + LLM_RETRY_SEC)
                break
            parsed = validate_llm_answer(self.llm.parse_json(text), batch, tax)
            with self._lock:
                for raw, res in parsed.items():
                    self._db.execute("INSERT OR REPLACE INTO gn_llm (raw, genres, junk, at) VALUES (?,?,?,?)",
                                     (raw, json.dumps(res.genres), 1 if res.stage == "llm_junk" else 0, time.time()))
                    if res.mapped or res.stage == "llm_junk":
                        answered += 1
                    else:
                        rejected += 1
                # asked but not answered: cache nothing, retry later
                self._db.commit()
            if len(parsed) < len(batch):
                self._set(llm_retry_at=time.time() + LLM_RETRY_SEC)
        return answered, rejected

    def _artist_genres(self, key: str, cache: dict[str, list[tuple[str, float]]]) -> list[tuple[str, float]]:
        """An artist's MusicBrainz genres (weight >= 0.3), at most 3, most specific kept, strongest first."""
        if key in cache:
            return cache[key]
        tax, mp = self.ensure_taxonomy(), self.mapper
        best: dict[str, float] = {}
        for r in self._db.execute("SELECT tag, weight FROM kb_tags WHERE key=? AND weight>=?", (key, ARTIST_MIN)):
            res = mp.map_tag(r["tag"], allow_token=False)
            for g, c in res.genres:
                best[g] = max(best.get(g, 0.0), r["weight"] * c)
        ranked = sorted(best.items(), key=lambda x: -x[1])
        # a parent next to its own descendant adds nothing ("rock" beside "indie rock"): keep the specific one
        drop = {g for g, _ in ranked if any(g in tax.ancestors(p) and best[p] >= 0.5 * best[g] for p, _ in ranked if p != g)}
        pick = [(g, round(w, 2)) for g, w in ranked if g not in drop][:ARTIST_TOP]
        cache[key] = pick
        return pick

    async def build(self, reason: str = "manual", force_llm: bool = False) -> dict[str, Any]:
        if self._building:
            return {"error": "already running"}
        self._building = True
        t_all = time.monotonic()
        timings: dict[str, float] = {}
        try:
            tax = self.ensure_taxonomy()
            mp = self.mapper
            albums = [dict(r) for r in self._db.execute("SELECT * FROM gn_albums")]
            raw_songs = self._blob("raw_songs") or {}
            for a in albums:
                a["raw"] = json.loads(a["raw"])
            raw_albums: Counter[str] = Counter(r for a in albums for r in a["raw"])
            universe = set(raw_songs) | set(raw_albums)

            # (a)-(d): deterministic stages
            self.state = "mapping"
            t = time.monotonic()
            results: dict[str, MapResult] = {r: mp.map_tag(r) for r in universe}
            timings["map_s"] = round(time.monotonic() - t, 3)

            # (e): the LLM, only for tags it has not seen (or all unmapped when forced)
            self.state = "llm"
            t = time.monotonic()
            if force_llm:
                with self._lock:
                    self._db.execute("DELETE FROM gn_llm")
                    self._db.commit()
            cached = {r["raw"]: r for r in self._db.execute("SELECT * FROM gn_llm")}
            todo = sorted(r for r, res in results.items() if res.stage == "unmapped" and r not in cached)
            answered, rejected = await self._llm_stage(todo)
            cached = {r["raw"]: r for r in self._db.execute("SELECT * FROM gn_llm")}
            for raw, res in list(results.items()):
                if res.stage != "unmapped" or raw not in cached:
                    continue
                c = cached[raw]
                genres = [(g, cf) for g, cf in json.loads(c["genres"]) if g in tax.names]  # re-validate on every use
                if genres:
                    results[raw] = MapResult("llm", genres)
                elif c["junk"]:
                    results[raw] = MapResult("llm_junk")
            timings["llm_s"] = round(time.monotonic() - t, 3)
            llm_info = {"asked": len(todo), "answered": answered, "rejected": rejected, "available": self.llm is not None}

            # albums
            self.state = "categorising"
            t = time.monotonic()
            acache: dict[str, list[tuple[str, float]]] = {}
            cleaned: dict[str, dict[str, Any]] = {}
            for a in albums:
                own: dict[str, float] = {}
                mapped_raws = []
                for raw in a["raw"]:
                    res = results.get(raw)
                    if res and res.genres:
                        mapped_raws.append(raw)
                        for g, c in res.genres:
                            own[g] = max(own.get(g, 0.0), c)
                weak = not mapped_raws or all(raw_albums[r] <= ONE_OFF for r in mapped_raws)
                genres: list[tuple[str, float, str]] = [(g, w, "tag") for g, w in sorted(own.items(), key=lambda x: -x[1])]
                from_artist = False
                if weak and a.get("artist"):
                    for g, w in self._artist_genres(artist_key(a["artist"]), acache):
                        if g not in own:
                            genres.append((g, w, "artist"))
                            from_artist = True
                genres = genres[:ALBUM_MAX]
                fams: list[str] = []
                for g, _, _ in genres:
                    f = tax.family(g)
                    if f not in fams:
                        fams.append(f)
                cleaned[a["id"]] = {"g": [g for g, _, _ in genres], "f": fams, "a": int(from_artist), "src": [s for _, _, s in genres],
                                    "artist": a.get("artist"), "songs": a["songs"]}
            timings["albums_s"] = round(time.monotonic() - t, 3)

            # counts
            canon_albums: Counter[str] = Counter()
            canon_songs: Counter[str] = Counter()
            fam_albums: Counter[str] = Counter()
            fam_songs: Counter[str] = Counter()
            for c in cleaned.values():
                for g in c["g"]:
                    canon_albums[g] += 1
                    canon_songs[g] += c["songs"]
                for f in c["f"]:
                    fam_albums[f] += 1
                    fam_songs[f] += c["songs"]

            # graph
            self.state = "graph"
            t = time.monotonic()
            graph = self._graph(tax, cleaned, canon_albums)
            timings["graph_s"] = round(time.monotonic() - t, 3)

            # persist
            now = time.time()
            stage_counts = Counter(r.stage for r in results.values())
            with self._lock:
                self._db.execute("DELETE FROM gn_raw")
                self._db.execute("DELETE FROM gn_map")
                for raw, res in results.items():
                    self._db.execute("INSERT INTO gn_raw (raw, songs, albums, stage, conf) VALUES (?,?,?,?,?)",
                                     (raw, int(raw_songs.get(raw, 0)), raw_albums.get(raw, 0), res.stage,
                                      max((c for _, c in res.genres), default=0.0)))
                    for g, c in res.genres:
                        self._db.execute("INSERT INTO gn_map (raw, canonical, confidence, stage) VALUES (?,?,?,?)", (raw, g, c, res.stage))
                prev = {r["id"]: (r["genres"], r["families"], r["from_artist"], r["changed_at"])
                        for r in self._db.execute("SELECT * FROM gn_album_clean")}
                for aid, c in cleaned.items():
                    gj, fj = json.dumps(c["g"], ensure_ascii=False), json.dumps(c["f"], ensure_ascii=False)
                    old = prev.get(aid)
                    changed = now if not old or old[0] != gj or old[1] != fj or old[2] != c["a"] else old[3]
                    self._db.execute("INSERT OR REPLACE INTO gn_album_clean (id, genres, families, from_artist, changed_at) VALUES (?,?,?,?,?)",
                                     (aid, gj, fj, c["a"], changed))
                self._db.commit()
            clean = self._clean_blob(tax, results, raw_albums, raw_songs, canon_albums, canon_songs, fam_albums, fam_songs, stage_counts, now)
            graph["version"] = now
            with self._lock:
                self._db.execute("INSERT OR REPLACE INTO gn_blob (k, v) VALUES ('clean', ?)", (json.dumps(clean, ensure_ascii=False),))
                self._db.execute("INSERT OR REPLACE INTO gn_blob (k, v) VALUES ('graph', ?)", (json.dumps(graph, ensure_ascii=False),))
                self._db.commit()
            timings["total_s"] = round(time.monotonic() - t_all, 3)
            last = {"reason": reason, "at": now, "timings": timings, "stages": dict(stage_counts), "llm": llm_info,
                    "albums": len(cleaned), "albums_from_artist": sum(c["a"] for c in cleaned.values()),
                    "raw_tags": len(results), "canonical": len(canon_albums), "edges": len(graph["edges"])}
            self._set(dirty=0, built_at=now, built_kb=self._kb_signature(), built_taxonomy=self._m("taxonomy_at") or "",
                      last_build=json.dumps(last))
            log.info("genres: built (%s) in %.2fs: %s", reason, timings["total_s"], dict(stage_counts))
            return last
        finally:
            self._building = False
            self.state = "idle"

    # --- graph ---

    def _graph(self, tax: Taxonomy, cleaned: dict[str, dict[str, Any]], canon_albums: Counter) -> dict[str, Any]:
        present = {g for g, n in canon_albums.items() if n > 0}
        # library co-occurrence: cosine over shared albums and over shared artists
        art_genres: dict[str, set[str]] = defaultdict(set)
        pair_alb: Counter[tuple[str, str]] = Counter()
        for c in cleaned.values():
            gs = sorted(set(c["g"]))
            if c.get("artist"):
                art_genres[artist_key(c["artist"])].update(gs)
            for i, a in enumerate(gs):
                for b in gs[i + 1:]:
                    pair_alb[(a, b)] += 1
        n_art: Counter[str] = Counter(g for gs in art_genres.values() for g in gs)
        pair_art: Counter[tuple[str, str]] = Counter()
        for gs in art_genres.values():
            s = sorted(gs)
            for i, a in enumerate(s):
                for b in s[i + 1:]:
                    pair_art[(a, b)] += 1
        co: dict[tuple[str, str], float] = {}
        for pair in set(pair_alb) | set(pair_art):
            a, b = pair
            ca = pair_alb[pair] / math.sqrt(canon_albums[a] * canon_albums[b]) if pair in pair_alb else 0.0
            cr = pair_art[pair] / math.sqrt(n_art[a] * n_art[b]) if pair in pair_art else 0.0
            co[pair] = round(0.5 * ca + 0.5 * cr, 4)
        # taxonomy links among the genres the library has (a missing parent is skipped to the nearest present ancestor)
        tx: dict[tuple[str, str], float] = {}

        def put(a: str, b: str, w: float) -> None:
            if a != b and a in present and b in present:
                k = (a, b) if a < b else (b, a)
                tx[k] = max(tx.get(k, 0.0), w)

        for g in present:
            for anc, d in sorted(tax.ancestors(g).items(), key=lambda x: x[1]):
                if anc in present:
                    put(g, anc, round(0.8 ** (d - 1), 3))
                    break
            for s in tax.siblings(g):
                put(g, s, 0.5)
            for x in tax.influences_of.get(g, []):
                put(g, x, 0.3)
        # ListenBrainz: genres of artists that listeners also play
        lb_acc: dict[tuple[str, str], float] = defaultdict(float)
        for r in self._db.execute("""SELECT s.key, s.other_key, s.score FROM kb_similar s JOIN kb_artists a ON a.key=s.other_key
                                     WHERE a.in_library=1"""):
            ga, gb = art_genres.get(r["key"]), art_genres.get(r["other_key"])
            if not ga or not gb:
                continue
            share = r["score"] / (len(ga) * len(gb))
            for a in ga:
                for b in gb:
                    if a != b:
                        lb_acc[(a, b) if a < b else (b, a)] += share
        top = max(lb_acc.values(), default=0.0) or 1.0
        lb = {k: math.sqrt(v / top) for k, v in lb_acc.items()}
        edges: dict[tuple[str, str], tuple[float, float, float, float]] = {}
        for k in set(co) | set(tx) | set(lb):
            if k[0] not in present or k[1] not in present:
                continue
            w = W_TAX * tx.get(k, 0.0) + W_CO * co.get(k, 0.0) + W_LB * lb.get(k, 0.0)
            if w >= EDGE_MIN:
                edges[k] = (w, co.get(k, 0.0), tx.get(k, 0.0), lb.get(k, 0.0))
        per: dict[str, list[tuple[float, tuple[str, str]]]] = defaultdict(list)
        for k, v in edges.items():
            per[k[0]].append((v[0], k))
            per[k[1]].append((v[0], k))
        keep: set[tuple[str, str]] = set()
        for lst in per.values():
            keep.update(k for _, k in sorted(lst, reverse=True)[:EDGE_TOP])
        out = [[a, b, round(edges[(a, b)][0], 3), round(edges[(a, b)][1], 3), round(edges[(a, b)][2], 3), round(edges[(a, b)][3], 3)]
               for a, b in sorted(keep, key=lambda k: -edges[k][0])]
        return {
            "fields": ["a", "b", "w", "co", "tx", "lb"],
            "weights": {"tx": W_TAX, "co": W_CO, "lb": W_LB},
            "nodes": [{"id": g, "family": tax.family(g), "albums": canon_albums[g]} for g in sorted(present)],
            "edges": out,
        }

    # --- payloads ---

    def _clean_blob(self, tax, results, raw_albums, raw_songs, canon_albums, canon_songs, fam_albums, fam_songs, stage_counts, now):
        raw: dict[str, Any] = {}
        for r, res in sorted(results.items(), key=lambda x: x[0].lower()):
            raw[r] = {"to": [g for g, _ in res.genres], "stage": res.stage, "conf": max((c for _, c in res.genres), default=0.0),
                      "albums": raw_albums.get(r, 0), "songs": int(raw_songs.get(r, 0))}
        names: set[str] = set(canon_albums)
        for g in list(names):
            names.update(tax.ancestors(g))
        canonical = {}
        for g in sorted(names):
            canonical[g] = {"label": label(g), "family": tax.family(g), "parents": tax.parents_of.get(g, []),
                            "ancestors": list(tax.ancestors(g)), "albums": canon_albums.get(g, 0), "songs": canon_songs.get(g, 0)}
        fams = {f: {"albums": fam_albums.get(f, 0), "songs": fam_songs.get(f, 0)} for f in FAMILY_ORDER + [OTHER] if fam_albums.get(f)}
        return {"ready": True, "version": now, "stages": dict(stage_counts), "raw": raw, "canonical": canonical, "families": fams,
                "note": "songs are counted per album: a song counts toward every genre of its album"}

    def artist_families(self) -> dict[str, dict[str, float]]:
        """artist_key -> {family: share of that artist's albums}, from the cleaned per-album families (Discover seeds).

        Empty until the pipeline has built once."""
        counts: dict[str, Counter] = defaultdict(Counter)
        albums: Counter = Counter()
        try:
            rows = self._db.execute("SELECT a.artist AS artist, c.families AS families FROM gn_albums a JOIN gn_album_clean c ON c.id = a.id").fetchall()
        except sqlite3.Error:
            return {}
        for r in rows:
            key = artist_key(r["artist"] or "")
            if not key:
                continue
            albums[key] += 1
            try:
                fams = json.loads(r["families"])
            except ValueError:
                continue
            for i, f in enumerate(fams):
                counts[key][f] += 1.0 if i == 0 else 0.5  # the album's first family counts most
        return {k: {f: round(n / albums[k], 3) for f, n in c.items()} for k, c in counts.items()}

    def library_albums(self) -> list[dict[str, Any]]:
        """The last library snapshot: [{id, name, artist}] (the fallback when Navidrome can't be asked right now)."""
        try:
            return [dict(r) for r in self._db.execute("SELECT id, name, artist FROM gn_albums")]
        except sqlite3.Error:
            return []

    def clean(self) -> dict[str, Any]:
        return self._blob("clean") or {"ready": False, "status": self.status()}

    def graph(self) -> dict[str, Any]:
        return self._blob("graph") or {"ready": False, "status": self.status(), "nodes": [], "edges": []}

    def albums(self, since: float = 0.0, limit: int | None = None, offset: int = 0) -> dict[str, Any]:
        sql = "SELECT id, genres, families, from_artist, changed_at FROM gn_album_clean WHERE changed_at > ? ORDER BY id"
        args: list[Any] = [since]
        if limit:
            sql += " LIMIT ? OFFSET ?"
            args += [limit + 1, offset]
        rows = self._db.execute(sql, args).fetchall()
        more = bool(limit and len(rows) > limit)
        rows = rows[:limit] if limit else rows
        out = {r["id"]: {"g": json.loads(r["genres"]), "f": json.loads(r["families"]), "a": r["from_artist"]} for r in rows}
        removed = [r["id"] for r in self._db.execute("SELECT id FROM gn_removed WHERE at > ?", (since,))] if since else []
        version = float(self._m("built_at") or 0)
        res: dict[str, Any] = {"ready": version > 0, "version": version, "full": not since, "albums": out, "removed": removed}
        if more:
            res["next"] = offset + limit  # type: ignore[operator]
        return res

    def status(self) -> dict[str, Any]:
        last = self._m("last_build")
        q = lambda sql: self._db.execute(sql).fetchone()[0]  # noqa: E731
        return {
            "state": "building" if self._building else self.state,
            "ready": self._m("built_at") is not None,
            "dirty": self._m("dirty") == "1",
            "library": {"albums": q("SELECT COUNT(*) FROM gn_albums"), "synced_at": float(self._m("library_synced_at") or 0) or None,
                        "raw_tags": q("SELECT COUNT(*) FROM gn_raw")},
            "taxonomy": {"genres": q("SELECT COUNT(*) FROM gn_taxonomy"), "snapshot": self._m("vendored"),
                         "live_refreshed_at": float(self._m("taxonomy_live_at") or 0) or None},
            "llm": {"enabled": self.llm is not None, "pending_tags": len(self._llm_pending()) if self.llm else 0,
                    "cached_answers": q("SELECT COUNT(*) FROM gn_llm")},
            "last_build": json.loads(last) if last else None,
        }
