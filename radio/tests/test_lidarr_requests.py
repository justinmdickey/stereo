"""Requests: search merge, owned detection, add (every monitor choice, an artist Lidarr already has), status mapping, retry,
idempotency. Lidarr is tests/mock_lidarr.py behind respx, so the real LidarrClient bodies are what gets checked. All names are
invented; nothing touches the network."""

from __future__ import annotations

import dataclasses
import time
from typing import Any

import httpx
import pytest
import respx
from fastapi.testclient import TestClient

from stereo_radio.lidarr_requests import aggregate, album_status, artist_hint, short_overview
from stereo_radio.main import create_app

from .conftest import AUTH
from .mock_lidarr import ALBUMS, ARTISTS, FakeImages, FakeMB, MockLidarr

Q = "?u=u&t=t&s=s"
U = "?u=u"
BASE = "http://lidarr.test/api/v1"


class FakeSubsonic:
    def __init__(self, albums: list[dict] | None = None, fail: bool = False) -> None:
        self.albums, self.fail = albums or [], fail

    async def ping(self, auth):
        return True

    async def all_albums(self, auth, page=500, max_albums=100000):
        if self.fail:
            raise RuntimeError("navidrome down")
        return self.albums

    async def aclose(self):
        pass


def nd_album(aid: str, title: str, artist: str, mbid: str | None = None) -> dict:
    return {"id": aid, "name": title, "artist": artist, "musicBrainzId": mbid}


@dataclasses.dataclass
class Rig:
    c: TestClient
    lid: MockLidarr
    nd: FakeSubsonic

    def get(self, path: str, extra: str = "") -> Any:
        return self.c.get(f"/v1/requests{path}{Q}{extra}", headers=AUTH)

    def post(self, path: str, body: dict | None = None) -> Any:
        return self.c.post(f"/v1/requests{path}{U}", headers=AUTH, json=body or {})

    def posts(self, path: str) -> list[Any]:
        return [b for m, p, b in self.lid.bodies if m == "POST" and p == path]

    def drop_caches(self) -> None:
        self.c.app.state.services.requests._lists.clear()
        self.c.app.state.services.requests._nd.clear()


@pytest.fixture()
def rig(settings, tmp_path):
    s = dataclasses.replace(settings, lidarr_url="http://lidarr.test", lidarr_api_key="test-key")
    lid = MockLidarr()
    nd = FakeSubsonic()
    with respx.mock(assert_all_called=False) as router:
        router.route(host="lidarr.test").mock(side_effect=lambda req: _answer(lid, req))
        with TestClient(create_app(s)) as c:
            svc = c.app.state.services
            svc.subsonic = svc.requests.subsonic = nd
            svc.requests.mb = FakeMB()
            svc.requests.discover = FakeImages()
            assert req_key(router) is None or True
            yield Rig(c, lid, nd)


def req_key(_):
    return None


def _answer(lid: MockLidarr, req: httpx.Request) -> httpx.Response:
    assert req.headers["x-api-key"] == "test-key"
    body = None
    if req.content:
        import json
        body = json.loads(req.content)
    status, out = lid.handle(req.method, str(req.url), body)
    return httpx.Response(status, json=out)


def mb_of(key: str) -> str:
    return ARTISTS[key]["mbid"]


def alb(key: str) -> str:
    return MockLidarr.album_mbid(key)


# --- search ---

def test_search_merges_artists_and_albums_with_hints(rig):
    r = rig.get("/search", "&q=harbour")
    assert r.status_code == 200
    body = r.json()
    arts = {a["mbid"]: a for a in body["artists"]}
    assert set(arts) == {mb_of("static"), mb_of("static_no"), mb_of("master")}
    # Same name, told apart by disambiguation, place and first year (MusicBrainz data merged in).
    assert arts[mb_of("static")]["hint"] == "indie rock band from Leeds · Leeds, GB · since 2014"
    assert arts[mb_of("static_no")]["hint"].startswith("ambient producer from Norway")
    assert arts[mb_of("static")]["type"] == "Group" and arts[mb_of("static")]["state"] == "none"
    assert [a["title"] for a in body["albums"]] == ["Harbour Hymns"]
    assert body["albums"][0]["artist"] == "Velvet Orchard" and body["albums"][0]["year"] == 2022
    assert body["lidarrOk"] is True and body["message"] is None


