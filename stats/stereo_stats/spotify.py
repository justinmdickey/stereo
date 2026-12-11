"""Spotify Extended Streaming History importer (design 4) and the re-match pass."""

from __future__ import annotations

import io
import json
import re
import sqlite3
import tempfile
import time
import zipfile
from datetime import datetime, timezone
from pathlib import Path
from typing import IO, Any, Iterator
from zoneinfo import ZoneInfo

from . import store
from .matching import CONF, LibIndex

AUDIO_RE = re.compile(r"Streaming_History_Audio_.*\.json$", re.I)
REASONS = {
    "trackdone": "finished", "fwdbtn": "skipped", "backbtn": "skipped",
    "clickrow": "replaced", "playbtn": "replaced", "remote": "replaced",
    "endplay": "stopped", "logout": "stopped",
}
OFFLINE_EARLIEST = 1_199_145_600  # 2008-01-01: anything earlier is not a play time


# ---------- reading ----------


def iter_json_array(fp: IO[str], chunk: int = 1 << 16) -> Iterator[dict]:
    """Stream the objects of a top-level JSON array without loading the file."""
    dec = json.JSONDecoder()
    buf = ""
    started = False
    eof = False
    while True:
        if not eof:
            data = fp.read(chunk)
            if not data:
                eof = True
            buf += data
        buf = buf.lstrip()
        if not started:
            if not buf:
                if eof:
                    return
                continue
            if buf[0] != "[":
                raise ValueError("not a JSON array")
            buf, started = buf[1:], True
        while True:
            buf = buf.lstrip(" \t\r\n,")
            if buf.startswith("]"):
                return
            if not buf:
                break
            try:
                obj, end = dec.raw_decode(buf)
            except json.JSONDecodeError:
                if eof:
                    raise
                break  # need more data
            yield obj
            buf = buf[end:]
        if eof:
            return


def iter_audio_files(path: Path) -> Iterator[tuple[str, IO[str]]]:
    """Audio history files from a zip, a folder or a single JSON file. Video files are ignored."""
    if path.is_dir():
        for p in sorted(path.rglob("*.json")):
            if AUDIO_RE.search(p.name):
                with open(p, encoding="utf-8") as f:
                    yield p.name, f
    elif zipfile.is_zipfile(path):
        with zipfile.ZipFile(path) as z:
            for n in sorted(z.namelist()):
                if AUDIO_RE.search(n):
                    with z.open(n) as raw, io.TextIOWrapper(raw, encoding="utf-8") as f:
                        yield n, f
    else:
        with open(path, encoding="utf-8") as f:
            yield path.name, f


def _parse_ts(s: str) -> int:
    return int(datetime.fromisoformat(s.replace("Z", "+00:00")).astimezone(timezone.utc).timestamp())


def map_reason(r: dict) -> str:
    end = (r.get("reason_end") or "").lower()
    out = "stopped" if end.startswith("unexpected-exit") else REASONS.get(end, "stopped")
    if r.get("skipped") is True and out not in ("skipped", "replaced"):
        out = "skipped"
    return out


def play_start(r: dict, ts: int, ms: int) -> int:
    """Start of the play. Normally ts (end) - ms_played. An offline play's `offline_timestamp` is the START of the
    play (ts is only the sync time); seconds or milliseconds, told apart by size; ignored unless plausible."""
    ot = r.get("offline_timestamp")
    if r.get("offline") and isinstance(ot, (int, float)) and ot > 0:
        if ot > 1e11:
            ot = ot / 1000.0
        if OFFLINE_EARLIEST <= ot < ts:
            return int(ot)
    return ts - ms // 1000


def map_row(r: dict) -> tuple[dict | None, str | None]:
    """(record, None) or (None, drop reason)."""
    if r.get("episode_name") or r.get("spotify_episode_uri") or r.get("audiobook_title") or r.get("audiobook_uri"):
        return None, "podcast_or_audiobook"
    title = r.get("master_metadata_track_name")
    uri = r.get("spotify_track_uri")
    if not title or not uri:
        return None, "no_track_name"
    ms = r.get("ms_played") or 0
    if ms < store.MIN_STORED_MS:
        return None, "too_short"
    try:
        ts = _parse_ts(r["ts"])
    except (KeyError, ValueError, TypeError):
        return None, "bad_timestamp"
    return {
        "ts_raw": r["ts"], "ts": ts, "ms": int(ms), "uri": uri, "title": title,
        "artist": r.get("master_metadata_album_artist_name") or "Unknown Artist",
        "album": r.get("master_metadata_album_album_name"),
        "end_reason": map_reason(r), "shuffle": r.get("shuffle"), "offline": bool(r.get("offline")),
        "start": play_start(r, ts, int(ms)),
    }, None


# ---------- matching and tracks ----------


def alias_track(c: sqlite3.Connection, idx: LibIndex, uri: str, info: dict, tiers: dict[str, int]) -> int:
    row = c.execute("SELECT track_id FROM track_alias WHERE source='spotify' AND ext_id=?", (uri,)).fetchone()
    if row:
        return row["track_id"]
    meta = json.dumps({"artist": info["artist"], "title": info["title"], "album": info["album"]})
    m = idx.match(info["artist"], info["title"], info["album"])
    if m:
        tid = store.library_track(c, m.nd_id)
        if tid:
            c.execute("INSERT INTO track_alias(source, ext_id, track_id, confidence, meta) VALUES ('spotify',?,?,?,?)", (uri, tid, m.confidence, meta))
            tiers[f"tier{m.tier}"] = tiers.get(f"tier{m.tier}", 0) + 1
            return tid
    tid = store.find_or_create_track(
        c, artist=info["artist"], artist_nd_id=None, title=info["title"], album=info["album"], duration_ms=info.get("duration_ms"),
    )
    c.execute("INSERT INTO track_alias(source, ext_id, track_id, confidence, meta) VALUES ('spotify',?,?,0,?)", (uri, tid, meta))
    tiers["unmatched"] = tiers.get("unmatched", 0) + 1
    return tid


