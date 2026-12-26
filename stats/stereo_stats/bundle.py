"""The offline pack: what `stats.summary` and `stats.top` say for the standard ranges, every month and every year.

Asking those two for each of some 180 ranges reads the whole history hundreds of times. Here each range is read once
(`Part`), and what a finished month or year said is kept in a small file beside the database, so a new play only costs the
ranges that are still running. The numbers are the same; `tests/test_bundle.py` compares every range with `stats`.

A kept range carries a digest of what it was made from and is only used while that still matches:
- the plays up to the end of its last month (earlier plays matter to it: the previous period, "was there history before"),
- the songs, artists and albums played in its own months (names, ids, year, genres).
So a late offline play or a hidden or imported batch redoes the ranges from its month on, and a play today none of them.
What later plays can still change (streaks, first-heard artists' play counts, "on repeat") is never kept: see `live`.
"""

from __future__ import annotations

import hashlib
import json
import logging
import os
import sqlite3
import time
import zlib
from bisect import bisect_left, bisect_right
from collections import Counter
from datetime import date, datetime, timedelta, timezone
from typing import Any, Iterable, Iterator

from . import stats as S

log = logging.getLogger("stereo_stats")
VERSION = 1  # raise it whenever a kept range would come out different for the same plays
TOP = 50
KINDS = ("songs", "artists", "albums")
END = "9999-12-31"
HEAD, DIGESTS = "~head", "~digests"  # kept like a range: the Part of everything before this month, and the digests of its months
SUMS = "COUNT(*), SUM(p.id), SUM(p.track_id), SUM(p.id*p.track_id), SUM(p.ms_played), SUM(p.counted)"  # differs when plays do


def ranges_for(first_day: date | None, today: date) -> list[str]:
    out = ["7d", "30d", "6m", "ytd", "all"]
    if first_day:
        out += [str(y) for y in range(first_day.year, today.year + 1)]
        y, m = first_day.year, first_day.month
        while (y, m) <= (today.year, today.month):
            out.append(f"{y}-{m:02d}")
            y, m = (y + 1, 1) if m == 12 else (y, m + 1)
    return out


