"""Naming an artist or a genre steers the station: the artist, artists like them, and the genre's songs."""

from __future__ import annotations

import json

import httpx
import respx

from tests.conftest import AUTH

SUB = {"u": "user", "t": "tok", "s": "sig"}

SONGS = {
    "w1": {"id": "w1", "title": "On the Road Again", "artist": "Willie Nelson", "genre": "Country", "duration": 150},
    "w2": {"id": "w2", "title": "Crazy", "artist": "Willie Nelson", "genre": "Country", "duration": 160},
    "w3": {"id": "w3", "title": "Getting Over You", "artist": "Willie Nelson, Bonnie Raitt", "genre": "Country", "duration": 200},
    "m1": {"id": "m1", "title": "Mama Tried", "artist": "Merle Haggard", "genre": "Country", "duration": 130},
    "m2": {"id": "m2", "title": "Okie from Muskogee", "artist": "Merle Haggard", "genre": "Country", "duration": 170},
    "k1": {"id": "k1", "title": "Ring of Fire", "artist": "Johnny Cash", "genre": "Country", "duration": 160},
    "k2": {"id": "k2", "title": "Hurt", "artist": "Johnny Cash", "genre": "Country", "duration": 210},
    "d1": {"id": "d1", "title": "Jolene", "artist": "Dolly Parton", "genre": "Country", "duration": 160},
    "e1": {"id": "e1", "title": "Divide", "artist": "Tigers Jaw", "genre": "Emo", "duration": 180},
}
TRACKS = {
    "Willie Nelson": ["w1", "w2"],
    "Merle Haggard": ["m1", "m2"],
    "Johnny Cash": ["k1", "k2"],
}


def _json(body, status=200):
    return httpx.Response(status, json=body)


def _get_song(req):
    return _json({"subsonic-response": {"status": "ok", "song": SONGS[req.url.params["id"]]}})


def _artist_tracks(req):
    a = req.url.params["artist"]
    return _json([{"item_id": i, "title": SONGS[i]["title"], "author": a} for i in TRACKS.get(a, [])])


def _similar_artists(req):
    return _json([
        {"artist": "Willie Nelson, Bonnie Raitt", "divergence": 0.1},  # a duet is not "another artist"
        {"artist": "Merle Haggard", "divergence": 0.2},
        {"artist": "Johnny Cash", "divergence": 0.3},
    ])


def _search3(req):
    q = req.url.params["query"].lower()
    hits = [{"id": "ar1", "name": "Willie Nelson"}] if "willie" in q else []
    return _json({"subsonic-response": {"status": "ok", "searchResult3": {"artist": hits}}})


def _mock_library(settings, llm_answer: dict):
    respx.get("http://navidrome.test/rest/getSong").mock(side_effect=_get_song)
    respx.get("http://navidrome.test/rest/search3").mock(side_effect=_search3)
    respx.get("http://navidrome.test/rest/getGenres").mock(return_value=_json({"subsonic-response": {"status": "ok", "genres": {"genre": [
        {"value": "Country", "songCount": 8}, {"value": "Alt-Country", "songCount": 1}, {"value": "Emo", "songCount": 1}]}}}))
    respx.get("http://navidrome.test/rest/getSongsByGenre").mock(side_effect=lambda r: _json({"subsonic-response": {"status": "ok", "songsByGenre": {
        "song": [s for s in SONGS.values() if s["genre"] == r.url.params["genre"]]}}}))
    respx.get("http://audiomuse.test/api/artist_tracks").mock(side_effect=_artist_tracks)
    respx.get("http://audiomuse.test/api/similar_artists").mock(side_effect=_similar_artists)
    respx.get("http://audiomuse.test/api/similar_tracks").mock(return_value=_json([]))
    respx.post("http://audiomuse.test/api/clap/search").mock(return_value=_json({"results": []}))
    respx.post(f"{settings.llm_url}/chat/completions").mock(
        return_value=_json({"choices": [{"message": {"content": json.dumps(llm_answer)}}]})
    )


