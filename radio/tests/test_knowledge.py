"""The knowledge index: library crawl, MusicBrainz tags with votes, ListenBrainz neighbours, and their use."""

from __future__ import annotations

import asyncio
import json

import httpx
import respx

from stereo_radio.knowledge import LB_SIMILAR_URL, MB_URL, Knowledge, tag_matches
from tests.conftest import AUTH

SUB = {"u": "user", "t": "tok", "s": "sig"}


def test_tag_matches():
    assert tag_matches("midwest emo", "emo")
    assert tag_matches("emo", "Emo")
    assert tag_matches("dance pop", "pop")
    assert not tag_matches("pop punk", "pop")
    assert not tag_matches("emo rap", "rap rock")


def _mb_search(req):
    q = req.url.params["query"]
    hits = {"artist:\"Mineral\"": [{"id": "mb-mineral", "name": "Mineral", "score": 100}],
            "artist:\"Tyler Childers\"": [{"id": "mb-tyler", "name": "Tyler Childers", "score": 100}]}.get(q, [])
    return httpx.Response(200, json={"artists": hits})


TAGS = {
    "mb-af": [{"name": "emo", "count": 12}, {"name": "midwest emo", "count": 9}, {"name": "math rock", "count": 3}],
    "mb-mineral": [{"name": "emo", "count": 8}, {"name": "indie rock", "count": 2}],
    "mb-tyler": [{"name": "country", "count": 10}, {"name": "americana", "count": 6}, {"name": "emo", "count": 1}],
}


def _mb_artist(req):
    mbid = req.url.path.rsplit("/", 1)[-1]
    return httpx.Response(200, json={"id": mbid, "tags": TAGS.get(mbid, []), "genres": []})


def _lb(req):
    mbid = req.url.params["artist_mbids"]
    rows = {"mb-af": [{"name": "Mineral", "score": 500}, {"name": "Cap'n Jazz", "score": 400}, {"name": "Tyler Childers", "score": 10}]}.get(mbid, [])
    return httpx.Response(200, json=rows)


@respx.mock
def test_enrichment_builds_weighted_tags_and_neighbours(tmp_path):
    respx.get(f"{MB_URL}/artist").mock(side_effect=_mb_search)
    respx.get(url__regex=rf"{MB_URL}/artist/.+").mock(side_effect=_mb_artist)
    respx.get(LB_SIMILAR_URL).mock(side_effect=_lb)

    async def run():
        kb = Knowledge(str(tmp_path / "kb.db"), mb_interval=0)
        kb.upsert_library([
            {"name": "American Football", "musicBrainzId": "mb-af"},  # MBID straight from the file tags
            {"name": "Mineral"},  # found by name
            {"name": "Tyler Childers"},
            {"name": "Some Bedroom Project"},  # MusicBrainz doesn't know it
        ])
        while await kb.enrich_one():
            pass
        return kb

    kb = asyncio.run(run())
    st = kb.status()
    assert st["artists"] == 4 and st["with_mbid"] == 3 and st["mbid_from_tags"] == 1 and st["unmatched"] == 1
    assert kb.tags_of("American Football")["midwest emo"] == 0.75  # 9 of the top tag's 12 votes
    emo = kb.artists_in_genres(["Emo"])
    assert set(emo) == {"american football", "mineral"}  # Tyler's single "emo" vote is noise (0.1 < 0.3)
    # Neighbours are kept only when they are in the library.
    assert [n for n, _ in kb.similar_in_library("American Football")] == ["Mineral", "Tyler Childers"]


