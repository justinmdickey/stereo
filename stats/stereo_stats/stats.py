"""Every stat is a direct query over `play` (design 2.5, section 3). All rows and queries are scoped to one user."""

from __future__ import annotations

import calendar
import json
import sqlite3
from collections import defaultdict
from datetime import date, datetime, timedelta, timezone
from typing import Any

# ---------- ranges ----------


class BadRange(ValueError):
    pass


def _d(s: str) -> date:
    try:
        return date.fromisoformat(s)
    except ValueError as e:
        raise BadRange(f"bad date {s!r}") from e


def _months_back(d: date, n: int) -> date:
    y, m = divmod(d.year * 12 + d.month - 1 - n, 12)
    m += 1
    return date(y, m, min(d.day, calendar.monthrange(y, m)[1]))


def resolve_range(rng: str, today: date, first_day: date | None, frm: str | None = None, to: str | None = None) -> tuple[date, date, str]:
    """(first local day, last local day, label), inclusive."""
    if rng == "7d":
        return today - timedelta(days=6), today, "7d"
    if rng == "30d":
        return today - timedelta(days=29), today, "30d"
    if rng == "6m":
        return _months_back(today, 6) + timedelta(days=1), today, "6m"
    if rng == "ytd":
        return date(today.year, 1, 1), today, "ytd"
    if rng == "all":
        return first_day or today, today, "all"
    if rng == "custom":
        if not frm or not to:
            raise BadRange("custom needs from and to")
        a, b = _d(frm), _d(to)
        if b < a:
            raise BadRange("to is before from")
        return a, b, f"{a}..{b}"
    if len(rng) == 4 and rng.isdigit():
        y = int(rng)
        return date(y, 1, 1), date(y, 12, 31), rng
    if len(rng) == 7 and rng[4] == "-" and rng[5:].isdigit():
        y, m = int(rng[:4]), int(rng[5:])
        if not 1 <= m <= 12:
            raise BadRange("bad month")
        return date(y, m, 1), date(y, m, calendar.monthrange(y, m)[1]), rng
    if len(rng) == 8 and rng[4:6] == "-W" and rng[6:].isdigit():
        try:
            a = date.fromisocalendar(int(rng[:4]), int(rng[6:]), 1)
        except ValueError as e:
            raise BadRange("bad week") from e
        return a, a + timedelta(days=6), rng
    raise BadRange(f"unknown range {rng!r}")


def previous_range(a: date, b: date) -> tuple[date, date]:
    n = (b - a).days + 1
    return a - timedelta(days=n), a - timedelta(days=1)


# ---------- context ----------


class Ctx:
    def __init__(self, c: sqlite3.Connection, user: str, today: date) -> None:
        self.c, self.user, self.today = c, user, today
        r = c.execute("SELECT MIN(local_day) a, MAX(local_day) b FROM play WHERE user=?", (user,)).fetchone()
        self.first_day = date.fromisoformat(r["a"]) if r["a"] else None
        self.last_day = date.fromisoformat(r["b"]) if r["b"] else None

    def q(self, sql: str, *args: Any) -> list[sqlite3.Row]:
        return self.c.execute(sql, args).fetchall()


def fingerprint(c: sqlite3.Connection, user: str) -> str:
    r = c.execute("SELECT COUNT(*), COALESCE(MAX(id),0), TOTAL(ms_played), TOTAL(track_id) FROM play WHERE user=?", (user,)).fetchone()
    lib = c.execute("SELECT value FROM meta WHERE key='library_synced_at'").fetchone()
    return f"{r[0]}-{r[1]}-{int(r[2])}-{int(r[3])}-{lib[0] if lib else 0}"


_W = "p.user=? AND p.local_day BETWEEN ? AND ?"


def _span(a: date, b: date) -> tuple[str, str]:
    return a.isoformat(), b.isoformat()


# ---------- pieces ----------