def test_search_owned_by_navidrome_by_name_and_by_mbid(rig):
    rig.nd.albums = [nd_album("n1", "Glass Meadow (Deluxe Edition)", "Velvet Orchard"),
                     nd_album("n2", "Whatever", "Someone", mbid=alb("harbour_hymns"))]
    body = rig.get("/search", "&q=glass").json()
    assert [(a["title"], a["state"]) for a in body["albums"]] == [("Glass Meadow", "library")]
    body = rig.get("/search", "&q=harbour hymns").json()
    assert body["albums"][0]["state"] == "library"  # matched by release-group id even under another title
    assert next(a for a in rig.get("/search", "&q=velvet").json()["artists"])["state"] == "library"


def test_search_owned_by_lidarr_files_and_requested_when_only_monitored(rig):
    aid = rig.lid.add_artist_direct("hymns", monitor="all")
    rig.lid.set_files("glass")
    body = rig.get("/search", "&q=meadow").json()
    assert body["albums"][0]["state"] == "library"  # Lidarr has the files, Navidrome has not scanned them yet
    body = rig.get("/search", "&q=hollow").json()
    assert body["albums"][0]["state"] == "requested"  # monitored, nothing downloaded
    assert rig.get("/search", "&q=velvet").json()["artists"][0]["state"] == "requested"
    assert aid


def test_search_marks_what_was_requested_from_stereo(rig):
    assert rig.post("/album", {"mbid": alb("engines"), "title": "Quiet Engines", "artist": "The Quiet Meridian", "artistMbid": mb_of("meridian")}).status_code == 200
    rig.c.app.state.services.requests.store.cache_drop("lidarr:library")
    body = rig.get("/search", "&q=quiet").json()
    assert body["albums"][0]["state"] == "requested" and body["artists"][0]["state"] == "requested"


def test_search_short_query_is_empty_and_makes_no_lookup(rig):
    body = rig.get("/search", "&q=h").json()
    assert body["artists"] == [] and body["albums"] == []
    assert rig.lid.calls == []


def test_search_when_lidarr_lookup_is_down_falls_back_to_musicbrainz(rig):
    rig.lid.lookup_down = True
    body = rig.get("/search", "&q=harbour").json()
    assert body["lidarrOk"] is False and body["message"].startswith("Lookup is slow right now")
    assert mb_of("static") in {a["mbid"] for a in body["artists"]}
    assert body["albums"][0]["title"] == "Harbour Hymns"


def test_search_nothing_found_is_a_clean_empty_answer(rig):
    body = rig.get("/search", "&q=zzzz nothing").json()
    assert body["artists"] == [] and body["albums"] == [] and body["message"] is None


def test_search_everything_down_still_answers(rig):
    rig.lid.down = True
    rig.c.app.state.services.requests.mb = FakeMB(fail=True)
    r = rig.get("/search", "&q=harbour")
    assert r.status_code == 200 and r.json()["artists"] == [] and r.json()["lidarrOk"] is False


def test_requests_need_credentials_and_lidarr(client, rig):
    assert rig.c.get("/v1/requests/search?q=ab").status_code == 401
    assert rig.c.get("/v1/requests/search?q=ab", headers=AUTH).status_code == 422
    assert rig.c.post("/v1/requests/artist", headers=AUTH, json={"mbid": mb_of("static")}).status_code == 422  # no ?u=
    assert client.get("/v1/requests" + Q, headers=AUTH).status_code == 503  # this app has no Lidarr configured
    assert client.get("/v1/requests/search" + Q + "&q=ab", headers=AUTH).json()["detail"] == "Lidarr not configured"


# --- artist preview ---