class Part:
    """Everything the stats need to know about the plays between two days. Parts of separate days can be added up."""

    def __init__(self) -> None:
        # track id -> [counted plays, ms, then without Navidrome's estimates: started, finished, skipped; first counted day]
        self.tracks: dict[int, list] = {}
        self.days: dict[str, list[int]] = {}  # day -> [ms, counted plays]
        self.clock: dict[int, int] = {}  # weekday * 24 + hour -> ms
        self.night: list | None = None  # [minutes after midnight, day, "HH:MM"]
        self.replay: list | None = None  # [plays, day, track id]
        self.app = [0, 0, 0]  # plays by the apps, of which shuffled, offline
        self.context: Counter = Counter()
        self.device: Counter = Counter()

    @classmethod
    def load(cls, c: sqlite3.Connection, user: str, a: str, b: str) -> "Part":
        p = cls()
        tracks, days, clock = p.tracks, p.days, p.clock
        day, today, again = "", [0, 0], {}
        for tid, d, counted, ms, skipped, source, hour, dow, start, tz, ct, cl, sh, off in c.execute(
            "SELECT track_id, local_day, counted, ms_played, skipped, source, local_hour, local_dow, started_at, tz_offset_min,"
            " context_type, client, shuffle, offline FROM play WHERE user=? AND local_day BETWEEN ? AND ? ORDER BY local_day", (user, a, b),
        ):
            if d != day:
                p._replayed(day, again)
                day, again = d, {}
                today = days[d] = [0, 0]
            today[0] += ms
            t = tracks.get(tid)
            if t is None:
                t = tracks[tid] = [0, 0, 0, 0, 0, None]
            t[1] += ms
            if counted:
                today[1] += 1
                t[0] += 1
                if t[5] is None:
                    t[5] = d
                again[tid] = again.get(tid, 0) + 1
            if source != "navidrome":
                t[2] += 1
                t[3] += counted
                t[4] += skipped
            cell = dow * 24 + hour
            clock[cell] = clock.get(cell, 0) + ms
            if hour < 5:
                at = datetime.fromtimestamp(start + tz * 60, tz=timezone.utc)
                mins = at.hour * 60 + at.minute
                if p.night is None or mins > p.night[0]:
                    p.night = [mins, d, at.strftime("%H:%M")]
            if source == "app":
                p.app[0] += 1
                p.app[1] += bool(sh)
                p.app[2] += bool(off)
                p.context[ct] += 1
                p.device[cl] += 1
        p._replayed(day, again)
        return p

    def _replayed(self, day: str, again: dict[int, int]) -> None:
        if again:
            tid, n = min(again.items(), key=lambda kv: (-kv[1], kv[0]))
            if self.replay is None or n > self.replay[0]:
                self.replay = [n, day, tid]

    def plus(self, later: "Part") -> "Part":
        """A new Part; `later` starts after the last day of this one."""
        p = Part()
        p.tracks = dict(self.tracks)
        for tid, t in later.tracks.items():
            o = p.tracks.get(tid)
            p.tracks[tid] = t if o is None else [o[0] + t[0], o[1] + t[1], o[2] + t[2], o[3] + t[3], o[4] + t[4], o[5] or t[5]]
        p.days = {**self.days, **later.days}
        p.clock = dict(Counter(self.clock) + Counter(later.clock))
        p.night = later.night if self.night is None or (later.night and later.night[0] > self.night[0]) else self.night
        p.replay = later.replay if self.replay is None or (later.replay and later.replay[0] > self.replay[0]) else self.replay
        p.app = [x + y for x, y in zip(self.app, later.app)]
        p.context = self.context + later.context
        p.device = self.device + later.device
        return p

    def dump(self) -> str:
        return json.dumps([[[k, *v] for k, v in self.tracks.items()], self.days, list(self.clock.items()), self.night, self.replay, self.app,
                           list(self.context.items()), list(self.device.items())], separators=(",", ":"))

    @classmethod
    def undump(cls, s: str) -> "Part":
        p = cls()
        tracks, p.days, clock, p.night, p.replay, p.app, context, device = json.loads(s)
        p.tracks = {t[0]: t[1:] for t in tracks}
        p.clock, p.context, p.device = dict(clock), Counter(dict(context)), Counter(dict(device))
        return p


