"""AI playlist drafts: tool loop, id validation, deterministic fallback, custom endpoint pass-through, key redaction.

Everything is made up (Artist A.., Song n); the LLM is a scripted fake or a respx-mocked endpoint."""

from __future__ import annotations

import json
import logging

import httpx
import respx

from stereo_radio.clients.llm import LLMError
from tests.conftest import AUTH

SUB = {"u": "user", "t": "tok", "s": "sig"}
NAV = "http://navidrome.test/rest"
AM = "http://audiomuse.test"

# artist -> songs (id, title, genre, year)
LIB = {
    "Artist A": [("a1", "Song One", "Indie", 2004), ("a2", "Song Two", "Indie", 2005), ("a3", "Song Three", "Indie", 2006)],
    "Artist B": [("b1", "Song Four", "Rock", 2001), ("b2", "Song Five", "Rock", 2002)],
    "Artist C": [("c1", "Song Six", "Pop", 2010), ("c2", "Song Seven", "Pop", 2011)],
}
ROWS = {}
for artist, songs in LIB.items():
    for sid, title, genre, year in songs:
        ROWS[sid] = {"id": sid, "title": title, "artist": artist, "album": f"{artist} LP", "genre": genre, "year": year,
                     "duration": 200, "coverArt": f"al-{sid}"}
ARTISTS = {name: {"id": f"ar-{i}", "name": name, "albumCount": 1} for i, name in enumerate(LIB)}


def nav_router(calls: list | None = None):
    def handler(request: httpx.Request) -> httpx.Response:
        op = request.url.path.rsplit("/", 1)[-1]
        q = dict(request.url.params)
        if calls is not None:
            calls.append((op, q))
        body: dict = {"status": "ok"}
        if op == "search3":
            query = q.get("query", "").lower()
            if q.get("artistCount") not in (None, "0"):
                body["searchResult3"] = {"artist": [a for n, a in ARTISTS.items() if query in n.lower()]}
            else:
                body["searchResult3"] = {"song": [r for r in ROWS.values() if query in r["title"].lower() or query in r["artist"].lower()]}
        elif op == "getArtist":
            name = next(n for n, a in ARTISTS.items() if a["id"] == q["id"])
            body["artist"] = {"id": q["id"], "name": name, "album": [{"id": f"al-{name}"}]}
        elif op == "getAlbum":
            name = q["id"][3:]
            body["album"] = {"id": q["id"], "song": [ROWS[s[0]] for s in LIB[name]]}
        elif op == "getSong":
            if q["id"] not in ROWS:
                return httpx.Response(200, json={"subsonic-response": {"status": "failed", "error": {"code": 70, "message": "not found"}}})
            body["song"] = ROWS[q["id"]]
        elif op == "getSongsByGenre":
            body["songsByGenre"] = {"song": [r for r in ROWS.values() if r["genre"].lower() == q["genre"].lower()]}
        elif op == "getGenres":
            body["genres"] = {"genre": [{"value": "Indie", "songCount": 3}, {"value": "Rock", "songCount": 2}]}
        elif op == "getAlbumList2":
            body["albumList2"] = {"album": [{"id": "al-Artist B"}]}
        elif op == "getStarred2":
            body["starred2"] = {"song": [ROWS["c1"]]}
        elif op == "getRandomSongs":
            body["randomSongs"] = {"song": list(ROWS.values())}
        return httpx.Response(200, json={"subsonic-response": body})

    return handler


class FakeLLM:
    """Scripted replies, one per chat turn; records the messages it was given."""

    def __init__(self, replies: list):
        self.replies = list(replies)
        self.seen: list[list[dict]] = []

    async def chat_messages(self, messages, json_mode=True, temperature=0.6):
        self.seen.append([dict(m) for m in messages])
        if not self.replies:
            raise LLMError("fake: no more replies")
        r = self.replies.pop(0)
        if isinstance(r, Exception):
            raise r
        return r if isinstance(r, str) else json.dumps(r)

    def redact(self, text):
        return text

    async def aclose(self):
        pass


def use_fake(client, replies):
    fake = FakeLLM(replies)
    client.app.state.services.llm = fake
    return fake


