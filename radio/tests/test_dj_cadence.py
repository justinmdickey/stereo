"""DJ cadence: a DJ item is inserted after every DJ_EVERY songs played."""

from __future__ import annotations

import httpx
import pytest
import respx

from stereo_radio.config import Settings
from stereo_radio.main import create_app
from fastapi.testclient import TestClient

from tests.conftest import AUTH

SUB = {"u": "user", "t": "tok", "s": "sig"}

SONGS = {
    "a1": {"id": "a1", "title": "Goodness", "artist": "Pinegrove", "album": "Cardinal", "genre": "indie folk", "duration": 300, "coverArt": "ca"},
    "a2": {"id": "a2", "title": "Song Two", "artist": "Two Artist", "album": "Alb2", "genre": "folk", "duration": 200, "coverArt": "cb"},
    "a3": {"id": "a3", "title": "Song Three", "artist": "Three Artist", "album": "Alb3", "genre": "folk", "duration": 210, "coverArt": "cc"},
    "a4": {"id": "a4", "title": "Song Four", "artist": "Four Artist", "album": "Alb4", "genre": "folk", "duration": 220, "coverArt": "cd"},
    "a5": {"id": "a5", "title": "Song Five", "artist": "Five Artist", "album": "Alb5", "genre": "folk", "duration": 230, "coverArt": "ce"},
    "a6": {"id": "a6", "title": "Song Six", "artist": "Six Artist", "album": "Alb6", "genre": "folk", "duration": 240, "coverArt": "cf"},
    "a7": {"id": "a7", "title": "Song Seven", "artist": "Seven Artist", "album": "Alb7", "genre": "folk", "duration": 250, "coverArt": "cg"},
    "a8": {"id": "a8", "title": "Song Eight", "artist": "Eight Artist", "album": "Alb8", "genre": "folk", "duration": 260, "coverArt": "ch"},
}

SIMILAR_IDS = ["a1", "a2", "a3", "a4", "a5", "a6", "a7", "a8"]


def _json(body: dict, status_code: int = 200) -> httpx.Response:
    return httpx.Response(status_code, json=body)


def _side_effect_getsong(request: httpx.Request) -> httpx.Response:
    sid = request.url.params["id"]
    song = SONGS.get(sid)
    if song is None:
        return _json({"subsonic-response": {"status": "failed"}})
    return _json({"subsonic-response": {"status": "ok", "song": song}})


def _side_effect_similar(request: httpx.Request) -> httpx.Response:
    return _json(
        [
            {"item_id": sid, "title": SONGS[sid]["title"], "author": SONGS[sid]["artist"], "album": "X", "distance": 0.5}
            for sid in SIMILAR_IDS
        ]
    )


def _side_effect_random(request: httpx.Request) -> httpx.Response:
    return _json({"subsonic-response": {"status": "ok", "randomSongs": {"song": list(SONGS.values())}}})


def _llm_dj(request: httpx.Request) -> httpx.Response:
    return _json(
        {
            "choices": [
                {
                    "message": {
                        "content": '{"text": "That was a good one. Here is another one to keep you company."}'
                    }
                }
            ]
        }
    )


def _tts(request: httpx.Request) -> httpx.Response:
    return httpx.Response(200, content=b"ID3-fake-mp3-bytes")


@pytest.fixture()
def cadence_client(tmp_path):
    settings = Settings(
        audiomuse_url="http://audiomuse.test",
        audiomuse_token=None,
        navidrome_url="http://navidrome.test",
        llm_url="http://llm.test/v1",
        llm_model="test-model",
        tts_url="http://tts.test/v1",
        tts_voice="am_michael",
        tts_format="mp3",
        station_token="test-token",
        data_dir=str(tmp_path),
        dj_every=2,  # DJ after every 2 songs
    )
    with TestClient(create_app(settings)) as c:
        yield c, settings


