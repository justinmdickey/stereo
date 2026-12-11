"""Discover: shelves, ownership matching, re-rolls, hidden items, images. Every upstream is a fake or mocked; nothing
touches the network. All names are invented."""

from __future__ import annotations

import asyncio
import random
from datetime import date, timedelta
from typing import Any

import httpx
import pytest
import respx
from fastapi.testclient import TestClient

from stereo_radio.clients.discover import LidarrClient, LidarrError, MusicBrainzClient, USER_AGENT, commons_file_name, commons_thumb
from stereo_radio.config import Settings
from stereo_radio.discover import Owned, album_key, artist_aliases, artist_norm, title_key
from stereo_radio.main import create_app

from .conftest import AUTH

TODAY = date(2026, 12, 8)
SUB = {"u": "u", "t": "t", "s": "s"}
Q = "?u=u&t=t&s=s"
A1, A2, A3 = "11111111-1111-1111-1111-111111111111", "22222222-2222-2222-2222-222222222222", "33333333-3333-3333-3333-333333333333"
S1, S2 = "aaaaaaaa-0000-0000-0000-000000000001", "aaaaaaaa-0000-0000-0000-000000000002"
RG = [f"bbbbbbbb-0000-0000-0000-{i:012d}" for i in range(1, 9)]


def uid(prefix: str, i: int) -> str:
    return f"{prefix}-0000-0000-0000-{i:012d}"


class FakeStats:
    def __init__(self, plays: dict[str, int], unmatched: list[dict] | None = None, recent: dict[str, dict[str, int]] | None = None) -> None:
        self.plays, self._unmatched, self.recent = plays, unmatched or [], recent or {}
        self.enabled = True

    async def profile(self, subsonic=None):
        return self.plays, ()

    async def artist_plays(self, subsonic, rng):
        return self.recent.get(rng, {})

    async def unmatched(self, subsonic=None, limit=30):
        return self._unmatched

    async def aclose(self):
        pass


class FakeSubsonic:
    """``albums``: artist name -> album titles; ``extra``: more raw album rows; ``songs``: library songs (title, artist)."""

    def __init__(self, starred: tuple[list[str], list[str]] = ([], []), albums: dict[str, list[str]] | None = None,
                 extra: list[dict] | None = None, songs: list[tuple[str, str]] | None = None, fail: bool = False) -> None:
        self.starred, self.albums, self.extra, self.songs, self.fail = starred, albums or {}, extra or [], songs or [], fail

    async def ping(self, auth):
        return True

    async def get_artists(self, auth):
        return []

    async def starred_artists_albums(self, auth):
        return self.starred

    async def all_albums(self, auth, page=500, max_albums=100000):
        if self.fail:
            return None
        rows = [{"id": f"al{n}", "name": t, "artist": a} for n, (a, ts) in enumerate(self.albums.items()) for t in ts]
        return rows + self.extra

    async def search_songs(self, auth, query, count=30):
        return [{"id": f"s{i}", "title": t, "artist": a} for i, (t, a) in enumerate(self.songs)]

    async def aclose(self):
        pass


class FakeKb:
    def __init__(self, rows: list[tuple[str, str]]) -> None:
        self.rows = rows

    def library_artists(self):
        return [{"key": n.lower(), "name": n, "mbid": m} for n, m in self.rows]

    def library_stale(self, max_age=86400):
        return False

    async def aclose(self):
        pass


class FakeLB:
    def __init__(self, similar: dict[str, list[dict]]) -> None:
        self.similar, self.calls, self.queried = similar, 0, []

    async def similar_artists(self, mbid):
        self.calls += 1
        self.queried.append(mbid)
        return self.similar.get(mbid, [])

    async def aclose(self):
        pass


class FakeMB:
    def __init__(self, groups: dict[str, list[dict]], fail: bool = False, images: dict[str, str | None] | None = None,
                 covers: dict[str, str | None] | None = None) -> None:
        self.groups, self.calls, self.fail = groups, 0, fail
        self.images, self.covers, self.image_calls = images or {}, covers or {}, 0

    async def release_groups(self, mbid):
        self.calls += 1
        if self.fail:
            raise httpx.ConnectError("down")
        return self.groups.get(mbid, [])

    async def artist_image(self, mbid):
        self.image_calls += 1
        return self.images.get(mbid)

    async def release_group_cover(self, rg, deep=False):
        return self.covers.get(rg, f"https://coverartarchive.org/release-group/{rg}/front-250")

    async def aclose(self):
        pass


class FakeLidarr:
    enabled = True

    def __init__(self, fail: bool = False, library: dict | None = None) -> None:
        self.calls, self.fail, self.lib = [], fail, library or {"albums": [], "artists": []}

    async def library(self):
        if self.fail:
            raise LidarrError("lidarr answered 500 for GET /album")
        return self.lib

    async def add_artist(self, mbid):
        if self.fail:
            raise LidarrError("lidarr answered 500 for POST /artist")
        self.calls.append(("artist", mbid))
        return "added"

    async def add_album(self, mbid):
        self.calls.append(("album", mbid))
        return "monitored"

    async def aclose(self):
        pass