def draft(client, **body):
    body.setdefault("subsonic", SUB)
    return client.post("/v1/playlists/draft", json=body, headers=AUTH)


def ids(resp):
    return [s["id"] for s in resp.json()["songs"]]


@respx.mock
def test_tool_loop_grounds_and_returns_reasons(client):
    calls = []
    respx.route(host="navidrome.test").mock(side_effect=nav_router(calls))
    fake = use_fake(client, [
        {"calls": [{"tool": "songs_by_genre", "args": {"genre": "Indie"}}, {"tool": "songs_by_artist", "args": {"artist": "Artist B"}}]},
        {"final": {"title": "Sunny Drive", "songs": [{"id": "a1", "reason": "bright"}, {"id": "b1", "reason": "driving"}, {"id": "a2", "reason": "warm"}]}},
    ])
    resp = draft(client, prompt="upbeat indie for a drive", length={"songs": 3})
    assert resp.status_code == 200, resp.text
    body = resp.json()
    assert body["source"] == "llm" and body["title"] == "Sunny Drive" and body["warning"] is None
    assert ids(resp) == ["a1", "b1", "a2"]
    assert body["songs"][0]["reason"] == "bright" and body["songs"][0]["coverArt"] == "al-a1" and body["totalSec"] == 600
    # the second turn carried the tool results, ids visible to the model
    assert "a1 | Song One | Artist A" in fake.seen[1][-1]["content"]
    assert any(op == "getSongsByGenre" for op, _ in calls)
    # nothing is written to Navidrome
    assert not any(op in ("createPlaylist", "updatePlaylist") for op, _ in calls)


@respx.mock
def test_invented_and_duplicate_ids_are_dropped_and_unseen_ids_checked(client):
    calls = []
    respx.route(host="navidrome.test").mock(side_effect=nav_router(calls))
    use_fake(client, [
        {"final": {"title": "T", "songs": [
            {"id": "a1", "reason": "x"}, {"id": "a1", "reason": "dup"}, {"id": "zzz", "reason": "invented"},
            {"id": "b1", "reason": "y"}, {"id": "c1", "reason": "never shown by a tool, but real"}]}},
    ])
    resp = draft(client, prompt="whatever", length={"songs": 3})
    assert resp.status_code == 200
    assert ids(resp) == ["a1", "b1", "c1"]  # zzz gone, dup gone, c1 confirmed with getSong
    assert [op for op, q in calls if q.get("id") == "zzz"] == ["getSong"]  # asked Navidrome, which said no


@respx.mock
def test_same_song_under_two_ids_is_deduped(client):
    ROWS["a1b"] = {**ROWS["a1"], "id": "a1b"}
    try:
        respx.route(host="navidrome.test").mock(side_effect=nav_router())
        use_fake(client, [{"final": {"title": "T", "songs": [{"id": "a1"}, {"id": "a1b"}, {"id": "b1"}, {"id": "b2"}]}}])
        resp = draft(client, prompt="p", length={"songs": 4})
        assert "a1b" not in ids(resp) and "a1" in ids(resp)
    finally:
        del ROWS["a1b"]


@respx.mock
def test_exclude_ids_are_never_returned(client):
    respx.route(host="navidrome.test").mock(side_effect=nav_router())
    fake = use_fake(client, [{"final": {"title": "T", "songs": [{"id": "a1"}, {"id": "b1"}, {"id": "b2"}, {"id": "a2"}]}}])
    resp = draft(client, prompt="p", length={"songs": 3}, exclude_ids=["a1"])
    assert "a1" not in ids(resp)
    assert "a1" in fake.seen[0][1]["content"]  # the model is told to avoid it too


@respx.mock
def test_minutes_length_trims_by_duration(client):
    respx.route(host="navidrome.test").mock(side_effect=nav_router())
    use_fake(client, [{"final": {"title": "T", "songs": [{"id": i} for i in ("a1", "a2", "a3", "b1", "b2", "c1", "c2")]}}])
    resp = draft(client, prompt="p", length={"minutes": 10})  # 600 s = 3 songs of 200 s
    assert ids(resp) == ["a1", "a2", "a3"] and resp.json()["totalSec"] == 600