class Library:
    """Names and ids for the track ids in a Part, and one number per track that changes when any of them does."""

    def __init__(self, c: sqlite3.Connection) -> None:
        self.artists = {r[0]: (r[1], r[2]) for r in c.execute("SELECT id, name, nd_id FROM artist")}
        self.albums = {r[0]: (r[1], r[2], r[3]) for r in c.execute("SELECT id, name, nd_id, artist_id FROM album")}
        genres: dict[str, list[str]] = {}
        self.tracks: dict[int, tuple] = {}  # id -> (title, variant, year, nd_id, artist_id, album_id, genres)
        for tid, title, variant, year, nd, artist, album, g in c.execute("SELECT id, title, variant, year, nd_id, artist_id, album_id, genres FROM track"):
            if g not in genres:
                genres[g] = json.loads(g or "[]")
            self.tracks[tid] = (title, variant, year, nd, artist, album, genres[g])

    def marks(self, tracks: Iterable[int]) -> Iterator[tuple[int, int]]:
        for tid in tracks:
            t = self.tracks[tid]
            al = self.albums.get(t[5])
            yield tid, zlib.crc32(repr((t, self.artists[t[4]], al, al and self.artists[al[2]])).encode())

    def item(self, kind: str, i: int, plays: int, ms: int) -> dict[str, Any]:
        base = {"plays": plays, "ms": ms}
        if kind == "songs":
            title, variant, _, nd, artist, album, _ = self.tracks[i]
            al = self.albums.get(album, (None, None, None))
            return {"id": i, "title": title, "artist": self.artists[artist][0], "album": al[0], "variant": variant, **base,
                    "nd_song_id": nd, "nd_album_id": al[1], "nd_artist_id": self.artists[artist][1], "in_library": nd is not None}
        if kind == "albums":
            name, nd, artist = self.albums[i]
            return {"id": i, "name": name, "artist": self.artists[artist][0], **base, "nd_album_id": nd, "nd_artist_id": self.artists[artist][1], "in_library": nd is not None}
        name, nd = self.artists[i]
        return {"id": i, "name": name, **base, "nd_artist_id": nd, "in_library": nd is not None}

    def rank(self, played: Iterable[tuple[int, int, int]]) -> dict[str, list[tuple[int, int, int]]]:
        """(track id, plays, ms) -> per kind [(id, plays, ms)], best first, only what has a counted play."""
        songs = []
        artists: dict[int, list[int]] = {}
        albums: dict[int, list[int]] = {}
        for tid, plays, ms in played:
            t = self.tracks[tid]
            if plays:
                songs.append((tid, plays, ms))
            for into, i in ((artists, t[4]), (albums, t[5])):
                if i is not None:
                    s = into.get(i)
                    if s is None:
                        into[i] = [plays, ms]
                    else:
                        s[0] += plays
                        s[1] += ms
        out = {"songs": songs, "artists": [(i, n, ms) for i, (n, ms) in artists.items() if n], "albums": [(i, n, ms) for i, (n, ms) in albums.items() if n]}
        for v in out.values():
            v.sort(key=lambda r: (-r[1], -r[2], r[0]))
        return out


class Kept:
    """The finished ranges on disk. Only a cache: any trouble with the file means computing again, never an error."""

    def __init__(self, path: str, user: str, spotify: bool) -> None:
        self.key = (user, int(spotify))
        self.c: sqlite3.Connection | None = None
        for fresh in (False, True):
            try:
                if fresh:
                    os.remove(path)
                self.c = sqlite3.connect(path, timeout=1, isolation_level=None)
                self.c.execute("PRAGMA synchronous=OFF")
                self.c.execute("CREATE TABLE IF NOT EXISTS kept (user TEXT, spotify INTEGER, range TEXT, digest TEXT, body BLOB, PRIMARY KEY (user, spotify, range)) WITHOUT ROWID")
                self.c.execute("BEGIN IMMEDIATE")
                return
            except sqlite3.OperationalError as e:  # locked, read-only or full: leave the file alone
                return self._off(e)
            except (sqlite3.DatabaseError, OSError) as e:  # damaged: once more with a new file
                self._off(e)

    def _off(self, e: Exception) -> None:
        log.warning("stats bundle cache not usable: %s", e)
        if self.c:
            self.c.close()
        self.c = None

    def get(self, rng: str, digest: str) -> str | None:
        if self.c is None:
            return None
        try:
            r = self.c.execute("SELECT body FROM kept WHERE user=? AND spotify=? AND range=? AND digest=?", (*self.key, rng, digest)).fetchone()
            return zlib.decompress(r[0]).decode() if r else None
        except sqlite3.Error as e:
            self._off(e)
        except zlib.error:
            pass
        return None

    def put(self, rng: str, digest: str, body: str) -> None:
        if self.c is None:
            return
        try:
            self.c.execute("INSERT OR REPLACE INTO kept VALUES (?,?,?,?,?)", (*self.key, rng, digest, zlib.compress(body.encode(), 1)))
        except sqlite3.Error as e:
            self._off(e)

    def close(self, ranges: list[str]) -> None:
        if self.c is None:
            return
        try:
            for (r,) in self.c.execute("SELECT range FROM kept WHERE user=? AND spotify=?", self.key).fetchall():
                if r not in (HEAD, DIGESTS) and r not in ranges:
                    self.c.execute("DELETE FROM kept WHERE user=? AND spotify=? AND range=?", (*self.key, r))
            self.c.execute("COMMIT")
            self.c.close()
        except sqlite3.Error as e:
            self._off(e)


