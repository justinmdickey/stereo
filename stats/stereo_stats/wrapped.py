"""Wrapped (design 6): the card deck as data. A card with no data is left out so short years still play."""

from __future__ import annotations

import calendar
from collections import defaultdict
from datetime import date
from typing import Any

from . import stats as S

MIN_YEAR_PLAYS = 500


def listing(x: S.Ctx) -> dict[str, Any]:
    years = []
    for r in x.q("SELECT substr(local_day,1,4) y, TOTAL(counted) plays, TOTAL(ms_played) ms FROM play WHERE user=? GROUP BY 1 ORDER BY 1", x.user):
        y = int(r["y"])
        ready = (x.today.month == 12 and r["plays"] > 0) if y == x.today.year else (y < x.today.year and r["plays"] >= MIN_YEAR_PLAYS)
        years.append({"year": y, "minutes": round(r["ms"] / 60000), "plays": int(r["plays"]), "ready": bool(ready), "current": y == x.today.year})
    months = []
    cur = (x.today.year, x.today.month)
    for r in x.q("SELECT substr(local_day,1,7) m, TOTAL(counted) plays, TOTAL(ms_played) ms FROM play WHERE user=? GROUP BY 1 ORDER BY 1", x.user):
        if (int(r["m"][:4]), int(r["m"][5:])) < cur and r["plays"] > 0:  # finished months only
            months.append({"month": r["m"], "minutes": round(r["ms"] / 60000), "plays": int(r["plays"])})
    return {"years": years, "months": months, "current_year_ready": any(y["current"] and y["ready"] for y in years)}


def _period(period: str, today: date) -> tuple[str, int, int | None]:
    """('year'|'month', year, month) or ValueError."""
    if len(period) == 4 and period.isdigit():
        return "year", int(period), None
    if len(period) == 7 and period[4] == "-" and period[:4].isdigit() and period[5:].isdigit() and 1 <= int(period[5:]) <= 12:
        return "month", int(period[:4]), int(period[5:])
    raise S.BadRange("period must be YYYY or YYYY-MM")


def _months_bars(x: S.Ctx, a: date, b: date) -> list[dict[str, Any]]:
    rows = x.q("SELECT substr(p.local_day,1,7) m, TOTAL(p.ms_played) ms, TOTAL(p.counted) plays FROM play p WHERE p.user=? AND p.local_day BETWEEN ? AND ? GROUP BY 1 ORDER BY 1", x.user, *S._span(a, b))
    return [{"month": r["m"], "minutes": round(r["ms"] / 60000), "plays": int(r["plays"])} for r in rows]


def _number_one_months(x: S.Ctx, a: date, b: date, artist_id: int) -> int:
    n = 0
    best: dict[str, tuple[int, float]] = {}
    for r in x.q("SELECT substr(p.local_day,1,7) m, t.artist_id aid, TOTAL(p.counted) plays FROM play p JOIN track t ON t.id=p.track_id WHERE p.user=? AND p.local_day BETWEEN ? AND ? GROUP BY 1,2", x.user, *S._span(a, b)):
        if r["m"] not in best or (r["plays"], -r["aid"]) > (best[r["m"]][1], -best[r["m"]][0]):
            best[r["m"]] = (r["aid"], r["plays"])
    for aid, _ in best.values():
        if aid == artist_id:
            n += 1
    return n


def _best_month_for_song(x: S.Ctx, a: date, b: date, track_id: int) -> dict[str, Any] | None:
    r = x.q("SELECT substr(p.local_day,1,7) m, TOTAL(p.counted) plays FROM play p WHERE p.user=? AND p.track_id=? AND p.local_day BETWEEN ? AND ? GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT 1", x.user, track_id, *S._span(a, b))
    return {"month": r[0]["m"], "plays": int(r[0]["plays"])} if r and r[0]["plays"] else None


def _clock_read(grid: list[list[int]]) -> str | None:
    parts = {"Mornings are yours": range(5, 12), "Afternoons are yours": range(12, 17), "Evenings are yours": range(17, 22), "Nights are yours": list(range(22, 24)) + list(range(0, 5))}
    sums = {k: sum(grid[d][h] for d in range(7) for h in hs) for k, hs in parts.items()}
    return max(sums, key=sums.get) if any(sums.values()) else None