@respx.mock
def test_artist_vibe_plays_artist_and_artists_like_them(client, settings):
    _mock_library(settings, {"vibe": "Willie and friends", "clap_query": "outlaw country", "artists": ["willie nelson", "Dolly Parton"]})
    resp = client.post("/v1/stations", json={"vibe": "willie nelson", "subsonic": SUB}, headers=AUTH)
    sid = resp.json()["station_id"]
    rules = client.get(f"/v1/stations/{sid}", headers=AUTH).json()["rules"]
    # Spelled as the library has it; the invented Dolly Parton is dropped.
    assert rules["include_artists"] == ["Willie Nelson"]
    assert rules["clap_query"] == "outlaw country"

    items = client.post(f"/v1/stations/{sid}/next", json={"count": 4, "subsonic": SUB}, headers=AUTH).json()["items"]
    songs = [i for i in items if i["type"] == "song"]
    artists = [s["artist"] for s in songs]
    assert "Willie Nelson" in artists
    assert {"Merle Haggard", "Johnny Cash"} & set(artists)
    assert "Willie Nelson, Bonnie Raitt" not in artists  # never offered as "like Willie"
    # No artist twice in a row.
    assert all(a != b for a, b in zip(artists, artists[1:]))
    assert any(s["reason"] == "if you like Willie Nelson" for s in songs)


@respx.mock
def test_genre_callin_maps_to_library_genres(client, settings):
    _mock_library(settings, {"reply": "Country it is.", "vibe": "country night", "genres": ["country"]})
    sid = client.post("/v1/stations", json={"subsonic": SUB, "seed_song_id": "e1"}, headers=AUTH).json()["station_id"]
    rules = client.post(f"/v1/stations/{sid}/callin", json={"text": "play some country", "subsonic": SUB}, headers=AUTH).json()["rules"]
    assert rules["genres"] == ["Alt-Country", "Country"]
    items = client.post(f"/v1/stations/{sid}/next", json={"count": 3, "subsonic": SUB}, headers=AUTH).json()["items"]
    songs = [i for i in items if i["type"] == "song"]
    assert songs and all(SONGS[s["id"]]["genre"] == "Country" for s in songs)


@respx.mock
def test_genre_station_never_leaves_the_genre(client, settings):
    """Sound-alikes and similar artists outside the asked genre are dropped, even if that means repeats."""
    _mock_library(settings, {"vibe": "house pop", "clap_query": "upbeat house pop", "genres": ["emo"]})
    # Sound-alikes and CLAP hits are all country; only the genre pool is emo.
    respx.get("http://audiomuse.test/api/similar_tracks").mock(return_value=_json([{"item_id": i} for i in ("w1", "m1", "k1", "d1")]))
    respx.post("http://audiomuse.test/api/clap/search").mock(return_value=_json({"results": [{"item_id": i} for i in ("w2", "m2", "k2")]}))
    sid = client.post("/v1/stations", json={"vibe": "emo", "subsonic": SUB}, headers=AUTH).json()["station_id"]
    for _ in range(2):
        items = client.post(f"/v1/stations/{sid}/next", json={"count": 3, "subsonic": SUB, "recently_played": ["w3"]}, headers=AUTH).json()["items"]
        songs = [i for i in items if i["type"] == "song"]
        # In-genre means tagged Emo or by a close relative of an Emo artist; Dolly is neither.
        assert all(SONGS[s["id"]]["genre"] == "Emo" or s["artist"] != "Dolly Parton" for s in songs)
        assert "Dolly Parton" not in {s["artist"] for s in songs}


def test_genre_tags_split():
    from stereo_radio.selection import genre_tags

    assert genre_tags("Pop; Dance") == {"pop", "dance"}
    assert genre_tags(None) == set()