def rg(i: int, title: str, days_ago: int | None = None, year: str = "2015-01-01", primary="Album", secondary=()):
    d = (TODAY - timedelta(days=days_ago)).isoformat() if days_ago is not None else year
    return {"id": RG[i], "title": title, "primary": primary, "secondary": list(secondary), "date": d}


def wire(client: TestClient, **fakes: Any) -> None:
    svc = client.app.state.services
    for k, v in fakes.items():
        setattr(svc, k, v)


def standard(client: TestClient, **over: Any) -> dict[str, Any]:
    fakes = dict(
        kb=FakeKb([("Pale Harbor", A1), ("Glass Orchard", A2)]),
        stats=FakeStats({"pale harbor": 50, "glass orchard": 10}),
        subsonic=FakeSubsonic(albums={"Pale Harbor": ["Old Songs", "Night Signals (Deluxe Edition)"], "Glass Orchard": ["Echo"]}),
        lb=FakeLB({A1: [
            {"mbid": S1, "name": "Copper Tide", "score": 0.9},
            {"mbid": A2, "name": "Glass Orchard", "score": 0.8},       # in the library: dropped
            {"mbid": S2, "name": "Low Meridian", "score": 0.5},
        ]}),
        mb=FakeMB({
            A1: [rg(0, "Old Songs"), rg(1, "Night Signals"), rg(2, "Lost Album", year="2019-06-02"),
                 rg(3, "Live at Nowhere", secondary=["Live"]), rg(4, "Fresh Thing", days_ago=20),
                 rg(5, "Old EP", year="2010-03-01", primary="EP"), rg(6, "Last Year", days_ago=200)],
            A2: [rg(7, "Echo")],
        }),
        lidarr=FakeLidarr(),
    )
    fakes.update(over)
    wire(client, **fakes)
    return fakes


@pytest.fixture()
def dc(client: TestClient, monkeypatch) -> TestClient:
    import stereo_radio.discover as d
    monkeypatch.setattr(d, "date", type("D", (date,), {"today": staticmethod(lambda: TODAY)}))
    monkeypatch.setattr(d, "IMAGE_WAIT", 30.0)
    d._OWNED.clear()
    d._FILLING.clear()
    return client


def shelves(resp) -> dict[str, dict]:
    assert resp.status_code == 200, resp.text
    return {s["id"]: s for s in resp.json()["shelves"]}


def names(sh: dict | None) -> list[str]:
    return [i["name"] for i in sh["items"]] if sh else []


def get(dc, extra: str = "") -> Any:
    return dc.get("/v1/discover" + Q + extra, headers=AUTH)


# --- shape ---

def test_shelves(dc):
    standard(dc)
    body = get(dc).json()
    sh = {s["id"]: s for s in body["shelves"]}
    artists = sh["artists"]
    assert artists["title"] == "Artists you might like" and artists["kind"] == "artist"
    assert sorted(names(artists)) == ["Copper Tide", "Low Meridian"]  # Glass Orchard is owned
    it = next(i for i in artists["items"] if i["mbid"] == S1)
    assert it["kind"] == "artist" and it["reason"] == "Because you like Pale Harbor"
    assert it["listenUrl"] == f"https://listenbrainz.org/artist/{S1}/" and it["requested"] is False
    assert "imageUrl" in it  # additive field

    # Missing studio albums only: no live, no EP; the Deluxe-titled owned album doesn't count as missing; the fresh
    # release sits on New releases and is not repeated.
    missing = names(sh["missing"])
    assert {"Lost Album", "Last Year"} <= set(missing)
    assert not {"Old Songs", "Night Signals", "Live at Nowhere", "Old EP", "Echo", "Fresh Thing"} & set(missing)
    cover = next(i for i in sh["missing"]["items"] if i["name"] == "Lost Album")["coverUrl"]
    assert cover == f"https://coverartarchive.org/release-group/{RG[2]}/front-250"
    assert names(sh["new"]) == ["Fresh Thing"]
    assert body["canRequest"] is True and body["hiddenCount"] == 0


def test_requires_subsonic_params_and_auth(dc):
    standard(dc)
    assert dc.get("/v1/discover", headers=AUTH).status_code == 422
    assert dc.get("/v1/discover").status_code == 401
    assert dc.post("/v1/discover/request", json={"kind": "artist", "mbid": S1}).status_code == 401
    assert dc.post("/v1/discover/hide", json={"kind": "artist", "name": "X"}).status_code == 401
    assert dc.post("/v1/discover/hide", headers=AUTH, json={"kind": "artist", "name": "X"}).status_code == 422  # no user


def test_upstream_down_gives_empty_not_error(dc):
    standard(dc, mb=FakeMB({}, fail=True))
    ids = shelves(get(dc))
    assert "missing" not in ids and "new" not in ids and "artists" in ids


def test_starred_artist_seeds(dc):
    standard(dc, stats=FakeStats({}), subsonic=FakeSubsonic(starred=(["Pale Harbor"], []), albums={"Pale Harbor": ["Old Songs"]}))
    assert "artists" in shelves(get(dc))


def test_no_history_no_shelves(dc):
    standard(dc, stats=FakeStats({}))
    assert get(dc).json()["shelves"] == []