def deck(x: S.Ctx, period: str) -> dict[str, Any]:
    kind, y, m = _period(period, x.today)
    if kind == "year":
        a, b = date(y, 1, 1), date(y, 12, 31)
        rng = str(y)
    else:
        a, b = date(y, m, 1), date(y, m, calendar.monthrange(y, m)[1])
        rng = f"{y}-{m:02d}"
    t = S.totals(x, a, b)
    base = {"period": period, "kind": kind, "from": a.isoformat(), "to": b.isoformat()}
    if t["plays"] == 0:
        return {**base, "ready": False, "cards": []}
    if kind == "year":
        ready = (b < x.today and t["plays"] >= MIN_YEAR_PLAYS) or (y == x.today.year and x.today.month == 12)
    else:
        ready = b < x.today
    arts, _ = S.ranked_with_prev(x, "artists", a, b, "plays", True)
    songs, _ = S.ranked_with_prev(x, "songs", a, b, "plays", True)
    albums, _ = S.ranked_with_prev(x, "albums", a, b, "plays", True)
    minutes = round(t["ms"] / 60000)
    bars = _months_bars(x, a, b)
    biggest = max(bars, key=lambda r: r["minutes"])["month"] if bars else None
    cards: list[dict[str, Any]] = []

    if kind == "year":
        cards.append({"type": "opening", "year": y})
    cards.append({"type": "minutes", "minutes": minutes, "days": round(minutes / 1440, 1), "hours": round(minutes / 60, 1), "plays": t["plays"],
                  "months": bars if kind == "year" else None, "biggest_month": biggest if kind == "year" else None})
    if arts:
        top_a = arts[0]
        cards.append({"type": "top_artist", "artist": top_a, "hours": round(top_a["ms"] / 3600000, 1),
                      "number_one_months": _number_one_months(x, a, b, top_a["id"]) if kind == "year" else None,
                      "months_in_year": 12 if kind == "year" else None, "next": arts[1:5]})
    if songs:
        top_s = songs[0]
        cards.append({"type": "top_songs", "songs": songs[:5], "number_one_best_month": _best_month_for_song(x, a, b, top_s["id"]) if kind == "year" else None})
    if kind == "month":
        return {**base, "ready": ready, "cards": _monthly(cards, arts, songs, albums, x, a, b, t, minutes)}
    if albums:
        cards.append({"type": "top_albums", "albums": albums[:5]})
    genres = S.genres_list(x, a, b)
    dec = S.decades(x, a, b)
    if genres or dec["top_year"]:
        cards.append({"type": "genres_decades", "genres": genres[:5], "decades": dec["decades"], "top_year": dec["top_year"]})
    ck = S.clock(x, a, b)
    if ck["busiest_hour"] is not None:
        cards.append({"type": "clock", **ck, "read": _clock_read(ck["grid"]), "latest_night": S.records(x, a, b)["latest_night"]})
    rec = S.records(x, a, b)
    in_year_days = [d for d in S.all_days(x) if a.isoformat() <= d <= b.isoformat()]
    st = S.streaks(in_year_days, x.today)
    if st["longest"] > 1 or rec["most_replayed"]:
        cards.append({"type": "streaks_records", "longest_streak": {"days": st["longest"], "from": st["longest_from"], "to": st["longest_to"]},
                      "biggest_day": rec["biggest_day"], "most_plays_day": rec["most_plays_day"], "most_replayed": rec["most_replayed"]})
    nty = S.new_to_you(x, a, b)
    cb = S.comeback(x, a, b)
    if nty and nty["count"]:
        stuck = nty["artists"][0]
        cards.append({"type": "discoveries", "new_artists": nty["count"], "stuck": stuck, "first_play": stuck["first_day"], "comeback": cb})
    elif cb:
        cards.append({"type": "discoveries", "new_artists": None, "stuck": None, "first_play": None, "comeback": cb})
    hl = S.how_you_listen(x, a, b)
    sk = S.skips(x, a, b)
    if hl or sk:
        cards.append({"type": "how_you_listen", "skips": sk, "listen": hl})
    cards.append({"type": "summary", "year": y, "minutes": minutes, "top_album": albums[0] if albums else None, "top_artists": arts[:5], "top_songs": songs[:5],
                  "top_genre": genres[0]["name"] if genres else None})
    return {**base, "ready": ready, "cards": cards}


def _monthly(cards: list[dict], arts: list, songs: list, albums: list, x: S.Ctx, a: date, b: date, t: dict, minutes: int) -> list[dict[str, Any]]:
    """Monthly recap: minutes, top artists, top songs, summary (four cards)."""
    return [
        cards[0],
        {"type": "top_artists", "artists": arts[:5]},
        {"type": "top_songs", "songs": songs[:5]},
        {"type": "summary", "month": a.strftime("%Y-%m"), "minutes": minutes, "top_album": albums[0] if albums else None, "top_artists": arts[:5], "top_songs": songs[:5]},
    ]
