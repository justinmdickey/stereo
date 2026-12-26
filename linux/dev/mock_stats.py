"""Mock of the stereo-stats service (`<server>/stereo-stats/v1/...`) for headless UI work. Fake data only, no real
server. The variant comes from MOCK_STATS (default `big`) and can be switched while running with
GET /stereo-stats/_variant/<name>:

  big    a long history (first play 2022-03-01): every range has data, comparisons, Wrapped for 2026 (ready) and 2025
  early  the real shape of the first days (first play 2026-12-04, 80 plays, 19 artists): `early: true`, no comparison;
         a range before the history (2026-11) answers `empty: true`
  none   no plays at all (coverage.first_play_day = null)

`spotify=0` ("Include Spotify history" off) answers `big` with the numbers of `early`. MOCK_STATS_OLD=1 is a service from
before that setting: it ignores the parameter and does not offer it. MOCK_STATS_FAIL=2 answers the first two bundle requests
with 503, to see the "offline" mark and the next tries.

MOCK_TODAY (default 2026-12-07) is "today" for the service; run the app with STEREO_TODAY set to the same day.
"""
import datetime as dt
import hashlib
import json
import os
import random
import threading

TODAY = dt.date.fromisoformat(os.environ.get("MOCK_TODAY", "2026-12-07"))
STATE = {"variant": os.environ.get("MOCK_STATS", "big")}
PLAYS_POSTED = []
FAIL = [None] * int(os.environ.get("MOCK_STATS_FAIL", "0"))
OLD = os.environ.get("MOCK_STATS_OLD") == "1"
LOCK = threading.Lock()

LIB = {"artists": {}, "albums": []}  # set by mock_subsonic: the fake library the stats talk about
EXTRA_ARTISTS = ["Ella Langley", "Zach Top", "MJ Lenderman", "Wednesday", "Waxahatchee", "Japanese Breakfast", "Big Thief", "Jason Isbell", "Sturgill Simpson",
                 "Tyler Childers", "Margo Price", "Hurray for the Riff Raff", "Adrianne Lenker", "Courtney Barnett", "Alvvays", "Cursive", "Bright Eyes", "Wilco",
                 "The National", "Sleater-Kinney", "Soccer Mommy", "Snail Mail", "Mitski", "Angel Olsen", "Tomberlin", "Caamp", "Noah Kahan", "Lord Huron",
                 "The Head and the Heart", "Fleet Foxes", "Bon Iver", "Iron and Wine", "Sufjan Stevens", "Hozier", "Gregory Alan Isakov", "Brandi Carlile",
                 "Kacey Musgraves", "Orville Peck", "Charley Crockett", "Colter Wall", "Bonny Light Horseman", "Slaughter Beach, Dog", "Hop Along", "Gouge Away",
                 "Origami Angel", "Remo Drive", "Tigers Jaw", "Joyce Manor", "Modern Baseball", "Prince Daddy", "Sorority Noise", "Basement", "Title Fight", "Turnover", "Hot Mulligan"]
GENRES = ["Indie rock", "Country", "Folk", "Pop punk", "Emo", "Rock", "Indie folk", "Prog rock", "Americana", "Alt country", "Singer-songwriter", "Post-hardcore"]


def first_day():
    v = STATE["variant"]
    return None if v == "none" else (dt.date(2022, 3, 1) if v == "big" else dt.date(2026, 12, 4))


def iso(d):
    return d.isoformat()


def rnd(*key):
    return random.Random(int(hashlib.sha1("|".join(map(str, key)).encode()).hexdigest()[:12], 16))


def resolve(rng, frm=None, to=None):
    f = first_day() or TODAY
    if rng == "7d":
        return TODAY - dt.timedelta(days=6), TODAY, "7d"
    if rng == "30d":
        return TODAY - dt.timedelta(days=29), TODAY, "30d"
    if rng == "6m":
        return TODAY - dt.timedelta(days=182), TODAY, "6m"
    if rng == "ytd":
        return dt.date(TODAY.year, 1, 1), TODAY, "ytd"
    if rng == "all":
        return f, TODAY, "all"
    if rng == "custom" and frm and to:
        return dt.date.fromisoformat(frm), dt.date.fromisoformat(to), "custom"
    if len(rng) == 4 and rng.isdigit():
        y = int(rng)
        return dt.date(y, 1, 1), min(dt.date(y, 12, 31), TODAY), rng
    y, m = int(rng[:4]), int(rng[5:7])
    nxt = dt.date(y + (m == 12), m % 12 + 1, 1)
    return dt.date(y, m, 1), min(nxt - dt.timedelta(days=1), TODAY), rng