def test_wishlist_only_with_stats_imports(dc):
    standard(dc)
    assert "wishlist" not in shelves(get(dc, "&refresh=true"))
    standard(dc, stats=FakeStats({"pale harbor": 5}, [{"spotify_uri": "spotify:track:abc", "plays": 7, "artist": "Nobody Known", "title": "Song X"}]))
    w = shelves(get(dc, "&refresh=true"))["wishlist"]["items"]
    assert w[0]["name"] == "Song X" and w[0]["listenUrl"] == "https://open.spotify.com/track/abc" and w[0]["kind"] == "song"


def test_cached_until_ttl_and_refresh_rebuilds(dc):
    f = standard(dc)
    get(dc)
    n_mb, n_lb = f["mb"].calls, f["lb"].calls
    assert n_lb == 2 and n_mb >= 2  # one similar fetch per seed; release groups for the seeds (and for image fallbacks)
    first = get(dc).json()
    assert (f["mb"].calls, f["lb"].calls) == (n_mb, n_lb)  # served from the cache
    assert get(dc).json()["generatedAt"] == first["generatedAt"]
    get(dc, "&reroll=true")
    assert f["mb"].calls == n_mb  # per-artist caches are still fresh; only the page is rebuilt


# --- why owned albums used to leak, one invented case each ---

OWNED_CASES = [
    ("curly apostrophe", "Don\u2019t Wait Up", ["Don't Wait Up"]),
    ("dash EP suffix", "Echo Hall - EP", ["Echo Hall"]),
    ("remaster suffix", "Echo Hall - Remastered 2011", ["Echo Hall"]),
    ("bracketed remaster", "Echo Hall (2011 Remaster)", ["Echo Hall"]),
    ("deluxe the other way round", "Echo Hall", ["Echo Hall (Deluxe Edition)"]),
    ("and vs ampersand", "Salt & Light", ["Salt and Light"]),
    ("accents", "Caf\u00e9 Noir", ["Cafe Noir"]),
    ("punctuation and case", "WHO? WHAT! WHEN...", ["who what when"]),
]


@pytest.mark.parametrize("label,release,have", OWNED_CASES, ids=[c[0] for c in OWNED_CASES])
def test_owned_title_variants_are_not_suggested(dc, label, release, have):
    standard(dc,
             subsonic=FakeSubsonic(albums={"Pale Harbor": have}),
             mb=FakeMB({A1: [{"id": RG[0], "title": release, "primary": "Album", "secondary": [], "date": "2016-01-01"},
                             rg(1, "Truly Missing", year="2017-01-01")]}))
    sh = shelves(get(dc))
    assert names(sh["missing"]) == ["Truly Missing"], label


def test_owned_under_a_different_artist_credit(dc):
    # Navidrome files it under a credit with a feature and a leading "The"; MusicBrainz has just the lead artist.
    standard(dc,
             subsonic=FakeSubsonic(albums={"The Pale Harbor feat. Someone Else": ["Old Songs"]}),
             mb=FakeMB({A1: [rg(0, "Old Songs"), rg(1, "Truly Missing", year="2017-01-01")]}))
    assert names(shelves(get(dc))["missing"]) == ["Truly Missing"]


def test_owned_by_release_group_mbid(dc):
    sub = FakeSubsonic(extra=[{"id": "x", "name": "A Completely Different Title", "artist": "Nobody", "musicBrainzId": RG[0]}])
    standard(dc, subsonic=sub, mb=FakeMB({A1: [rg(0, "Old Songs"), rg(1, "Truly Missing", year="2017-01-01")]}))
    assert names(shelves(get(dc))["missing"]) == ["Truly Missing"]


def test_owned_credit_in_the_artists_list(dc):
    sub = FakeSubsonic(extra=[{"id": "x", "name": "Old Songs", "artist": "Various Artists", "artists": [{"name": "Pale Harbor"}]}])
    standard(dc, subsonic=sub, mb=FakeMB({A1: [rg(0, "Old Songs"), rg(1, "Truly Missing", year="2017-01-01")]}))
    assert names(shelves(get(dc))["missing"]) == ["Truly Missing"]


def test_new_release_not_filtered_before_when_artist_search_failed(dc):
    # The old code looked the artist up by exact name and, when that failed, listed the new release unfiltered.
    standard(dc, subsonic=FakeSubsonic(albums={"The PALE  Harbor": ["Fresh Thing"]}),
             mb=FakeMB({A1: [rg(4, "Fresh Thing", days_ago=20)]}))
    assert "new" not in shelves(get(dc))


def test_single_whose_title_track_is_on_an_owned_album(dc):
    standard(dc, subsonic=FakeSubsonic(albums={"Pale Harbor": ["Old Songs"]}, songs=[("Fresh Thing", "Pale Harbor")]),
             mb=FakeMB({A1: [rg(4, "Fresh Thing", days_ago=20, primary="EP"), rg(5, "Other Fresh", days_ago=10)]}))
    assert names(shelves(get(dc))["new"]) == ["Other Fresh"]


def test_library_unreachable_shows_no_album_shelves(dc):
    standard(dc, subsonic=FakeSubsonic(fail=True))
    ids = shelves(get(dc))
    assert "missing" not in ids and "new" not in ids and "artists" in ids