def totals(x: Ctx, a: date, b: date) -> dict[str, int]:
    r = x.q(
        "SELECT TOTAL(p.ms_played) ms, TOTAL(p.counted) plays,"
        " COUNT(DISTINCT CASE WHEN p.counted THEN p.track_id END) songs,"
        " COUNT(DISTINCT CASE WHEN p.counted THEN t.artist_id END) artists,"
        " COUNT(DISTINCT CASE WHEN p.counted THEN t.album_id END) albums,"
        " COUNT(DISTINCT CASE WHEN p.counted THEN p.local_day END) active_days"
        f" FROM play p JOIN track t ON t.id=p.track_id WHERE {_W}", x.user, *_span(a, b),
    )[0]
    return {"ms": int(r["ms"]), "plays": int(r["plays"]), "songs": r["songs"], "artists": r["artists"], "albums": r["albums"], "active_days": r["active_days"]}


def activity(x: Ctx, a: date, b: date) -> dict[str, Any]:
    days = (b - a).days + 1
    gran = "day" if days <= 31 else ("week" if days <= 370 else "month")
    rows = x.q(f"SELECT p.local_day d, TOTAL(p.ms_played) ms, TOTAL(p.counted) plays FROM play p WHERE {_W} GROUP BY p.local_day", x.user, *_span(a, b))
    per_day = {r["d"]: (r["ms"], r["plays"]) for r in rows}

    def key(d: date) -> str:
        if gran == "day":
            return d.isoformat()
        if gran == "week":
            return (d - timedelta(days=d.weekday())).isoformat()
        return d.strftime("%Y-%m")

    buckets: dict[str, list[float]] = {}
    d = a
    while d <= b:
        buckets.setdefault(key(d), [0, 0])
        d += timedelta(days=1)
    for ds, (ms, pl) in per_day.items():
        k = key(date.fromisoformat(ds))
        buckets[k][0] += ms
        buckets[k][1] += pl
    return {"granularity": gran, "series": [{"key": k, "minutes": round(v[0] / 60000), "plays": int(v[1])} for k, v in sorted(buckets.items())]}


def _item(kind: str, r: sqlite3.Row) -> dict[str, Any]:
    base = {"plays": int(r["plays"]), "ms": int(r["ms"])}
    if kind == "songs":
        return {"id": r["tid"], "title": r["title"], "artist": r["artist"], "album": r["album"], "variant": r["variant"], **base,
                "nd_song_id": r["nd_id"], "nd_album_id": r["album_nd"], "nd_artist_id": r["artist_nd"], "in_library": r["nd_id"] is not None}
    if kind == "albums":
        return {"id": r["aid"], "name": r["name"], "artist": r["artist"], **base, "nd_album_id": r["nd_id"], "nd_artist_id": r["artist_nd"], "in_library": r["nd_id"] is not None}
    return {"id": r["rid"], "name": r["name"], **base, "nd_artist_id": r["nd_id"], "in_library": r["nd_id"] is not None}


def _rank_all(x: Ctx, kind: str, a: date, b: date, sort: str) -> list[dict[str, Any]]:
    order = "plays DESC, ms DESC" if sort == "plays" else "ms DESC, plays DESC"
    if kind == "songs":
        sql = ("SELECT t.id tid, t.title, t.variant, ar.name artist, al.name album, t.nd_id, al.nd_id album_nd, ar.nd_id artist_nd,"
               " TOTAL(p.counted) plays, TOTAL(p.ms_played) ms FROM play p JOIN track t ON t.id=p.track_id JOIN artist ar ON ar.id=t.artist_id"
               f" LEFT JOIN album al ON al.id=t.album_id WHERE {_W} GROUP BY t.id")
    elif kind == "albums":
        sql = ("SELECT al.id aid, al.name, ar.name artist, al.nd_id, ar.nd_id artist_nd, TOTAL(p.counted) plays, TOTAL(p.ms_played) ms"
               f" FROM play p JOIN track t ON t.id=p.track_id JOIN album al ON al.id=t.album_id JOIN artist ar ON ar.id=al.artist_id WHERE {_W} GROUP BY al.id")
    elif kind == "artists":
        sql = ("SELECT ar.id rid, ar.name, ar.nd_id, TOTAL(p.counted) plays, TOTAL(p.ms_played) ms"
               f" FROM play p JOIN track t ON t.id=p.track_id JOIN artist ar ON ar.id=t.artist_id WHERE {_W} GROUP BY ar.id")
    else:
        raise BadRange(f"unknown kind {kind!r}")
    sql += f" HAVING {'plays' if sort == 'plays' else 'ms'}>0 ORDER BY {order}, 1"
    return [_item(kind, r) for r in x.q(sql, x.user, *_span(a, b))]


