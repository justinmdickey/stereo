"""SQLite persistence for stations, history, feedback and song metadata."""

from __future__ import annotations

import json
import sqlite3
import threading
import time
import uuid
from typing import Any

from .selection import artist_key
from .taste import ArtistFeedback

SKIP_FULL_DAYS = 30
SKIP_HALF_DAYS = 90

_SCHEMA = """
CREATE TABLE IF NOT EXISTS stations (
    id TEXT PRIMARY KEY,
    vibe TEXT,
    rules TEXT NOT NULL DEFAULT '{}',
    seed_song_id TEXT,
    songs_since_dj INTEGER NOT NULL DEFAULT 0,
    downweights TEXT NOT NULL DEFAULT '{}',
    created_at REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    station_id TEXT NOT NULL,
    kind TEXT NOT NULL,            -- 'song' | 'dj'
    song_id TEXT,
    artist TEXT,
    reason TEXT,
    text TEXT,
    audio_url TEXT,
    ts REAL NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_events_station ON events(station_id, id);
CREATE TABLE IF NOT EXISTS seeds (
    station_id TEXT NOT NULL,
    song_id TEXT NOT NULL,
    PRIMARY KEY (station_id, song_id)
);
CREATE TABLE IF NOT EXISTS song_meta (
    song_id TEXT PRIMARY KEY,
    title TEXT,
    artist TEXT,
    album TEXT,
    genre TEXT,
    duration_sec INTEGER,
    cover_art TEXT
);
CREATE TABLE IF NOT EXISTS discover_cache (
    key TEXT PRIMARY KEY,
    fetched_at REAL NOT NULL,
    body TEXT NOT NULL             -- JSON
);
CREATE TABLE IF NOT EXISTS discover_requests (
    kind TEXT NOT NULL,            -- 'artist' | 'album'
    mbid TEXT NOT NULL,
    name TEXT,
    requested_at REAL NOT NULL,
    PRIMARY KEY (kind, mbid)
);
CREATE TABLE IF NOT EXISTS discover_hidden (
    user TEXT NOT NULL,
    kind TEXT NOT NULL,            -- 'artist' | 'album'
    nkey TEXT NOT NULL,            -- artist: normalised name; album: normalised artist|title
    mbid TEXT,
    name TEXT NOT NULL,
    artist TEXT,
    hidden_at REAL NOT NULL,
    PRIMARY KEY (user, kind, nkey)
);
CREATE TABLE IF NOT EXISTS discover_seen (
    user TEXT NOT NULL,
    kind TEXT NOT NULL,
    nkey TEXT NOT NULL,
    mbid TEXT,
    shown_at REAL NOT NULL,
    PRIMARY KEY (user, kind, nkey)
);
CREATE TABLE IF NOT EXISTS lidarr_requests (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user TEXT NOT NULL,
    kind TEXT NOT NULL,            -- 'artist' (all albums / only new releases) | 'album' (one album)
    mbid TEXT NOT NULL,            -- artist MBID, or release-group MBID for an album
    name TEXT NOT NULL,            -- artist name, or album title
    artist TEXT,
    artist_mbid TEXT,
    monitor TEXT NOT NULL,         -- all | new | album | pick
    pending TEXT NOT NULL DEFAULT '[]',   -- album MBIDs Lidarr had not loaded yet (JSON)
    lidarr_artist_id INTEGER,
    requested_at REAL NOT NULL,
    searched_at REAL NOT NULL,
    status TEXT NOT NULL DEFAULT 'searching',
    status_changed_at REAL NOT NULL,
    ready_at REAL,
    albums TEXT NOT NULL DEFAULT '[]',    -- last seen per-album status (JSON)
    dismissed INTEGER NOT NULL DEFAULT 0,
    UNIQUE (user, kind, mbid)
);
CREATE TABLE IF NOT EXISTS dj_clips (
    id TEXT PRIMARY KEY,
    station_id TEXT NOT NULL,
    text TEXT NOT NULL,
    path TEXT,
    created_at REAL NOT NULL
);
"""

DEFAULT_RULES: dict[str, Any] = {
    "clap_query": None,
    "include_artists": [],
    "genres": [],
    "scene_artists": [],
    "exclude_artists": [],
    "exclude_genres": [],
    "energy": "same",
}


