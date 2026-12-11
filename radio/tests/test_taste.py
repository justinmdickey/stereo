"""Taste prior: his plays and skips steer free-form stations, and the service works without the stats service."""

from __future__ import annotations

import asyncio
import collections

import httpx
import pytest
import respx

from stereo_radio.clients.stats import StatsClient
from stereo_radio.selection import Candidate, SelectionState, SongInfo, select_tracks
from stereo_radio.taste import ArtistFeedback, Taste
from tests.conftest import AUTH

SUB = {"u": "user", "t": "tok", "s": "sig"}


def test_plays_boost_unknown_discounted_only_with_history():
    taste = Taste(plays={"artist one": 20, "artist two": 2})
    assert taste.bias("artist one") > taste.bias("artist two") > 1.0
    assert taste.bias("artist three") < 1.0  # never played, a play history exists: filler
    assert Taste().bias("artist three") == 1.0  # no history at all: neutral


def test_skips_halve_and_repeated_skips_block():
    one = Taste(feedback={"a": ArtistFeedback(picks=3, skips=1)})
    three = Taste(feedback={"a": ArtistFeedback(picks=5, skips=3)})
    often_picked = Taste(feedback={"a": ArtistFeedback(picks=30, skips=3)})
    assert one.bias("a") == pytest.approx(0.5)
    assert three.bias("a") < one.bias("a") and three.blocked("a")
    assert not one.blocked("a") and not often_picked.blocked("a")  # 3 skips in 30 picks is not a rule


def test_plays_and_likes_protect_against_skips():
    played = Taste(plays={"a": 30}, feedback={"a": ArtistFeedback(picks=6, skips=3)})
    assert not played.blocked("a") and played.bias("a") > 1.0 * 0.5
    liked = Taste(feedback={"a": ArtistFeedback(picks=6, skips=3, likes=2)})
    assert not liked.blocked("a")


def _meta(table):
    return lambda sid: table.get(sid)


def test_selection_prefers_played_artists_and_drops_blocked():
    table, cands = {}, []
    for i in range(40):  # strangers
        table[f"x{i}"] = SongInfo(f"x{i}", "t", f"Stranger {i}", genre="Rock")
        cands.append(Candidate(f"x{i}", "similar", "r"))
    for i in range(10):
        table[f"p{i}"] = SongInfo(f"p{i}", "t", f"Played {i % 5}", genre="Rock")
        cands.append(Candidate(f"p{i}", "similar", "r"))
    table["b0"] = SongInfo("b0", "t", "Blocked", genre="Rock")
    cands.append(Candidate("b0", "similar", "r"))
    taste = Taste(plays={f"played {i}": 15 for i in range(5)}, feedback={"blocked": ArtistFeedback(picks=4, skips=4)})
    hits = collections.Counter()
    for seed in range(30):
        picked = select_tracks(cands, _meta(table), SelectionState(taste=taste, artist_gap=1), 10, seed)
        hits["played"] += sum(p.info.artist.startswith("Played") for p in picked)
        hits["blocked"] += sum(p.info.artist == "Blocked" for p in picked)
    base = sum(sum(p.info.artist.startswith("Played") for p in select_tracks(cands, _meta(table), SelectionState(artist_gap=1), 10, s))
               for s in range(30))
    assert hits["blocked"] == 0
    assert hits["played"] > 2 * base  # 5 of 51 candidate artists, picked far more often than by chance


def test_blocked_artist_still_plays_when_asked_for_by_name():
    table = {"b0": SongInfo("b0", "t", "Blocked")}
    taste = Taste(feedback={"blocked": ArtistFeedback(picks=4, skips=4)})
    picked = select_tracks([Candidate("b0", "artist", "you asked")], _meta(table), SelectionState(taste=taste), 1, 1)
    assert [p.song_id for p in picked] == ["b0"]


def test_without_taste_selection_is_unchanged():
    table = {f"s{i}": SongInfo(f"s{i}", "t", f"A{i}") for i in range(6)}
    cands = [Candidate(f"s{i}", "similar", "r") for i in range(6)]
    a = select_tracks(cands, _meta(table), SelectionState(), 4, 7)
    b = select_tracks(cands, _meta(table), SelectionState(taste=None), 4, 7)
    assert [p.song_id for p in a] == [p.song_id for p in b]


@respx.mock
def test_stats_client_reads_top_lists_and_degrades():
    asyncio.run(_stats_client_case())