def test_lidarr_files_hide_and_monitored_marks_requested(dc):
    lib = {"albums": [
        {"mbid": RG[2], "title": "Lost Album", "artist": "Pale Harbor", "files": 9, "monitored": True},   # downloaded: owned
        {"mbid": "cccccccc-0000-0000-0000-000000000009", "title": "Last Year!", "artist": "Pale Harbor", "files": 0, "monitored": True},  # wanted
    ], "artists": [{"mbid": S2, "name": "Low Meridian", "monitored": True}]}
    standard(dc, lidarr=FakeLidarr(library=lib))
    sh = shelves(get(dc))
    assert "Lost Album" not in names(sh["missing"])
    last = next(i for i in sh["missing"]["items"] if i["name"] == "Last Year")
    assert last["requested"] is True
    arts = {i["name"]: i for i in sh["artists"]["items"]}
    assert arts["Low Meridian"]["requested"] is True and arts["Copper Tide"]["requested"] is False


def test_lidarr_down_is_not_an_error(dc):
    standard(dc, lidarr=FakeLidarr(fail=True))
    assert "missing" in shelves(get(dc))


def test_title_key_cases():
    same = [("Night Signals (Deluxe Edition)", "night signals"), ("Echo - Remastered", "Echo"), ("Echo EP", "echo"),
            ("Echo - Single", "Echo"), ("Echo [Expanded Edition] (2011 Remaster)", "Echo"), ("Sea \u2013 EP", "Sea"),
            ("Caf\u00e9", "Cafe"), ("Rock & Roll", "Rock and Roll"), ("Echo (40th Anniversary Edition)", "Echo")]
    for a, b in same:
        assert title_key(a) == title_key(b), (a, b)
    different = [("Songs (Part 1)", "Songs (Part 2)"), ("Echo", "Echo Live in Paris"), ("Sea - Single Girl", "Sea"), ("1984", "1985")]
    for a, b in different:
        assert title_key(a) != title_key(b), (a, b)
    assert title_key("Single") == "single" and title_key("Deluxe") == "deluxe"  # never normalised to nothing
    assert album_key is title_key


def test_artist_names():
    assert artist_norm("The Glass Orchard") == artist_norm("glass orchard") == "glass orchard"
    assert artist_aliases("Pale Harbor feat. Someone") & artist_aliases("The Pale Harbor")
    o = Owned()
    o.add("Echo", ["The Glass Orchard"], "AAAAAAAA-0000-0000-0000-000000000001")
    assert o.has("Glass Orchard", "Echo (Deluxe)") and o.has("Nobody", "Other", "aaaaaaaa-0000-0000-0000-000000000001")
    assert not o.has("Someone Else", "Echo")


# --- re-roll, seen memory, sampling ---

def many(n_seeds: int = 16, per: int = 8):
    """A library of n_seeds played artists, each with `per` unique similar artists (all invented)."""
    lib = [(f"Seed Band {i}", uid("dddddddd", i)) for i in range(n_seeds)]
    sim = {uid("dddddddd", i): [{"mbid": uid("eeeeeeee", i * 100 + j), "name": f"Newcomer {i}-{j}", "score": 1.0 - j * 0.05} for j in range(per)]
           for i in range(n_seeds)}
    plays = {f"seed band {i}": 100 - i * 3 for i in range(n_seeds)}
    return lib, sim, plays


def test_reroll_gives_a_different_set_and_normal_open_is_stable(dc):
    lib, sim, plays = many()
    standard(dc, kb=FakeKb(lib), stats=FakeStats(plays), lb=FakeLB(sim), mb=FakeMB({}), subsonic=FakeSubsonic())
    first = names(shelves(get(dc))["artists"])
    assert len(first) == 24
    assert names(shelves(get(dc))["artists"]) == first  # stable until the TTL
    second = names(shelves(get(dc, "&refresh=true"))["artists"])
    assert second != first
    assert len(set(second) & set(first)) <= 10, "the recently shown are strongly de-prioritised"
    assert names(shelves(get(dc))["artists"]) == second  # and the new set is what a normal open now sees
    third = names(shelves(get(dc, "&reroll=true"))["artists"])
    assert third not in (first, second)


def test_no_seed_dominates_and_reasons_name_several(dc):
    lib, sim, plays = many()
    plays["seed band 0"] = 10_000_000  # one overwhelming favourite
    standard(dc, kb=FakeKb(lib), stats=FakeStats(plays), lb=FakeLB(sim), mb=FakeMB({}), subsonic=FakeSubsonic())
    items = shelves(get(dc))["artists"]["items"]
    leads: dict[str, int] = {}
    for it in items:
        assert it["reason"].startswith("Because you like ")
        leads[it["reason"]] = leads.get(it["reason"], 0) + 1
    assert max(leads.values()) <= 4
    assert len(leads) >= 6