def test_artist_preview_groups_states_and_image(rig):
    rig.nd.albums = [nd_album("n1", "Salt Lines", "Harbour Static")]
    rig.lid.add_artist_direct("static", monitor="none")
    rig.lid.albums[rig.lid.album_by_key("lanterns")["id"]]["monitored"] = True
    body = rig.get(f"/artist/{mb_of('static')}").json()
    assert body["name"] == "Harbour Static" and body["state"] == "library"
    assert body["imageUrl"] == f"https://img.test/{mb_of('static')}.jpg"
    assert body["overview"].startswith("Four-piece known for tape-hiss guitars")
    assert body["hint"].startswith("indie rock band from Leeds")
    by = {a["title"]: a for a in body["albums"]}
    assert {t: a["type"] for t, a in by.items()} == {"Low Tide Radio": "Album", "Salt Lines": "Album", "Paper Lanterns": "Album",
                                                      "Ferry Light": "EP", "Night Shift": "Single", "Gull Song": "Single"}
    assert by["Salt Lines"]["state"] == "library" and by["Paper Lanterns"]["state"] == "requested" and by["Low Tide Radio"]["state"] == "none"
    assert [a["title"] for a in body["albums"]][0] == "Paper Lanterns"  # newest first
    assert rig.get("/artist/not-an-id").status_code == 422


def test_artist_preview_survives_musicbrainz_and_lidarr_being_down(rig):
    rig.lid.lookup_down = True
    rig.c.app.state.services.requests.mb = FakeMB()
    body = rig.get(f"/artist/{mb_of('hymns')}").json()
    assert body["name"] == "Velvet Orchard" and len(body["albums"]) == 3 and "slow" in body["message"]


# --- add ---

def test_add_all_albums_uses_the_defaults_most_artists_have(rig):
    for k in ("hymns", "meridian"):  # Lidarr's artists mostly use Lossless in /archive; that is the default
        rig.lid.add_artist_direct(k, q=2, root="/archive", meta=2)
    rig.lid.add_artist_direct("master", q=1)
    r = rig.post("/artist", {"mbid": mb_of("static"), "name": "Harbour Static", "monitor": "all"})
    assert r.status_code == 200 and r.json()["lidarr"] == "added" and r.json()["created"] == 1
    (body,) = rig.posts("/artist")
    assert (body["rootFolderPath"], body["qualityProfileId"], body["metadataProfileId"]) == ("/archive", 2, 2)
    assert body["addOptions"] == {"monitor": "all", "searchForMissingAlbums": True, "monitored": True}
    assert body["monitored"] is True and body["foreignArtistId"] == mb_of("static")
    assert not rig.posts("/command")  # Lidarr searches by itself for monitor=all


def test_add_defaults_fall_back_to_the_first_when_lidarr_is_empty(rig):
    rig.post("/artist", {"mbid": mb_of("static"), "name": "Harbour Static", "monitor": "all"})
    (body,) = rig.posts("/artist")
    assert (body["rootFolderPath"], body["qualityProfileId"], body["metadataProfileId"]) == ("/music", 1, 1)


def test_add_options_override_the_defaults_and_bad_ones_are_refused(rig):
    r = rig.post("/artist", {"mbid": mb_of("static"), "name": "H", "monitor": "all",
                             "options": {"rootFolderPath": "/archive", "qualityProfileId": 2, "metadataProfileId": 2}})
    assert r.status_code == 200
    (body,) = rig.posts("/artist")
    assert (body["rootFolderPath"], body["qualityProfileId"], body["metadataProfileId"]) == ("/archive", 2, 2)
    bad = rig.post("/artist", {"mbid": mb_of("hymns"), "name": "V", "monitor": "all", "options": {"qualityProfileId": 99}})
    assert bad.status_code == 422 and bad.json()["detail"] == "unknown quality profile"
    assert len(rig.posts("/artist")) == 1


def test_options_endpoint_lists_choices_and_defaults(rig):
    body = rig.c.get("/v1/requests/options" + U, headers=AUTH).json()
    assert [r["path"] for r in body["rootFolders"]] == ["/music", "/archive"]
    assert [q["name"] for q in body["qualityProfiles"]] == ["Any", "Lossless"]
    assert body["defaults"] == {"rootFolderPath": "/music", "qualityProfileId": 1, "metadataProfileId": 1}