async def _stats_client_case():
    seen = []

    def top_artists(request):
        seen.append(dict(request.url.params) | {"auth": request.headers.get("authorization")})
        return httpx.Response(200, json={"items": [
            {"name": "Artist One", "plays": 24}, {"name": "Artist Two, Someone", "plays": 10}, {"name": "Zero", "plays": 0}]})

    respx.get("http://stats.test/v1/stats/top/artists").mock(side_effect=top_artists)
    respx.get("http://stats.test/v1/stats/top/songs").mock(return_value=httpx.Response(200, json={"items": [
        {"nd_song_id": "n1"}, {"nd_song_id": None}]}))
    sub = {"u": "me", "t": "tok", "s": "salt"}
    client = StatsClient("http://stats.test")  # no token configured: the caller's Subsonic auth is used
    plays, top = await client.profile(sub)
    assert plays == {"artist one": 24, "artist two": 10} and top == ("n1",)
    assert seen[0]["u"] == "me" and seen[0]["t"] == "tok" and seen[0]["auth"] is None
    # No credentials and no token: nothing to ask with.
    assert await client.profile(None) == ({}, ())
    # A later outage serves the cached profile for that user; a user never seen gets nothing.
    respx.get("http://stats.test/v1/stats/top/artists").mock(return_value=httpx.Response(500))
    client._cache["me"] = (0.0, plays, top)  # expire the cache
    assert await client.profile(sub) == (plays, top)
    assert await client.profile({"u": "other", "t": "x", "s": "y"}) == ({}, ())
    # Optional admin-token fallback when a request carries no credentials.
    respx.get("http://stats.test/v1/stats/top/artists").mock(side_effect=top_artists)
    tokened = StatsClient("http://stats.test", "secret", "me")
    assert (await tokened.profile(None))[0] == plays
    assert seen[-1]["auth"] == "Bearer secret" and seen[-1]["user"] == "me" and "t" not in seen[-1]
    assert await StatsClient(None).profile(sub) == ({}, ())
    for c in (client, tokened):
        await c.aclose()


# --- through the app -------------------------------------------------------------------------------------------

LIB = {}
for i in range(30):
    LIB[f"x{i}"] = {"id": f"x{i}", "title": f"T{i}", "artist": f"Stranger {i}", "album": "A", "genre": "rock", "duration": 200, "coverArt": f"c{i}"}
for i in range(8):
    LIB[f"p{i}"] = {"id": f"p{i}", "title": f"P{i}", "artist": f"Played {i}", "album": "A", "genre": "rock", "duration": 200, "coverArt": f"pc{i}"}
LIB["seed"] = {"id": "seed", "title": "Seed", "artist": "Seed Artist", "album": "A", "genre": "rock", "duration": 200, "coverArt": "cs"}


def _json(body):
    return httpx.Response(200, json=body)


def mock_world(settings, similar_log):
    def similar(request):
        similar_log.append(request.url.params["item_id"])
        ids = [k for k in LIB if k != "seed"]
        # distances interleave strangers and played artists (nearest-first ranking must not decide the test)
        return _json([{"item_id": k, "title": LIB[k]["title"], "author": LIB[k]["artist"], "album": "A", "distance": ((n * 7) % 38) / 100}
                      for n, k in enumerate(ids)])

    respx.get("http://audiomuse.test/api/similar_tracks").mock(side_effect=similar)
    respx.get("http://navidrome.test/rest/getSong").mock(side_effect=lambda r: _json(
        {"subsonic-response": {"status": "ok", "song": LIB[r.url.params["id"]]}} if r.url.params["id"] in LIB
        else {"subsonic-response": {"status": "failed"}}))
    respx.get("http://navidrome.test/rest/getRandomSongs").mock(return_value=_json({"subsonic-response": {"status": "ok", "randomSongs": {"song": []}}}))
    respx.get("http://navidrome.test/rest/getStarred2").mock(return_value=_json({"subsonic-response": {"status": "ok", "starred2": {"song": [LIB["seed"]]}}}))


@pytest.fixture()
def stats_settings(settings):
    import dataclasses
    return dataclasses.replace(settings, stats_url="http://stats.test")  # no token: Subsonic auth


@respx.mock
def test_app_favours_played_artists_and_works_without_stats(stats_settings, settings):
    from fastapi.testclient import TestClient

    from stereo_radio.main import create_app

    def run(cfg, stats_up):
        log: list[str] = []
        mock_world(cfg, log)
        if stats_up:
            respx.get("http://stats.test/v1/stats/top/artists", params={"u": "user", "t": "tok", "s": "sig"}).mock(
                return_value=_json({"items": [{"name": f"Played {i}", "plays": 20} for i in range(8)]}))
            respx.get("http://stats.test/v1/stats/top/songs").mock(return_value=_json({"items": []}))
        with TestClient(create_app(cfg)) as c:
            sid = c.post("/v1/stations", json={"seed_song_id": "seed", "subsonic": SUB}, headers=AUTH).json()["station_id"]
            out = []
            for _ in range(2):
                out += c.post(f"/v1/stations/{sid}/next", json={"count": 6, "subsonic": SUB}, headers=AUTH).json()["items"]
        return [i["artist"] for i in out if i["type"] == "song"]

    # Four stations (station ids seed the randomness): 8 played artists among 38 candidates is about 2.5 of
    # every 12 picks by chance; with the prior it is a good deal more.
    with_stats = [a for _ in range(4) for a in run(stats_settings, True)]
    without = run(settings, False)  # no STATS_URL: still serves a full batch
    assert len(without) == 12
    assert sum(a.startswith("Played") for a in with_stats) >= 14  # chance is about 10


