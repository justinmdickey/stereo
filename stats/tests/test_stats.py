from datetime import date

from stereo_stats import spotify, stats

from .conftest import AUTH, NOW, add_library, event, song
from .test_import import fixture_rows, make_zip

P = "/stereo-stats/v1"


def seed(client, conn):
    add_library(conn, [song("s1", "Alpha", "Ann", "LP", year=1999, genres=("Rock", "Pop")), song("s2", "Beta", "Bob", "EP", year=2005)])
    evs, n = [], 0
    for day in (1, 2, 3, 5, 6, 7):  # a 3-day run, a gap, a 3-day run (current: ends today Dec 7)
        for k in range(5 if day == 6 else 1):
            n += 1
            evs.append(event(f"e{n}", "s1", f"2026-12-{day:02d}T{12 + k}:30:00Z", tz=-300))
    n += 1
    evs.append(event(f"e{n}", "s2", "2026-12-04T07:30:00Z", tz=-300, ms=20000, end_reason="skipped"))
    assert not client.post(f"{P}/plays", params=AUTH, json=evs).json()["rejected"]


def test_summary_pieces(client, conn):
    seed(client, conn)
    s = client.get(f"{P}/stats/summary", params={**AUTH, "range": "all"}).json()
    assert s["totals"]["plays"] == 10 and s["totals"]["artists"] == 1 and s["totals"]["active_days"] == 6
    assert s["streaks"]["longest"] == 3 and s["streaks"]["current"] == 3 and s["streaks"]["longest_from"] == "2026-12-01"
    assert s["records"]["most_plays_day"] == {"day": "2026-12-06", "plays": 5}
    assert s["records"]["latest_night"] == {"day": "2026-12-04", "time": "02:30"}  # 07:30Z at UTC-5
    assert s["skips"]["skipped"] == 1
    assert [g["name"] for g in s["top_genres"]] == ["Pop", "Rock"] or [g["name"] for g in s["top_genres"]] == ["Rock", "Pop"]
    assert s["decades"]["top_year"] == 1999
    assert s["early"] is False and s["new_to_you"] is None  # exactly 7 days of history; nothing before the range
    assert len(s["clock"]["grid"]) == 7 and s["clock"]["busiest_hour"] is not None
    assert s["activity"]["granularity"] == "day"
    assert s["on_repeat"][0]["plays"] == 10
    assert s["deltas"] is None


def test_on_repeat_and_item(client, conn):
    seed(client, conn)
    s = client.get(f"{P}/stats/summary", params={**AUTH, "range": "7d"}).json()
    assert s["on_repeat"][0]["plays"] == 10
    it = client.get(f"{P}/stats/item/artist/ar-Ann", params=AUTH).json()
    assert it["plays_all_time"] == 10 and it["first_play"] == "2026-12-01" and it["top_songs"][0]["plays"] == 10
    assert client.get(f"{P}/stats/item/song/nope", params=AUTH).status_code == 404


def test_bundle_etag(client, conn):
    seed(client, conn)
    r = client.get(f"{P}/stats/bundle", params=AUTH)
    b = r.json()
    assert {"7d", "30d", "6m", "ytd", "all", "2026", "2026-12"} <= set(b["ranges"])
    assert b["ranges"]["all"]["top50"]["songs"][0]["plays"] == 10
    assert client.get(f"{P}/stats/bundle", params={**AUTH, "have": b["etag"]}).status_code == 304
    client.post(f"{P}/plays", params=AUTH, json=[event("zz", "s2", "2026-12-07T20:00:00Z")])
    assert client.get(f"{P}/stats/bundle", params={**AUTH, "have": b["etag"]}).status_code == 200


