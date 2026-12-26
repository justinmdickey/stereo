"""Entities, play insertion, the play rules (design 2.3) and the de-dup rule (2.6)."""

from __future__ import annotations

import json
import sqlite3
from datetime import datetime, timezone
from typing import Any
from zoneinfo import ZoneInfo

from . import norm as N

MIN_STORED_MS = 2000
COUNTED_MS = 30000
DEDUPE_SLACK_S = 60
SOURCE_RANK = {"app": 3, "spotify": 2, "navidrome": 1}  # who has real ms_played wins


# ---------- time and the play rules ----------


def local_fields(started_at: int, tz_offset_min: int) -> tuple[str, int, int]:
    """(local day, hour, weekday 0=Monday) of a play, from its own offset."""
    dt = datetime.fromtimestamp(started_at + tz_offset_min * 60, tz=timezone.utc)
    return dt.strftime("%Y-%m-%d"), dt.hour, dt.weekday()


def zone_offset_min(started_at: int, zone: ZoneInfo) -> int:
    off = datetime.fromtimestamp(started_at, tz=zone).utcoffset()
    return int(off.total_seconds() // 60) if off else 0


def is_counted(ms_played: int, duration_ms: int | None) -> bool:
    """30 s played, or the whole track when the track is shorter than 30 s."""
    if ms_played >= COUNTED_MS:
        return True
    if duration_ms and 0 < duration_ms < COUNTED_MS:
        return ms_played >= duration_ms - 1000
    return False


def is_skipped(counted: bool, end_reason: str | None) -> bool:
    return (not counted) and end_reason in ("skipped", "replaced")


# ---------- entities ----------


def ensure_artist(c: sqlite3.Connection, name: str, nd_id: str | None = None) -> int:
    n = N.norm_artist(name) or "unknown artist"
    row = c.execute("SELECT id, nd_id FROM artist WHERE norm=?", (n,)).fetchone()
    if row:
        if nd_id and not row["nd_id"]:
            c.execute("UPDATE artist SET nd_id=? WHERE id=?", (nd_id, row["id"]))
        return row["id"]
    return c.execute("INSERT INTO artist(name, norm, nd_id) VALUES (?,?,?)", (name or "Unknown Artist", n, nd_id)).lastrowid


def ensure_album(c: sqlite3.Connection, artist_id: int, name: str | None, nd_id: str | None = None, year: int | None = None) -> int | None:
    if not name:
        return None
    n = N.norm_album(name)
    row = c.execute("SELECT id, nd_id, year FROM album WHERE artist_id=? AND norm=?", (artist_id, n)).fetchone()
    if row:
        if (nd_id and not row["nd_id"]) or (year and not row["year"]):
            c.execute("UPDATE album SET nd_id=COALESCE(nd_id,?), year=COALESCE(year,?) WHERE id=?", (nd_id, year, row["id"]))
        return row["id"]
    return c.execute("INSERT INTO album(artist_id, name, norm, nd_id, year) VALUES (?,?,?,?,?)", (artist_id, name, n, nd_id, year)).lastrowid


def find_or_create_track(
    c: sqlite3.Connection,
    *,
    artist: str,
    artist_nd_id: str | None,
    title: str,
    album: str | None,
    album_nd_id: str | None = None,
    duration_ms: int | None = None,
    year: int | None = None,
    genres: list[str] | None = None,
    nd_id: str | None = None,
) -> int:
    """The track row for this recording. A library track adopts a Spotify-only row with the same key."""
    if nd_id:
        row = c.execute("SELECT id FROM track WHERE nd_id=?", (nd_id,)).fetchone()
        if row:
            return row["id"]
    artist_id = ensure_artist(c, artist, artist_nd_id)
    album_id = ensure_album(c, artist_id, album, album_nd_id, year)
    tnorm, variant = N.split_title(title)
    row = c.execute(
        "SELECT id, nd_id FROM track WHERE artist_id=? AND norm=? AND variant=? AND album_id IS ? AND (nd_id IS NULL OR nd_id=?)",
        (artist_id, tnorm, variant, album_id, nd_id or ""),
    ).fetchone()
    if row:
        if nd_id and not row["nd_id"]:
            c.execute(
                "UPDATE track SET nd_id=?, duration_ms=COALESCE(?,duration_ms), year=COALESCE(?,year), genres=? WHERE id=?",
                (nd_id, duration_ms, year, json.dumps(genres or []), row["id"]),
            )
        return row["id"]
    return c.execute(
        "INSERT INTO track(artist_id, album_id, title, norm, variant, duration_ms, year, genres, nd_id) VALUES (?,?,?,?,?,?,?,?,?)",
        (artist_id, album_id, title, tnorm, variant, duration_ms, year, json.dumps(genres or []), nd_id),
    ).lastrowid


def library_track(c: sqlite3.Connection, nd_id: str) -> int | None:
    """Track row for a library song (made on first use from the catalogue mirror)."""
    row = c.execute("SELECT id FROM track WHERE nd_id=?", (nd_id,)).fetchone()
    if row:
        return row["id"]
    s = c.execute("SELECT * FROM library_song WHERE nd_id=?", (nd_id,)).fetchone()
    if not s:
        return None
    artists = json.loads(s["artists"] or "[]")
    primary = N.primary_artist(s["album_artist"], artists, s["artist"])
    use_album_artist = bool(s["album_artist"]) and not N.is_various(s["album_artist"]) and primary == s["album_artist"]
    artist_nd = (s["album_artist_id"] or s["artist_id"]) if use_album_artist else s["artist_id"]
    tid = find_or_create_track(
        c,
        artist=primary,
        artist_nd_id=artist_nd,
        title=s["title"] or "?",
        album=s["album"],
        album_nd_id=s["album_id"],
        duration_ms=s["duration_ms"],
        year=s["year"],
        genres=json.loads(s["genres"] or "[]"),
        nd_id=nd_id,
    )
    c.execute("INSERT OR IGNORE INTO track_alias(source, ext_id, track_id, confidence) VALUES ('nd',?,?,1)", (nd_id, tid))
    return tid


def resolve_app_track(c: sqlite3.Connection, nd_id: str, snapshot: dict[str, Any] | None) -> int | None:
    row = c.execute("SELECT track_id FROM track_alias WHERE source='nd' AND ext_id=?", (nd_id,)).fetchone()
    if row:
        return row["track_id"]
    tid = library_track(c, nd_id)
    if tid:
        return tid
    if not snapshot or not snapshot.get("title"):
        return None
    artists = snapshot.get("artists") or []
    primary = N.primary_artist(snapshot.get("album_artist"), artists, snapshot.get("artist"))
    use_aa = bool(snapshot.get("album_artist")) and primary == snapshot.get("album_artist")
    tid = find_or_create_track(
        c,
        artist=primary,
        artist_nd_id=(snapshot.get("album_artist_id") if use_aa else snapshot.get("artist_id")),
        title=snapshot["title"],
        album=snapshot.get("album"),
        album_nd_id=snapshot.get("album_id"),
        duration_ms=snapshot.get("duration_ms"),
        year=snapshot.get("year"),
        genres=list(snapshot.get("genres") or []),
        nd_id=nd_id,
    )
    c.execute("INSERT OR IGNORE INTO track_alias(source, ext_id, track_id, confidence) VALUES ('nd',?,?,1)", (nd_id, tid))
    return tid


# ---------- plays ----------


def insert_play(
    c: sqlite3.Connection,
    *,
    user: str,
    track_id: int,
    started_at: int,
    ms_played: int,
    source: str,
    source_key: str,
    tz_offset_min: int,
    duration_ms: int | None = None,
    ms_estimated: int = 0,
    end_reason: str | None = None,
    context_type: str | None = None,
    context_name: str | None = None,
    shuffle: bool | None = None,
    offline: bool | None = None,
    client: str | None = None,
    counted: bool | None = None,
) -> str:
    """Returns 'added', 'duplicate' or 'dropped'. Applies the de-dup rule across sources (2.6).

    Two rows of different sources for the same user and track are one listen when their intervals
    [started_at, started_at + ms_played] overlap or come within 60 s. The better source (app > spotify >
    navidrome) wins; the check runs here, so import order does not matter. Rows of the SAME source are never
    merged (a quick replay of a song is two plays); their idempotency is source_key. A listen that was hidden stays
    hidden when a better source replaces its row.
    """
    if not ms_estimated and ms_played < MIN_STORED_MS:
        return "dropped"
    if c.execute("SELECT 1 FROM play WHERE source_key=?", (source_key,)).fetchone():
        return "duplicate"
    new_end = started_at + ms_played / 1000.0
    rank = SOURCE_RANK[source]
    clash = c.execute(
        "SELECT id, source, hidden_batch FROM play WHERE user=? AND track_id=? AND source<>? AND started_at<=? AND started_at + ms_played/1000.0 >= ?",
        (user, track_id, source, new_end + DEDUPE_SLACK_S, started_at - DEDUPE_SLACK_S),
    ).fetchall()
    if any(SOURCE_RANK[r["source"]] > rank for r in clash):
        return "duplicate"
    hidden = next((r["hidden_batch"] for r in clash if r["hidden_batch"]), None)
    for r in clash:
        c.execute("DELETE FROM play WHERE id=?", (r["id"],))
    if counted is None:
        counted = is_counted(ms_played, duration_ms)
    day, hour, dow = local_fields(started_at, tz_offset_min)
    c.execute(
        "INSERT INTO play(user, track_id, started_at, ms_played, ms_estimated, counted, skipped, end_reason, context_type,"
        " context_name, shuffle, offline, client, source, source_key, local_day, local_hour, local_dow, tz_offset_min, hidden_batch)"
        " VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        (
            user, track_id, started_at, ms_played, ms_estimated, int(counted), int(is_skipped(counted, end_reason)),
            end_reason, context_type, context_name,
            None if shuffle is None else int(shuffle), None if offline is None else int(offline),
            client, source, source_key, day, hour, dow, tz_offset_min, hidden,
        ),
    )
    return "added"