@respx.mock
def test_skipped_songs_never_seed_the_next_batch(settings):
    from fastapi.testclient import TestClient

    from stereo_radio.main import create_app

    log: list[str] = []
    mock_world(settings, log)
    with TestClient(create_app(settings)) as c:
        sid = c.post("/v1/stations", json={"seed_song_id": "seed", "subsonic": SUB}, headers=AUTH).json()["station_id"]
        first = c.post(f"/v1/stations/{sid}/next", json={"count": 4, "subsonic": SUB}, headers=AUTH).json()["items"]
        skipped = [i["id"] for i in first if i["type"] == "song"]
        for song_id in skipped:
            c.post(f"/v1/stations/{sid}/feedback", json={"song_id": song_id, "action": "skipped"}, headers=AUTH)
        log.clear()
        c.post(f"/v1/stations/{sid}/next", json={"count": 4, "subsonic": SUB}, headers=AUTH)
    assert log and not set(log) & set(skipped)


@respx.mock
def test_skips_on_one_station_hold_back_that_artist_on_the_next(settings):
    from fastapi.testclient import TestClient

    from stereo_radio.main import create_app

    log: list[str] = []
    mock_world(settings, log)
    with TestClient(create_app(settings)) as c:
        first = c.post("/v1/stations", json={"seed_song_id": "seed", "subsonic": SUB}, headers=AUTH).json()["station_id"]
        # Three songs by "Stranger 0".. "Stranger 2" skipped three times each is not possible with one song per artist,
        # so give one artist three skipped songs through the metadata cache.
        store = c.app.state.services.store
        for n in range(3):
            store.save_meta(f"bad{n}", f"B{n}", "Stranger 0", "A", "rock", 200, "c")
            store.add_negative(first, f"bad{n}")
        fb = store.artist_feedback()
    assert fb["stranger 0"].skips == 3
    assert Taste(feedback=fb).blocked("stranger 0")


def test_feedback_counts_skips_whose_metadata_row_is_gone(tmp_path):
    from stereo_radio.store import Store

    store = Store(str(tmp_path / "t.db"))
    a, b = store.create_station(None), store.create_station(None)
    for station, song in ((a, "s1"), (b, "s2")):
        store.add_song_event(station, song, "Artist Three", "r")  # picked, but never cached in song_meta
        store.add_negative(station, song)
    store.add_song_event(a, "s3", "Artist Three", "r")
    fb = store.artist_feedback()["artist three"]
    assert (fb.picks, fb.skips, fb.likes) == (3, 2, 0)
    store.close()


DAY = 86400.0


def test_skips_decay_and_blocks_end_on_their_own(tmp_path):
    from stereo_radio.store import Store

    store = Store(str(tmp_path / "d.db"))
    st = store.create_station(None)
    for n in range(4):
        store.add_song_event(st, f"x{n}", "Old Artist", "r")
        store.add_negative(st, f"x{n}")
    now = store._db.execute("SELECT MAX(ts) FROM events").fetchone()[0]
    fb = store.artist_feedback(now=now)["old artist"]
    assert fb.skips == 4 and Taste(feedback={"old artist": fb}).blocked("old artist")
    fb = store.artist_feedback(now=now + 45 * DAY)["old artist"]  # 31-90 days old: half weight
    assert fb.skips == 2 and not Taste(feedback={"old artist": fb}).blocked("old artist")
    fb = store.artist_feedback(now=now + 100 * DAY)["old artist"]  # older than 90 days: gone
    assert fb.skips == 0 and Taste(feedback={"old artist": fb}).bias("old artist") == 1.0
    # A mix: two fresh skips and two old ones.
    store._db.execute("UPDATE events SET ts = ? WHERE kind = 'negative' AND song_id IN ('x0', 'x1')", (now - 120 * DAY,))
    assert store.artist_feedback(now=now)["old artist"].skips == 2
    store.close()


def test_like_unblocks_at_once():
    blocked = Taste(feedback={"a": ArtistFeedback(picks=6, skips=4)})
    assert blocked.blocked("a")
    assert not Taste(feedback={"a": ArtistFeedback(picks=6, skips=4, likes=1)}).blocked("a")


def test_named_artist_is_never_blocked_or_penalised():
    table = {"b0": SongInfo("b0", "t", "Blocked Artist", genre="Rock"), "o0": SongInfo("o0", "t", "Other", genre="Rock")}
    taste = Taste(feedback={"blocked artist": ArtistFeedback(picks=6, skips=6)})
    cands = [Candidate("b0", "similar", "r"), Candidate("o0", "similar", "r")]
    plain = select_tracks(cands, _meta(table), SelectionState(taste=taste), 2, 1)
    assert [p.song_id for p in plain] == ["o0"]  # dropped on a station that doesn't name it
    named = select_tracks(cands, _meta(table), SelectionState(taste=taste, named_artists=frozenset({"blocked artist"})), 2, 1)
    assert {p.song_id for p in named} == {"b0", "o0"}