def rematch(c: sqlite3.Connection) -> dict[str, int]:
    """Re-run matching for Spotify-only tracks (after a library refresh). Merges the track into the library
    track on a hit, so its history lights up. Hand-set 'not in library' (manual=2) stays."""
    idx = LibIndex.from_db(c)
    rows = c.execute(
        "SELECT a.ext_id, a.meta, a.track_id FROM track_alias a JOIN track t ON t.id=a.track_id "
        "WHERE a.source='spotify' AND t.nd_id IS NULL AND a.manual<>2 ORDER BY a.track_id"
    ).fetchall()
    done: set[int] = set()
    merged = 0
    for r in rows:
        if r["track_id"] in done or not r["meta"]:
            continue
        m = json.loads(r["meta"])
        hit = idx.match(m["artist"], m["title"], m.get("album"))
        if not hit:
            continue
        lib = store.library_track(c, hit.nd_id)
        if not lib:
            continue
        done.add(r["track_id"])
        c.execute("UPDATE track_alias SET confidence=? WHERE track_id=? AND source='spotify'", (CONF[hit.tier], r["track_id"]))
        store.merge_track(c, r["track_id"], lib)
        merged += 1
    return {"checked": len(rows), "merged": merged}


# ---------- the import ----------


def import_spotify(c: sqlite3.Connection, path: str | Path, user: str, tz: str, progress=None) -> dict[str, Any]:
    path = Path(path)
    zone = ZoneInfo(tz)
    started = int(time.time())
    files: list[str] = []
    dropped: dict[str, int] = {}
    records: list[dict] = []
    rows_read = 0
    for name, fp in iter_audio_files(path):
        files.append(name)
        for raw in iter_json_array(fp):
            rows_read += 1
            rec, why = map_row(raw)
            if rec:
                records.append(rec)
            else:
                dropped[why] = dropped.get(why, 0) + 1
    # a track's length is not in the export: the longest finished listen is the best estimate
    by_uri: dict[str, dict] = {}
    for r in records:
        u = by_uri.setdefault(r["uri"], {"artist": r["artist"], "title": r["title"], "album": r["album"], "duration_ms": 0, "plays": 0})
        u["plays"] += 1
        if r["end_reason"] == "finished":
            u["duration_ms"] = max(u["duration_ms"], r["ms"])
    idx = LibIndex.from_db(c)
    tiers: dict[str, int] = {}
    added = dup = 0
    c.execute("BEGIN")
    try:
        track_of = {uri: alias_track(c, idx, uri, info, tiers) for uri, info in by_uri.items()}
        for r in records:
            info = by_uri[r["uri"]]
            dur = info["duration_ms"] or None
            res = store.insert_play(
                c, user=user, track_id=track_of[r["uri"]], started_at=r["start"], ms_played=r["ms"], source="spotify",
                source_key=f"sp:{r['ts_raw']}:{r['uri']}:{r['ms']}", tz_offset_min=store.zone_offset_min(r["start"], zone),
                duration_ms=dur, end_reason=r["end_reason"], shuffle=r["shuffle"], offline=r["offline"], client="Spotify",
            )
            if res == "added":
                added += 1
            elif res == "duplicate":
                dup += 1
            else:
                dropped["too_short"] = dropped.get("too_short", 0) + 1
        report = {
            "rows_read": rows_read, "rows_added": added, "rows_duplicate": dup, "rows_dropped": sum(dropped.values()),
            "dropped": dropped, "distinct_tracks": len(by_uri), "tiers": tiers,
            "matched_tracks": len(by_uri) - tiers.get("unmatched", 0), "unmatched_tracks": tiers.get("unmatched", 0),
        }
        c.execute(
            "INSERT INTO import_run(user, source, started_at, finished_at, files, rows_read, rows_added, rows_duplicate, rows_dropped,"
            " matched_tracks, unmatched_tracks, report) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
            (user, "spotify", started, int(time.time()), json.dumps(files), rows_read, added, dup, sum(dropped.values()),
             report["matched_tracks"], report["unmatched_tracks"], json.dumps(report)),
        )
        report["import_run"] = c.execute("SELECT last_insert_rowid()").fetchone()[0]
        c.execute("COMMIT")
    except Exception:
        c.execute("ROLLBACK")
        raise
    return report


def import_spotify_uploads(c: sqlite3.Connection, uploads: list[tuple[str, bytes]], user: str, tz: str) -> dict[str, Any]:
    """HTTP path: write the uploaded zip / JSON files to a temp dir (deleted after), then run the same importer."""
    with tempfile.TemporaryDirectory() as d:
        dp = Path(d)
        if len(uploads) == 1 and zipfile.is_zipfile(io.BytesIO(uploads[0][1])):
            target = dp / "export.zip"
            target.write_bytes(uploads[0][1])
        else:
            for i, (name, data) in enumerate(uploads):
                (dp / f"{i}_{Path(name).name}").write_bytes(data)
            target = dp
        return import_spotify(c, target, user, tz)