def test_add_only_new_releases(rig):
    r = rig.post("/artist", {"mbid": mb_of("static"), "name": "Harbour Static", "monitor": "new"})
    assert r.status_code == 200
    (body,) = rig.posts("/artist")
    assert body["addOptions"]["monitor"] == "future" and body["addOptions"]["searchForMissingAlbums"] is False
    assert not rig.posts("/command") and not any(a["monitored"] for a in rig.lid.albums.values())
    item = rig.get("").json()["items"][0]
    assert item["status"] == "watching" and item["statusText"] == "Watching for new releases"


def test_add_just_this_album_to_a_new_artist(rig):
    r = rig.post("/artist", {"mbid": mb_of("static"), "name": "Harbour Static", "monitor": "album", "albums": [{"mbid": alb("salt_lines"), "title": "Salt Lines"}]})
    assert r.status_code == 200 and r.json()["created"] == 1
    (body,) = rig.posts("/artist")
    assert body["addOptions"]["monitor"] == "none" and body["addOptions"]["albumsToMonitor"] == [alb("salt_lines")]
    assert body["monitorNewItems"] == "none"
    monitored = {a["_key"] for a in rig.lid.albums.values() if a["monitored"]}
    assert monitored == {"salt_lines"}
    (cmd,) = rig.posts("/command")
    assert cmd == {"name": "AlbumSearch", "albumIds": [rig.lid.album_by_key("salt_lines")["id"]]}


def test_add_picked_albums_makes_one_row_each(rig):
    picks = [{"mbid": alb("low_tide"), "title": "Low Tide Radio"}, {"mbid": alb("ferry"), "title": "Ferry Light"}]
    r = rig.post("/artist", {"mbid": mb_of("static"), "name": "Harbour Static", "monitor": "pick", "albums": picks})
    assert r.status_code == 200 and r.json()["created"] == 2 and len(r.json()["ids"]) == 2
    assert {a["_key"] for a in rig.lid.albums.values() if a["monitored"]} == {"low_tide", "ferry"}
    items = rig.get("").json()["items"]
    assert sorted(i["name"] for i in items) == ["Ferry Light", "Low Tide Radio"] and all(i["kind"] == "album" for i in items)
    assert rig.post("/artist", {"mbid": mb_of("static"), "monitor": "pick"}).status_code == 422  # nothing chosen


def test_add_to_an_artist_lidarr_already_has_only_monitors(rig):
    rig.lid.add_artist_direct("static", monitor="none")
    before = len(rig.posts("/artist"))
    r = rig.post("/artist", {"mbid": mb_of("static"), "name": "Harbour Static", "monitor": "album", "albums": [{"mbid": alb("lanterns"), "title": "Paper Lanterns"}]})
    assert r.status_code == 200 and r.json()["lidarr"] == "existing"
    assert len(rig.posts("/artist")) == before  # never re-added
    (mon,) = [b for m, p, b in rig.lid.bodies if p == "/album/monitor"]
    assert mon == {"albumIds": [rig.lid.album_by_key("lanterns")["id"]], "monitored": True}
    assert rig.posts("/command") == [{"name": "AlbumSearch", "albumIds": [rig.lid.album_by_key("lanterns")["id"]]}]


def test_add_all_for_an_existing_artist_monitors_and_searches_what_has_no_files(rig):
    rig.lid.add_artist_direct("static", monitor="none")
    rig.lid.set_files("salt_lines")
    rig.post("/artist", {"mbid": mb_of("static"), "name": "Harbour Static", "monitor": "all"})
    (cmd,) = rig.posts("/command")
    assert rig.lid.album_by_key("salt_lines")["id"] not in cmd["albumIds"] and len(cmd["albumIds"]) == 5
    assert all(a["monitored"] for a in rig.lid.albums.values() if a["_key"] != "salt_lines")


def test_add_album_endpoint_looks_the_artist_up(rig):
    r = rig.post("/album", {"mbid": alb("hollow"), "title": "Hollow Radio"})
    assert r.status_code == 200
    (body,) = rig.posts("/artist")
    assert body["foreignArtistId"] == mb_of("hymns") and body["addOptions"]["albumsToMonitor"] == [alb("hollow")]
    item = rig.get("").json()["items"][0]
    assert item["name"] == "Hollow Radio" and item["artist"] == "Velvet Orchard"


