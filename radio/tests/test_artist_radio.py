"""Artist / album / playlist radio through the API, every upstream faked with respx."""

from __future__ import annotations

import json
import sqlite3

import httpx
import respx

from stereo_radio.store import Store
from tests.conftest import AUTH

SUB = {"u": "user", "t": "tok", "s": "sig"}
NAV = "http://navidrome.test/rest"
AM = "http://audiomuse.test/api"


def song(sid, title, artist, album, year=2004, genre="Rock"):
    return {"id": sid, "title": title, "artist": artist, "album": album, "year": year, "genre": genre,
            "duration": 200, "coverArt": f"c-{sid}"}


KILLERS = [
    song("k1", "Mr. Brightside", "The Killers", "Hot Fuss"),
    song("k2", "Somebody Told Me", "The Killers", "Hot Fuss"),
    song("k3", "All These Things That I've Done", "The Killers", "Hot Fuss"),
    song("k4", "Jenny Was a Friend of Mine", "The Killers", "Hot Fuss"),
    song("k5", "When You Were Young", "The Killers", "Sam's Town", 2006),
    song("k6", "Bones", "The Killers", "Sam's Town", 2006),
    song("k7", "Read My Mind", "The Killers", "Sam's Town", 2006),
    song("k8", "For Reasons Unknown", "The Killers", "Sam's Town", 2006),
]
NEIGHBOURS = [song(f"n{i}", f"Neighbour song {i}", f"Band {i}", f"LP {i}", 2005) for i in range(1, 25)]
BRAVERY = [song(f"b{i}", f"Bravery song {i}", "The Bravery", "The Bravery", 2005) for i in range(1, 4)]
OTHERS = [song("f1", "Everlong", "Foo Fighters", "TCATS", 1997), song("f2", "Best of You", "Foo Fighters", "IYITW", 2005),
          song("w1", "Buddy Holly", "Weezer", "Blue", 1994), song("w2", "Say It Ain't So", "Weezer", "Blue", 1994),
          song("g1", "Dig", "Incubus", "Make Yourself", 1999)]
LIB = {s["id"]: s for s in [*KILLERS, *NEIGHBOURS, *BRAVERY, *OTHERS]}
ALBUMS = {"al1": ("Hot Fuss", "The Killers", KILLERS[:4]), "al2": ("Sam's Town", "The Killers", KILLERS[4:])}
HOME = {s["id"] for s in KILLERS}


def ok(body):
    return httpx.Response(200, json={"subsonic-response": {"status": "ok", **body}})


def mock_world(similar_requests=None, popular=None):
    def get_artist(req):
        if req.url.params["id"] != "ar1":
            return httpx.Response(200, json={"subsonic-response": {"status": "failed"}})
        return ok({"artist": {"id": "ar1", "name": "The Killers", "album": [{"id": "al1"}, {"id": "al2"}]}})

    def get_album(req):
        aid = req.url.params["id"]
        if aid not in ALBUMS:
            return httpx.Response(200, json={"subsonic-response": {"status": "failed"}})
        name, artist, songs = ALBUMS[aid]
        return ok({"album": {"id": aid, "name": name, "artist": artist, "song": songs}})

    def get_playlist(req):
        entry = [LIB[i] for i in ("k1", "f1", "f2", "w1", "w2", "g1")]
        return ok({"playlist": {"id": "pl1", "name": "Road trip", "entry": entry}})

    def similar_tracks(req):
        if similar_requests is not None:
            similar_requests.append(req.url.params["item_id"])
        return httpx.Response(200, json=[{"item_id": s["id"], "title": s["title"], "author": s["artist"]} for s in NEIGHBOURS])

    def artist_tracks(req):
        if req.url.params["artist"] == "The Bravery":
            return httpx.Response(200, json=[{"item_id": s["id"], "title": s["title"], "author": s["artist"]} for s in BRAVERY])
        return httpx.Response(200, json=[])

    respx.get(f"{NAV}/getArtist").mock(side_effect=get_artist)
    respx.get(f"{NAV}/getAlbum").mock(side_effect=get_album)
    respx.get(f"{NAV}/getPlaylist").mock(side_effect=get_playlist)
    respx.get(f"{NAV}/getArtistInfo2").mock(return_value=ok({"artistInfo2": {"similarArtist": [{"id": "ar9", "name": "The Bravery"}]}}))
    respx.get(f"{NAV}/getSong").mock(side_effect=lambda r: ok({"song": LIB[r.url.params["id"]]}) if r.url.params["id"] in LIB
                                     else httpx.Response(200, json={"subsonic-response": {"status": "failed"}}))
    respx.get(f"{NAV}/getRandomSongs").mock(return_value=ok({"randomSongs": {"song": NEIGHBOURS}}))
    respx.get(f"{NAV}/getSongsByGenre").mock(return_value=ok({"songsByGenre": {"song": NEIGHBOURS[10:16]}}))
    respx.get(f"{AM}/similar_tracks").mock(side_effect=similar_tracks)
    respx.get(f"{AM}/artist_tracks").mock(side_effect=artist_tracks)
    respx.get(f"{AM}/similar_artists").mock(return_value=httpx.Response(200, json=[]))


