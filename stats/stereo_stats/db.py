"""SQLite schema (design 2.5) and connection helper.

Differences from the design, all additive: `play.tz_offset_min` (needed to place a play in local time after the
fact, e.g. the "latest night" record), `track_alias.meta` (the Spotify text, so a pin can be undone and a
rematch has something to match), and a `meta` key/value table (library sync time).
"""

from __future__ import annotations

import sqlite3

HIDDEN_COLUMN = ",\n  hidden_batch TEXT"  # set: the play counts nowhere (python -m stereo_stats hide)

SCHEMA = """
CREATE TABLE IF NOT EXISTS artist (
  id INTEGER PRIMARY KEY, name TEXT NOT NULL, norm TEXT NOT NULL UNIQUE, nd_id TEXT
);
CREATE TABLE IF NOT EXISTS album (
  id INTEGER PRIMARY KEY, artist_id INTEGER NOT NULL REFERENCES artist(id),
  name TEXT NOT NULL, norm TEXT NOT NULL, nd_id TEXT, year INTEGER,
  UNIQUE (artist_id, norm)
);
CREATE TABLE IF NOT EXISTS track (
  id INTEGER PRIMARY KEY, artist_id INTEGER NOT NULL REFERENCES artist(id),
  album_id INTEGER REFERENCES album(id),
  title TEXT NOT NULL, norm TEXT NOT NULL, variant TEXT NOT NULL DEFAULT '',
  duration_ms INTEGER, year INTEGER, genres TEXT NOT NULL DEFAULT '[]',
  nd_id TEXT
);
CREATE INDEX IF NOT EXISTS track_key ON track(artist_id, norm, variant);
CREATE TABLE IF NOT EXISTS track_alias (
  source TEXT NOT NULL, ext_id TEXT NOT NULL,
  track_id INTEGER NOT NULL REFERENCES track(id),
  confidence REAL NOT NULL DEFAULT 1, manual INTEGER NOT NULL DEFAULT 0,
  meta TEXT,
  PRIMARY KEY (source, ext_id)
);
CREATE INDEX IF NOT EXISTS alias_track ON track_alias(track_id);
CREATE TABLE IF NOT EXISTS play (
  id INTEGER PRIMARY KEY,
  user TEXT NOT NULL,
  track_id INTEGER NOT NULL REFERENCES track(id),
  started_at INTEGER NOT NULL,
  ms_played INTEGER NOT NULL, ms_estimated INTEGER NOT NULL DEFAULT 0,
  counted INTEGER NOT NULL,
  skipped INTEGER NOT NULL DEFAULT 0,
  end_reason TEXT, context_type TEXT, context_name TEXT,
  shuffle INTEGER, offline INTEGER, client TEXT,
  source TEXT NOT NULL,
  source_key TEXT NOT NULL UNIQUE,
  local_day TEXT NOT NULL,
  local_hour INTEGER NOT NULL, local_dow INTEGER NOT NULL,
  tz_offset_min INTEGER NOT NULL DEFAULT 0""" + HIDDEN_COLUMN + """
);
CREATE INDEX IF NOT EXISTS play_user_time ON play(user, started_at);
CREATE INDEX IF NOT EXISTS play_user_day ON play(user, local_day);
CREATE INDEX IF NOT EXISTS play_track ON play(track_id);
CREATE INDEX IF NOT EXISTS play_own_day ON play(user, local_day) WHERE source<>'spotify';
CREATE TABLE IF NOT EXISTS import_run (
  id INTEGER PRIMARY KEY, user TEXT, source TEXT, started_at INTEGER, finished_at INTEGER,
  files TEXT, rows_read INTEGER, rows_added INTEGER, rows_duplicate INTEGER, rows_dropped INTEGER,
  matched_tracks INTEGER, unmatched_tracks INTEGER, report TEXT
);
CREATE TABLE IF NOT EXISTS library_song (
  nd_id TEXT PRIMARY KEY, title TEXT, artist TEXT, artists TEXT, album TEXT, album_artist TEXT,
  album_id TEXT, artist_id TEXT, album_artist_id TEXT, duration_ms INTEGER, year INTEGER, genres TEXT, synced_at INTEGER
);
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT);
"""


def connect(path: str) -> sqlite3.Connection:
    """Every row, for writing: plays, imports, matching, hiding. Stats must read through `reader`."""
    c = sqlite3.connect(path, timeout=10, isolation_level=None, check_same_thread=False)
    c.row_factory = sqlite3.Row
    c.execute("PRAGMA journal_mode=WAL")
    c.execute("PRAGMA synchronous=NORMAL")
    c.execute("PRAGMA foreign_keys=ON")
    c.execute("PRAGMA busy_timeout=10000")
    return c


def reader(path: str, spotify: bool = True) -> sqlite3.Connection:
    """The plays that count: hidden ones never, imported Spotify ones only with `spotify`. This is the one place that filters.
    A temporary view named `play` covers the table for every query on this connection (SQLite looks a name up in `temp`
    before `main`), so no query needs its own condition. A view cannot be written to, so plays are read-only here."""
    c = connect(path)
    c.execute("PRAGMA temp_store=MEMORY")
    own = "" if spotify else " AND source<>'spotify'"
    c.execute(f"CREATE TEMP VIEW play AS SELECT * FROM main.play WHERE hidden_batch IS NULL{own}")
    return c


def init(path: str) -> None:
    c = connect(path)
    try:
        c.executescript(SCHEMA)
        # a database from before plays could be hidden; an older server ignores the column (it names the ones it writes)
        if "hidden_batch" not in {r["name"] for r in c.execute("PRAGMA table_info(play)")}:
            c.execute("ALTER TABLE play ADD COLUMN hidden_batch TEXT")
    finally:
        c.close()