class Store:
    def __init__(self, db_path: str) -> None:
        self._lock = threading.Lock()
        self._db = sqlite3.connect(db_path, check_same_thread=False)
        self._db.row_factory = sqlite3.Row
        with self._lock:
            self._db.executescript(_SCHEMA)
            self._migrate()
            self._db.commit()

    def _migrate(self) -> None:
        """Additive column migrations for databases created by older versions (safe to re-run, safe to roll back)."""
        cols = {r["name"] for r in self._db.execute("PRAGMA table_info(stations)")}
        if "title" not in cols:
            self._db.execute("ALTER TABLE stations ADD COLUMN title TEXT")
        if "source" not in cols:
            self._db.execute("ALTER TABLE stations ADD COLUMN source TEXT")  # JSON, see source_mix.SourceInfo

    def close(self) -> None:
        with self._lock:
            self._db.close()

    # --- stations ---

    def create_station(self, vibe: str | None, seed_song_id: str | None = None, title: str | None = None,
                       source: dict[str, Any] | None = None) -> str:
        station_id = uuid.uuid4().hex[:12]
        with self._lock:
            self._db.execute(
                "INSERT INTO stations (id, vibe, rules, seed_song_id, created_at, title, source) VALUES (?,?,?,?,?,?,?)",
                (station_id, vibe, json.dumps(dict(DEFAULT_RULES)), seed_song_id, time.time(), title,
                 json.dumps(source) if source else None),
            )
            self._db.commit()
        return station_id

    def get_source(self, station_id: str) -> dict[str, Any] | None:
        st = self.get_station(station_id)
        return json.loads(st["source"]) if st and st.get("source") else None

    def get_recent_song_flags(self, station_id: str, limit: int = 5000) -> list[tuple[str, str | None]]:
        """(song_id, artist) of this station's picks, newest first."""
        return [(r["song_id"], r["artist"]) for r in self.get_song_events(station_id, limit) if r["song_id"]]

    def get_station(self, station_id: str) -> dict[str, Any] | None:
        row = self._db.execute("SELECT * FROM stations WHERE id = ?", (station_id,)).fetchone()
        return dict(row) if row else None

    def get_rules(self, station_id: str) -> dict[str, Any]:
        st = self.get_station(station_id)
        rules = dict(DEFAULT_RULES)
        if st:
            rules.update(json.loads(st["rules"]))
        return rules

    def update_rules(self, station_id: str, rules: dict[str, Any], vibe: str | None = None) -> None:
        with self._lock:
            if vibe is not None:
                self._db.execute("UPDATE stations SET rules = ?, vibe = ? WHERE id = ?", (json.dumps(rules), vibe, station_id))
            else:
                self._db.execute("UPDATE stations SET rules = ? WHERE id = ?", (json.dumps(rules), station_id))
            self._db.commit()

    # --- events / history ---

    def add_song_event(self, station_id: str, song_id: str, artist: str | None, reason: str | None) -> None:
        with self._lock:
            self._db.execute(
                "INSERT INTO events (station_id, kind, song_id, artist, reason, ts) VALUES (?, 'song', ?, ?, ?, ?)",
                (station_id, song_id, artist, reason, time.time()),
            )
            self._db.execute(
                "UPDATE stations SET songs_since_dj = songs_since_dj + 1 WHERE id = ?", (station_id,)
            )
            self._db.commit()

    def add_played_event(self, station_id: str, song_id: str, artist: str | None) -> None:
        """Feedback 'played': record without advancing the DJ counter."""
        with self._lock:
            self._db.execute(
                "INSERT INTO events (station_id, kind, song_id, artist, ts) VALUES (?, 'song', ?, ?, ?)",
                (station_id, song_id, artist, time.time()),
            )
            self._db.commit()

    def add_negative(self, station_id: str, song_id: str) -> None:
        with self._lock:
            self._db.execute(
                "INSERT OR REPLACE INTO events (station_id, kind, song_id, ts) VALUES (?, 'negative', ?, ?)",
                (station_id, song_id, time.time()),
            )
            self._db.commit()

    def get_negatives(self, station_id: str) -> list[str]:
        rows = self._db.execute(
            "SELECT DISTINCT song_id FROM events WHERE station_id = ? AND kind = 'negative'",
            (station_id,),
        ).fetchall()
        return [r["song_id"] for r in rows]

    def add_callin(self, station_id: str, text: str) -> None:
        with self._lock:
            self._db.execute(
                "INSERT INTO events (station_id, kind, text, ts) VALUES (?, 'callin', ?, ?)",
                (station_id, text, time.time()),
            )
            self._db.commit()

    def get_last_callin(self, station_id: str) -> str | None:
        row = self._db.execute(
            "SELECT text FROM events WHERE station_id = ? AND kind = 'callin' ORDER BY id DESC LIMIT 1",
            (station_id,),
        ).fetchone()
        return row["text"] if row else None

    def add_dj_event(self, station_id: str, clip_id: str, text: str, audio_url: str | None) -> None:
        with self._lock:
            self._db.execute(
                "INSERT INTO events (station_id, kind, text, audio_url, ts) VALUES (?, 'dj', ?, ?, ?)",
                (station_id, text, audio_url, time.time()),
            )
            self._db.commit()

    def get_song_events(self, station_id: str, limit: int | None = None) -> list[sqlite3.Row]:
        """Song events, newest first."""
        q = "SELECT * FROM events WHERE station_id = ? AND kind = 'song' ORDER BY id DESC"
        if limit:
            q += f" LIMIT {int(limit)}"
        return self._db.execute(q, (station_id,)).fetchall()

    def get_recent_song_ids(self, station_id: str, limit: int = 200) -> list[str]:
        return [row["song_id"] for row in self.get_song_events(station_id, limit) if row["song_id"]]

    def get_recent_artists(self, station_id: str, limit: int = 10) -> list[str]:
        return [row["artist"] for row in self.get_song_events(station_id, limit) if row["artist"]]

    def get_downweights(self, station_id: str) -> dict[str, float]:
        st = self.get_station(station_id)
        return json.loads(st["downweights"]) if st else {}

    def add_downweight(self, station_id: str, song_id: str, weight: float = 0.5) -> None:
        with self._lock:
            dw = self.get_downweights(station_id)
            dw[song_id] = weight
            self._db.execute("UPDATE stations SET downweights = ? WHERE id = ?", (json.dumps(dw), station_id))
            self._db.commit()

    def bump_songs_since_dj(self, station_id: str, delta: int) -> int:
        with self._lock:
            self._db.execute(
                "UPDATE stations SET songs_since_dj = MAX(0, songs_since_dj + ?) WHERE id = ?",
                (delta, station_id),
            )
            self._db.commit()
            row = self._db.execute("SELECT songs_since_dj FROM stations WHERE id = ?", (station_id,)).fetchone()
        return int(row["songs_since_dj"]) if row else 0

    def get_history(self, station_id: str, limit: int = 20) -> list[dict[str, Any]]:
        rows = self._db.execute(
            "SELECT * FROM events WHERE station_id = ? ORDER BY id DESC LIMIT ?", (station_id, limit)
        ).fetchall()
        out = []
        for r in reversed(rows):
            if r["kind"] == "song":
                out.append({"type": "song", "id": r["song_id"], "artist": r["artist"], "reason": r["reason"]})
            elif r["kind"] == "dj":
                out.append({"type": "dj", "text": r["text"], "audio_url": r["audio_url"]})
            elif r["kind"] == "callin":
                out.append({"type": "callin", "text": r["text"]})
        return out

    def artist_feedback(self, now: float | None = None) -> dict[str, ArtistFeedback]:
        """Skips, likes and picks per artist across every station (artist_key -> ArtistFeedback)."""
        acc: dict[str, list[float]] = {}

        def add(artist: str | None, idx: int, n: float) -> None:
            key = artist_key(artist)
            if key:
                acc.setdefault(key, [0, 0, 0])[idx] += n

        # The artist comes from the metadata cache, or failing that from the pick's own event: the live database
        # has skipped songs whose cache row is gone, and those are exactly the ones that must still count.
        # Skips age out: full weight for 30 days, half up to 90, then nothing, so a block ends on its own.
        now = time.time() if now is None else now
        for r in self._db.execute(
            "SELECT COALESCE(m.artist, (SELECT p.artist FROM events p WHERE p.kind = 'song' AND p.song_id = e.song_id "
            "AND p.artist IS NOT NULL LIMIT 1)) AS artist, e.ts AS ts "
            "FROM (SELECT station_id, song_id, MAX(ts) AS ts FROM events WHERE kind = 'negative' GROUP BY station_id, song_id) e "
            "LEFT JOIN song_meta m ON m.song_id = e.song_id"
        ):
            age_days = (now - r["ts"]) / 86400.0
            add(r["artist"], 1, 1.0 if age_days <= SKIP_FULL_DAYS else 0.5 if age_days <= SKIP_HALF_DAYS else 0.0)
        for r in self._db.execute(
            "SELECT artist, COUNT(*) AS n FROM events WHERE kind = 'song' AND reason IS NOT NULL AND artist IS NOT NULL GROUP BY artist"
        ):
            add(r["artist"], 0, r["n"])
        for r in self._db.execute(
            "SELECT m.artist AS artist, COUNT(DISTINCT s.song_id) AS n FROM seeds s JOIN song_meta m ON m.song_id = s.song_id GROUP BY m.artist"
        ):
            add(r["artist"], 2, r["n"])
        return {k: ArtistFeedback(picks=int(v[0]), skips=v[1], likes=int(v[2])) for k, v in acc.items()}

    # --- seeds ---

    def add_seed(self, station_id: str, song_id: str) -> None:
        with self._lock:
            self._db.execute(
                "INSERT OR IGNORE INTO seeds (station_id, song_id) VALUES (?, ?)", (station_id, song_id)
            )
            self._db.commit()

    def get_seeds(self, station_id: str) -> list[str]:
        rows = self._db.execute(
            "SELECT song_id FROM seeds WHERE station_id = ? ORDER BY rowid", (station_id,)
        ).fetchall()
        return [r["song_id"] for r in rows]

    # --- song metadata cache ---

    def get_meta(self, song_id: str) -> dict[str, Any] | None:
        row = self._db.execute("SELECT * FROM song_meta WHERE song_id = ?", (song_id,)).fetchone()
        return dict(row) if row else None

    def save_meta(self, song_id: str, title: str | None, artist: str | None, album: str | None,
                  genre: str | None, duration_sec: int | None, cover_art: str | None) -> None:
        with self._lock:
            self._db.execute(
                "INSERT OR REPLACE INTO song_meta (song_id, title, artist, album, genre, duration_sec, cover_art)"
                " VALUES (?,?,?,?,?,?,?)",
                (song_id, title, artist, album, genre, duration_sec, cover_art),
            )
            self._db.commit()

    # --- discover ---

    def cache_get(self, key: str, max_age: float) -> Any | None:
        row = self._db.execute("SELECT fetched_at, body FROM discover_cache WHERE key = ?", (key,)).fetchone()
        if row and time.time() - row["fetched_at"] < max_age:
            return json.loads(row["body"])
        return None

    def cache_put(self, key: str, body: Any) -> None:
        with self._lock:
            self._db.execute("INSERT OR REPLACE INTO discover_cache (key, fetched_at, body) VALUES (?,?,?)",
                             (key, time.time(), json.dumps(body)))
            self._db.commit()

    def mark_requested(self, kind: str, mbid: str, name: str | None) -> None:
        with self._lock:
            self._db.execute("INSERT OR REPLACE INTO discover_requests (kind, mbid, name, requested_at) VALUES (?,?,?,?)",
                             (kind, mbid, name, time.time()))
            self._db.commit()

    def cache_drop(self, key: str) -> None:
        with self._lock:
            self._db.execute("DELETE FROM discover_cache WHERE key = ?", (key,))
            self._db.commit()

    # --- requests (Lidarr requests made from Stereo) ---

    _REQ_JSON = ("pending", "albums")

    def _req_row(self, r: sqlite3.Row | None) -> dict[str, Any] | None:
        if r is None:
            return None
        d = dict(r)
        for k in self._REQ_JSON:
            d[k] = json.loads(d[k] or "[]")
        d["dismissed"] = bool(d["dismissed"])
        return d

    def req_get(self, user: str, kind: str, mbid: str) -> dict[str, Any] | None:
        return self._req_row(self._db.execute("SELECT * FROM lidarr_requests WHERE user = ? AND kind = ? AND mbid = ?",
                                              (user, kind, mbid)).fetchone())

    def req_by_id(self, user: str, rid: int) -> dict[str, Any] | None:
        return self._req_row(self._db.execute("SELECT * FROM lidarr_requests WHERE user = ? AND id = ?", (user, rid)).fetchone())

    def req_list(self, user: str | None = None, include_dismissed: bool = False) -> list[dict[str, Any]]:
        q, args = "SELECT * FROM lidarr_requests", []
        conds = []
        if user is not None:
            conds.append("user = ?")
            args.append(user)
        if not include_dismissed:
            conds.append("dismissed = 0")
        if conds:
            q += " WHERE " + " AND ".join(conds)
        return [self._req_row(r) for r in self._db.execute(q + " ORDER BY requested_at DESC, id DESC", args)]

    def req_users(self) -> list[str]:
        return [r["user"] for r in self._db.execute("SELECT DISTINCT user FROM lidarr_requests WHERE dismissed = 0")]

    def req_upsert(self, user: str, kind: str, mbid: str, **f: Any) -> dict[str, Any]:
        """Create the row (or update the given fields of the existing one) and return it. A dismissed row comes back."""
        now = time.time()
        with self._lock:
            row = self._db.execute("SELECT id FROM lidarr_requests WHERE user = ? AND kind = ? AND mbid = ?", (user, kind, mbid)).fetchone()
            vals = {k: (json.dumps(v) if k in self._REQ_JSON else v) for k, v in f.items()}
            if row is None:
                base = {"name": mbid, "monitor": "all", "requested_at": now, "searched_at": now, "status_changed_at": now}
                base.update(vals)
                cols = ["user", "kind", "mbid", *base]
                self._db.execute(f"INSERT INTO lidarr_requests ({', '.join(cols)}) VALUES ({', '.join('?' * len(cols))})",
                                 [user, kind, mbid, *base.values()])
            else:
                vals["dismissed"] = 0
                self._db.execute(f"UPDATE lidarr_requests SET {', '.join(k + ' = ?' for k in vals)} WHERE id = ?", [*vals.values(), row["id"]])
            self._db.commit()
        return self.req_get(user, kind, mbid)  # type: ignore[return-value]

    def req_update(self, rid: int, **f: Any) -> None:
        if not f:
            return
        vals = {k: (json.dumps(v) if k in self._REQ_JSON else v) for k, v in f.items()}
        with self._lock:
            self._db.execute(f"UPDATE lidarr_requests SET {', '.join(k + ' = ?' for k in vals)} WHERE id = ?", [*vals.values(), rid])
            self._db.commit()

    def req_dismiss(self, user: str, rid: int) -> bool:
        with self._lock:
            cur = self._db.execute("UPDATE lidarr_requests SET dismissed = 1 WHERE user = ? AND id = ?", (user, rid))
            self._db.commit()
            return cur.rowcount > 0

    def requested(self) -> set[tuple[str, str]]:
        return {(r["kind"], r["mbid"]) for r in self._db.execute("SELECT kind, mbid FROM discover_requests")}

    def cache_age(self, key: str) -> tuple[Any, float] | None:
        """(body, seconds old) of a cache row of any age, or None."""
        row = self._db.execute("SELECT fetched_at, body FROM discover_cache WHERE key = ?", (key,)).fetchone()
        return (json.loads(row["body"]), time.time() - row["fetched_at"]) if row else None

    # Not interested: per listener, permanent until undone. Rows are keyed by the normalised name so the same
    # artist or album stays hidden under any release-group id; the MBID is kept for exact matches.
    def hide(self, user: str, kind: str, nkey: str, mbid: str | None, name: str, artist: str | None) -> None:
        with self._lock:
            self._db.execute("INSERT OR REPLACE INTO discover_hidden (user, kind, nkey, mbid, name, artist, hidden_at) VALUES (?,?,?,?,?,?,?)",
                             (user, kind, nkey, mbid or None, name, artist, time.time()))
            self._db.commit()

    def unhide(self, user: str, kind: str, nkey: str, mbid: str | None) -> int:
        with self._lock:
            cur = self._db.execute("DELETE FROM discover_hidden WHERE user = ? AND kind = ? AND (nkey = ? OR (? IS NOT NULL AND mbid = ?))",
                                   (user, kind, nkey, mbid or None, mbid or None))
            self._db.commit()
            return cur.rowcount

    def hidden(self, user: str) -> list[dict[str, Any]]:
        rows = self._db.execute("SELECT kind, nkey, mbid, name, artist, hidden_at FROM discover_hidden WHERE user = ? ORDER BY hidden_at DESC", (user,))
        return [dict(r) for r in rows]

    def mark_seen(self, user: str, rows: list[tuple[str, str, str | None]]) -> None:
        """Remember what a freshly built page showed: (kind, nkey, mbid). Rows older than 60 days are dropped."""
        now = time.time()
        with self._lock:
            self._db.execute("DELETE FROM discover_seen WHERE shown_at < ?", (now - 60 * 86400,))
            self._db.executemany("INSERT OR REPLACE INTO discover_seen (user, kind, nkey, mbid, shown_at) VALUES (?,?,?,?,?)",
                                 [(user, k, n, m or None, now) for k, n, m in rows])
            self._db.commit()

    def seen_since(self, user: str, since: float) -> list[tuple[str, str, str | None]]:
        rows = self._db.execute("SELECT kind, nkey, mbid FROM discover_seen WHERE user = ? AND shown_at >= ?", (user, since))
        return [(r["kind"], r["nkey"], r["mbid"]) for r in rows]

    # --- dj clips ---

    def save_clip(self, clip_id: str, station_id: str, text: str, path: str | None) -> None:
        with self._lock:
            self._db.execute(
                "INSERT INTO dj_clips (id, station_id, text, path, created_at) VALUES (?,?,?,?,?)",
                (clip_id, station_id, text, path, time.time()),
            )
            self._db.commit()

    def get_clip(self, clip_id: str) -> dict[str, Any] | None:
        row = self._db.execute("SELECT * FROM dj_clips WHERE id = ?", (clip_id,)).fetchone()
        return dict(row) if row else None