def seed_popularity(client):
    kb = client.app.state.services.kb
    kb._db.execute("INSERT OR REPLACE INTO kb_artists (key, name, mbid, in_library) VALUES ('the killers', 'The Killers', 'mb-k', 1)")
    kb._db.execute("INSERT OR REPLACE INTO kb_popular (mbid, fetched_at, body) VALUES ('mb-k', 9999999999, ?)", (json.dumps({
        "albums": [], "songs": [{"name": "Mr. Brightside", "album": "Hot Fuss", "listens": 1000},
                                {"name": "Somebody Told Me (Remastered)", "album": "Hot Fuss", "listens": 250}]}),))
    kb._db.commit()


def create(client, seed):
    r = client.post("/v1/stations", json={"seed": seed, "subsonic": SUB}, headers=AUTH)
    assert r.status_code == 200, r.text
    return r.json()


def pull(client, sid, rounds, count=5, recently=None):
    songs = []
    for _ in range(rounds):
        r = client.post(f"/v1/stations/{sid}/next", json={"count": count, "subsonic": SUB}, headers=AUTH)
        assert r.status_code == 200
        songs += [i for i in r.json()["items"] if i["type"] == "song"]
    return songs


def home_flags(songs, home=HOME):
    return [s["id"] in home for s in songs]


@respx.mock
def test_artist_station_title_source_and_mix(client):
    mock_world()
    seed_popularity(client)
    body = create(client, {"type": "artist", "id": "ar1"})
    assert body["title"] == "The Killers Radio"
    assert body["source"] == {"type": "artist", "id": "ar1", "name": "The Killers", "home_artists": ["The Killers"], "song_count": 8}
    sid = body["station_id"]

    songs = pull(client, sid, rounds=4, count=5)  # 20 songs
    ids = [s["id"] for s in songs]
    assert len(ids) == len(set(ids))  # no repeats
    flags = home_flags(songs)
    assert flags[0] is True  # opens with the artist
    assert not any(a and b for a, b in zip(flags, flags[1:]))  # never back to back
    share = sum(flags) / len(flags)
    assert 0.15 <= share <= 0.34  # about 1 in 4-5
    # Neighbours are real neighbours (sound-alikes / similar artists), not the source artist.
    assert all(s["artist"] != "The Killers" for s in songs if s["id"] not in HOME)
    assert any(s["artist"] == "The Bravery" for s in songs)  # similar artist from getArtistInfo2
    assert all(s["reason"] for s in songs)

    state = client.get(f"/v1/stations/{sid}", headers=AUTH).json()
    assert state["title"] == "The Killers Radio" and state["source"]["song_count"] == 8


@respx.mock
def test_popular_songs_get_weight(client):
    mock_world()
    seed_popularity(client)
    sid = create(client, {"type": "artist", "id": "ar1"})["station_id"]
    weights = client.app.state.services.store.get_source(sid)["weights"]
    assert weights["k1"] == 7.0 and weights["k2"] == 4.0 and "k8" not in weights


@respx.mock
def test_neighbours_rotate_through_several_seeds(client):
    seen = []
    mock_world(similar_requests=seen)
    sid = create(client, {"type": "artist", "id": "ar1"})["station_id"]
    pull(client, sid, rounds=3, count=4)
    assert len(set(seen)) >= 3 and set(seen) <= HOME