def test_seeds_use_long_term_recent_and_starred(dc):
    lib, sim, plays = many(6, 6)
    plays = {k: 0 for k in plays}
    plays["seed band 0"] = 500                         # long-term only
    recent = {"30d": {"seed band 1": 12}, "6m": {"seed band 2": 30}}  # recent only
    standard(dc, kb=FakeKb(lib), stats=FakeStats(plays, recent=recent), lb=FakeLB(sim), mb=FakeMB({}),
             subsonic=FakeSubsonic(starred=(["Seed Band 3"], ["Seed Band 4"])))
    reasons = " ".join(i["reason"] for i in shelves(get(dc))["artists"]["items"])
    for n in range(5):
        assert f"Seed Band {n}" in reasons, n
    assert "Seed Band 5" not in reasons  # never played or starred


def test_genre_families_spread_the_seeds(dc):
    lib, sim, plays = many(21, 4)
    fam = ["Rock", "Jazz", "Folk"]
    fams = {f"seed band {i}": {fam[i % 3]: 1.0} for i in range(21)}

    class G:
        def artist_families(self):
            return fams

        def library_albums(self):
            return []

    standard(dc, kb=FakeKb(lib), stats=FakeStats(plays), lb=FakeLB(sim), mb=FakeMB({}), subsonic=FakeSubsonic(), genres=G())
    lb = dc.app.state.services.lb
    get(dc)
    assert lb.calls == 14  # SEED_QUERIES
    per = [sum(1 for m in lb.queried if int(m.rsplit("-", 1)[1]) % 3 == k) for k in range(3)]
    assert max(per) <= 5 and sum(per) == 14


def test_few_families_still_fill_the_seeds(dc):
    lib, sim, plays = many(20, 4)

    class G:
        def artist_families(self):
            return {f"seed band {i}": {"Rock": 1.0} for i in range(20)}

        def library_albums(self):
            return []

    standard(dc, kb=FakeKb(lib), stats=FakeStats(plays), lb=FakeLB(sim), mb=FakeMB({}), subsonic=FakeSubsonic(), genres=G())
    get(dc)
    assert dc.app.state.services.lb.calls == 14


def test_albums_reroll_and_per_artist_cap(dc):
    lib = [(f"Seed Band {i}", uid("dddddddd", i)) for i in range(6)]
    groups = {}
    for i in range(6):
        groups[uid("dddddddd", i)] = [{"id": uid("ffffffff", i * 10 + j), "title": f"Album {i}-{j}", "primary": "Album", "secondary": [],
                                       "date": f"{2000 + j}-01-01"} for j in range(8)]
    standard(dc, kb=FakeKb(lib), stats=FakeStats({f"seed band {i}": 50 for i in range(6)}), lb=FakeLB({}), mb=FakeMB(groups), subsonic=FakeSubsonic())
    a = names(shelves(get(dc))["missing"])
    assert len(a) == 18  # 6 artists x 3 per artist
    per: dict[str, int] = {}
    for n in a:
        per[n.split()[1].split("-")[0]] = per.get(n.split()[1].split("-")[0], 0) + 1
    assert max(per.values()) == 3
    b = names(shelves(get(dc, "&refresh=true"))["missing"])
    assert set(a) != set(b)


# --- not interested ---

def test_hide_and_unhide_artist_and_album(dc):
    standard(dc)
    sh = shelves(get(dc))
    assert "Copper Tide" in names(sh["artists"]) and "Lost Album" in names(sh["missing"])
    r = dc.post("/v1/discover/hide" + Q, headers=AUTH, json={"kind": "artist", "name": "Copper Tide", "mbid": S1})
    assert r.status_code == 200 and r.json()["hiddenCount"] == 1
    r = dc.post("/v1/discover/hide" + Q, headers=AUTH, json={"kind": "album", "name": "Lost Album", "artist": "Pale Harbor", "mbid": RG[2]})
    assert r.json()["hiddenCount"] == 2
    sh = shelves(get(dc))  # immediately, from the cached page
    assert "Copper Tide" not in names(sh["artists"]) and "Lost Album" not in names(sh["missing"])
    assert "Last Year" in names(sh["missing"])
    assert shelves(get(dc, "&refresh=true"))["artists"]["items"] and "Copper Tide" not in names(shelves(get(dc, "&refresh=true"))["artists"])
    hidden = dc.get("/v1/discover/hidden" + Q, headers=AUTH).json()["items"]
    assert {(h["kind"], h["name"]) for h in hidden} == {("artist", "Copper Tide"), ("album", "Lost Album")}
    assert hidden[0]["hiddenAt"] > 0
    # Other listeners are unaffected
    assert dc.get("/v1/discover/hidden?u=someone", headers=AUTH).json()["items"] == []
    # Undo (the same row the Hidden list shows)
    r = dc.post("/v1/discover/unhide" + Q, headers=AUTH, json={"kind": "artist", "name": "Copper Tide", "artist": "Copper Tide"})
    assert r.json() == {"removed": 1, "hiddenCount": 1}
    assert "Copper Tide" in names(shelves(get(dc, "&refresh=true"))["artists"])