def test_rank_change_and_new_to_you(client, conn):
    add_library(conn, [song("s1", "Alpha", "Ann", "LP"), song("s2", "Beta", "Bob", "EP")])
    evs = [event("a1", "s1", "2026-11-05T15:00:00Z"), event("a2", "s1", "2026-11-06T15:00:00Z"), event("b1", "s2", "2026-11-07T15:00:00Z"),
           event("b2", "s2", "2026-12-02T15:00:00Z"), event("b3", "s2", "2026-12-03T15:00:00Z"), event("a3", "s1", "2026-12-04T15:00:00Z")]
    client.post(f"{P}/plays", params=AUTH, json=evs)
    top = client.get(f"{P}/stats/top/artists", params={**AUTH, "range": "2026-12"}).json()
    assert [(i["name"], i["rank"], i["previous_rank"]) for i in top["items"]] == [("Bob", 1, 2), ("Ann", 2, 1)]
    # artists first heard in the range: none (both heard in November); in November itself: history starts there -> hidden
    s = client.get(f"{P}/stats/summary", params={**AUTH, "range": "2026-12"}).json()
    assert s["new_to_you"]["count"] == 0 and s["deltas"]["plays"]["previous"] == 3
    assert client.get(f"{P}/stats/summary", params={**AUTH, "range": "2026-11"}).json()["new_to_you"] is None


def test_wrapped_and_monthly(client, conn, tmp_path):
    add_library(conn, [song("L1", "Alpha", "Ann", "LP", genres=("Rock",)), song("L2", "Beta", "Bob", "EP")])
    evs = [event(f"n{i}", "L1" if i % 3 else "L2", f"2026-{1 + i % 12:02d}-{1 + i % 27:02d}T{i % 10 + 10:02d}:00:00Z", tz=-300) for i in range(60)]
    client.post(f"{P}/plays", params=AUTH, json=evs)
    ls = client.get(f"{P}/wrapped", params=AUTH).json()
    assert ls["years"][0]["year"] == 2026 and ls["current_year_ready"] is True
    assert any(m["month"] == "2026-11" for m in ls["months"]) and all(m["month"] != "2026-12" for m in ls["months"])
    d = client.get(f"{P}/wrapped/2026", params=AUTH).json()
    types = [c["type"] for c in d["cards"]]
    assert types[0] == "opening" and types[-1] == "summary" and "top_artist" in types and "clock" in types
    assert "how_you_listen" in types  # app events exist
    assert d["ready"] is True  # December, current year
    m = client.get(f"{P}/wrapped/2026-11", params=AUTH).json()
    assert [c["type"] for c in m["cards"]] == ["minutes", "top_artists", "top_songs", "summary"]
    assert client.get(f"{P}/wrapped/2019", params=AUTH).json()["cards"] == []  # empty year: no deck
    assert client.get(f"{P}/wrapped/abc", params=AUTH).status_code == 422


def test_spotify_vs_app_overlap_via_import(client, conn, tmp_path):
    """The switch-over day: the same listen in the Spotify export and as an app event is one play, app wins."""
    add_library(conn, [song("L1", "Bottom Of Your Boots", "Ella Langley", "Dandelion")])
    rows = fixture_rows()[:1]  # ends 2026-11-02T12:03:20Z, 199 s -> starts 12:00:01
    client.post(f"{P}/plays", params=AUTH, json=[event("app1", "L1", "2026-11-02T12:00:05Z", ms=195000)])
    spotify.import_spotify(conn, make_zip(tmp_path / "z.zip", rows, split=False), "justin", "America/New_York")
    assert [r["source"] for r in conn.execute("SELECT source FROM play")] == ["app"]


def test_library_refresh_kicked_by_authenticated_call(client, services, conn):
    import time
    services.pages = [[{"id": "x1", "title": "Via Search", "artist": "Zed", "artists": [{"name": "Zed"}], "album": "Z", "albumId": "za",
                        "artistId": "zr", "duration": 120, "year": 2001, "genres": [{"name": "Jazz"}], "albumArtists": [{"id": "zr", "name": "Zed"}]}]]
    client.get(f"{P}/stats/coverage", params=AUTH)
    for _ in range(50):
        if conn.execute("SELECT COUNT(*) FROM library_song").fetchone()[0]:
            break
        time.sleep(0.05)
    row = conn.execute("SELECT title, album_artist_id, duration_ms FROM library_song").fetchone()
    assert tuple(row) == ("Via Search", "zr", 120000)