def genres_list(x: Ctx, a: date, b: date) -> list[dict[str, Any]]:
    """Share of counted plays per genre; several genres on a song split its play evenly. Library songs only."""
    tot: dict[str, float] = defaultdict(float)
    ms: dict[str, float] = defaultdict(float)
    for r in x.q(f"SELECT t.genres g, TOTAL(p.counted) plays, TOTAL(p.ms_played) ms FROM play p JOIN track t ON t.id=p.track_id WHERE {_W} AND t.nd_id IS NOT NULL GROUP BY t.id", x.user, *_span(a, b)):
        gs = json.loads(r["g"] or "[]")
        for g in gs:
            tot[g] += r["plays"] / len(gs)
            ms[g] += r["ms"] / len(gs)
    allp = sum(tot.values()) or 1
    out = [{"name": g, "plays": round(v, 2), "ms": int(ms[g]), "share": round(v / allp, 4)} for g, v in tot.items() if v > 0]
    out.sort(key=lambda i: (-i["plays"], i["name"]))
    return out


def decades(x: Ctx, a: date, b: date) -> dict[str, Any]:
    by_year: dict[int, int] = defaultdict(int)
    for r in x.q(f"SELECT t.year y, TOTAL(p.counted) plays FROM play p JOIN track t ON t.id=p.track_id WHERE {_W} AND t.year IS NOT NULL AND t.year>0 GROUP BY t.year", x.user, *_span(a, b)):
        by_year[r["y"]] += int(r["plays"])
    dec: dict[int, int] = defaultdict(int)
    for y, n in by_year.items():
        dec[y // 10 * 10] += n
    allp = sum(dec.values()) or 1
    top_year = max(by_year.items(), key=lambda kv: (kv[1], -kv[0]))[0] if by_year else None
    return {"decades": [{"decade": d, "plays": n, "share": round(n / allp, 4)} for d, n in sorted(dec.items())], "top_year": top_year}


def clock(x: Ctx, a: date, b: date) -> dict[str, Any]:
    grid = [[0] * 24 for _ in range(7)]
    for r in x.q(f"SELECT p.local_dow d, p.local_hour h, TOTAL(p.ms_played) ms FROM play p WHERE {_W} GROUP BY 1,2", x.user, *_span(a, b)):
        grid[r["d"]][r["h"]] = round(r["ms"] / 60000)
    hours = [sum(grid[d][h] for d in range(7)) for h in range(24)]
    days = [sum(row) for row in grid]
    if not any(hours):
        return {"grid": grid, "busiest_hour": None, "busiest_weekday": None}
    return {"grid": grid, "busiest_hour": hours.index(max(hours)), "busiest_weekday": days.index(max(days))}


def streaks(days: list[str], today: date) -> dict[str, Any]:
    """Runs of consecutive local days with a counted play. `days` sorted unique ISO dates."""
    ds = [date.fromisoformat(d) for d in days]
    best = (0, None, None)
    run = 0
    start = None
    prev = None
    for d in ds:
        if prev is not None and (d - prev).days == 1:
            run += 1
        else:
            run, start = 1, d
        if run > best[0]:
            best = (run, start, d)
        prev = d
    current = 0
    if ds and (today - ds[-1]).days <= 1:
        current = run
    return {"current": current, "longest": best[0], "longest_from": best[1].isoformat() if best[1] else None, "longest_to": best[2].isoformat() if best[2] else None}


def all_days(x: Ctx) -> list[str]:
    return [r["d"] for r in x.q("SELECT DISTINCT local_day d FROM play WHERE user=? AND counted=1 ORDER BY 1", x.user)]


def records(x: Ctx, a: date, b: date) -> dict[str, Any]:
    out: dict[str, Any] = {"biggest_day": None, "most_plays_day": None, "latest_night": None, "most_replayed": None}
    r = x.q(f"SELECT p.local_day d, TOTAL(p.ms_played) ms FROM play p WHERE {_W} GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT 1", x.user, *_span(a, b))
    if r:
        out["biggest_day"] = {"day": r[0]["d"], "minutes": round(r[0]["ms"] / 60000)}
    r = x.q(f"SELECT p.local_day d, TOTAL(p.counted) n FROM play p WHERE {_W} GROUP BY 1 HAVING n>0 ORDER BY 2 DESC, 1 LIMIT 1", x.user, *_span(a, b))
    if r:
        out["most_plays_day"] = {"day": r[0]["d"], "plays": int(r[0]["n"])}
    best = None
    for p in x.q(f"SELECT p.started_at s, p.tz_offset_min o, p.local_day d FROM play p WHERE {_W} AND p.local_hour<5", x.user, *_span(a, b)):
        dt = datetime.fromtimestamp(p["s"] + p["o"] * 60, tz=timezone.utc)
        mins = dt.hour * 60 + dt.minute
        if best is None or mins > best[0]:
            best = (mins, p["d"], dt.strftime("%H:%M"))
    if best:
        out["latest_night"] = {"day": best[1], "time": best[2]}
    r = x.q("SELECT p.local_day d, t.id tid, t.title, ar.name artist, COUNT(*) n FROM play p JOIN track t ON t.id=p.track_id JOIN artist ar ON ar.id=t.artist_id "
            f"WHERE {_W} AND p.counted=1 GROUP BY p.local_day, t.id ORDER BY n DESC, p.local_day LIMIT 1", x.user, *_span(a, b))
    if r and r[0]["n"] > 1:
        out["most_replayed"] = {"day": r[0]["d"], "track_id": r[0]["tid"], "title": r[0]["title"], "artist": r[0]["artist"], "plays": r[0]["n"]}
    return out


def on_repeat(x: Ctx) -> list[dict[str, Any]]:
    a = x.today - timedelta(days=6)
    rows = x.q("SELECT t.id tid, t.title, ar.name artist, t.nd_id, COUNT(*) n FROM play p JOIN track t ON t.id=p.track_id JOIN artist ar ON ar.id=t.artist_id "
               f"WHERE {_W} AND p.counted=1 GROUP BY t.id HAVING n>=4 ORDER BY n DESC, t.id LIMIT 10", x.user, *_span(a, x.today))
    return [{"id": r["tid"], "title": r["title"], "artist": r["artist"], "plays": r["n"], "nd_song_id": r["nd_id"]} for r in rows]


def new_to_you(x: Ctx, a: date, b: date) -> dict[str, Any] | None:
    """None (hidden) until history exists before the range; otherwise artists whose first counted play is in range."""
    if x.first_day is None or x.first_day >= a:
        return None
    rows = x.q(
        "SELECT ar.id rid, ar.name, ar.nd_id, MIN(p.local_day) first_day, TOTAL(p.counted) plays FROM play p JOIN track t ON t.id=p.track_id "
        "JOIN artist ar ON ar.id=t.artist_id WHERE p.user=? AND p.counted=1 GROUP BY ar.id HAVING first_day BETWEEN ? AND ?",
        x.user, *_span(a, b),
    )
    # plays counted over the whole history of that artist == plays in range (first play is in range)
    rows = sorted(rows, key=lambda r: (-r["plays"], r["name"]))
    return {"count": len(rows), "artists": [{"id": r["rid"], "name": r["name"], "plays": int(r["plays"]), "first_day": r["first_day"], "nd_artist_id": r["nd_id"]} for r in rows[:5]]}


def comeback(x: Ctx, a: date, b: date) -> dict[str, Any] | None:
    cutoff = _months_back(a, 12)
    rows = x.q(
        "SELECT ar.id rid, ar.name, TOTAL(CASE WHEN p.local_day BETWEEN ? AND ? THEN p.counted END) n,"
        " SUM(CASE WHEN p.local_day >= ? AND p.local_day < ? THEN 1 ELSE 0 END) prior FROM play p JOIN track t ON t.id=p.track_id "
        "JOIN artist ar ON ar.id=t.artist_id WHERE p.user=? AND p.counted=1 GROUP BY ar.id HAVING n>=5 AND prior=0 "
        "AND MIN(p.local_day)<? ORDER BY n DESC LIMIT 1",
        *_span(a, b), cutoff.isoformat(), a.isoformat(), x.user, a.isoformat(),
    )
    return {"id": rows[0]["rid"], "name": rows[0]["name"], "plays": int(rows[0]["n"])} if rows else None


def skips(x: Ctx, a: date, b: date) -> dict[str, Any] | None:
    r = x.q(f"SELECT COUNT(*) started, TOTAL(p.counted) finished, TOTAL(p.skipped) skipped FROM play p WHERE {_W} AND p.source<>'navidrome'", x.user, *_span(a, b))[0]
    if not r["started"]:
        return None
    worst = x.q(
        "SELECT t.id tid, t.title, ar.name artist, COUNT(*) started, TOTAL(p.skipped) skipped FROM play p JOIN track t ON t.id=p.track_id JOIN artist ar ON ar.id=t.artist_id "
        f"WHERE {_W} AND p.source<>'navidrome' GROUP BY t.id HAVING skipped>0 ORDER BY skipped DESC, started DESC, t.id LIMIT 5", x.user, *_span(a, b),
    )
    return {"started": r["started"], "finished": int(r["finished"]), "skipped": int(r["skipped"]),
            "finished_share": round(r["finished"] / r["started"], 4),
            "most_skipped": [{"id": w["tid"], "title": w["title"], "artist": w["artist"], "skipped": int(w["skipped"]), "started": w["started"]} for w in worst]}


def how_you_listen(x: Ctx, a: date, b: date) -> dict[str, Any] | None:
    rows = x.q(f"SELECT p.context_type ct, p.client cl, p.shuffle sh, p.offline off FROM play p WHERE {_W} AND p.source='app'", x.user, *_span(a, b))
    if not rows:
        return None
    n = len(rows)

    def share(vals: list[Any]) -> list[dict[str, Any]]:
        cnt: dict[Any, int] = defaultdict(int)
        for v in vals:
            if v:
                cnt[v] += 1
        return [{"name": k, "plays": v, "share": round(v / n, 4)} for k, v in sorted(cnt.items(), key=lambda kv: (-kv[1], str(kv[0])))]

    return {"plays": n, "context": share([r["ct"] for r in rows]), "device": share([r["cl"] for r in rows]),
            "shuffle_share": round(sum(1 for r in rows if r["sh"]) / n, 4), "offline_share": round(sum(1 for r in rows if r["off"]) / n, 4)}


def variety(x: Ctx, a: date, b: date, plays: int) -> dict[str, Any] | None:
    if not plays:
        return None
    top10 = sum(i["plays"] for i in _rank_all(x, "artists", a, b, "plays")[:10])
    distinct = totals(x, a, b)["artists"]
    return {"artists_per_100_plays": round(distinct * 100 / plays, 1), "top10_share": round(top10 / plays, 4)}


# ---------- summary ----------


def _delta(cur: int, prev: int) -> dict[str, Any]:
    return {"previous": prev, "change": cur - prev, "pct": round((cur - prev) * 100 / prev, 1) if prev else None}


def ranked_with_prev(x: Ctx, kind: str, a: date, b: date, sort: str, rng_is_all: bool) -> tuple[list[dict], bool]:
    cur = _rank_all(x, kind, a, b, sort)
    prev_has = False
    prev_rank: dict[Any, int] = {}
    if not rng_is_all:
        pa, pb = previous_range(a, b)
        if x.first_day is not None and x.first_day <= pb:
            prev = _rank_all(x, kind, pa, pb, sort)
            prev_has = bool(prev)
            prev_rank = {i["id"]: n for n, i in enumerate(prev, 1)}
    for n, i in enumerate(cur, 1):
        i["rank"] = n
        i["previous_rank"] = prev_rank.get(i["id"])
    return cur, prev_has


def summary(x: Ctx, rng: str, frm: str | None = None, to: str | None = None) -> dict[str, Any]:
    a, b, label = resolve_range(rng, x.today, x.first_day, frm, to)
    t = totals(x, a, b)
    out: dict[str, Any] = {"range": label, "from": a.isoformat(), "to": b.isoformat(), "generated_at": int(datetime.now(timezone.utc).timestamp())}
    out["totals"] = t
    out["empty"] = t["ms"] == 0
    out["history_starts"] = x.first_day.isoformat() if x.first_day else None
    if rng != "all" and x.first_day is not None:
        pa, pb = previous_range(a, b)
        if x.first_day <= pb:
            pt = totals(x, pa, pb)
            out["deltas"] = {"ms": _delta(t["ms"], pt["ms"]), "plays": _delta(t["plays"], pt["plays"])} if pt["ms"] else None
        else:
            out["deltas"] = None
    else:
        out["deltas"] = None
    out["activity"] = activity(x, a, b)
    for kind in ("artists", "songs", "albums"):
        lst, _ = ranked_with_prev(x, kind, a, b, "plays", rng == "all")
        out[f"top_{kind}"] = lst[:5]
    g = genres_list(x, a, b)
    out["top_genres"] = g[:5]
    out["decades"] = decades(x, a, b)
    days = all_days(x)
    history_days = (x.today - x.first_day).days + 1 if x.first_day else 0
    out["early"] = history_days < 7
    out["clock"] = clock(x, a, b)
    out["streaks"] = streaks(days, x.today)
    out["records"] = records(x, a, b)
    out["on_repeat"] = on_repeat(x)
    out["new_to_you"] = new_to_you(x, a, b)
    out["skips"] = skips(x, a, b)
    out["how_you_listen"] = how_you_listen(x, a, b)
    out["variety"] = variety(x, a, b, t["plays"])
    return out


def top(x: Ctx, kind: str, rng: str, sort: str = "plays", limit: int = 50, offset: int = 0, frm: str | None = None, to: str | None = None) -> dict[str, Any]:
    if sort not in ("plays", "time"):
        raise BadRange("sort must be plays or time")
    a, b, label = resolve_range(rng, x.today, x.first_day, frm, to)
    if kind == "genres":
        lst = genres_list(x, a, b)
        if sort == "time":
            lst.sort(key=lambda i: (-i["ms"], i["name"]))
        for n, i in enumerate(lst, 1):
            i["rank"] = n
        return {"range": label, "from": a.isoformat(), "to": b.isoformat(), "kind": kind, "total": len(lst), "items": lst[offset:offset + limit]}
    lst, prev_has = ranked_with_prev(x, kind, a, b, sort, rng == "all")
    return {"range": label, "from": a.isoformat(), "to": b.isoformat(), "kind": kind, "sort": sort, "has_previous": prev_has, "total": len(lst), "items": lst[offset:offset + limit]}


def item(x: Ctx, kind: str, ident: str, rng: str = "all", frm: str | None = None, to: str | None = None) -> dict[str, Any] | None:
    a, b, label = resolve_range(rng, x.today, x.first_day, frm, to)
    if kind not in ("song", "album", "artist"):
        raise BadRange("kind must be artist, album or song")
    table = {"song": "track", "album": "album", "artist": "artist"}[kind]
    row = x.q(f"SELECT id, {'title' if kind == 'song' else 'name'} name FROM {table} WHERE nd_id=?", ident)
    if not row and ident.isdigit():
        row = x.q(f"SELECT id, {'title' if kind == 'song' else 'name'} name FROM {table} WHERE id=?", int(ident))
    if not row:
        return None
    iid = row[0]["id"]
    pred = {"song": "t.id=?", "album": "t.album_id=?", "artist": "t.artist_id=?"}[kind]
    base = f"FROM play p JOIN track t ON t.id=p.track_id WHERE p.user=? AND {pred}"
    months = x.q(f"SELECT substr(p.local_day,1,7) m, TOTAL(p.counted) plays, TOTAL(p.ms_played) ms {base} AND p.local_day BETWEEN ? AND ? GROUP BY 1 ORDER BY 1", x.user, iid, *_span(a, b))
    fl = x.q(f"SELECT MIN(p.local_day) f, MAX(p.local_day) l, TOTAL(p.counted) plays, TOTAL(p.ms_played) ms {base}", x.user, iid)[0]
    out = {
        "kind": kind, "id": iid, "name": row[0]["name"], "range": label, "from": a.isoformat(), "to": b.isoformat(),
        "first_play": fl["f"], "last_play": fl["l"], "plays_all_time": int(fl["plays"]), "ms_all_time": int(fl["ms"]),
        "by_month": [{"month": m["m"], "plays": int(m["plays"]), "minutes": round(m["ms"] / 60000)} for m in months],
    }
    if kind == "artist":
        songs = x.q("SELECT t.id tid, t.title, t.nd_id, TOTAL(p.counted) plays FROM play p JOIN track t ON t.id=p.track_id "
                    f"WHERE {_W} AND t.artist_id=? GROUP BY t.id HAVING plays>0 ORDER BY plays DESC, t.id LIMIT 10", x.user, *_span(a, b), iid)
        out["top_songs"] = [{"id": s["tid"], "title": s["title"], "plays": int(s["plays"]), "nd_song_id": s["nd_id"]} for s in songs]
    # rank among its kind, per calendar year with plays
    hist = []
    kk = {"song": "songs", "album": "albums", "artist": "artists"}[kind]
    for y in sorted({m["m"][:4] for m in months}):
        lst = _rank_all(x, kk, date(int(y), 1, 1), date(int(y), 12, 31), "plays")
        pos = next((n for n, i in enumerate(lst, 1) if i["id"] == iid), None)
        hist.append({"year": int(y), "rank": pos})
    out["rank_history"] = hist
    return out


def coverage(x: Ctx) -> dict[str, Any]:
    per_source = {r["source"]: r["n"] for r in x.q("SELECT source, COUNT(*) n FROM play WHERE user=? GROUP BY source", x.user)}
    runs = {r["source"]: r for r in x.q("SELECT source, MAX(finished_at) f, COUNT(*) n FROM import_run WHERE user=? GROUP BY source", x.user)}
    sp = runs.get("spotify")
    pending = x.q("SELECT COUNT(DISTINCT a.track_id) n FROM track_alias a JOIN track t ON t.id=a.track_id WHERE a.source='spotify' AND t.nd_id IS NULL AND a.manual<>2")[0]["n"]
    return {
        "first_play_day": x.first_day.isoformat() if x.first_day else None,
        "last_play_day": x.last_day.isoformat() if x.last_day else None,
        "plays_per_source": per_source,
        "spotify": "imported" if sp else "none",
        "spotify_last_run": sp["f"] if sp else None,
        "navidrome_last_run": runs["navidrome"]["f"] if "navidrome" in runs else None,
        "pending_rematch": pending,
    }


# ---------- bundle ----------


def bundle(x: Ctx) -> dict[str, Any]:
    """Offline pack: summary for the standard ranges, every month and every year with data, plus top 50 of each kind."""
    ranges = ["7d", "30d", "6m", "ytd", "all"]
    if x.first_day:
        ranges += [str(y) for y in range(x.first_day.year, x.today.year + 1)]
        y, m = x.first_day.year, x.first_day.month
        while (y, m) <= (x.today.year, x.today.month):
            ranges.append(f"{y}-{m:02d}")
            y, m = (y + 1, 1) if m == 12 else (y, m + 1)
    out: dict[str, Any] = {}
    for r in ranges:
        s = summary(x, r)
        s["top50"] = {k: top(x, k, r, "plays", 50)["items"] for k in ("songs", "artists", "albums", "genres")}
        out[r] = s
    return {"generated_at": int(datetime.now(timezone.utc).timestamp()), "ranges": out}