def test_hiding_an_artist_hides_their_albums_and_an_album_stays_hidden_under_another_id(dc):
    standard(dc)
    dc.post("/v1/discover/hide" + Q, headers=AUTH, json={"kind": "artist", "name": "The Pale Harbor"})
    sh = shelves(get(dc))
    assert "missing" not in sh and "new" not in sh
    dc.post("/v1/discover/unhide" + Q, headers=AUTH, json={"kind": "artist", "name": "Pale Harbor"})
    dc.post("/v1/discover/hide" + Q, headers=AUTH, json={"kind": "album", "name": "Lost Album (Deluxe)", "artist": "Pale Harbor"})
    assert "Lost Album" not in names(shelves(get(dc, "&refresh=true")).get("missing"))


def test_seen_memory_prefers_unseen(dc):
    lib, sim, plays = many(4, 8)  # 32 candidates, 16 fit under the per-seed cap
    standard(dc, kb=FakeKb(lib), stats=FakeStats(plays), lb=FakeLB(sim), mb=FakeMB({}), subsonic=FakeSubsonic())
    store = dc.app.state.services.store
    a = names(shelves(get(dc))["artists"])
    seen = {n for _k, n, _m in store.seen_since("u", 0)}
    assert len(seen) >= len(a)
    # a 14-day memory: older rows no longer count
    assert store.seen_since("u", 10**12) == []


# --- images and covers ---

def test_artist_images_chain_and_new_release_covers(dc):
    f = standard(dc, mb=FakeMB({
        A1: [rg(0, "Old Songs"), rg(2, "Lost Album", year="2019-06-02"), rg(4, "Fresh Thing", days_ago=20)],
        S1: [rg(5, "First Record", year="2001-01-01")],
        S2: [],
    }, images={S1: "https://commons.wikimedia.org/wiki/Special:FilePath/Copper.jpg?width=256", S2: None},
       covers={RG[4]: None, RG[5]: "https://coverartarchive.org/release-group/%s/front-250" % RG[5]}))
    get(dc)
    sh = shelves(get(dc))  # overlay reads what the fill cached
    arts = {i["name"]: i for i in sh["artists"]["items"]}
    assert arts["Copper Tide"]["imageUrl"].startswith("https://commons.wikimedia.org/")
    assert arts["Low Meridian"]["imageUrl"] is None  # no Wikidata image and no albums: letter avatar
    assert sh["new"]["items"][0]["coverUrl"] is None  # the archive has no art for it: letter
    f["mb"].image_calls = 0
    get(dc, "&refresh=true")
    assert f["mb"].image_calls == 0  # cached, not asked again


def test_artist_image_falls_back_to_first_album_cover(dc):
    standard(dc, mb=FakeMB({A1: [rg(0, "Old Songs")], S1: [rg(5, "First Record", year="2001-01-01")]}, images={}))
    arts = {i["name"]: i for i in shelves(get(dc))["artists"]["items"]}
    assert arts["Copper Tide"]["imageUrl"] == f"https://coverartarchive.org/release-group/{RG[5]}/front-250"


# --- request flow (unchanged) ---

def test_request_without_lidarr_is_503(client):
    r = client.post("/v1/discover/request", headers=AUTH, json={"kind": "artist", "mbid": S1})
    assert r.status_code == 503 and r.json()["detail"] == "Lidarr not configured"
    assert client.get("/v1/discover" + Q, headers=AUTH).json()["canRequest"] is False


def test_request_marks_requested(dc):
    f = standard(dc)
    r = dc.post("/v1/discover/request", headers=AUTH, json={"kind": "artist", "mbid": S1, "name": "Copper Tide"})
    assert r.status_code == 200 and f["lidarr"].calls == [("artist", S1)]
    r = dc.post("/v1/discover/request", headers=AUTH, json={"kind": "album", "mbid": RG[2]})
    assert r.status_code == 200 and f["lidarr"].calls[-1] == ("album", RG[2])
    sh = shelves(get(dc))
    assert next(i for i in sh["artists"]["items"] if i["mbid"] == S1)["requested"] is True
    assert next(i for i in sh["missing"]["items"] if i["mbid"] == RG[2])["requested"] is True
    assert next(i for i in sh["artists"]["items"] if i["mbid"] == S2)["requested"] is False


def test_request_failure_not_marked_and_no_key(dc):
    standard(dc, lidarr=FakeLidarr(fail=True))
    r = dc.post("/v1/discover/request", headers=AUTH, json={"kind": "artist", "mbid": S1})
    assert r.status_code == 502
    assert ("artist", S1) not in dc.app.state.services.store.requested()


def test_request_validates_body(dc):
    standard(dc)
    assert dc.post("/v1/discover/request", headers=AUTH, json={"kind": "song", "mbid": S1}).status_code == 422
    assert dc.post("/v1/discover/request", headers=AUTH, json={"kind": "artist", "mbid": "not-a-uuid"}).status_code == 422
    assert dc.post("/v1/discover/hide" + Q, headers=AUTH, json={"kind": "song", "name": "x"}).status_code == 422


def test_old_clients_still_read_the_page(dc):
    """Every field the 0.26 apps read is still there with the same meaning (they ignore the new ones)."""
    standard(dc)
    body = get(dc, "&refresh=true").json()
    assert set(body) >= {"canRequest", "shelves"}
    for s in body["shelves"]:
        assert set(s) >= {"id", "title", "kind", "items"}
        for it in s["items"]:
            assert set(it) >= {"kind", "name", "artist", "mbid", "year", "reason", "coverUrl", "listenUrl", "requested"}