@respx.mock
def test_album_station(client):
    mock_world()
    body = create(client, {"type": "album", "id": "al1"})
    assert body["title"] == "Hot Fuss Radio"
    assert body["source"]["home_artists"] == ["The Killers"] and body["source"]["song_count"] == 4
    songs = pull(client, body["station_id"], rounds=3, count=5)
    flags = home_flags(songs, home={"k1", "k2", "k3", "k4"})
    assert flags[0] and not any(a and b for a, b in zip(flags, flags[1:]))
    ids = [s["id"] for s in songs]
    assert len(ids) == len(set(ids))


@respx.mock
def test_playlist_station_leans_on_its_artists(client):
    mock_world()
    body = create(client, {"type": "playlist", "id": "pl1"})
    assert body["title"] == "Road trip Radio"
    assert body["source"]["home_artists"][0] in ("Foo Fighters", "Weezer")
    assert body["source"]["song_count"] == 6
    songs = pull(client, body["station_id"], rounds=3, count=5)
    flags = home_flags(songs, home={"k1", "f1", "f2", "w1", "w2", "g1"})
    assert flags[0] and not any(a and b for a, b in zip(flags, flags[1:]))


@respx.mock
def test_feedback_steers_neighbours_and_home(client):
    seen = []
    mock_world(similar_requests=seen)
    sid = create(client, {"type": "artist", "id": "ar1"})["station_id"]
    first = pull(client, sid, rounds=1, count=5)
    neighbour = next(s["id"] for s in first if s["id"] not in HOME)
    home_skipped = first[0]["id"]
    liked = next(f"n{i}" for i in range(24, 0, -1) if f"n{i}" != neighbour)
    for sid_, act in ((neighbour, "disliked"), (home_skipped, "skipped"), (liked, "liked")):
        assert client.post(f"/v1/stations/{sid}/feedback", json={"song_id": sid_, "action": act}, headers=AUTH).status_code == 204
    more = pull(client, sid, rounds=4, count=5)
    ids = {s["id"] for s in more}
    assert neighbour not in ids and home_skipped not in ids
    assert liked in seen  # the liked song became a seed for the neighbours


@respx.mock
def test_source_not_found_and_legacy_unchanged(client):
    mock_world()
    r = client.post("/v1/stations", json={"seed": {"type": "artist", "id": "nope"}, "subsonic": SUB}, headers=AUTH)
    assert r.status_code == 404
    r = client.post("/v1/stations", json={"seed": {"type": "label", "id": "x"}, "subsonic": SUB}, headers=AUTH)
    assert r.status_code == 422
    legacy = client.post("/v1/stations", json={"seed_song_id": "k1", "subsonic": SUB}, headers=AUTH).json()
    assert legacy["title"] is None and legacy["source"] is None and legacy["vibe"] is None
    songs = pull(client, legacy["station_id"], rounds=1, count=3)
    assert len(songs) == 3


@respx.mock
def test_source_exhausted_allows_repeats_not_back_to_back(client):
    mock_world()
    sid = create(client, {"type": "album", "id": "al1"})["station_id"]  # 4 home songs
    songs = pull(client, sid, rounds=8, count=5)  # 40 songs: home must recycle
    home_ids = [s["id"] for s in songs if s["id"] in {"k1", "k2", "k3", "k4"}]
    assert len(home_ids) > 4
    assert all(a != b for a, b in zip(home_ids, home_ids[1:]))


def test_store_migrates_an_old_database(tmp_path):
    path = str(tmp_path / "old.db")
    db = sqlite3.connect(path)
    db.execute("CREATE TABLE stations (id TEXT PRIMARY KEY, vibe TEXT, rules TEXT NOT NULL DEFAULT '{}', seed_song_id TEXT, "
               "songs_since_dj INTEGER NOT NULL DEFAULT 0, downweights TEXT NOT NULL DEFAULT '{}', created_at REAL NOT NULL)")
    db.execute("INSERT INTO stations (id, vibe, created_at) VALUES ('old1', 'lofi', 1)")
    db.commit()
    db.close()
    store = Store(path)
    Store(path).close()  # a second start is a no-op
    assert store.get_station("old1")["title"] is None and store.get_source("old1") is None
    sid = store.create_station(None, "s1", title="X Radio", source={"type": "album", "id": "a", "song_ids": []})
    assert store.get_source(sid)["type"] == "album"