@respx.mock
def test_dj_every_two_songs(cadence_client):
    client, settings = cadence_client
    respx.get("http://audiomuse.test/api/similar_tracks").mock(side_effect=_side_effect_similar)
    respx.get("http://navidrome.test/rest/getSong").mock(side_effect=_side_effect_getsong)
    respx.get("http://navidrome.test/rest/getRandomSongs").mock(side_effect=_side_effect_random)
    respx.get("http://navidrome.test/rest/getStarred2").mock(
        return_value=_json({"subsonic-response": {"status": "ok", "starred2": {"song": [{"id": "a1"}]}}})
    )
    respx.post(f"{settings.llm_url}/chat/completions").mock(side_effect=_llm_dj)
    respx.post(f"{settings.tts_url}/audio/speech").mock(side_effect=_tts)

    station = client.post("/v1/stations", json={"seed_song_id": "a1", "subsonic": SUB}, headers=AUTH).json()
    sid = station["station_id"]

    # 4 songs requested with DJ_EVERY=2 -> two DJ items interleaved.
    resp = client.post(f"/v1/stations/{sid}/next", json={"count": 4, "subsonic": SUB}, headers=AUTH)
    assert resp.status_code == 200
    items = resp.json()["items"]
    types = [i["type"] for i in items]
    assert types == ["song", "song", "dj", "song", "song", "dj"]
    song_ids = [i["id"] for i in items if i["type"] == "song"]
    assert len(song_ids) == len(set(song_ids)) == 4

    for item in items:
        if item["type"] == "dj":
            assert item["text"]
            assert item["audio_url"].startswith(f"/v1/dj/{item['id']}.mp3")

    # Counter is consumed: next batch of 2 songs triggers exactly one DJ.
    resp = client.post(f"/v1/stations/{sid}/next", json={"count": 2, "subsonic": SUB}, headers=AUTH)
    types = [i["type"] for i in resp.json()["items"]]
    assert types == ["song", "song", "dj"]

    # And a 1-song batch alone produces no DJ.
    resp = client.post(f"/v1/stations/{sid}/next", json={"count": 1, "subsonic": SUB}, headers=AUTH)
    types = [i["type"] for i in resp.json()["items"]]
    assert types == ["song"]


@respx.mock
def test_dj_audio_file_served(cadence_client):
    client, settings = cadence_client
    respx.get("http://audiomuse.test/api/similar_tracks").mock(side_effect=_side_effect_similar)
    respx.get("http://navidrome.test/rest/getSong").mock(side_effect=_side_effect_getsong)
    respx.get("http://navidrome.test/rest/getRandomSongs").mock(side_effect=_side_effect_random)
    respx.post(f"{settings.llm_url}/chat/completions").mock(side_effect=_llm_dj)
    respx.post(f"{settings.tts_url}/audio/speech").mock(side_effect=_tts)

    sid = client.post("/v1/stations", json={"seed_song_id": "a1", "subsonic": SUB}, headers=AUTH).json()["station_id"]
    items = client.post(f"/v1/stations/{sid}/next", json={"count": 2, "subsonic": SUB}, headers=AUTH).json()["items"]
    dj_item = next(i for i in items if i["type"] == "dj")
    audio = client.get(dj_item["audio_url"], headers=AUTH)
    assert audio.status_code == 200
    assert audio.content == b"ID3-fake-mp3-bytes"
    assert audio.headers["content-type"] == "audio/mpeg"
    # A media player can fetch the clip by plain URL with ?token=.
    assert client.get(dj_item["audio_url"] + "?token=" + settings.station_token).status_code == 200
    assert client.get(dj_item["audio_url"] + "?token=wrong").status_code == 401


@respx.mock
def test_tts_failure_yields_text_only_dj(cadence_client):
    client, settings = cadence_client
    respx.get("http://audiomuse.test/api/similar_tracks").mock(side_effect=_side_effect_similar)
    respx.get("http://navidrome.test/rest/getSong").mock(side_effect=_side_effect_getsong)
    respx.get("http://navidrome.test/rest/getRandomSongs").mock(side_effect=_side_effect_random)
    respx.post(f"{settings.llm_url}/chat/completions").mock(side_effect=_llm_dj)
    respx.post(f"{settings.tts_url}/audio/speech").mock(return_value=httpx.Response(500, text="nope"))

    sid = client.post("/v1/stations", json={"seed_song_id": "a1", "subsonic": SUB}, headers=AUTH).json()["station_id"]
    items = client.post(f"/v1/stations/{sid}/next", json={"count": 2, "subsonic": SUB}, headers=AUTH).json()["items"]
    dj_item = next(i for i in items if i["type"] == "dj")
    assert dj_item["audio_url"] is None
    assert dj_item["text"]