@respx.mock
def test_genre_station_plays_musicbrainz_tagged_artists(client, settings):
    """Mineral is tagged Rock in the files, but MusicBrainz voters call it emo, so an emo station plays it."""
    songs = {
        "mn1": {"id": "mn1", "title": "Gloria", "artist": "Mineral", "genre": "Rock", "duration": 300},
        "mn2": {"id": "mn2", "title": "Five, Eight and Ten", "artist": "Mineral", "genre": "Rock", "duration": 280},
        "ty1": {"id": "ty1", "title": "Feathered Indians", "artist": "Tyler Childers", "genre": "Rock", "duration": 240},
        "be1": {"id": "be1", "title": "Lua", "artist": "Bright Eyes", "genre": "Emo", "duration": 270},
    }
    respx.get("http://navidrome.test/rest/getGenres").mock(return_value=httpx.Response(200, json={"subsonic-response": {
        "status": "ok", "genres": {"genre": [{"value": "Emo", "songCount": 1}, {"value": "Rock", "songCount": 3}]}}}))
    respx.get("http://navidrome.test/rest/getSongsByGenre").mock(side_effect=lambda r: httpx.Response(200, json={"subsonic-response": {
        "status": "ok", "songsByGenre": {"song": [s for s in songs.values() if s["genre"] == r.url.params["genre"]]}}}))
    respx.get("http://navidrome.test/rest/search3").mock(side_effect=lambda r: httpx.Response(200, json={"subsonic-response": {
        "status": "ok", "searchResult3": {"artist": [{"id": "ar-" + n, "name": n} for n in ("Mineral", "Tyler Childers", "Bright Eyes")
                                                      if n.lower() == r.url.params["query"].lower()]}}}))
    respx.get("http://navidrome.test/rest/getArtist").mock(side_effect=lambda r: httpx.Response(200, json={"subsonic-response": {
        "status": "ok", "artist": {"album": [{"id": "al-" + r.url.params["id"][3:]}]}}}))
    respx.get("http://navidrome.test/rest/getAlbum").mock(side_effect=lambda r: httpx.Response(200, json={"subsonic-response": {
        "status": "ok", "album": {"song": [s for s in songs.values() if s["artist"] == r.url.params["id"][3:]]}}}))
    respx.get("http://navidrome.test/rest/getArtists").mock(return_value=httpx.Response(200, json={"subsonic-response": {
        "status": "ok", "artists": {"index": [{"name": "M", "artist": [{"id": "x", "name": "Mineral"}]}]}}}))
    respx.post(f"{settings.llm_url}/chat/completions").mock(return_value=httpx.Response(200, json={"choices": [{"message": {
        "content": json.dumps({"vibe": "emo", "clap_query": "emo", "genres": ["emo"], "scene_artists": []})}}]}))

    services = client.app.state.services
    services.kb.upsert_library([{"name": "Mineral"}, {"name": "Tyler Childers"}, {"name": "Bright Eyes"}])
    services.kb._db.executescript(
        "INSERT INTO kb_tags VALUES ('mineral','emo',1.0,8,'musicbrainz');"
        "INSERT INTO kb_tags VALUES ('tyler childers','country',1.0,10,'musicbrainz');"
        "INSERT INTO kb_tags VALUES ('tyler childers','emo',0.1,1,'musicbrainz');"
    )

    sid = client.post("/v1/stations", json={"vibe": "emo", "subsonic": SUB}, headers=AUTH).json()["station_id"]
    artists = set()
    for _ in range(3):
        items = client.post(f"/v1/stations/{sid}/next", json={"count": 3, "subsonic": SUB}, headers=AUTH).json()["items"]
        artists |= {i.get("artist") for i in items if i.get("artist")}
    assert "Mineral" in artists
    assert "Tyler Childers" not in artists
    assert client.get("/v1/knowledge", headers=AUTH).json()["tagged"] == 2



@respx.mock
def test_scene_fit_keeps_only_artists_the_model_rates_as_fitting(client, settings):
    """With a known library, scene artists come from a separate 0-10 fit call, so a famous misfit is dropped."""
    songs = {
        "cx1": {"id": "cx1", "title": "Von dutch", "artist": "Charli XCX", "genre": "Pop", "duration": 160},
        "qn1": {"id": "qn1", "title": "Bohemian Rhapsody", "artist": "Queen", "genre": "Pop", "duration": 350},
    }
    respx.get("http://navidrome.test/rest/getGenres").mock(return_value=httpx.Response(200, json={"subsonic-response": {
        "status": "ok", "genres": {"genre": [{"value": "Pop", "songCount": 2}]}}}))
    respx.get("http://navidrome.test/rest/getSongsByGenre").mock(return_value=httpx.Response(200, json={"subsonic-response": {
        "status": "ok", "songsByGenre": {"song": []}}}))
    respx.get("http://navidrome.test/rest/search3").mock(side_effect=lambda r: httpx.Response(200, json={"subsonic-response": {
        "status": "ok", "searchResult3": {"artist": [{"id": "ar-" + n, "name": n} for n in ("Charli XCX", "Queen")
                                                      if n.lower() == r.url.params["query"].lower()]}}}))
    respx.get("http://navidrome.test/rest/getArtist").mock(side_effect=lambda r: httpx.Response(200, json={"subsonic-response": {
        "status": "ok", "artist": {"album": [{"id": "al-" + r.url.params["id"][3:]}]}}}))
    respx.get("http://navidrome.test/rest/getAlbum").mock(side_effect=lambda r: httpx.Response(200, json={"subsonic-response": {
        "status": "ok", "album": {"song": [s for s in songs.values() if s["artist"] == r.url.params["id"][3:]]}}}))
    respx.get("http://navidrome.test/rest/getArtists").mock(return_value=httpx.Response(200, json={"subsonic-response": {
        "status": "ok", "artists": {"index": []}}}))

    def llm(req):
        system = json.loads(req.content)["messages"][0]["content"]
        if system.startswith("You judge which artists"):
            body = {"Charli XCX": 9, "Queen": 2}
        else:  # the interpreter pads its own list with a misfit
            body = {"vibe": "house pop", "clap_query": "house pop", "genres": ["house pop"], "scene_artists": ["Queen", "Charli XCX"]}
        return httpx.Response(200, json={"choices": [{"message": {"content": json.dumps(body)}}]})

    respx.post(f"{settings.llm_url}/chat/completions").mock(side_effect=llm)
    client.app.state.services.kb.upsert_library([{"name": "Charli XCX"}, {"name": "Queen"}])

    sid = client.post("/v1/stations", json={"vibe": "house pop", "subsonic": SUB}, headers=AUTH).json()["station_id"]
    artists = set()
    for _ in range(3):
        items = client.post(f"/v1/stations/{sid}/next", json={"count": 3, "subsonic": SUB}, headers=AUTH).json()["items"]
        artists |= {i.get("artist") for i in items if i.get("artist")}
    assert "Charli XCX" in artists
    assert "Queen" not in artists


