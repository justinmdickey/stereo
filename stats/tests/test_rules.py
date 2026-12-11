from datetime import date

import pytest

from stereo_stats import norm, stats, store
from stereo_stats.stats import BadRange, resolve_range

from .conftest import ADMIN, AUTH, add_library, event, song


def test_counted_rule():
    assert store.is_counted(30000, 200000)
    assert not store.is_counted(29999, 200000)
    assert store.is_counted(20000, 21000)  # whole short track
    assert not store.is_counted(10000, 21000)
    assert store.is_skipped(False, "skipped") and store.is_skipped(False, "replaced")
    assert not store.is_skipped(True, "skipped") and not store.is_skipped(False, "finished")


def test_thirty_second_rule_and_short_rows_via_api(client, conn):
    add_library(conn, [song("s1", "Alpha", "Ann", "LP")])
    evs = [event("a", ms=1500), event("b", started="2026-12-07T15:10:00Z", ms=12000, end_reason="skipped"),
           event("c", started="2026-12-07T15:20:00Z", ms=31000)]
    r = client.post("/stereo-stats/v1/plays", params=AUTH, json=evs).json()
    assert r["dropped"] == ["a"] and r["accepted"] == ["b", "c"]
    rows = conn.execute("SELECT ms_played, counted, skipped FROM play ORDER BY started_at").fetchall()
    assert [tuple(x) for x in rows] == [(12000, 0, 1), (31000, 1, 0)]
    s = client.get("/stereo-stats/v1/stats/summary", params={**AUTH, "range": "7d"}).json()
    assert s["totals"]["plays"] == 1  # counted plays only
    assert s["totals"]["ms"] == 43000  # listening time counts every stored row
    assert s["skips"]["skipped"] == 1 and s["skips"]["started"] == 2


def test_idempotent_ingest(client, conn):
    add_library(conn, [song("s1", "Alpha", "Ann", "LP")])
    batch = [event("x1"), event("x2", started="2026-12-07T16:00:00Z")]
    r1 = client.post("/stereo-stats/v1/plays", params=AUTH, json={"plays": batch}).json()
    r2 = client.post("/stereo-stats/v1/plays", params=AUTH, json={"plays": batch}).json()
    assert r1["accepted"] == ["x1", "x2"] and r2["accepted"] == [] and r2["duplicate"] == ["x1", "x2"]
    assert conn.execute("SELECT COUNT(*) FROM play").fetchone()[0] == 2


def test_batch_limits_and_future_and_unknown(client, conn):
    assert client.post("/stereo-stats/v1/plays", params=AUTH, json=[event(str(i)) for i in range(201)]).status_code == 413
    r = client.post("/stereo-stats/v1/plays", params=AUTH, json=[
        event("f", started="2026-12-10T00:00:00Z"), event("u", track_id="nope"), {"id": "bad"}]).json()
    assert [x["id"] for x in r["rejected"]] == ["f", "u", "bad"]


def test_time_zone_placement_uses_device_offset_not_arrival(client, conn):
    add_library(conn, [song("s1", "Alpha", "Ann", "LP"), song("s2", "Beta", "Ann", "LP")])
    # offline play: 2026-12-08 03:30 UTC on a phone at UTC-5 = Monday Dec 7, 22:30 local. Sent later (NOW is Dec 8 00:00 UTC).
    client.post("/stereo-stats/v1/plays", params=AUTH, json=[event("a", started="2026-12-08T03:30:00Z", tz=-300, offline=True)])
    # the same instant on a phone in Tokyo (UTC+9) = Tuesday Dec 8, 12:30
    client.post("/stereo-stats/v1/plays", params=AUTH, json=[event("b", track_id="s2", started="2026-12-08T03:30:00Z", tz=540)])
    rows = conn.execute("SELECT local_day, local_hour, local_dow, offline FROM play ORDER BY id").fetchall()
    assert [tuple(r) for r in rows] == [("2026-12-07", 22, 0, 1), ("2026-12-08", 12, 1, None)]


def test_same_source_replays_are_not_merged(client, conn):
    add_library(conn, [song("s1", "Alpha", "Ann", "LP")])
    r = client.post("/stereo-stats/v1/plays", params=AUTH, json=[event("a", ms=100000), event("b", started="2026-12-07T15:01:50Z", ms=100000)]).json()
    assert r["accepted"] == ["a", "b"]