@respx.mock
def test_tool_loop_is_bounded(client):
    respx.route(host="navidrome.test").mock(side_effect=nav_router())
    respx.get(f"{AM}/api/similar_tracks").mock(return_value=httpx.Response(200, json=[]))
    fake = use_fake(client, [{"calls": [{"tool": "list_genres", "args": {}}]}] * 50)
    resp = draft(client, prompt="p", length={"songs": 3})
    assert resp.status_code == 200 and resp.json()["source"] == "fallback"
    assert len(fake.seen) == client.app.state.services.settings.playlist_max_steps  # 8 turns, then stops


@respx.mock
def test_unparseable_answer_falls_back_deterministically(client):
    respx.route(host="navidrome.test").mock(side_effect=nav_router())
    respx.get(f"{AM}/api/similar_tracks").mock(return_value=httpx.Response(200, json=[
        {"item_id": "b2", "distance": 0.3}, {"item_id": "b1", "distance": 0.1}, {"item_id": "a3", "distance": 0.2}]))
    use_fake(client, ["I think you'd like some indie!"] * 10)
    first = draft(client, prompt="", seed={"song_id": "a1"}, length={"songs": 4})
    assert first.status_code == 200
    body = first.json()
    assert body["source"] == "fallback" and body["warning"] and "Songs like Song One" == body["title"]
    assert ids(first)[0] == "a1" and ids(first)[1:4] == ["b1", "a3", "b2"]  # nearest first
    use_fake(client, ["nope"] * 10)
    assert ids(draft(client, prompt="", seed={"song_id": "a1"}, length={"songs": 4})) == ids(first)  # deterministic


@respx.mock
def test_llm_error_falls_back(client):
    respx.route(host="navidrome.test").mock(side_effect=nav_router())
    use_fake(client, [LLMError("LLM endpoint answered 500")])
    resp = draft(client, prompt="rock", length={"songs": 3})
    assert resp.status_code == 200 and resp.json()["source"] == "fallback" and "500" in resp.json()["warning"]
    assert resp.json()["songs"]


@respx.mock
def test_short_llm_answer_is_topped_up(client):
    respx.route(host="navidrome.test").mock(side_effect=nav_router())
    use_fake(client, [{"final": {"title": "T", "songs": [{"id": "a1"}, {"id": "b1"}, {"id": "b2"}]}}])
    resp = draft(client, prompt="p", length={"songs": 6})
    assert resp.json()["source"] == "llm" and len(ids(resp)) == 6 and len(set(ids(resp))) == 6


def test_prompt_or_seed_required_and_bad_body(client):
    assert draft(client).status_code == 422
    assert draft(client, prompt="x", length={"songs": 0}).status_code == 422
    assert client.post("/v1/playlists/draft", json={"prompt": "x", "subsonic": SUB}).status_code == 401


@respx.mock
def test_nothing_in_library_is_502(client):
    respx.route(host="navidrome.test").mock(return_value=httpx.Response(200, json={"subsonic-response": {"status": "ok"}}))
    use_fake(client, ["junk"] * 10)
    assert draft(client, prompt="p").status_code == 502


@respx.mock
def test_custom_endpoint_is_used_for_that_request_only(client, settings):
    respx.route(host="navidrome.test").mock(side_effect=nav_router())
    custom = respx.post("https://llm.example.test/v1/chat/completions").mock(return_value=httpx.Response(200, json={
        "choices": [{"message": {"content": json.dumps({"final": {"title": "Mine", "songs": [{"id": "a1"}, {"id": "a2"}]}})}}]}))
    default = respx.post(f"{settings.llm_url}/chat/completions").mock(return_value=httpx.Response(500))
    resp = draft(client, prompt="p", length={"songs": 2},
                 llm={"base_url": "https://llm.example.test/v1/", "model": "my-model", "api_key": "sk-secret-123456"})
    assert resp.status_code == 200 and resp.json()["title"] == "Mine"
    req = custom.calls[0].request
    assert req.headers["authorization"] == "Bearer sk-secret-123456"
    assert json.loads(req.content)["model"] == "my-model"
    assert not default.called
    # the next request without llm uses the server's own model, with no key
    respx.post(f"{settings.llm_url}/chat/completions").mock(return_value=httpx.Response(200, json={
        "choices": [{"message": {"content": json.dumps({"final": {"title": "Default", "songs": [{"id": "b1"}, {"id": "b2"}]}})}}]}))
    resp2 = draft(client, prompt="p", length={"songs": 2})
    assert resp2.json()["title"] == "Default"
    assert len(custom.calls) == 1
    assert default.called and "authorization" not in default.calls.last.request.headers