def test_album_key():
    assert album_key("Night Signals (Deluxe Edition)") == album_key("night signals") == "night signals"
    assert album_key("Echo - Remastered") == "echo"


# --- store ---

def test_store_hide_seen_roundtrip(client):
    st = client.app.state.services.store
    st.hide("u", "artist", "x band", S1, "X Band", None)
    st.hide("u", "artist", "x band", S1, "X Band", None)  # idempotent
    assert len(st.hidden("u")) == 1 and st.hidden("w") == []
    assert st.unhide("u", "artist", "other", S1) == 1  # by mbid too
    assert st.hidden("u") == []
    st.mark_seen("u", [("artist", "x band", S1)])
    assert st.seen_since("u", 0) == [("artist", "x band", S1)]


# --- real clients against respx ---

@respx.mock
def test_musicbrainz_client_user_agent_and_spacing():
    asyncio.run(_test_musicbrainz_client_user_agent_and_spacing())


async def _test_musicbrainz_client_user_agent_and_spacing():
    route = respx.get("https://musicbrainz.org/ws/2/release-group").mock(return_value=httpx.Response(200, json={"release-groups": [
        {"id": RG[0], "title": "A", "primary-type": "Album", "secondary-types": [], "first-release-date": "2020-01-01"}]}))
    mb = MusicBrainzClient(interval=0.2)
    import time
    t0 = time.monotonic()
    out = await mb.release_groups(A1)
    await mb.release_groups(A1)
    assert time.monotonic() - t0 >= 0.19  # the second call waited out the interval
    assert out[0]["primary"] == "Album"
    ua = route.calls[0].request.headers["user-agent"]
    assert ua == USER_AGENT and ua.startswith("Stereo/") and "@" not in ua
    await mb.aclose()


@respx.mock
def test_lidarr_add_artist_uses_first_defaults_and_hides_key():
    asyncio.run(_test_lidarr_add_artist_uses_first_defaults_and_hides_key())


async def _test_lidarr_add_artist_uses_first_defaults_and_hides_key():
    h = {"X-Api-Key": "k"}
    respx.get("http://lidarr.test/api/v1/artist/lookup").mock(return_value=httpx.Response(200, json=[{"foreignArtistId": A1, "artistName": "X"}]))
    respx.get("http://lidarr.test/api/v1/rootfolder").mock(return_value=httpx.Response(200, json=[{"path": "/music", "defaultMetadataProfileId": 4}]))
    respx.get("http://lidarr.test/api/v1/qualityprofile").mock(return_value=httpx.Response(200, json=[{"id": 2}, {"id": 3}]))
    respx.get("http://lidarr.test/api/v1/metadataprofile").mock(return_value=httpx.Response(200, json=[{"id": 1}]))
    post = respx.post("http://lidarr.test/api/v1/artist").mock(return_value=httpx.Response(201, json={}))
    c = LidarrClient("http://lidarr.test", "secret-key")
    assert await c.add_artist(A1) == "added"
    import json
    body = json.loads(post.calls[0].request.content)
    assert body["rootFolderPath"] == "/music" and body["qualityProfileId"] == 2 and body["metadataProfileId"] == 4
    assert body["monitored"] is True and body["addOptions"]["searchForMissingAlbums"] is True
    assert post.calls[0].request.headers["x-api-key"] == "secret-key"
    respx.get("http://lidarr.test/api/v1/artist/lookup").mock(return_value=httpx.Response(401))
    with pytest.raises(LidarrError) as e:
        await c.add_artist(A1)
    assert "secret-key" not in str(e.value) and "401" in str(e.value)
    await c.aclose()


@respx.mock
def test_lidarr_add_album_new_artist_and_existing():
    asyncio.run(_test_lidarr_add_album_new_artist_and_existing())


async def _test_lidarr_add_album_new_artist_and_existing():
    respx.get("http://lidarr.test/api/v1/rootfolder").mock(return_value=httpx.Response(200, json=[{"path": "/music"}]))
    respx.get("http://lidarr.test/api/v1/qualityprofile").mock(return_value=httpx.Response(200, json=[{"id": 2}]))
    respx.get("http://lidarr.test/api/v1/metadataprofile").mock(return_value=httpx.Response(200, json=[{"id": 1}]))
    look = respx.get("http://lidarr.test/api/v1/album/lookup").mock(return_value=httpx.Response(200, json=[{"title": "T", "foreignAlbumId": RG[0], "artist": {"artistName": "X"}}]))
    post = respx.post("http://lidarr.test/api/v1/album").mock(return_value=httpx.Response(201, json={}))
    c = LidarrClient("http://lidarr.test", "k")
    assert await c.add_album(RG[0]) == "added"
    import json
    body = json.loads(post.calls[0].request.content)
    assert body["monitored"] is True and body["addOptions"]["searchForNewAlbum"] is True and body["artist"]["qualityProfileId"] == 2
    look.mock(return_value=httpx.Response(200, json=[{"id": 9, "title": "T"}]))
    put = respx.put("http://lidarr.test/api/v1/album/9").mock(return_value=httpx.Response(202, json={}))
    cmd = respx.post("http://lidarr.test/api/v1/command").mock(return_value=httpx.Response(201, json={}))
    assert await c.add_album(RG[0]) == "monitored"
    assert put.called and json.loads(cmd.calls[0].request.content) == {"name": "AlbumSearch", "albumIds": [9]}
    await c.aclose()