def dedupe_track(c: sqlite3.Connection, track_id: int) -> int:
    """Re-apply the de-dup rule to one track's plays (after a merge). Returns rows removed. When either row of a pair was
    hidden, the one that stays is hidden too."""
    removed = 0
    rows = c.execute("SELECT id, user, source, started_at, ms_played, hidden_batch FROM play WHERE track_id=? ORDER BY started_at", (track_id,)).fetchall()
    dead: set[int] = set()
    hidden: dict[int, str | None] = {r["id"]: r["hidden_batch"] for r in rows}
    for a in rows:
        if a["id"] in dead:
            continue
        for b in rows:
            if b["id"] in dead or b["id"] == a["id"] or a["user"] != b["user"] or a["source"] == b["source"]:
                continue
            if a["started_at"] <= b["started_at"] + b["ms_played"] / 1000.0 + DEDUPE_SLACK_S and b["started_at"] <= a["started_at"] + a["ms_played"] / 1000.0 + DEDUPE_SLACK_S:
                loser = b if SOURCE_RANK[a["source"]] > SOURCE_RANK[b["source"]] else a
                keeper = a if loser is b else b
                dead.add(loser["id"])
                if hidden[loser["id"]] and not hidden[keeper["id"]]:
                    hidden[keeper["id"]] = hidden[loser["id"]]
                    c.execute("UPDATE play SET hidden_batch=? WHERE id=?", (hidden[keeper["id"]], keeper["id"]))
                if loser is a:
                    break
    for i in dead:
        c.execute("DELETE FROM play WHERE id=?", (i,))
        removed += 1
    return removed