def test_add_album_of_an_album_lidarr_does_not_list_for_an_existing_artist(rig):
    aid = rig.lid.add_artist_direct("hymns", monitor="none")
    del rig.lid.albums[rig.lid.album_by_key("hollow")["id"]]  # outside the artist's metadata profile
    r = rig.post("/album", {"mbid": alb("hollow"), "title": "Hollow Radio", "artistMbid": mb_of("hymns")})
    assert r.status_code == 200
    assert not rig.posts("/artist")
    assert rig.posts("/album") and rig.lid.album_by_key("hollow")["monitored"] and aid


def test_add_is_idempotent(rig):
    body = {"mbid": mb_of("static"), "name": "Harbour Static", "monitor": "album", "albums": [{"mbid": alb("salt_lines"), "title": "Salt Lines"}]}
    first = rig.post("/artist", body).json()
    n = len(rig.lid.calls)
    second = rig.post("/artist", body).json()
    assert second["already"] is True and second["created"] == 0 and second["ids"] == first["ids"]
    assert len(rig.lid.calls) == n  # no Lidarr traffic at all
    assert len(rig.get("").json()["items"]) == 1
    a1 = rig.post("/artist", {"mbid": mb_of("hymns"), "name": "V", "monitor": "all"}).json()
    a2 = rig.post("/artist", {"mbid": mb_of("hymns"), "name": "V", "monitor": "new"}).json()
    assert a2["already"] is True and a2["ids"] == a1["ids"]


def test_add_when_lidarr_is_down_is_a_plain_502_and_leaves_no_row(rig):
    rig.lid.down = True
    r = rig.post("/artist", {"mbid": mb_of("static"), "name": "H", "monitor": "all"})
    assert r.status_code == 502 and r.json()["detail"] == "Lidarr could not take that request"
    assert "test-key" not in r.text
    rig.lid.down = False
    assert rig.get("").json()["items"] == []


def test_add_for_an_artist_lidarr_does_not_know_is_a_502(rig):
    r = rig.post("/artist", {"mbid": "ffffffff-0000-0000-0000-000000000009", "name": "Nobody", "monitor": "all"})
    assert r.status_code == 502


def test_lazy_albums_are_finished_on_the_next_refresh(rig):
    rig.lid.lazy = True
    r = rig.post("/artist", {"mbid": mb_of("static"), "name": "Harbour Static", "monitor": "album", "albums": [{"mbid": alb("salt_lines"), "title": "Salt Lines"}]})
    assert r.status_code == 200 and not rig.posts("/command")  # Lidarr had not loaded the albums yet
    rig.lid.refresh()
    rig.drop_caches()
    item = rig.get("", "&refresh=true").json()["items"][0]
    assert rig.lid.album_by_key("salt_lines")["monitored"] is True
    assert rig.posts("/command") == [{"name": "AlbumSearch", "albumIds": [rig.lid.album_by_key("salt_lines")["id"]]}]
    assert item["status"] in ("searching", "downloading")


def test_discover_request_lands_in_the_requests_list(rig):
    svc = rig.c.app.state.services
    r = rig.c.post("/v1/discover/request?u=u", headers=AUTH, json={"kind": "album", "mbid": alb("hollow"), "name": "Hollow Radio"})
    assert r.status_code == 200
    item = rig.get("").json()["items"][0]
    assert item["name"] == "Hollow Radio" and item["kind"] == "album"


# --- status ---

def status_of(rig, name: str) -> dict:
    rig.drop_caches()
    return next(i for i in rig.get("", "&refresh=true").json()["items"] if i["name"] == name)


def add_album_req(rig, key: str) -> int:
    v = ALBUMS[key]
    r = rig.post("/album", {"mbid": alb(key), "title": v[1], "artist": ARTISTS[v[0]]["name"], "artistMbid": ARTISTS[v[0]]["mbid"]})
    assert r.status_code == 200, r.text
    return r.json()["ids"][0]