# ---------------------------------------------------------------- the library the mock stats talk about

def artists_list():
    out = [{"name": n, "nd": nd} for n, nd in LIB["artists"].items()] + [{"name": n, "nd": None} for n in EXTRA_ARTISTS]
    if STATE["variant"] == "early":
        out = out[:19]
    return out


def songs_list(lib):
    out = []
    for a in lib["albums"]:
        for s in a["song"]:
            out.append({"title": s["title"], "artist": a["artist"], "album": a["name"], "nd_song": s["id"], "nd_album": a["id"], "nd_artist": a["artistId"]})
    for i in range(40):
        out.append({"title": "Spotify-only song %d" % (i + 1), "artist": EXTRA_ARTISTS[i % 8], "album": "Elsewhere %d" % (i % 5), "nd_song": None, "nd_album": None, "nd_artist": None})
    return out


def items(kind, lib, r, total):
    """Ranked items of a kind for this range key; their plays add up to about `total` plays."""
    rr = rnd("items", kind, r)
    if kind == "artists":
        base = [(a["name"], {"nd_artist_id": a["nd"], "in_library": a["nd"] is not None}) for a in artists_list()]
    elif kind == "songs":
        base = [(s["title"], {"artist": s["artist"], "album": s["album"], "nd_song_id": s["nd_song"], "nd_album_id": s["nd_album"], "nd_artist_id": s["nd_artist"], "in_library": s["nd_song"] is not None}) for s in songs_list(lib)]
        rr.shuffle(base)
    elif kind == "albums":
        base = [(a["name"], {"artist": a["artist"], "nd_album_id": a["id"], "nd_artist_id": a["artistId"], "in_library": True}) for a in lib["albums"]]
        base += [("Elsewhere %d" % i, {"artist": EXTRA_ARTISTS[i], "nd_album_id": None, "in_library": False}) for i in range(20)]
        rr.shuffle(base)
    else:
        base = [(g, {"in_library": True}) for g in GENRES]
    if STATE["variant"] == "early":
        base = base[:19]
    n = len(base)
    ws = [(n - i) ** (2.6 if kind != "songs" else 2.2) * (0.7 + rr.random() * 0.6) for i in range(n)]
    sw = sum(ws)
    rows = []
    for i, (name, extra) in enumerate(base):
        plays = max(1, round(total * ws[i] / sw * (0.5 if kind == "songs" else 1.0)))
        row = {"id": i + 1, "name": name, "plays": plays, "ms": plays * (210_000 if kind == "songs" else 220_000) + rr.randint(0, 90_000)}
        if kind == "songs":
            row["title"] = name
        row.update(extra)
        rows.append(row)
    rows.sort(key=lambda x: -x["plays"])
    total = sum(x["plays"] for x in rows) or 1
    for i, x in enumerate(rows):
        x["rank"] = i + 1
        x["previous_rank"] = None if rr.random() < 0.12 else max(1, i + 1 + rr.randint(-3, 3))
        if kind == "genres":
            x["plays"] = float(x["plays"])
            x["share"] = round(x["plays"] / total, 4)
    return rows


# ---------------------------------------------------------------- summaries

