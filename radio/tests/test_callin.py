"""Call-in rule merging with a mocked LLM (valid and invalid answers)."""

from __future__ import annotations

import json

import respx

from tests.conftest import AUTH
from stereo_radio.config import Settings

SUB = {"u": "user", "t": "tok", "s": "sig"}


def llm_answer(content: str) -> dict:
    return {"choices": [{"message": {"content": content}}]}


def make_station(client) -> str:
    resp = client.post("/v1/stations", json={"vibe": "chill evening", "subsonic": SUB}, headers=AUTH)
    return resp.json()["station_id"]


@respx.mock
def test_callin_merges_rules(client, settings: Settings):
    respx.post(f"{settings.llm_url}/chat/completions").mock(
        return_value=_resp(
            llm_answer(
                json.dumps(
                    {
                        "reply": "Pinegrove it is, and no hip hop tonight.",
                        "vibe": "warm mellow indie folk vibes",
                        "clap_query": "warm mellow indie folk, acoustic guitar",
                        "exclude_genres": ["hip hop"],
                        "energy": "lower",
                    }
                )
            )
        )
    )
    station_id = make_station(client)
    resp = client.post(
        f"/v1/stations/{station_id}/callin",
        json={"text": "more like Pinegrove, no hip hop tonight", "subsonic": SUB},
        headers=AUTH,
    )
    assert resp.status_code == 200
    body = resp.json()
    assert "Pinegrove" in body["reply"]
    assert body["vibe"] == "warm mellow indie folk vibes"
    rules = body["rules"]
    assert rules["clap_query"] == "warm mellow indie folk, acoustic guitar"
    assert rules["exclude_genres"] == ["hip hop"]
    assert rules["energy"] == "lower"

    # Second call-in: later wins for clap_query, exclusions accumulate.
    respx.post(f"{settings.llm_url}/chat/completions").mock(
        return_value=_resp(
            llm_answer(
                json.dumps(
                    {
                        "reply": "Picking it up!",
                        "vibe": "upbeat but not rowdy",
                        "clap_query": "upbeat indie pop, bright synths",
                        "exclude_genres": ["heavy metal"],
                        "exclude_artists": ["Bad Apple", "Garth Brooks"],
                        "include_artists": ["Dua Lipa"],
                        "energy": "higher",
                    }
                )
            )
        )
    )
    resp = client.post(
        f"/v1/stations/{station_id}/callin",
        json={"text": "actually pick it up, and no more bad apple", "subsonic": SUB},
        headers=AUTH,
    )
    rules = resp.json()["rules"]
    assert rules["clap_query"] == "upbeat indie pop, bright synths"  # later wins
    assert set(rules["exclude_genres"]) == {"hip hop", "heavy metal"}  # accumulates
    assert rules["exclude_artists"] == ["Bad Apple"]  # invented names dropped
    assert rules["include_artists"] == []
    assert rules["energy"] == "higher"

    # State reflects the merged rules.
    state = client.get(f"/v1/stations/{station_id}", headers=AUTH).json()
    assert state["rules"]["clap_query"] == "upbeat indie pop, bright synths"
    assert state["vibe"] == "upbeat but not rowdy"


@respx.mock
def test_callin_invalid_llm_answer_is_graceful(client, settings: Settings):
    route = respx.post(f"{settings.llm_url}/chat/completions").mock(
        return_value=_resp(llm_answer("Sorry, I cannot help with that. not-json"))
    )
    station_id = make_station(client)
    resp = client.post(
        f"/v1/stations/{station_id}/callin",
        json={"text": "more like Pinegrove", "subsonic": SUB},
        headers=AUTH,
    )
    assert resp.status_code == 200
    body = resp.json()
    # Canned reply, no rule changes, vibe unchanged.
    assert body["reply"]
    assert body["vibe"] == "chill evening"
    assert body["rules"] == {
        "clap_query": "chill evening",  # the starting vibe is the first CLAP search
        "include_artists": [],
        "genres": [],
        "scene_artists": [],
        "exclude_artists": [],
        "exclude_genres": [],
        "energy": "same",
    }
    assert route.called


@respx.mock
def test_callin_llm_http_error_is_graceful(client, settings: Settings):
    respx.post(f"{settings.llm_url}/chat/completions").mock(return_value=_resp("", status_code=500))
    station_id = make_station(client)
    resp = client.post(
        f"/v1/stations/{station_id}/callin",
        json={"text": "whatever", "subsonic": SUB},
        headers=AUTH,
    )
    assert resp.status_code == 200
    assert resp.json()["reply"]


def _resp(body: dict | str, status_code: int = 200):
    import httpx

    if isinstance(body, str):
        return httpx.Response(status_code, text=body)
    return httpx.Response(status_code, json=body)


@respx.mock
def test_less_like_this_targets_now_playing(client, settings: Settings):
    import httpx

    song = {"id": "w1", "title": "Getting Over You", "artist": "Willie Nelson, Bonnie Raitt", "album": "A", "genre": "country", "duration": 200}
    respx.get("http://navidrome.test/rest/getSong").mock(
        return_value=httpx.Response(200, json={"subsonic-response": {"status": "ok", "song": song}})
    )
    llm = respx.post(f"{settings.llm_url}/chat/completions").mock(
        return_value=_resp(llm_answer(json.dumps({"reply": "Moving on.", "vibe": "something else", "exclude_artists": ["Willie Nelson", "Dolly Parton"]})))
    )
    sid = make_station(client)
    resp = client.post(
        f"/v1/stations/{sid}/callin",
        json={"text": "Less like this", "subsonic": SUB, "now_playing_id": "w1"},
        headers=AUTH,
    )
    assert resp.status_code == 200
    # The LLM was told what "this" is.
    assert "Getting Over You by Willie Nelson, Bonnie Raitt" in llm.calls.last.request.content.decode()
    rules = resp.json()["rules"]
    # Lead artist excluded (from the chip and the LLM); an invented name is still dropped.
    assert rules["exclude_artists"] == ["Willie Nelson"]


def test_artist_key_groups_duets():
    from stereo_radio.selection import artist_key, lead_artist

    assert artist_key("Willie Nelson, Bonnie Raitt") == "willie nelson"
    assert artist_key("Willie Nelson Featuring Francine Reed") == "willie nelson"
    assert artist_key("Willie Nelson & Sinéad O'Connor") == "willie nelson"
    assert artist_key("Simon & Garfunkel") == "simon"  # consistent, if blunt
    assert artist_key("Dixie Chicks") == "dixie chicks"
    assert lead_artist("Willie Nelson, Bonnie Raitt") == "Willie Nelson"