def merge_track(c: sqlite3.Connection, old_id: int, new_id: int) -> None:
    """Fold a Spotify-only track into a library track: plays and aliases move, the old row goes."""
    if old_id == new_id:
        return
    c.execute("UPDATE play SET track_id=? WHERE track_id=?", (new_id, old_id))
    c.execute("UPDATE track_alias SET track_id=? WHERE track_id=?", (new_id, old_id))
    c.execute("DELETE FROM track WHERE id=?", (old_id,))
    dedupe_track(c, new_id)


def get_meta(c: sqlite3.Connection, key: str) -> str | None:
    r = c.execute("SELECT value FROM meta WHERE key=?", (key,)).fetchone()
    return r["value"] if r else None


def set_meta(c: sqlite3.Connection, key: str, value: str) -> None:
    c.execute("INSERT INTO meta(key, value) VALUES (?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", (key, value))


def replace_library(c: sqlite3.Connection, songs: list[dict[str, Any]], now: int) -> int:
    """Upsert catalogue rows (dicts with library_song columns). Does not delete songs that vanished."""
    c.execute("BEGIN")
    try:
        for s in songs:
            c.execute(
                "INSERT INTO library_song(nd_id,title,artist,artists,album,album_artist,album_id,artist_id,album_artist_id,duration_ms,year,genres,synced_at)"
                " VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(nd_id) DO UPDATE SET title=excluded.title, artist=excluded.artist,"
                " artists=excluded.artists, album=excluded.album, album_artist=excluded.album_artist, album_id=excluded.album_id,"
                " artist_id=excluded.artist_id, album_artist_id=excluded.album_artist_id, duration_ms=excluded.duration_ms,"
                " year=excluded.year, genres=excluded.genres, synced_at=excluded.synced_at",
                (
                    s["nd_id"], s.get("title"), s.get("artist"), json.dumps(s.get("artists") or []), s.get("album"),
                    s.get("album_artist"), s.get("album_id"), s.get("artist_id"), s.get("album_artist_id"),
                    s.get("duration_ms"), s.get("year"), json.dumps(s.get("genres") or []), now,
                ),
            )
        set_meta(c, "library_synced_at", str(now))
        c.execute("COMMIT")
    except Exception:
        c.execute("ROLLBACK")
        raise
    return len(songs)
