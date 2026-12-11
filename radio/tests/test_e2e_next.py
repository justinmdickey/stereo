"""End-to-end /next with every upstream mocked by respx (no real calls)."""

from __future__ import annotations

import httpx
import respx

from tests.conftest import AUTH

SUB = {"u": "user", "t": "tok", "s": "sig"}

LIBRARY = {
    "seed": {"id": "seed", "title": "Goodness", "artist": "Pinegrove", "album": "Cardinal", "genre": "indie folk", "duration": 301, "coverArt": "cover-seed"},
    "t1": {"id": "t1", "title": "Mountain Moved", "artist": "Moving Mountains", "album": "Walking on a Ghost", "genre": "post rock", "duration": 400, "coverArt": "c1"},
    "t2": {"id": "t2", "title": "Slow Dust", "artist": "This Will Destroy You", "album": "Tunnel Blanket", "genre": "post rock", "duration": 410, "coverArt": "c2"},
    "t3": {"id": "t3", "title": "Cello Song", "artist": "Nick Drake", "album": "Five Leaves Left", "genre": "folk", "duration": 250, "coverArt": "c3"},
    "t4": {"id": "t4", "title": "Rhire", "artist": "Pinegrove", "album": "Ephphrasis", "genre": "indie folk", "duration": 260, "coverArt": "c4"},
    "t5": {"id": "t5", "title": "Ambling Alp", "artist": "Yeasayer", "album": "Odd Blood", "genre": "indie", "duration": 270, "coverArt": "c5"},
    "t6": {"id": "t6", "title": "Sunk", "artist": "Beach House", "album": "Bloom", "genre": "dream pop", "duration": 280, "coverArt": "c6"},
}

SIMILAR = ["t1", "t2", "t3", "t4", "t5", "t6"]


def _json(body, status_code=200):
    return httpx.Response(status_code, json=body)


def _get_song(request: httpx.Request) -> httpx.Response:
    sid = request.url.params["id"]
    song = LIBRARY.get(sid)
    if song is None:
        return _json({"subsonic-response": {"status": "failed", "error": {"message": "not found"}}})
    return _json({"subsonic-response": {"status": "ok", "song": song}})


def _similar(request: httpx.Request) -> httpx.Response:
    return _json(
        [
            {"item_id": sid, "title": LIBRARY[sid]["title"], "author": LIBRARY[sid]["artist"], "album": LIBRARY[sid]["album"], "distance": 0.4}
            for sid in SIMILAR
        ]
    )


def _random(request: httpx.Request) -> httpx.Response:
    return _json({"subsonic-response": {"status": "ok", "randomSongs": {"song": list(LIBRARY.values())}}})


def _starred(request: httpx.Request) -> httpx.Response:
    return _json({"subsonic-response": {"status": "ok", "starred2": {"song": [LIBRARY["seed"]]}}})


def _llm(request: httpx.Request) -> httpx.Response:
    return _json(
        {"choices": [{"message": {"content": '{"text": "Pinegrove keeps us company. Next up, something from the same shelf."}'}}]}
    )


def _tts(request: httpx.Request) -> httpx.Response:
    return httpx.Response(200, content=b"FAKEMP3")


@respx.mock
def test_end_to_end_next(client, settings):
    respx.get("http://navidrome.test/rest/getStarred2").mock(side_effect=_starred)
    respx.get("http://audiomuse.test/api/similar_tracks").mock(side_effect=_similar)
    respx.get("http://navidrome.test/rest/getSong").mock(side_effect=_get_song)
    respx.get("http://navidrome.test/rest/getRandomSongs").mock(side_effect=_random)
    respx.post(f"{settings.llm_url}/chat/completions").mock(side_effect=_llm)
    respx.post(f"{settings.tts_url}/audio/speech").mock(side_effect=_tts)

    # 1) Create station with no seed and no vibe -> random starred song seeds it.
    resp = client.post("/v1/stations", json={"subsonic": SUB}, headers=AUTH)
    assert resp.status_code == 200
    station_id = resp.json()["station_id"]

    # 2) /next with 5 songs; DJ_EVERY=4 -> one DJ after the 4th song.
    resp = client.post(
        f"/v1/stations/{station_id}/next",
        json={"count": 5, "subsonic": SUB, "recently_played": []},
        headers=AUTH,
    )
    assert resp.status_code == 200
    items = resp.json()["items"]
    types = [i["type"] for i in items]
    assert types == ["song", "song", "song", "song", "dj", "song"]

    songs = [i for i in items if i["type"] == "song"]
    assert len(songs) == 5
    ids = [s["id"] for s in songs]
    assert len(set(ids)) == 5  # no duplicates
    for s in songs:
        assert s["title"] and s["artist"]
        assert s["reason"]  # every pick has a human reason
        assert s["durationSec"] is not None
        assert s["coverArt"] is not None

    dj_item = next(i for i in items if i["type"] == "dj")
    assert dj_item["text"]
    assert dj_item["audio_url"] == f"/v1/dj/{dj_item['id']}.mp3"

    # 3) DJ audio is served back.
    audio = client.get(dj_item["audio_url"], headers=AUTH)
    assert audio.status_code == 200
    assert audio.content == b"FAKEMP3"

    # 4) Feedback endpoints all return 204.
    for action in ("played", "skipped", "liked", "disliked"):
        resp = client.post(
            f"/v1/stations/{station_id}/feedback",
            json={"song_id": "t1", "action": action},
            headers=AUTH,
        )
        assert resp.status_code == 204

    # 5) Station state reflects history and rules.
    state = client.get(f"/v1/stations/{station_id}", headers=AUTH).json()
    assert state["station_id"] == station_id
    kinds = [h["type"] for h in state["recent_history"]]
    assert "song" in kinds and "dj" in kinds
    assert state["rules"]["energy"] == "same"

    # 6) Skipped song is excluded from the following batch.
    resp = client.post(
        f"/v1/stations/{station_id}/next",
        json={"count": 3, "subsonic": SUB},
        headers=AUTH,
    )
    assert resp.status_code == 200
    assert all(i["type"] == "song" and i["id"] != "t1" for i in resp.json()["items"])


@respx.mock
def test_next_without_seeds_still_works(client, settings):
    """Everything upstream fails: the request must not crash."""
    respx.get("http://navidrome.test/rest/getStarred2").mock(return_value=httpx.Response(503))
    respx.get("http://navidrome.test/rest/getRandomSongs").mock(return_value=httpx.Response(503))
    respx.get("http://audiomuse.test/api/similar_tracks").mock(return_value=httpx.Response(503))
    respx.post("http://audiomuse.test/api/clap/search").mock(return_value=httpx.Response(503))
    resp = client.post("/v1/stations", json={"vibe": "lofi", "subsonic": SUB}, headers=AUTH)
    assert resp.status_code == 200
    station_id = resp.json()["station_id"]
    resp = client.post(f"/v1/stations/{station_id}/next", json={"count": 2, "subsonic": SUB}, headers=AUTH)
    assert resp.status_code == 200
    assert resp.json()["items"] == []