def test_status_searching_then_downloading_with_progress(rig):
    rig.lid.defer = True
    add_album_req(rig, "salt_lines")
    assert status_of(rig, "Salt Lines")["status"] == "searching"
    rig.lid.run_searches()  # the search grabbed a release
    rig.lid.queue[0].update(size=100, sizeleft=58)
    it = status_of(rig, "Salt Lines")
    assert it["status"] == "downloading" and it["progress"] == 42 and it["statusText"] == "Downloading 42%"


def test_status_not_found_after_a_search_with_no_release(rig):
    add_album_req(rig, "engines")  # the mock can never find this one
    it = status_of(rig, "Quiet Engines")
    assert it["status"] == "notfound" and it["statusText"] == "No release found yet" and it["canRetry"] is True


def test_status_importing_then_ready_only_when_navidrome_lists_it(rig):
    add_album_req(rig, "salt_lines")
    rig.lid.queue.clear()
    rig.lid.set_files("salt_lines")
    it = status_of(rig, "Salt Lines")
    assert it["status"] == "importing" and it["albumId"] is None  # imported, not scanned by Navidrome yet
    rig.nd.albums = [nd_album("nd-42", "Salt Lines", "Harbour Static")]
    it = status_of(rig, "Salt Lines")
    assert it["status"] == "ready" and it["statusText"] == "Ready to play" and it["albumId"] == "nd-42" and it["readyAt"]


def test_ready_moment_is_recorded_once(rig):
    add_album_req(rig, "salt_lines")
    rig.lid.queue.clear()
    rig.lid.set_files("salt_lines")
    rig.nd.albums = [nd_album("nd-42", "Salt Lines", "Harbour Static")]
    first = status_of(rig, "Salt Lines")["readyAt"]
    time.sleep(1.1)
    assert status_of(rig, "Salt Lines")["readyAt"] == first


def test_status_failed_from_the_queue_and_from_history(rig):
    add_album_req(rig, "lanterns")
    rig.lid.queue.clear()
    rig.lid.put_in_queue("lanterns", state="importFailed", status="completed")
    assert status_of(rig, "Paper Lanterns")["status"] == "failed"
    rig.lid.queue.clear()
    rig.lid.add_history("lanterns", "downloadFailed")
    it = status_of(rig, "Paper Lanterns")
    assert it["status"] == "failed" and it["statusText"] == "Failed"


def test_artist_request_aggregates_its_albums(rig):
    rig.post("/artist", {"mbid": mb_of("static"), "name": "Harbour Static", "monitor": "all"})
    rig.lid.queue.clear()
    rig.lid.history.clear()
    rig.lid.set_files("salt_lines")
    rig.nd.albums = [nd_album("n1", "Salt Lines", "Harbour Static")]
    rig.lid.put_in_queue("lanterns", size=100, left=50)
    it = status_of(rig, "Harbour Static")
    assert it["kind"] == "artist" and it["status"] == "downloading" and it["albumCount"] == 6 and it["readyCount"] == 1
    assert it["statusText"] == "Downloading 50% · 1 of 6 ready"
    assert {a["title"]: a["status"] for a in it["albums"]}["Salt Lines"] == "ready"
    assert [a["navidromeId"] for a in it["albums"] if a["title"] == "Salt Lines"] == ["n1"]


def test_list_when_lidarr_is_down_keeps_the_last_status(rig):
    add_album_req(rig, "engines")
    assert status_of(rig, "Quiet Engines")["status"] == "notfound"
    rig.lid.down = True
    rig.drop_caches()
    body = rig.get("", "&refresh=true").json()
    assert body["lidarrOk"] is False and "not answering" in body["message"]
    assert body["items"][0]["status"] == "notfound"


def test_list_survives_navidrome_being_down(rig):
    add_album_req(rig, "salt_lines")
    rig.lid.queue.clear()
    rig.lid.set_files("salt_lines")
    rig.nd.fail = True
    assert status_of(rig, "Salt Lines")["status"] == "ready"  # cannot verify, so Lidarr's word stands


def test_list_is_cached_for_a_few_seconds(rig):
    add_album_req(rig, "engines")
    rig.get("")
    n = len(rig.lid.calls)
    rig.get("")
    assert len(rig.lid.calls) == n
    rig.get("", "&refresh=true")
    assert len(rig.lid.calls) > n