@respx.mock
def test_artist_image_from_wikidata_and_url_rel():
    asyncio.run(_test_artist_image())


async def _test_artist_image():
    mb_route = respx.get(f"https://musicbrainz.org/ws/2/artist/{A1}").mock(return_value=httpx.Response(200, json={"relations": [
        {"type": "official homepage", "url": {"resource": "https://example.invalid/"}},
        {"type": "wikidata", "url": {"resource": "https://www.wikidata.org/wiki/Q42"}}]}))
    wd = respx.get("https://www.wikidata.org/w/api.php").mock(return_value=httpx.Response(200, json={"claims": {"P18": [
        {"mainsnak": {"datavalue": {"value": "Pale Harbor live 2019.jpg"}}}]}}))
    mb = MusicBrainzClient(interval=0.0)
    url = await mb.artist_image(A1)
    assert url == "https://commons.wikimedia.org/wiki/Special:FilePath/Pale_Harbor_live_2019.jpg?width=256"
    assert wd.calls[0].request.url.params["entity"] == "Q42" and wd.calls[0].request.url.params["property"] == "P18"
    assert mb_route.calls[0].request.headers["user-agent"] == USER_AGENT
    # a direct image relation wins and needs no Wikidata call
    respx.get(f"https://musicbrainz.org/ws/2/artist/{A2}").mock(return_value=httpx.Response(200, json={"relations": [
        {"type": "image", "url": {"resource": "https://commons.wikimedia.org/wiki/File:Glass%20Orchard.png"}}]}))
    assert (await mb.artist_image(A2)).endswith("Special:FilePath/Glass_Orchard.png?width=256")
    assert len(wd.calls) == 1
    # no relations at all: None
    respx.get(f"https://musicbrainz.org/ws/2/artist/{A3}").mock(return_value=httpx.Response(200, json={"relations": []}))
    assert await mb.artist_image(A3) is None
    await mb.aclose()


@respx.mock
def test_cover_art_archive_checks():
    asyncio.run(_test_caa())


async def _test_caa():
    front = f"https://coverartarchive.org/release-group/{RG[0]}/front-250"
    respx.head(front).mock(return_value=httpx.Response(404))
    respx.get(f"https://musicbrainz.org/ws/2/release-group/{RG[0]}").mock(return_value=httpx.Response(200, json={"releases": [
        {"id": "r1"}, {"id": "r2"}]}))
    respx.head("https://coverartarchive.org/release/r1/front-250").mock(return_value=httpx.Response(404))
    respx.head("https://coverartarchive.org/release/r2/front-250").mock(return_value=httpx.Response(307, headers={"location": "https://archive.invalid/x.jpg"}))
    respx.head("https://archive.invalid/x.jpg").mock(return_value=httpx.Response(200))
    mb = MusicBrainzClient(interval=0.0)
    assert await mb.release_group_cover(RG[0]) is None  # shallow: the archive has none for the group itself
    assert await mb.release_group_cover(RG[0], deep=True) == "https://coverartarchive.org/release/r2/front-250"
    respx.head(f"https://coverartarchive.org/release-group/{RG[1]}/front-250").mock(side_effect=httpx.ConnectError("x"))
    assert await mb.has_cover(f"https://coverartarchive.org/release-group/{RG[1]}/front-250") is False
    await mb.aclose()


def test_commons_helpers():
    assert commons_file_name("https://commons.wikimedia.org/wiki/File:A%20b.jpg") == "A b.jpg"
    assert commons_file_name("https://example.invalid/x.jpg") == ""
    assert commons_thumb("A b.jpg", 128) == "https://commons.wikimedia.org/wiki/Special:FilePath/A_b.jpg?width=128"


@respx.mock
def test_lidarr_library_parsing():
    asyncio.run(_test_lidarr_library())


async def _test_lidarr_library():
    respx.get("http://lidarr.test/api/v1/album").mock(return_value=httpx.Response(200, json=[
        {"foreignAlbumId": RG[0], "title": "T", "monitored": True, "statistics": {"trackFileCount": 4}, "artist": {"artistName": "X"}},
        {"title": "no id"}, {"foreignAlbumId": RG[1], "title": "U", "monitored": False, "artist": {}}]))
    respx.get("http://lidarr.test/api/v1/artist").mock(return_value=httpx.Response(200, json=[{"foreignArtistId": A1, "artistName": "X", "monitored": True}]))
    c = LidarrClient("http://lidarr.test", "k")
    lib = await c.library()
    assert [a["mbid"] for a in lib["albums"]] == [RG[0], RG[1]] and lib["albums"][0]["files"] == 4 and lib["albums"][1]["files"] == 0
    assert lib["artists"] == [{"mbid": A1, "name": "X", "monitored": True}]
    await c.aclose()