def test_ranges():
    t = date(2026, 12, 7)
    f = date(2026, 12, 5)
    assert resolve_range("7d", t, f)[:2] == (date(2026, 12, 1), t)
    assert resolve_range("30d", t, f)[:2] == (date(2026, 11, 8), t)
    assert resolve_range("6m", t, f)[:2] == (date(2026, 6, 8), t)
    assert resolve_range("ytd", t, f)[:2] == (date(2026, 1, 1), t)
    assert resolve_range("all", t, f)[:2] == (f, t)
    assert resolve_range("2025", t, f)[:2] == (date(2025, 1, 1), date(2025, 12, 31))
    assert resolve_range("2026-11", t, f)[:2] == (date(2026, 11, 1), date(2026, 11, 30))
    assert resolve_range("2024-02", t, f)[1] == date(2024, 2, 29)
    assert resolve_range("2026-W49", t, f)[:2] == (date(2026, 11, 30), date(2026, 12, 6))
    assert resolve_range("custom", t, f, "2026-11-01", "2026-11-03")[:2] == (date(2026, 11, 1), date(2026, 11, 3))
    for bad in ("nope", "2026-13", "2026-W60"):
        with pytest.raises(BadRange):
            resolve_range(bad, t, f)
    with pytest.raises(BadRange):
        resolve_range("custom", t, f)


def test_range_filtering_via_api(client, conn):
    add_library(conn, [song("s1", "Alpha", "Ann", "LP")])
    evs = [event("a", started="2026-11-10T15:00:00Z"), event("b", started="2026-11-20T15:00:00Z"), event("c", started="2026-12-06T15:00:00Z")]
    client.post("/stereo-stats/v1/plays", params=AUTH, json=evs)
    g = lambda r, **k: client.get("/stereo-stats/v1/stats/summary", params={**AUTH, "range": r, **k}).json()
    assert g("2026-11")["totals"]["plays"] == 2
    assert g("7d")["totals"]["plays"] == 1
    assert g("all")["totals"]["plays"] == 3
    assert g("custom", **{"from": "2026-11-15", "to": "2026-12-01"})["totals"]["plays"] == 1
    assert g("2026-10")["empty"] is True
    assert g("2026-W49")["totals"]["plays"] == 1
    assert client.get("/stereo-stats/v1/stats/summary", params={**AUTH, "range": "zzz"}).status_code == 422
    top = client.get("/stereo-stats/v1/stats/top/songs", params={**AUTH, "range": "all"}).json()
    assert top["items"][0]["plays"] == 3 and top["items"][0]["nd_song_id"] == "s1"


def test_users_are_isolated(client, conn):
    add_library(conn, [song("s1", "Alpha", "Ann", "LP")])
    client.post("/stereo-stats/v1/plays", params=AUTH, json=[event("a")])
    anna = {"u": "anna", "t": "tok", "s": "salt"}
    assert client.get("/stereo-stats/v1/stats/summary", params={**anna, "range": "all"}).json()["totals"]["plays"] == 0


def test_auth(client):
    assert client.get("/stereo-stats/v1/stats/coverage").status_code == 401
    assert client.get("/stereo-stats/v1/stats/coverage", params={"u": "justin", "t": "bad", "s": "x"}).status_code == 401
    assert client.get("/stereo-stats/v1/stats/coverage", params=AUTH).status_code == 200
    assert client.get("/stereo-stats/v1/stats/coverage", headers=ADMIN).status_code == 400  # admin must name the user
    assert client.get("/stereo-stats/v1/stats/coverage", headers=ADMIN, params={"user": "justin"}).status_code == 200
    assert client.get("/stereo-stats/v1/stats/coverage", headers={"Authorization": "Bearer wrong"}, params={"user": "x"}).status_code == 401
    assert client.post("/stereo-stats/v1/import/rematch", params=AUTH).status_code == 401  # app sign-in is not enough
    assert client.get("/stereo-stats/healthz").json() == {"status": "ok"}


def test_featured_artist_credit_goes_to_main_artist_only(client, conn):
    add_library(conn, [
        song("f1", "Duet (feat. Guest Star)", "Main Act feat. Guest Star", "Album One", album_artist="Main Act", artists=["Main Act", "Guest Star"]),
        song("v1", "Comp Song", "Lead Person", "Hits", album_artist="Various Artists", artists=["Lead Person", "Other Person"]),
    ])
    client.post("/stereo-stats/v1/plays", params=AUTH, json=[event("a", "f1"), event("b", "v1", started="2026-12-07T16:00:00Z")])
    top = client.get("/stereo-stats/v1/stats/top/artists", params={**AUTH, "range": "all"}).json()["items"]
    assert sorted(i["name"] for i in top) == ["Lead Person", "Main Act"]
    assert norm.primary_artist("Various Artists", ["X", "Y"]) == "X"
    assert norm.primary_artist("A", ["B", "A"]) == "A"


def test_app_snapshot_makes_unknown_track(client, conn):
    snap = {"title": "Bottom Of Your Boots", "artist": "Ella Langley", "artists": ["Ella Langley", "Cameo"], "album": "Dandelion",
            "album_artist": "Ella Langley", "album_id": "a1", "artist_id": "r1", "year": 2026, "genres": ["Country"]}
    r = client.post("/stereo-stats/v1/plays", params=AUTH, json=[event("a", "zz9", snapshot=snap)]).json()
    assert r["accepted"] == ["a"]
    g = client.get("/stereo-stats/v1/stats/top/genres", params={**AUTH, "range": "all"}).json()
    assert g["items"][0]["name"] == "Country"