def activity(a, b, r, per_day):
    rr = rnd("act", r)
    days = (b - a).days + 1
    if r in ("7d", "30d") or days <= 62:
        gran, keys = "day", [iso(a + dt.timedelta(days=i)) for i in range(days)]
    elif days <= 200:
        gran, keys = "week", [iso(a - dt.timedelta(days=a.weekday()) + dt.timedelta(weeks=i)) for i in range(days // 7 + 1)]
    else:
        gran, keys, d = "month", [], dt.date(a.year, a.month, 1)
        while d <= b:
            keys.append(d.strftime("%Y-%m"))
            d = dt.date(d.year + (d.month == 12), d.month % 12 + 1, 1)
    f = first_day()
    series = []
    for k in keys:
        kd = dt.date.fromisoformat(k if len(k) == 10 else k + "-01")
        step = {"day": 1, "week": 7, "month": 30}[gran]
        live = f is not None and kd + dt.timedelta(days=step - 1) >= f and kd <= b
        mins = round(per_day * step * (0.3 + rr.random() * 1.4)) if live else 0
        series.append({"key": k, "minutes": mins, "plays": round(mins / 3.6)})
    return {"granularity": gran, "series": series}


def summary(rng, frm=None, to=None, lib=None, full=True):
    a, b, label = resolve(rng, frm, to)
    f = first_day()
    out = {"range": label, "from": iso(a), "to": iso(b), "generated_at": int(dt.datetime.now(dt.timezone.utc).timestamp())}
    if f is None or b < f:
        out.update(totals={"ms": 0, "plays": 0, "songs": 0, "artists": 0, "albums": 0, "active_days": 0}, empty=True, history_starts=iso(f) if f else None, deltas=None,
                   activity=activity(a, b, label, 0), top_artists=[], top_songs=[], top_albums=[], top_genres=[], decades={"decades": [], "top_year": None}, early=False)
        return out
    early = STATE["variant"] == "early"
    days = (b - max(a, f)).days + 1
    if early:
        plays, per_day = 80, 80 * 3.4 / 4
        n_art = 19
    else:
        per_day = 86 if label != "all" else 74
        plays = round(per_day * days / 3.6)
        n_art = min(60, 9 + days // 3)
    scale = plays
    ms = plays * 205_000
    out["totals"] = {"ms": ms, "plays": plays, "songs": round(plays * 0.62), "artists": n_art, "albums": round(n_art * 1.4), "active_days": min(days, round(days * 0.8))}
    out["empty"] = False
    out["history_starts"] = iso(f)
    prev_end = a - dt.timedelta(days=1)
    has_prev = (not early) and label != "all" and f <= prev_end
    if has_prev:
        pr = rnd("prev", label)
        prev_ms = round(ms * (0.7 + pr.random() * 0.6))
        out["deltas"] = {"ms": {"previous": prev_ms, "change": ms - prev_ms, "pct": round((ms - prev_ms) / prev_ms * 100, 1)},
                         "plays": {"previous": round(plays * 0.9), "change": plays - round(plays * 0.9), "pct": 11.1}}
    else:
        out["deltas"] = None
    out["activity"] = activity(a, b, label, per_day)
    lib = lib or {"albums": []}
    out["top_artists"] = items("artists", lib, label, scale)[:5]
    out["top_songs"] = items("songs", lib, label, scale)[:5]
    out["top_albums"] = items("albums", lib, label, scale)[:5]
    out["top_genres"] = items("genres", lib, label, scale)[:5]
    out["decades"] = {"decades": [{"decade": d, "plays": 10 * (i + 2), "share": s} for i, (d, s) in enumerate([(1970, 0.08), (2000, 0.27), (2010, 0.5), (2020, 0.15)])], "top_year": 2014}
    out["early"] = early
    rr = rnd("clock", label)
    grid = [[(rr.randint(0, 3) if h < 7 else rr.randint(0, 12)) * (2 if 18 <= h <= 22 else 1) for h in range(24)] for _ in range(7)]
    out["clock"] = {"grid": grid, "busiest_hour": 21, "busiest_weekday": 4}
    out["streaks"] = {"current": 2 if early else 9, "longest": 4 if early else 31, "longest_from": "2026-10-03", "longest_to": "2026-11-02"}
    out["records"] = {"biggest_day": {"day": "2026-11-08", "minutes": 410}, "most_plays_day": {"day": "2026-11-08", "plays": 118}, "latest_night": {"day": "2026-11-03", "time": "2:14 AM"},
                      "most_replayed": {"day": "2026-11-21", "title": "Mr. Brightside", "artist": "The Killers", "plays": 9}}
    out["on_repeat"] = [{"id": i + 1, "title": t, "artist": ar, "plays": 12 - i * 2, "nd_song_id": None} for i, (t, ar) in enumerate([("Mr. Brightside", "The Killers"), ("Smile Like You Mean It", "The Killers"), ("Somebody Told Me", "The Killers")])]
    out["new_to_you"] = {"count": 3 if early else 14, "artists": [dict(x, first_day="2026-11-%02d" % (3 + i * 4)) for i, x in enumerate(items("artists", lib, "new", 30)[:5])]}
    out["skips"] = {"started": plays, "finished": round(plays * 0.8), "skipped": round(plays * 0.2), "finished_share": 0.8, "most_skipped": [{"title": "Midnight Show", "artist": "The Killers", "skipped": 6, "started": 9}]}
    out["how_you_listen"] = {"plays": plays, "context": [{"name": "album", "plays": 60, "share": 0.6}, {"name": "radio", "plays": 10, "share": 0.1}], "device": [{"name": "Stereo Desktop", "plays": 70, "share": 0.7}, {"name": "Stereo Android", "plays": 30, "share": 0.3}],
                             "shuffle_share": 0.31, "offline_share": 0.04}
    if full:
        out["top50"] = {k: items(k, lib, label, scale)[:50] for k in ("songs", "artists", "albums", "genres")}
    return out


def months_between(f, t):
    y, m = f.year, f.month
    while (y, m) <= (t.year, t.month):
        yield "%d-%02d" % (y, m)
        y, m = (y + 1, 1) if m == 12 else (y, m + 1)


def bundle(lib):
    f = first_day()
    ranges = ["7d", "30d", "6m", "ytd", "all"]
    if f:
        ranges += [str(y) for y in range(f.year, TODAY.year + 1)] + list(months_between(f, TODAY))
    body = {"generated_at": int(dt.datetime.now(dt.timezone.utc).timestamp()), "ranges": {r: summary(r, lib=lib) for r in ranges}}
    etag = hashlib.sha1(("%s|%s" % (STATE["variant"], TODAY)).encode()).hexdigest()[:16]
    return dict(etag=etag, **body)


def coverage():
    f = first_day()
    return {"first_play_day": iso(f) if f else None, "last_play_day": iso(TODAY) if f else None,
            "spotify": "imported" if STATE["variant"] == "big" else "pending", "spotify_last_run": 1796400000 if STATE["variant"] == "big" else None, "pending_rematch": 0}


# ---------------------------------------------------------------- Wrapped

def wrapped_list():
    if STATE["variant"] != "big":
        return {"years": [], "months": [], "current_year_ready": False}
    return {"years": [{"year": 2026, "minutes": 18420, "plays": 4120, "ready": True, "current": True}, {"year": 2025, "minutes": 15200, "plays": 3500, "ready": True, "current": False},
                      {"year": 2024, "minutes": 9100, "plays": 2100, "ready": True, "current": False}],
            "months": [{"month": "2026-11", "minutes": 1720, "plays": 398}, {"month": "2026-10", "minutes": 1400, "plays": 330}], "current_year_ready": True}


def deck(period, lib):
    if STATE["variant"] != "big":
        return {"period": period, "kind": "year", "from": period + "-01-01", "to": period + "-12-31", "ready": False, "cards": []}
    arts = items("artists", lib, period, 4120)[:5]
    songs = items("songs", lib, period, 4120)[:5]
    albums = items("albums", lib, period, 4120)[:5]
    genres = items("genres", lib, period, 4120)[:5]
    summ = summary("2026", lib=lib, full=False)
    if len(period) == 7:
        return {"period": period, "kind": "month", "from": period + "-01", "to": period + "-30", "ready": True, "cards": [
            {"type": "minutes", "minutes": 1720, "days": 1.2, "hours": 28.7, "plays": 398, "months": None, "biggest_month": None},
            {"type": "top_artists", "artists": arts}, {"type": "top_songs", "songs": songs},
            {"type": "summary", "month": period, "minutes": 1720, "top_album": albums[0], "top_artists": arts, "top_songs": songs}]}
    months = [{"month": "2026-%02d" % m, "minutes": 600 + (m * 173) % 1400, "plays": 150 + m * 11} for m in range(1, 13)]
    return {"period": period, "kind": "year", "from": period + "-01-01", "to": period + "-12-31", "ready": True, "cards": [
        {"type": "opening", "year": int(period)},
        {"type": "minutes", "minutes": 18420, "days": 12.8, "hours": 307.0, "plays": 4120, "months": months, "biggest_month": "2026-11"},
        {"type": "top_artist", "artist": arts[0], "hours": 38.2, "number_one_months": 3, "months_in_year": 12, "next": arts[1:5]},
        {"type": "top_songs", "songs": songs, "number_one_best_month": {"month": "2026-11", "plays": 20}},
        {"type": "top_albums", "albums": albums},
        {"type": "genres_decades", "genres": genres, "decades": summ["decades"]["decades"], "top_year": 2014},
        {"type": "clock", "grid": summ["clock"]["grid"], "busiest_hour": 21, "busiest_weekday": 4, "read": "Evenings are yours", "latest_night": summ["records"]["latest_night"]},
        {"type": "streaks_records", "longest_streak": {"days": 31, "from": "2026-10-03", "to": "2026-11-02"}, "biggest_day": summ["records"]["biggest_day"], "most_plays_day": summ["records"]["most_plays_day"], "most_replayed": summ["records"]["most_replayed"]},
        {"type": "discoveries", "new_artists": 42, "stuck": {"name": "Zach Top", "plays": 88, "first_day": "2026-03-02"}, "first_play": "2026-03-02", "comeback": {"id": 5, "name": "Free Throw", "plays": 31}},
        {"type": "how_you_listen", "skips": summ["skips"], "listen": summ["how_you_listen"]},
        {"type": "summary", "year": int(period), "minutes": 18420, "top_album": albums[0], "top_artists": arts, "top_songs": songs, "top_genre": genres[0]["name"]}]}


def item(kind, ident, lib):
    return {"kind": kind, "id": int(ident) if ident.isdigit() else 1, "name": "Mr. Brightside" if kind == "song" else "The Killers", "range": "all", "first_play": "2022-04-02", "last_play": "2026-12-06",
            "plays_all_time": 412, "ms_all_time": 412 * 222_000,
            "by_month": [{"month": m, "plays": 10 + (i * 7) % 30, "minutes": 40 + (i * 37) % 150} for i, m in enumerate(months_between(dt.date(2026, 1, 1), TODAY))],
            "top_songs": [{"id": i + 1, "title": t, "plays": 60 - i * 8, "nd_song_id": None} for i, t in enumerate(["Mr. Brightside", "Somebody Told Me", "Smile Like You Mean It"])] if kind == "artist" else [],
            "rank_history": [{"year": 2023, "rank": 7}, {"year": 2024, "rank": 3}, {"year": 2025, "rank": 2}, {"year": 2026, "rank": 1}]}


# ---------------------------------------------------------------- routing

def handle(path, query, method, body, lib):
    """Returns (status, json-able or None, extra headers) for a /stereo-stats/ request."""
    if FAIL and path.endswith("/v1/stats/bundle"):
        FAIL.pop()
        return 503, {"detail": "busy"}, {}
    if OLD or query.get("spotify") != ["0"]:
        code, data, headers = answer(path, query, method, body, lib)
        if path.endswith("/v1/stats/coverage") and not OLD:
            data["spotify_switch"] = True
        return code, data, headers
    with LOCK:
        real = STATE["variant"]
        STATE["variant"] = "early" if real == "big" else real
        try:
            code, data, headers = answer(path, query, method, body, lib)
        finally:
            STATE["variant"] = real
    if path.endswith("/v1/stats/coverage"):
        data.update({k: v for k, v in coverage().items() if k.startswith("spotify")}, spotify_switch=True)
    return code, data, {**headers, "X-Stereo-Spotify": "off"}


def answer(path, query, method, body, lib):
    p = path.split("/stereo-stats", 1)[1]
    q = {k: v[0] for k, v in query.items()}
    if p.startswith("/_variant/"):
        STATE["variant"] = p.rsplit("/", 1)[1]
        return 200, {"variant": STATE["variant"]}, {}
    if p == "/_plays":
        return 200, PLAYS_POSTED, {}
    if p == "/v1/plays" and method == "POST":
        evs = (json.loads(body or b"{}") or {}).get("plays", [])
        PLAYS_POSTED.extend(evs)
        return 200, {"accepted": [e["id"] for e in evs], "duplicate": [], "dropped": [], "rejected": []}, {}
    if p == "/v1/stats/bundle":
        b = bundle(lib)
        if q.get("have", "").strip('"') == b["etag"]:
            return 304, None, {"ETag": '"%s"' % b["etag"]}
        return 200, b, {"ETag": '"%s"' % b["etag"]}
    if p == "/v1/stats/summary":
        return 200, summary(q.get("range", "30d"), q.get("from"), q.get("to"), lib=lib, full=False), {}
    if p.startswith("/v1/stats/top/"):
        kind = p.rsplit("/", 1)[1]
        a, b, label = resolve(q.get("range", "30d"), q.get("from"), q.get("to"))
        days = (b - max(a, first_day() or a)).days + 1
        rows = items(kind, lib, label, 80 if STATE["variant"] == "early" else round(86 * days / 3.6))
        if q.get("sort") == "time":
            rows.sort(key=lambda x: -x["ms"])
            for i, x in enumerate(rows):
                x["rank"] = i + 1
        off, lim = int(q.get("offset", 0)), int(q.get("limit", 50))
        return 200, {"range": label, "from": iso(a), "to": iso(b), "kind": kind, "sort": q.get("sort", "plays"), "has_previous": label != "all", "total": len(rows), "items": rows[off:off + lim]}, {}
    if p == "/v1/stats/coverage":
        return 200, coverage(), {}
    if p.startswith("/v1/stats/item/"):
        _, _, _, _, kind, ident = p.split("/")
        return 200, item(kind, ident, lib), {}
    if p == "/v1/wrapped":
        return 200, wrapped_list(), {}
    if p.startswith("/v1/wrapped/"):
        return 200, deck(p.rsplit("/", 1)[1], lib), {}
    return 404, {"detail": "not found"}, {}
