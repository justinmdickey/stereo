#!/usr/bin/env python3
"""Save synced lyrics from LRCLIB as `<track>.lrc` beside the music files.

Dry-run by default; pass --apply to write. Tracks come from Lidarr's SQLite DB
(opened read-only), never from walking the disk. Only .lrc files are created; audio
files are never touched. Progress is kept in a small state DB so each run continues
where the last stopped. See README.md."""
import argparse, fcntl, json, os, re, sqlite3, sys, time, unicodedata
import urllib.error, urllib.parse, urllib.request

LIDARR_DB = "/home/justin/docker/lidarr/config/lidarr.db"
MUSIC_ROOT = "/mnt/media/music"
LIDARR_PREFIX = "/library/music"
STATE_DIR = os.path.expanduser("~/.lrc-sidecar")
LRCLIB = "https://lrclib.net"
UA = "Stereo lrc-sidecar (https://github.com/justinmdickey/stereo)"
DURATION_TOL = 5.0          # seconds, same as the Stereo apps
NOTFOUND_RETRY = 30 * 86400
AUDIO_EXT = {".flac", ".mp3", ".m4a", ".mp4", ".alac", ".ogg", ".opus", ".wma", ".aac", ".wv", ".ape"}

QUERY = """
SELECT tf.Id, tf.Path, MIN(t.Title), MIN(am.Name), a.Title, MIN(t.Duration)
FROM TrackFiles tf
JOIN Tracks t ON t.TrackFileId = tf.Id
JOIN Albums a ON a.Id = tf.AlbumId
JOIN ArtistMetadata am ON am.Id = t.ArtistMetadataId
GROUP BY tf.Id
HAVING COUNT(*) = 1
ORDER BY tf.Path
"""  # files mapped to several tracks (rare) are skipped: the title would be ambiguous


def hostpath(p, lidarr_prefix=LIDARR_PREFIX, music_root=MUSIC_ROOT):
    if p == lidarr_prefix or p.startswith(lidarr_prefix + "/"):
        return music_root + p[len(lidarr_prefix):]
    return p


def norm(s):
    s = unicodedata.normalize("NFKD", s or "").casefold()
    return "".join(c for c in s if c.isalnum())


# ---------- LRCLIB ----------
class Failed(Exception):
    """Transport error, timeout or 5xx: try again next run."""


class Budget:
    def __init__(self, max_requests, delay):
        self.left, self.delay, self.last = max_requests, delay, 0.0

    def take(self):
        if self.left <= 0:
            return False
        wait = self.last + self.delay - time.monotonic()
        if wait > 0:
            time.sleep(wait)
        self.left -= 1
        self.last = time.monotonic()
        return True


class OutOfBudget(Exception):
    pass