class Digests:
    """What the kept ranges are checked against, for the months before `end`."""

    def __init__(self, months: list[str], upto: list[str], names: list[int]) -> None:
        self.months, self.upto, self.names = months, upto, names  # upto: the plays up to each month's end; names: the marks of its songs

    @classmethod
    def load(cls, c: sqlite3.Connection, user: str, end: str, marks: list[tuple[int, int]]) -> "Digests":
        c.execute("CREATE TEMP TABLE mark (id INTEGER PRIMARY KEY, n INTEGER)")
        c.executemany("INSERT INTO mark VALUES (?,?)", marks)
        h = hashlib.sha1()
        rows = []
        for m, names, *plays in c.execute(
            f"SELECT substr(p.local_day,1,7), SUM(k.n), {SUMS} FROM play p JOIN mark k ON k.id=p.track_id WHERE p.user=? AND p.local_day<? GROUP BY 1 ORDER BY 1", (user, end),
        ):
            h.update(repr((m, plays)).encode())
            rows.append((m, h.hexdigest(), names))
        c.execute("DROP TABLE mark")
        return cls(*map(list, zip(*rows))) if rows else cls([], [], [])

    def of(self, a: date, b: date) -> str:
        n = bisect_right(self.months, b.isoformat()[:7])
        names = self.names[bisect_left(self.months, a.isoformat()[:7]):n]
        return hashlib.sha1(f"{VERSION}|{self.upto[n - 1] if n else ''}|{names}".encode()).hexdigest()