@respx.mock
def test_genre_callin_does_not_pin_the_playing_artist(client, settings):
    _mock_library(settings, {"reply": "Emo night.", "vibe": "midwest emo", "genres": ["emo"], "artists": ["Willie Nelson"]})
    sid = client.post("/v1/stations", json={"subsonic": SUB, "seed_song_id": "e1"}, headers=AUTH).json()["station_id"]
    rules = client.post(f"/v1/stations/{sid}/callin", json={"text": "Midwest emo", "subsonic": SUB, "now_playing_id": "w1"}, headers=AUTH).json()["rules"]
    assert rules["include_artists"] == []
    assert rules["genres"] == ["Emo"]


@respx.mock
def test_named_genre_is_not_widened(client, settings):
    """"midwest emo" means Emo, not the Indie/Rock the model likes to add."""
    _mock_library(settings, {"reply": "Emo it is.", "vibe": "midwest emo", "genres": ["emo", "indie rock", "rock"], "mood_genres": ["indie"]})
    sid = client.post("/v1/stations", json={"subsonic": SUB, "seed_song_id": "e1"}, headers=AUTH).json()["station_id"]
    rules = client.post(f"/v1/stations/{sid}/callin", json={"text": "Midwest emo", "subsonic": SUB}, headers=AUTH).json()["rules"]
    assert rules["genres"] == ["Emo"]


@respx.mock
def test_blank_station_falls_back_to_random_songs(client, settings):
    """No favourites, no vibe: the real getRandomSongs shape ("randomSongs"/"song") fills the station."""
    _mock_library(settings, {})
    respx.get("http://navidrome.test/rest/getStarred2").mock(return_value=_json({"subsonic-response": {"status": "ok", "starred2": {}}}))
    respx.get("http://navidrome.test/rest/getRandomSongs").mock(
        return_value=_json({"subsonic-response": {"status": "ok", "randomSongs": {"song": list(SONGS.values())}}})
    )
    sid = client.post("/v1/stations", json={"subsonic": SUB}, headers=AUTH).json()["station_id"]
    items = client.post(f"/v1/stations/{sid}/next", json={"count": 3, "subsonic": SUB}, headers=AUTH).json()["items"]
    assert len([i for i in items if i["type"] == "song"]) == 3


@respx.mock
def test_multi_genre_song_counts_for_every_genre(client, settings):
    """A song tagged Rock + Emo (OpenSubsonic "genres") belongs on an emo station even if "genre" says Rock."""
    multi = {"id": "x1", "title": "Both", "artist": "Somebody", "genre": "Rock", "genres": [{"name": "Rock"}, {"name": "Emo"}], "duration": 200}
    SONGS["x1"] = multi
    try:
        _mock_library(settings, {"vibe": "emo", "genres": ["emo"]})
        respx.get("http://audiomuse.test/api/similar_tracks").mock(return_value=_json([{"item_id": "x1"}]))
        respx.get("http://navidrome.test/rest/getSongsByGenre").mock(return_value=_json({"subsonic-response": {"status": "ok", "songsByGenre": {}}}))
        sid = client.post("/v1/stations", json={"vibe": "emo", "subsonic": SUB, "seed_song_id": "e1"}, headers=AUTH).json()["station_id"]
        client.post(f"/v1/stations/{sid}/callin", json={"text": "more like this", "subsonic": SUB, "now_playing_id": "e1"}, headers=AUTH)
        items = client.post(f"/v1/stations/{sid}/next", json={"count": 1, "subsonic": SUB, "recently_played": ["e1"]}, headers=AUTH).json()["items"]
        assert [i["id"] for i in items if i["type"] == "song"] == ["x1"]
    finally:
        SONGS.pop("x1")


