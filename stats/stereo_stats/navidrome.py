"""Navidrome backfill (design 2.6). Reads a COPY of navidrome.db, given as a file path, strictly read-only: both
the scrobbles and the track metadata (media_file table) come from that copy. Nothing here ever writes to it."""

from __future__ import annotations

import csv
import io
import json
import sqlite3
import time
from pathlib import Path
from typing import Any, Iterable
from zoneinfo import ZoneInfo

from . import store


def open_copy(path: str | Path) -> sqlite3.Connection:
    p = Path(path)
    if not p.is_file():
        raise FileNotFoundError(str(p))
    c = sqlite3.connect(f"file:{p}?mode=ro", uri=True)
    c.row_factory = sqlite3.Row
    c.execute("PRAGMA query_only=ON")
    return c


def _cols(c: sqlite3.Connection, table: str) -> set[str]:
    return {r["name"] for r in c.execute(f"PRAGMA table_info({table})")}


def _json(v: Any) -> Any:
    if isinstance(v, (str, bytes)) and v:
        try:
            return json.loads(v)
        except ValueError:
            return None
    return None


def _tag_values(tags: Any, name: str) -> list[str]:
    out = []
    if isinstance(tags, dict):
        for item in tags.get(name) or []:
            v = item.get("value") if isinstance(item, dict) else item
            if v:
                out.append(str(v))
    return out


def song_from_media_file(r: sqlite3.Row) -> dict[str, Any]:
    d = dict(r)
    tags = _json(d.get("tags"))
    parts = _json(d.get("participants"))
    artists: list[str] = []
    if isinstance(parts, dict):
        for item in parts.get("artist") or []:
            name = item.get("name") if isinstance(item, dict) else None
            if name and name not in artists:
                artists.append(name)
    if not artists and d.get("artist"):
        artists = [d["artist"]]
    genres = _tag_values(tags, "genre")
    if not genres and d.get("genre"):
        genres = [g.strip() for g in str(d["genre"]).replace(";", "/").split("/") if g.strip()]
    year = d.get("original_year") or d.get("year") or None
    if not year:
        for v in _tag_values(tags, "originalyear") + _tag_values(tags, "date"):
            if v[:4].isdigit():
                year = int(v[:4])
                break
    return {
        "nd_id": d["id"], "title": d.get("title"), "artist": d.get("artist"), "artists": artists,
        "album": d.get("album"), "album_artist": d.get("album_artist"), "album_id": d.get("album_id"),
        "artist_id": d.get("artist_id"), "album_artist_id": d.get("album_artist_id"),
        "duration_ms": int(round(float(d.get("duration") or 0) * 1000)) or None, "year": int(year) if year else None,
        "genres": genres,
    }


def load_library(nd: sqlite3.Connection, c: sqlite3.Connection) -> int:
    """Mirror the media_file table of the copy into library_song (live songs only, `missing` rows skipped)."""
    where = " WHERE COALESCE(missing,0)=0" if "missing" in _cols(nd, "media_file") else ""
    songs = [song_from_media_file(r) for r in nd.execute(f"SELECT * FROM media_file{where}")]
    return store.replace_library(c, songs, int(time.time()))


def read_scrobbles(nd: sqlite3.Connection, username: str | None) -> list[dict[str, Any]]:
    cols = _cols(nd, "scrobbles")
    ucol = "user_id" if "user_id" in cols else None
    q = "SELECT s.media_file_id AS media_file_id, s.submission_time AS submission_time, "
    q += "s.id AS id, " if "id" in cols else "s.rowid AS id, "
    if ucol:
        q += "u.user_name AS username FROM scrobbles s JOIN user u ON u.id=s.user_id"
    else:
        q += "NULL AS username FROM scrobbles s"
    rows = [dict(r) for r in nd.execute(q)]
    if username:
        rows = [r for r in rows if r["username"] in (None, username)]
    return rows


def parse_csv(data: str) -> list[dict[str, Any]]:
    """CSV of `scrobble id, username, media_file_id, submission_time` (header optional)."""
    out = []
    for row in csv.reader(io.StringIO(data)):
        if len(row) < 4 or row[0].strip().lower() in ("id", "scrobble id", "scrobble_id"):
            continue
        try:
            out.append({"id": row[0].strip(), "username": row[1].strip(), "media_file_id": row[2].strip(), "submission_time": int(float(row[3]))})
        except ValueError:
            continue
    return out


def import_scrobbles(c: sqlite3.Connection, rows: Iterable[dict[str, Any]], user: str, tz: str) -> dict[str, Any]:
    """Each scrobble becomes an estimated play: ms_played = the song's duration, started_at = time - duration/2."""
    zone = ZoneInfo(tz)
    started = int(time.time())
    read = added = dup = unknown = 0
    c.execute("BEGIN")
    try:
        for r in rows:
            read += 1
            lib = c.execute("SELECT duration_ms FROM library_song WHERE nd_id=?", (r["media_file_id"],)).fetchone()
            tid = store.library_track(c, r["media_file_id"]) if lib else None
            if tid is None:
                unknown += 1
                continue
            dur = lib["duration_ms"] or 0
            if dur <= 0:
                unknown += 1
                continue
            start = int(r["submission_time"] - dur / 2000)
            res = store.insert_play(
                c, user=user, track_id=tid, started_at=start, ms_played=dur, ms_estimated=1, counted=True,
                source="navidrome", source_key=f"nd:{r['id']}", tz_offset_min=store.zone_offset_min(start, zone),
                duration_ms=dur, client="navidrome",
            )
            if res == "added":
                added += 1
            else:
                dup += 1
        report = {"rows_read": read, "rows_added": added, "rows_duplicate": dup, "rows_dropped": unknown, "dropped": {"unknown_song": unknown}}
        c.execute(
            "INSERT INTO import_run(user, source, started_at, finished_at, rows_read, rows_added, rows_duplicate, rows_dropped, report)"
            " VALUES (?,?,?,?,?,?,?,?,?)",
            (user, "navidrome", started, int(time.time()), read, added, dup, unknown, json.dumps(report)),
        )
        c.execute("COMMIT")
    except Exception:
        c.execute("ROLLBACK")
        raise
    return report