def finished_part(x: S.Ctx, lib: Library, rng: str, a: date, b: date, p: Part) -> dict[str, Any]:
    """The part of a range's answer that only depends on the plays up to its end."""
    ranked = lib.rank((tid, t[0], t[1]) for tid, t in p.tracks.items())
    prev_rank: dict[str, dict[int, int]] = {k: {} for k in KINDS}
    deltas = None
    ms, plays = sum(d[0] for d in p.days.values()), sum(d[1] for d in p.days.values())
    if rng != "all" and x.first_day is not None:
        pa, pb = S.previous_range(a, b)
        if x.first_day <= pb:
            before = [tuple(r) for r in x.q("SELECT track_id, SUM(counted), SUM(ms_played) FROM play WHERE user=? AND local_day BETWEEN ? AND ? GROUP BY track_id", x.user, *S._span(pa, pb))]
            prev_rank = {k: {r[0]: n for n, r in enumerate(v, 1)} for k, v in lib.rank(before).items()}
            pms = sum(r[2] for r in before)
            if pms:
                deltas = {"ms": S._delta(ms, pms), "plays": S._delta(plays, sum(r[1] for r in before))}
    top: dict[str, list[dict[str, Any]]] = {
        k: [{**lib.item(k, i, n, t), "rank": at, "previous_rank": prev_rank[k].get(i)} for at, (i, n, t) in enumerate(ranked[k][:TOP], 1)] for k in KINDS
    }
    genres = S.genres_of((lib.tracks[tid][6], p.tracks[tid][0], p.tracks[tid][1]) for tid in sorted(p.tracks) if lib.tracks[tid][3] is not None)
    by_year: Counter = Counter()
    for tid, t in p.tracks.items():
        year = lib.tracks[tid][2]
        if year and year > 0:
            by_year[year] += t[0]
    out: dict[str, Any] = {
        "range": rng, "from": a.isoformat(), "to": b.isoformat(), "empty": ms == 0, "deltas": deltas,
        "totals": {"ms": ms, "plays": plays, "songs": len(ranked["songs"]), "artists": len(ranked["artists"]), "albums": len(ranked["albums"]),
                   "active_days": sum(1 for d in p.days.values() if d[1])},
        "activity": S.activity_of(p.days, a, b),
        **{f"top_{k}": top[k][:5] for k in KINDS}, "top_genres": genres[:5],
        "decades": S.decades_of(by_year), "clock": S.clock_of((*divmod(cell, 24), t) for cell, t in p.clock.items()),
        "skips": None, "how_you_listen": None, "variety": None,
    }
    rec: dict[str, Any] = {"biggest_day": None, "most_plays_day": None, "latest_night": None, "most_replayed": None}
    if p.days:
        day, d = min(p.days.items(), key=lambda kv: (-kv[1][0], kv[0]))
        rec["biggest_day"] = {"day": day, "minutes": round(d[0] / 60000)}
        day, d = min(p.days.items(), key=lambda kv: (-kv[1][1], kv[0]))
        rec["most_plays_day"] = {"day": day, "plays": d[1]} if d[1] else None
    if p.night:
        rec["latest_night"] = {"day": p.night[1], "time": p.night[2]}
    if p.replay and p.replay[0] > 1:
        n, day, tid = p.replay
        rec["most_replayed"] = {"day": day, "track_id": tid, "title": lib.tracks[tid][0], "artist": lib.artists[lib.tracks[tid][4]][0], "plays": n}
    out["records"] = rec
    started = sum(t[2] for t in p.tracks.values())
    if started:
        done = sum(t[3] for t in p.tracks.values())
        worst = sorted(((tid, t) for tid, t in p.tracks.items() if t[4]), key=lambda r: (-r[1][4], -r[1][2], r[0]))[:5]
        out["skips"] = {"started": started, "finished": done, "skipped": sum(t[4] for t in p.tracks.values()), "finished_share": round(done / started, 4),
                        "most_skipped": [{"id": tid, "title": lib.tracks[tid][0], "artist": lib.artists[lib.tracks[tid][4]][0], "skipped": t[4], "started": t[2]} for tid, t in worst]}
    if p.app[0]:
        out["how_you_listen"] = S.listening_of(p.app[0], p.context, p.device, p.app[1], p.app[2])
    if plays:
        out["variety"] = {"artists_per_100_plays": round(len(ranked["artists"]) * 100 / plays, 1), "top10_share": round(sum(r[1] for r in ranked["artists"][:10]) / plays, 4)}
    out["top50"] = {**top, "genres": [{**g, "rank": n} for n, g in enumerate(genres[:TOP], 1)]}
    return out


class Discoveries:
    """`stats.new_to_you` for any range. An artist's play count covers the whole history, so this is never kept."""

    def __init__(self, lib: Library, history: Part) -> None:
        first: dict[int, list] = {}
        for tid, t in history.tracks.items():
            if t[0]:
                a = first.setdefault(lib.tracks[tid][4], [t[5], 0])
                a[0] = min(a[0], t[5])
                a[1] += t[0]
        self.lib = lib
        self.rows = sorted((day, -plays, lib.artists[i][0], i) for i, (day, plays) in first.items())
        self.days = [r[0] for r in self.rows]

    def of(self, first_day: date | None, a: date, b: date) -> dict[str, Any] | None:
        if first_day is None or first_day >= a:
            return None
        new = self.rows[bisect_left(self.days, a.isoformat()):bisect_right(self.days, b.isoformat())]
        return {"count": len(new), "artists": [{"id": i, "name": name, "plays": -plays, "first_day": day, "nd_artist_id": self.lib.artists[i][1]}
                                               for day, plays, name, i in sorted(new, key=lambda r: r[1:])[:5]]}


def etag_of(c: sqlite3.Connection, user: str, today: date, spotify: bool) -> str:
    return hashlib.sha1(f"{S.fingerprint(c, user)}|{today}{'' if spotify else '|own'}".encode()).hexdigest()[:16]