def http_json(base, path, params, budget):
    if not budget.take():
        raise OutOfBudget()
    url = base.rstrip("/") + path + "?" + urllib.parse.urlencode(params)
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    try:
        with urllib.request.urlopen(req, timeout=15) as r:
            return json.loads(r.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        if e.code >= 500:
            raise Failed(f"HTTP {e.code}")
        return None  # 404 and other 4xx = none
    except (urllib.error.URLError, TimeoutError, OSError, ValueError) as e:
        raise Failed(str(e))


def dur_ok(a, b):
    return not a or not b or abs(a - b) <= DURATION_TOL


def classify(rec):
    """-> ('instrumental',None) | ('synced', text) | ('plain', text) | None"""
    if not isinstance(rec, dict):
        return None
    if rec.get("instrumental"):
        return ("instrumental", None)
    s = (rec.get("syncedLyrics") or "").strip()
    if s:
        return ("synced", s)
    p = (rec.get("plainLyrics") or "").strip()
    if p:
        return ("plain", p)
    return None


def lookup(base, budget, title, artist, album, duration):
    """Returns ('synced'|'plain'|'instrumental', text) or None. Raises Failed/OutOfBudget.
    A failed step still lets the next step run; if nothing was found and a step
    failed, Failed is raised."""
    failed = None
    params = {"track_name": title, "artist_name": artist}
    if album:
        params["album_name"] = album
    if duration:
        params["duration"] = int(round(duration))
    best = None
    try:
        rec = http_json(base, "/api/get", params, budget)
        if rec and dur_ok(duration, rec.get("duration")):
            c = classify(rec)
            if c:
                if c[0] != "plain":
                    return c
                best = c  # plain: still look for a synced version via search
    except Failed as e:
        failed = e
    try:
        hits = http_json(base, "/api/search", {"track_name": title, "artist_name": artist}, budget)
        cand = []
        for h in hits if isinstance(hits, list) else []:
            if not isinstance(h, dict) or norm(h.get("trackName")) != norm(title):
                continue
            if not dur_ok(duration, h.get("duration")):
                continue
            ha, a = norm(h.get("artistName")), norm(artist)
            if ha and a and ha not in a and a not in ha:
                continue  # stricter than the apps: we write to disk
            c = classify(h)
            if not c:
                continue
            d = abs(duration - h["duration"]) if duration and h.get("duration") else 0
            cand.append((c[0] != "synced", d, c))
        if cand:
            cand.sort(key=lambda x: (x[0], x[1]))
            c = cand[0][2]
            if c[0] == "instrumental" or best is None or c[0] == "synced":
                return c
    except Failed as e:
        failed = e
    if best:
        return best
    if failed:
        raise failed
    return None


# ---------- tags ----------
def read_tags(path):
    """-> (has_embedded_lyrics, length_seconds|None). Read-only."""
    try:
        import mutagen
    except ImportError:
        return False, None
    try:
        f = mutagen.File(path)
        length = getattr(getattr(f, "info", None), "length", None)
        tags = f.tags if f is not None else None
    except Exception:
        f, length, tags = None, None, None
    if tags is None and path.lower().endswith(".mp3"):
        try:
            from mutagen.id3 import ID3
            tags = ID3(path)
        except Exception:
            tags = None
    if tags is None:
        return False, length
    has = False
    if tags is not None:
        try:
            for k in tags.keys():
                kl = str(k).lower()
                if kl.startswith(("uslt", "sylt")) or kl in ("lyrics", "unsyncedlyrics", "syncedlyrics", "\xa9lyr", "lyrics-eng"):
                    v = tags[k]
                    vals = v if isinstance(v, (list, tuple)) else [v]
                    if any(str(getattr(x, "text", x)).strip() for x in vals):
                        has = True
                        break
        except Exception:
            pass
    return has, length


# ---------- state ----------
class State:
    def __init__(self, path, writable):
        self.writable = writable
        if writable:
            os.makedirs(os.path.dirname(path), exist_ok=True)
            self.con = sqlite3.connect(path, timeout=30)
        else:
            self.con = sqlite3.connect(path, timeout=30) if os.path.exists(path) else sqlite3.connect(":memory:")
        self.con.execute("CREATE TABLE IF NOT EXISTS results (path TEXT PRIMARY KEY, status TEXT NOT NULL,"
                         " retry_after REAL NOT NULL DEFAULT 0, mtime REAL, size INTEGER, updated REAL, detail TEXT)")
        if writable:
            self.con.commit()

    def get(self, path):
        return self.con.execute("SELECT status, retry_after, mtime, size FROM results WHERE path=?", (path,)).fetchone()

    def put(self, path, status, retry_after, st, detail=""):
        if not self.writable:
            return
        self.con.execute("INSERT OR REPLACE INTO results VALUES (?,?,?,?,?,?,?)",
                         (path, status, retry_after, st.st_mtime, st.st_size, time.time(), detail[:200]))
        self.con.commit()


# ---------- writing ----------
def write_atomic(dest, text):
    """Create dest atomically, never overwriting. Returns False if it already exists."""
    d = os.path.dirname(dest)
    dst = os.stat(d)
    tmp = os.path.join(d, f".{os.path.basename(dest)}.tmp{os.getpid()}")
    try:
        with open(tmp, "w", encoding="utf-8", newline="\n") as f:
            f.write(text if text.endswith("\n") else text + "\n")
            f.flush()
            os.fsync(f.fileno())
        os.chmod(tmp, dst.st_mode & 0o666)
        try:
            os.chown(tmp, dst.st_uid, dst.st_gid)
        except OSError:
            pass
        try:
            os.link(tmp, dest)  # fails if dest appeared meanwhile
        except FileExistsError:
            return False
        return True
    finally:
        try:
            os.unlink(tmp)
        except FileNotFoundError:
            pass


def has_lrc(dest):
    base = dest[:-4]
    return os.path.exists(dest) or os.path.exists(base + ".LRC")


def plain_as_lrc(text):
    # Navidrome parses an .lrc with no timestamps as unsynced lyrics.
    return text


# ---------- main ----------
def run(args, out=print):
    now = time.time()
    uri = "file:" + urllib.parse.quote(args.db) + "?mode=ro"
    con = sqlite3.connect(uri, uri=True, timeout=30)
    rows = con.execute(QUERY).fetchall()
    con.close()
    state = State(os.path.join(args.state_dir, "state.db"), writable=args.apply)
    budget = Budget(args.max_requests, args.delay)
    c = dict(tracks=0, written=0, would_write=0, instrumental=0, embedded=0, has_lrc=0, cached=0,
             notfound=0, plain_only=0, errors=0, missing=0, lookups=0)
    examples = []
    for tf_id, p, title, artist, album, dur_ms in rows:
        path = hostpath(p, args.lidarr_prefix, args.music_root)
        if os.path.splitext(path)[1].lower() not in AUDIO_EXT:
            continue
        c["tracks"] += 1
        try:
            st = os.stat(path)
        except OSError:
            c["missing"] += 1
            continue
        dest = os.path.splitext(path)[0] + ".lrc"
        if has_lrc(dest):
            c["has_lrc"] += 1
            continue
        row = state.get(path)
        if row:
            status, retry, mt, sz = row
            same = mt == st.st_mtime and sz == st.st_size
            if status in ("written", "instrumental", "embedded") and same:
                c["cached"] += 1
                continue
            if status in ("notfound", "plain_only") and retry > now:
                c["cached"] += 1
                continue
        if args.limit is not None and c["lookups"] >= args.limit:
            break
        if budget.left <= 0:
            break
        has_emb, length = read_tags(path)
        if has_emb:
            c["embedded"] += 1
            state.put(path, "embedded", 0, st)
            continue
        c["lookups"] += 1
        duration = length or (dur_ms / 1000.0 if dur_ms else None)
        try:
            res = lookup(args.lrclib, budget, title, artist, album, duration)
        except OutOfBudget:
            c["lookups"] -= 1
            break
        except Failed as e:
            c["errors"] += 1
            state.put(path, "error", 0, st, str(e))
            continue
        if res is None:
            c["notfound"] += 1
            state.put(path, "notfound", now + NOTFOUND_RETRY, st)
            continue
        kind, text = res
        if kind == "instrumental":
            c["instrumental"] += 1
            state.put(path, "instrumental", 0, st)
            continue
        if kind == "plain" and not args.include_plain:
            c["plain_only"] += 1
            state.put(path, "plain_only", now + NOTFOUND_RETRY, st)
            continue
        if not args.apply:
            c["would_write"] += 1
            if len(examples) < 5:
                examples.append(dest)
            out(f"WOULD WRITE ({kind}) {dest}")
            continue
        try:
            if write_atomic(dest, plain_as_lrc(text) if kind == "plain" else text):
                c["written"] += 1
                state.put(path, "written", 0, st, kind)
                out(f"WROTE ({kind}) {dest}")
            else:
                c["has_lrc"] += 1
        except OSError as e:
            c["errors"] += 1
            state.put(path, "error", 0, st, f"write: {e}")
    mode = "apply" if args.apply else "dry-run"
    out(f"SUMMARY mode={mode} " + " ".join(f"{k}={v}" for k, v in c.items())
        + f" requests_left={budget.left}")
    return c, examples


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    g = ap.add_mutually_exclusive_group()
    g.add_argument("--dry-run", action="store_true", help="print what would be written (default)")
    g.add_argument("--apply", action="store_true", help="write .lrc files and record state")
    ap.add_argument("--limit", type=int, help="max tracks to look up this run")
    ap.add_argument("--max-requests", type=int, default=400, help="max LRCLIB requests per run (default 400)")
    ap.add_argument("--delay", type=float, default=1.0, help="seconds between requests (default 1.0)")
    ap.add_argument("--include-plain", action="store_true",
                    help="also write unsynced lyrics as timestamp-free .lrc (default: skip them)")
    ap.add_argument("--db", default=LIDARR_DB)
    ap.add_argument("--state-dir", default=STATE_DIR)
    ap.add_argument("--lrclib", default=os.environ.get("LRCLIB_URL", LRCLIB))
    ap.add_argument("--music-root", default=MUSIC_ROOT)
    ap.add_argument("--lidarr-prefix", default=LIDARR_PREFIX)
    args = ap.parse_args(argv)
    try:
        import mutagen  # noqa: F401
    except ImportError:
        sys.exit("mutagen is required (embedded-lyrics check); refusing to run without it")
    lock_dir = args.state_dir if args.apply else "/tmp"
    os.makedirs(lock_dir, exist_ok=True)
    lock = open(os.path.join(lock_dir, "lrc-sidecar.lock"), "w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        print("another run holds the lock; exiting")
        return 0
    run(args)
    return 0


if __name__ == "__main__":
    sys.exit(main())