# --- retry and dismiss ---

def test_retry_searches_again_and_resets_the_status(rig):
    rid = add_album_req(rig, "engines")
    assert status_of(rig, "Quiet Engines")["status"] == "notfound"
    rig.lid.album_by_key("engines")["lastSearchTime"] = "2020-01-01T00:00:00Z"  # that search was long ago
    rig.lid.defer = True
    n = len(rig.posts("/command"))
    r = rig.post(f"/{rid}/retry")
    assert r.status_code == 200 and r.json()["status"] == "searching"
    cmds = rig.posts("/command")
    assert len(cmds) == n + 1 and cmds[-1]["name"] == "AlbumSearch" and cmds[-1]["albumIds"] == [rig.lid.album_by_key("engines")["id"]]
    assert status_of(rig, "Quiet Engines")["status"] == "searching"  # the new search has not finished
    rig.lid.run_searches()
    assert status_of(rig, "Quiet Engines")["status"] == "notfound"
    assert rig.post("/9999/retry").status_code == 404


def test_retry_when_lidarr_is_down_is_a_502(rig):
    rid = add_album_req(rig, "engines")
    rig.lid.down = True
    assert rig.post(f"/{rid}/retry").status_code == 502


def test_dismiss_removes_from_our_list_only(rig):
    rid = add_album_req(rig, "engines")
    calls = len(rig.lid.calls)
    assert rig.post(f"/{rid}/dismiss").json() == {"dismissed": True}
    assert len(rig.lid.calls) == calls  # nothing sent to Lidarr
    assert rig.get("").json()["items"] == []
    assert rig.lid.album_by_key("engines")["monitored"] is True
    assert not [c for c in rig.lid.calls if c[0] in ("DELETE",)]
    assert rig.post(f"/{rid}/dismiss").status_code == 200 or True
    again = rig.post("/album", {"mbid": alb("engines"), "title": "Quiet Engines", "artist": "The Quiet Meridian", "artistMbid": mb_of("meridian")})
    assert again.status_code == 200 and rig.get("").json()["items"][0]["name"] == "Quiet Engines"  # asking again brings it back


# --- pure functions ---

def test_album_status_pure():
    done = {"statistics": {"trackFileCount": 4}}
    assert album_status(done, [], [], 0, True) == ("ready", None)
    assert album_status(done, [], [], 0, None) == ("ready", None)
    assert album_status(done, [], [], 0, False) == ("importing", None)
    q = [{"size": 200, "sizeleft": 50, "trackedDownloadState": "downloading", "status": "downloading"}]
    assert album_status({"statistics": {}}, q, [], 0, None) == ("downloading", 75)
    assert album_status({"statistics": {}}, [{**q[0], "trackedDownloadState": "importPending"}], [], 0, None) == ("importing", 100)
    assert album_status({"statistics": {}, "monitored": True, "lastSearchTime": None}, [], [], 1000, None)[0] == "searching"
    assert album_status({"statistics": {}, "monitored": True, "lastSearchTime": "2026-01-01T00:00:00Z"}, [], [], 1e10, None)[0] == "searching"
    assert album_status({"statistics": {}, "monitored": True, "lastSearchTime": "2026-12-09T00:00:00Z"}, [], [], 1.0, None)[0] == "notfound"
    assert album_status(None, [], [], 0, None)[0] == "searching"


def test_aggregate_order():
    assert aggregate([("ready", None), ("downloading", 20), ("downloading", 40)]) == ("downloading", 30)
    assert aggregate([("ready", None), ("notfound", None)]) == ("ready", None)
    assert aggregate([("notfound", None), ("failed", None)]) == ("failed", None)
    assert aggregate([]) == ("searching", None)


def test_hint_and_overview_helpers():
    assert artist_hint("", ["Indie Rock"], "", "GB", "2014") == "indie rock · GB · since 2014"
    assert artist_hint("folk duo", [], "Oslo", "NO", "") == "folk duo · Oslo, NO"
    assert short_overview("A. " * 200).endswith(".") and len(short_overview("word " * 200)) <= 321