@respx.mock
def test_popularity_ranks_albums_and_caches(tmp_path):
    from stereo_radio.knowledge import LB_POPULAR_URL

    albums = respx.get(f"{LB_POPULAR_URL}/top-release-groups-for-artist/mb-tj").mock(return_value=httpx.Response(200, json=[
        {"release_group": {"name": "Tigers Jaw"}, "release_group_mbid": "rg1", "total_listen_count": 781595},
        {"release_group": {"name": "Charmer"}, "release_group_mbid": "rg2", "total_listen_count": 414359},
    ]))
    respx.get(f"{LB_POPULAR_URL}/top-recordings-for-artist/mb-tj").mock(return_value=httpx.Response(200, json=[
        {"recording_name": "Plane vs Tank vs Submarine", "release_name": "Tigers Jaw", "total_listen_count": 140971},
    ]))

    async def run():
        kb = Knowledge(str(tmp_path / "kb.db"), mb_interval=0)
        kb.upsert_library([{"name": "Tigers Jaw", "musicBrainzId": "mb-tj"}])
        assert await kb.popularity("Tigers Jaw", None, None) is None  # no token, no lookup
        first = await kb.popularity("Tigers Jaw", None, "tok")
        second = await kb.popularity("Tigers Jaw", None, "tok")
        return first, second

    first, second = asyncio.run(run())
    assert [a["name"] for a in first["albums"]] == ["Tigers Jaw", "Charmer"]
    assert first["songs"][0] == {"name": "Plane vs Tank vs Submarine", "album": "Tigers Jaw", "listens": 140971}
    assert second == first and albums.call_count == 1  # served from the week-long cache
    assert albums.calls[0].request.headers["Authorization"] == "Token tok"


@respx.mock
def test_library_popularity_collects_artists_and_albums(tmp_path):
    from stereo_radio.knowledge import LB_POPULAR_URL

    respx.post(f"{LB_POPULAR_URL}/artist").mock(return_value=httpx.Response(200, json=[
        {"artist_mbid": "mb-tj", "total_listen_count": 1811244}, {"artist_mbid": "mb-cx", "total_listen_count": 9000000}]))
    respx.get(url__regex=rf"{LB_POPULAR_URL}/top-release-groups-for-artist/.+").mock(side_effect=lambda r: httpx.Response(200, json=[
        {"release_group": {"name": "BRAT" if r.url.path.endswith("mb-cx") else "Charmer"}, "total_listen_count": 5}]))
    respx.get(url__regex=rf"{LB_POPULAR_URL}/top-recordings-for-artist/.+").mock(return_value=httpx.Response(200, json=[]))

    async def run():
        kb = Knowledge(str(tmp_path / "kb.db"), mb_interval=0)
        kb.upsert_library([{"name": "Tigers Jaw", "musicBrainzId": "mb-tj"}, {"name": "Charli XCX", "musicBrainzId": "mb-cx"},
                           {"name": "Bedroom Project"}])
        await kb.warm_popularity("tok", gap=0)
        return kb.library_popularity()

    pop = asyncio.run(run())
    assert pop["artists"] == {"Tigers Jaw": 1811244, "Charli XCX": 9000000}
    assert {(a["artist"], a["name"]) for a in pop["albums"]} == {("Tigers Jaw", "Charmer"), ("Charli XCX", "BRAT")}