def _json(d: Any) -> str:
    return json.dumps(d, ensure_ascii=False, separators=(",", ":"))


def build(c: sqlite3.Connection, user: str, today: date, spotify: bool, cache_path: str) -> tuple[str, bytes]:
    """(etag, the whole answer as gzipped JSON). `c` comes from `db.reader(..., spotify)`. The answer is several MB of
    text, so it goes through the compressor range by range and never exists in one piece."""
    t0 = time.monotonic()
    c.execute("BEGIN")  # one state of the database for the digests, the numbers and the etag
    try:
        etag = etag_of(c, user, today, spotify)
        x = S.Ctx(c, user, today)
        lib = Library(c)
        ranges = ranges_for(x.first_day, today)
        kept = Kept(cache_path, user, spotify)
        month = today.replace(day=1).isoformat()
        before = (today.replace(day=1) - timedelta(days=1)).isoformat()

        # everything before this month: usually as it was last time, which one pass over the plays can tell
        old = f"{VERSION}|{month}|{tuple(x.q(f'SELECT {SUMS} FROM play p WHERE p.user=? AND p.local_day<?', user, month)[0])}"
        saved = kept.get(HEAD, old)
        if saved:
            head = Part.undump(saved)
        else:
            head = Part.load(c, user, "", before)
            kept.put(HEAD, old, head.dump())
        marks = list(lib.marks(sorted(head.tracks)))
        old += hashlib.sha1(repr(marks).encode()).hexdigest()
        saved = kept.get(DIGESTS, old)
        if saved:
            digests = Digests(*json.loads(saved))
        else:
            digests = Digests.load(c, user, month, marks)
            kept.put(DIGESTS, old, json.dumps([digests.months, digests.upto, digests.names]))
        del saved, marks
        history = head.plus(Part.load(c, user, month, END))
        now = int(datetime.now(timezone.utc).timestamp())
        live = {
            "generated_at": now, "history_starts": x.first_day.isoformat() if x.first_day else None,
            "early": ((today - x.first_day).days + 1 if x.first_day else 0) < 7,
            "streaks": S.streaks(sorted(d for d, v in history.days.items() if v[1]), today), "on_repeat": S.on_repeat(x),
        }
        new = Discoveries(lib, history)
        last = min(x.last_day or today, today).isoformat()
        whole = history if max(history.days, default="") <= last else head.plus(Part.load(c, user, month, last))
        del history, head
        running: dict[tuple[str, str], Part] = {}  # "year to date" and this year are usually the same plays

        gz = zlib.compressobj(4, zlib.DEFLATED, 31)
        out = [gz.compress(f'{{"etag":"{etag}","generated_at":{now},"ranges":{{'.encode())]
        made = 0
        for n, rng in enumerate(ranges):
            a, b, _ = S.resolve_range(rng, today, x.first_day)
            digest = digests.of(a, b) if b < today else None
            body = kept.get(rng, digest) if digest else None
            if body is None:
                span = (a.isoformat(), min(b, x.last_day or b).isoformat())
                part = whole if rng == "all" else running.get(span) or Part.load(c, user, *span)
                if b >= today:
                    running[span] = part
                body = _json(finished_part(x, lib, rng, a, b, part))
                made += 1
                if digest:
                    kept.put(rng, digest, body)
            rest = _json({**live, "new_to_you": new.of(x.first_day, a, b)})
            out.append(gz.compress(f'{"," if n else ""}"{rng}":{body[:-1]},{rest[1:]}'.encode()))
        out += [gz.compress(b"}}"), gz.flush()]
        kept.close(ranges)
    finally:
        c.execute("ROLLBACK")  # nothing was written
    log.info("stats bundle: %d of %d ranges computed, %.1f s", made, len(ranges), time.monotonic() - t0)
    return etag, b"".join(out)