@respx.mock
def test_key_never_in_response_errors_or_logs(client, caplog):
    secret = "sk-very-secret-key-987"
    respx.route(host="navidrome.test").mock(side_effect=nav_router())
    # the endpoint fails and even echoes the key back in its error body
    respx.post("https://llm.example.test/v1/chat/completions").mock(
        return_value=httpx.Response(401, text=f"bad key {secret}"))
    with caplog.at_level(logging.DEBUG):
        resp = draft(client, prompt="p", length={"songs": 2}, llm={"base_url": "https://llm.example.test/v1", "model": "m", "api_key": secret})
        invalid = draft(client, prompt="p", length={"songs": 0}, llm={"base_url": "https://llm.example.test/v1", "model": "m", "api_key": secret})
        bad_url = draft(client, prompt="p", llm={"base_url": "ftp://x", "model": "m", "api_key": secret})
    assert resp.status_code == 200 and resp.json()["source"] == "fallback"
    assert "401" in resp.json()["warning"]
    for text in (resp.text, invalid.text, bad_url.text, caplog.text):
        assert secret not in text
    assert invalid.status_code == 422 and bad_url.status_code == 422


def test_redact_helper_and_repr():
    from stereo_radio.clients.llm import LLMClient, redact_secrets
    from stereo_radio.models import CustomLLM
    assert redact_secrets("Bearer sk-abcdef failed", "sk-abcdef") == "Bearer [redacted] failed"
    c = CustomLLM(base_url="https://x.test/v1", model="m", api_key="sk-abcdef")
    assert "sk-abcdef" not in repr(c) and "sk-abcdef" not in c.model_dump_json()
    assert "sk-abcdef" not in LLMClient("https://x.test/v1", "m", 5, "sk-abcdef").redact("oops sk-abcdef")


@respx.mock
def test_tools_stats_top_songs_and_unknown_tool(client):
    respx.route(host="navidrome.test").mock(side_effect=nav_router())
    from stereo_radio.taste import Taste
    from stereo_radio import playlist_draft as pd
    import asyncio

    async def go():
        svc = client.app.state.services
        d = pd.Draft(sub=__import__("stereo_radio.models", fromlist=["SubsonicAuth"]).SubsonicAuth(**SUB), subsonic=svc.subsonic,
                     audiomuse=svc.audiomuse, stats=svc.stats, taste=Taste(plays={"artist a": 9, "artist b": 2}, top_song_ids=("a1", "gone")))
        top = await d.run_tool("my_top_songs", {})
        arts = await d.run_tool("my_top_artists", {})
        bad = await d.run_tool("drop_tables", {})
        return top, arts, bad

    top, arts, bad = asyncio.run(go())
    assert "a1 | Song One | Artist A" in top and "gone" not in top
    assert json.loads(arts)[0] == {"artist": "artist a", "plays": 9}
    assert "unknown tool" in bad


@respx.mock
def test_wall_clock_limit_falls_back(client):
    import asyncio
    respx.route(host="navidrome.test").mock(side_effect=nav_router())

    class Slow(FakeLLM):
        async def chat_messages(self, messages, json_mode=True, temperature=0.6):
            await asyncio.sleep(5)

    client.app.state.services.llm = Slow([])
    object.__setattr__(client.app.state.services.settings, "playlist_timeout", 0.05)
    resp = draft(client, prompt="p", length={"songs": 3})
    assert resp.status_code == 200 and resp.json()["source"] == "fallback" and "too long" in resp.json()["warning"]
