"""Auth enforcement."""

from __future__ import annotations

import httpx
import respx

from tests.conftest import TEST_TOKEN


def test_healthz_needs_no_auth(client):
    resp = client.get("/healthz")
    assert resp.status_code == 200
    assert resp.json() == {"ok": True}


def test_endpoints_require_bearer_token(client):
    assert client.post("/v1/stations", json={"subsonic": {"u": "a", "t": "b", "s": "c"}}).status_code == 401
    assert client.get("/v1/stations/doesnotexist").status_code == 401
    assert client.post("/v1/stations/x/next", json={"subsonic": {"u": "a", "t": "b", "s": "c"}}).status_code == 401
    assert client.post("/v1/stations/x/callin", json={"text": "hi", "subsonic": {"u": "a", "t": "b", "s": "c"}}).status_code == 401
    assert client.post("/v1/stations/x/feedback", json={"song_id": "s", "action": "liked"}).status_code == 401
    assert client.get("/v1/dj/whatever.mp3").status_code == 401


def test_wrong_token_rejected(client):
    resp = client.post(
        "/v1/stations",
        json={"subsonic": {"u": "a", "t": "b", "s": "c"}},
        headers={"Authorization": "Bearer nope"},
    )
    assert resp.status_code == 401


def test_correct_token_accepted(client):
    # No upstream mocks needed: with a vibe set, no starred lookup happens.
    resp = client.post(
        "/v1/stations",
        json={"vibe": "cozy", "subsonic": {"u": "a", "t": "b", "s": "c"}},
        headers={"Authorization": f"Bearer {TEST_TOKEN}"},
    )
    assert resp.status_code == 200
    assert resp.json()["vibe"] == "cozy"

@respx.mock
def test_navidrome_signin_accepted_instead_of_token(client, settings):
    ping = respx.get(f"{settings.navidrome_url}/rest/ping").mock(
        side_effect=lambda r: httpx.Response(
            200, json={"subsonic-response": {"status": "ok" if r.url.params["t"] == "good" else "failed"}}
        )
    )
    ok = client.post("/v1/stations?u=me&t=good&s=salt", json={"vibe": "cozy", "subsonic": {"u": "me", "t": "good", "s": "salt"}})
    assert ok.status_code == 200
    # Cached: a second call with the same params does not ping again.
    sid = ok.json()["station_id"]
    assert client.get(f"/v1/stations/{sid}?u=me&t=good&s=salt").status_code == 200
    assert ping.call_count == 1
    assert client.get(f"/v1/stations/{sid}?u=me&t=bad&s=salt").status_code == 401