@respx.mock
def test_genre_station_borrows_close_kin_of_genre_artists(client, settings):
    """Only Tigers Jaw is tagged Emo; artists closest to them count as in-genre, unrelated ones don't."""
    _mock_library(settings, {"vibe": "emo", "genres": ["emo"]})
    # Dolly Parton sounds alike but isn't kin of any emo artist: never picked.
    respx.post("http://audiomuse.test/api/clap/search").mock(return_value=_json({"results": [{"item_id": "d1"}]}))
    sid = client.post("/v1/stations", json={"vibe": "emo", "subsonic": SUB}, headers=AUTH).json()["station_id"]
    items = client.post(f"/v1/stations/{sid}/next", json={"count": 4, "subsonic": SUB}, headers=AUTH).json()["items"]
    artists = {i["artist"] for i in items if i["type"] == "song"}
    assert "Tigers Jaw" in artists
    assert artists & {"Merle Haggard", "Johnny Cash"}
    assert "Dolly Parton" not in artists


@respx.mock
def test_genre_station_plays_scene_artists_whatever_their_tags(client, settings):
    """Most emo bands are tagged Rock: the LLM's scene list (kept only if in the library) fills the station."""
    lib = {
        "mf1": {"id": "mf1", "title": "Never Meant", "artist": "American Football", "genre": "Rock", "duration": 260},
        "mf2": {"id": "mf2", "title": "Honestly?", "artist": "American Football", "genre": "Rock", "duration": 340},
        "mn1": {"id": "mn1", "title": "Gloria", "artist": "Mineral", "genre": "Alternative", "duration": 300},
        "gk1": {"id": "gk1", "title": "Holiday", "artist": "The Get Up Kids", "genre": "Pop Punk", "duration": 200},
    }
    SONGS.update(lib)
    try:
        _mock_library(settings, {"vibe": "midwest emo", "clap_query": "twinkly emo", "genres": ["emo"],
                                 "scene_artists": ["American Football", "Mineral", "The Get Up Kids", "Cap'n Jazz"]})
        in_lib = {"american football": "AF", "mineral": "MN", "the get up kids": "GK", "dolly parton": "DP"}
        albums = {"AF": ["mf1", "mf2"], "MN": ["mn1"], "GK": ["gk1"], "DP": ["d1"]}

        def search3(req):
            q = req.url.params["query"].lower()
            hits = [{"id": i, "name": n} for n, i in [(k.title().replace("The Get Up Kids", "The Get Up Kids"), v) for k, v in in_lib.items()] if n.lower() == q]
            return _json({"subsonic-response": {"status": "ok", "searchResult3": {"artist": hits}}})

        respx.get("http://navidrome.test/rest/search3").mock(side_effect=search3)
        respx.get("http://navidrome.test/rest/getArtist").mock(side_effect=lambda r: _json({"subsonic-response": {"status": "ok", "artist": {"album": [{"id": "al-" + r.url.params["id"]}]}}}))
        respx.get("http://navidrome.test/rest/getAlbum").mock(side_effect=lambda r: _json({"subsonic-response": {"status": "ok", "album": {"song": [SONGS[i] for i in albums[r.url.params["id"][3:]]]}}}))
        respx.get("http://audiomuse.test/api/similar_artists").mock(return_value=_json([]))  # AudioMuse doesn't know them

        sid = client.post("/v1/stations", json={"vibe": "midwest emo", "subsonic": SUB}, headers=AUTH).json()["station_id"]
        rules = client.get(f"/v1/stations/{sid}", headers=AUTH).json()["rules"]
        assert "Cap'n Jazz" not in rules["scene_artists"]  # not in the library
        artists = set()
        for _ in range(3):
            items = client.post(f"/v1/stations/{sid}/next", json={"count": 4, "subsonic": SUB}, headers=AUTH).json()["items"]
            artists |= {i["artist"] for i in items if i.get("type", "song") == "song" and i.get("artist")}
        assert {"American Football", "Mineral", "The Get Up Kids"} <= artists
    finally:
        for k in lib:
            SONGS.pop(k, None)
