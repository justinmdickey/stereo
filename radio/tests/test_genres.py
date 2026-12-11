"""Genre pipeline: junk filter, mapping stages, LLM validation, artist fallback, family roll-up, graph, API.

Fixtures hold invented/generic tags only; the taxonomy is a tiny synthetic tree, not the real library or MusicBrainz data.
"""

from __future__ import annotations

import asyncio
import json
import sqlite3

import httpx
import pytest
import respx

from stereo_radio.genre_aliases import ALIASES
from stereo_radio.genre_map import Mapper, is_junk, validate_llm_answer
from stereo_radio.genre_taxonomy import Taxonomy, fold, vendored_taxonomy
from stereo_radio.genres import GenrePipeline, album_raw_genres
from stereo_radio.knowledge import Knowledge
from tests.conftest import AUTH

TREE = {
    "rock": [], "alternative rock": ["rock"], "indie rock": ["rock"], "blues": [], "blues rock": ["blues", "rock"],
    "electronic": [], "techno": ["electronic"], "drum and bass": ["electronic"],
    "hip hop": [], "r&b": [], "jazz": [], "heavy metal": ["rock"], "death metal": ["heavy metal"],
    "punk rock": ["rock"], "pop punk": ["punk rock", "pop"], "pop": [], "folk": [], "folk rock": ["folk", "rock"],
    "soundtrack": [], "classical": [], "country": [], "world music": [], "spoken word": [], "lonely genre": [], "swamp rock": [],
}
SYN = {"fetched": "test", "genres": {n: {"id": f"id-{i}", **({"parents": p} if p else {})} for i, (n, p) in enumerate(TREE.items())}}


@pytest.fixture()
def tax() -> Taxonomy:
    return Taxonomy(SYN["genres"])


@pytest.fixture()
def mapper(tax) -> Mapper:
    return Mapper(tax)


# --- (a) junk ---

@pytest.mark.parametrize("raw", ["www.example-site.ru", "http://x.test/a", "Other", "unknown", "(17)", "1994", "Should Be Public Domain",
                                 "N/A", "", "x", "name@example.com", "Free Downloads from example.com"])
def test_junk_filter(raw):
    assert is_junk(raw)


@pytest.mark.parametrize("raw", ["Rock", "Alt. Rock", "Chicago Blues", "Nashville Sound", "Drum & Bass"])
def test_not_junk(raw):
    assert not is_junk(raw)


def test_junk_stage(mapper):
    r = mapper.map_tag("www.example-site.ru")
    assert r.stage == "junk" and not r.genres


# --- (b) normalise and alias ---

def test_case_and_punctuation_merge(mapper):
    assert mapper.map_tag("hip hop").stage == "exact"
    r = mapper.map_tag("Hip-Hop")
    assert r.stage == "alias" and r.genres[0][0] == "hip hop"
    assert mapper.map_tag("HIP  HOP!").genres[0][0] == "hip hop"


def test_abbreviation_and_ampersand(mapper):
    assert mapper.map_tag("Alt. Rock").genres[0][0] == "alternative rock"
    assert mapper.map_tag("Alt. Rock").stage == "alias"
    assert mapper.map_tag("Drum & Bass").genres[0][0] == "drum and bass"
    assert mapper.map_tag("R&B").genres[0][0] == "r&b"
    r = mapper.map_tag("Prog Rock")  # no 'progressive rock' in this tiny tree: the head noun is all that is left
    assert r.stage == "token" and r.genres[0][0] == "rock"


def test_translations_map_to_english(mapper):
    assert mapper.map_tag("Альтернативная музыка").genres[0][0] == "alternative rock"
    assert mapper.map_tag("Alternatif et Indé").genres[0][0] == "alternative rock"
    assert mapper.map_tag("Musique classique").genres[0][0] == "classical"
    assert mapper.map_tag("Рок").genres[0][0] == "rock"
    assert mapper.map_tag("Рок").stage == "alias"


def test_aliases_point_at_real_genres():
    """Every alias value is a genre in the shipped taxonomy (a typo here would silently drop the alias)."""
    tax = vendored_taxonomy()
    bad = {k: v for k, v in ALIASES.items() if tax.resolve(v) is None}
    assert not bad, bad


# --- (c) exact / near ---

def test_exact_and_near_match(mapper):
    assert mapper.map_tag("Indie Rock").stage == "exact" and mapper.map_tag("Indie Rock").genres == [("indie rock", 1.0)]
    r = mapper.map_tag("Indie Rok")
    assert r.stage == "near" and r.genres[0][0] == "indie rock" and r.genres[0][1] >= 0.9


# --- (d) token containment ---

def test_token_head_noun_keeps_parent(mapper):
    r = mapper.map_tag("Chicago Blues")
    assert r.stage == "token" and r.genres[0][0] == "blues"


def test_token_prefers_longest_ngram(mapper):
    assert mapper.map_tag("Progressive Death Metal").genres[0][0] == "death metal"


def test_split_multi_tags(mapper):
    r = mapper.map_tag("Rock/Pop")
    assert {g for g, _ in r.genres} == {"rock", "pop"}
    r = mapper.map_tag("Jazz; Blues")
    assert {g for g, _ in r.genres} == {"jazz", "blues"}


def test_unmappable_stays_unmapped(mapper):
    assert mapper.map_tag("Nashville Sound").stage == "unmapped"
    assert mapper.map_tag("Late Night Drive Vibes").stage == "unmapped"


# --- (e) LLM answer validation ---

def test_llm_hallucinated_name_rejected(tax):
    out = validate_llm_answer({"mappings": {"Nashville Sound": ["country"], "Weird Tag": ["mega-rock-9000"],
                                            "Mixed": ["blues", "invented genre"], "Junk": None, "Never Asked": ["rock"]}},
                              ["Nashville Sound", "Weird Tag", "Mixed", "Junk"], tax)
    assert out["Nashville Sound"].genres == [("country", 0.6)] and out["Nashville Sound"].stage == "llm"
    assert out["Weird Tag"].stage == "unmapped" and not out["Weird Tag"].genres
    assert [g for g, _ in out["Mixed"].genres] == ["blues"]
    assert out["Junk"].stage == "llm_junk"
    assert "Never Asked" not in out


def test_llm_answer_wrong_shape_and_no_fuzzy_rescue(tax):
    assert validate_llm_answer("nonsense", ["a"], tax) == {}
    assert validate_llm_answer({"mappings": []}, ["a"], tax) == {}
    out = validate_llm_answer({"mappings": {"a": ["Rock"]}}, ["a"], tax)  # wrong case is not an exact taxonomy name
    assert out["a"].stage == "unmapped"


# --- family roll-up ---

def test_family_rollup(tax):
    assert tax.family("death metal") == "Metal"  # metal is nearer than rock
    assert tax.family("indie rock") == "Rock"
    assert tax.family("techno") == "Electronic"
    assert tax.family("drum and bass") == "Electronic"
    assert tax.family("pop punk") == "Punk"  # tie with Pop at the same distance: Punk comes first
    assert tax.family("blues rock") == "Blues"
    assert tax.family("folk rock") == "Folk"
    assert tax.family("r&b") == "Soul/R&B"
    assert tax.family("lonely genre") == "Other"
    assert tax.family("swamp rock") == "Rock"  # no parent in the tree: the name ends in a root


def test_ancestors_and_siblings(tax):
    assert tax.ancestors("death metal") == {"heavy metal": 1, "rock": 2}
    assert tax.siblings("alternative rock") >= {"indie rock", "punk rock", "heavy metal", "blues rock"}


def test_vendored_taxonomy_loads_with_hierarchy():
    t = vendored_taxonomy()
    assert len(t.names) > 1500
    assert any(t.parents_of[n] for n in t.names)
    assert t.family("rock") == "Rock" and t.family("jazz") == "Jazz"


# --- pipeline over a synthetic library ---

SUB = {"u": "user", "t": "tok", "s": "sig"}


def _album(i, name, artist, genres, songs=10):
    return {"id": f"al-{i}", "name": name, "artist": artist, "songCount": songs, "genres": [{"name": g} for g in genres]}


GENRE_ROWS = [{"value": "Rock", "songCount": 40, "albumCount": 4}, {"value": "Alt. Rock", "songCount": 20, "albumCount": 2},
              {"value": "Chicago Blues", "songCount": 10, "albumCount": 1}, {"value": "Nashville Sound", "songCount": 10, "albumCount": 1},
              {"value": "www.example-site.ru", "songCount": 10, "albumCount": 1}, {"value": "Other", "songCount": 5, "albumCount": 1},
              {"value": "Hip-Hop", "songCount": 30, "albumCount": 3}, {"value": "Zorblax", "songCount": 7, "albumCount": 1}]
ALBUMS = [
    _album(1, "One", "Artist A", ["Rock"]), _album(2, "Two", "Artist A", ["Rock", "Alt. Rock"]), _album(3, "Three", "Artist B", ["Rock"]),
    _album(4, "Four", "Artist B", ["Alt. Rock"]), _album(5, "Five", "Artist C", ["Hip-Hop"]), _album(6, "Six", "Artist C", ["Hip-Hop"]),
    _album(7, "Seven", "Artist D", ["Hip-Hop"]),
    _album(8, "Eight", "Artist E", ["Chicago Blues"]),  # one-off
    _album(9, "Nine", "Artist F", ["www.example-site.ru"]),  # junk only
    _album(10, "Ten", "Artist G", []),  # no tags at all
    _album(11, "Eleven", "Artist H", ["Nashville Sound"]),  # one-off the LLM maps
    _album(12, "Twelve", "Artist I", ["Zorblax"]),  # the LLM invents a name for this one
    _album(13, "Thirteen", "Artist A", ["Other"]),
]


class FakeLLM:
    def __init__(self, answer):
        self.answer, self.calls = answer, []

    async def chat_messages(self, messages, json_mode=True, temperature=0.6):
        self.calls.append(messages[1]["content"])
        return json.dumps(self.answer)

    @staticmethod
    def parse_json(text):
        from stereo_radio.clients.llm import LLMClient
        return LLMClient.parse_json(text)


def _kb(tmp_path):
    return Knowledge(str(tmp_path / "kb.db"), mb_interval=0)


def _seed_artist(kb, name, tags, similar=()):
    from stereo_radio.selection import artist_key
    k = artist_key(name)
    kb.db.execute("INSERT OR REPLACE INTO kb_artists (key, name, mbid, mbid_source, tags_at, in_library) VALUES (?,?,?,?,?,1)", (k, name, "mb-" + k, "tags", 1.0))
    for tag, w in tags:
        kb.db.execute("INSERT OR REPLACE INTO kb_tags (key, tag, weight, votes, source) VALUES (?,?,?,?, 'musicbrainz')", (k, tag, w, int(w * 10)))
    for other, score in similar:
        kb.db.execute("INSERT OR REPLACE INTO kb_similar (key, other_key, other_name, score) VALUES (?,?,?,?)", (k, artist_key(other), other, score))
    kb.db.commit()


def _pipeline(tmp_path, llm):
    kb = _kb(tmp_path)
    for name, tags in [("Artist E", [("blues rock", 1.0), ("blues", 0.6), ("rock", 0.5), ("seen live", 0.9), ("jazz", 0.1)]),
                       ("Artist F", [("techno", 1.0)]), ("Artist G", [("jazz", 1.0), ("blues", 0.4)]),
                       ("Artist I", [("folk rock", 1.0), ("folk", 0.9), ("rock", 0.8), ("country", 0.5)]),
                       ("Artist A", [("rock", 1.0)]), ("Artist B", [("rock", 1.0), ("alternative rock", 0.5)]),
                       ("Artist C", [("hip hop", 1.0)]), ("Artist D", [("hip hop", 1.0)]), ("Artist H", [("country", 1.0)])]:
        _seed_artist(kb, name, tags, similar=[("Artist C", 1.0)] if name == "Artist D" else [])
    gp = GenrePipeline(kb, llm, vendored=SYN)
    gp.ingest_library(GENRE_ROWS, ALBUMS)
    return kb, gp


def test_album_raw_genres_prefers_list_then_string():
    assert album_raw_genres({"genres": [{"name": "A"}, {"name": "A"}, {"name": "B"}], "genre": "Z"}) == ["A", "B"]
    assert album_raw_genres({"genre": "Z"}) == ["Z"]
    assert album_raw_genres({}) == []


def test_pipeline_build_end_to_end(tmp_path):
    llm = FakeLLM({"mappings": {"Nashville Sound": ["country"], "Zorblax": ["totally invented genre"]}})
    kb, gp = _pipeline(tmp_path, llm)
    res = asyncio.run(gp.build())
    clean = gp.clean()
    raw = clean["raw"]
    assert raw["www.example-site.ru"]["stage"] == "junk" and raw["Other"]["stage"] == "junk"
    assert raw["Hip-Hop"]["stage"] == "alias" and raw["Hip-Hop"]["to"] == ["hip hop"]
    assert raw["Alt. Rock"]["to"] == ["alternative rock"]
    assert raw["Chicago Blues"]["stage"] == "token" and raw["Chicago Blues"]["to"] == ["blues"]
    assert raw["Nashville Sound"]["stage"] == "llm" and raw["Nashville Sound"]["to"] == ["country"]
    assert raw["Zorblax"]["stage"] == "unmapped" and raw["Zorblax"]["to"] == []  # hallucinated name rejected
    assert sum(clean["stages"].values()) == len(GENRE_ROWS)
    assert set(res["timings"]) >= {"map_s", "llm_s", "albums_s", "graph_s", "total_s"}
    assert len(llm.calls) == 1 and "Zorblax" in llm.calls[0] and "Rock" not in llm.calls[0].split("RAW TAGS")[1]

    rock = clean["canonical"]["rock"]
    assert rock["family"] == "Rock" and rock["albums"] >= 4 and clean["canonical"]["alternative rock"]["parents"] == ["rock"]
    assert clean["canonical"]["hip hop"]["albums"] == 3 and clean["canonical"]["hip hop"]["songs"] == 30
    assert clean["families"]["Hip hop"]["albums"] == 3

    # second build: the LLM answers are cached, nothing is asked again
    asyncio.run(gp.build())
    assert len(llm.calls) == 1


def test_artist_fallback_for_missing_junk_and_one_off_tags(tmp_path):
    kb, gp = _pipeline(tmp_path, FakeLLM({"mappings": {}}))
    asyncio.run(gp.build())
    albums = gp.albums()["albums"]
    assert albums["al-1"] == {"g": ["rock"], "f": ["Rock"], "a": 0}  # solid own tag: artist not consulted
    assert albums["al-9"]["a"] == 1 and albums["al-9"]["g"] == ["techno"] and albums["al-9"]["f"] == ["Electronic"]  # junk only
    assert albums["al-10"]["g"][:1] == ["jazz"]  # no tags; weak 0.4 'blues' also qualifies (>= 0.3)
    e = albums["al-8"]  # one-off "Chicago Blues" -> blues, plus the artist's top genres, specific over generic
    assert e["g"][0] == "blues" and e["a"] == 1 and "blues rock" in e["g"] and "rock" not in e["g"]
    assert "seen live" not in str(e) and "jazz" not in e["g"]  # non-genre tag and a weight under 0.3 are ignored
    assert albums["al-13"]["a"] == 1 and albums["al-13"]["g"] == ["rock"]  # "Other" is junk; artist A is rock
    # the artist fallback lends at most 3 genres
    assert len(albums["al-12"]["g"]) <= 3


def test_albums_since_and_removed(tmp_path):
    kb, gp = _pipeline(tmp_path, None)
    asyncio.run(gp.build())
    v = gp.albums()["version"]
    assert gp.albums(since=v)["albums"] == {}
    gp.ingest_library(GENRE_ROWS, ALBUMS[1:])  # album 1 vanishes
    asyncio.run(gp.build())
    changed = gp.albums(since=v)
    assert "al-1" in changed["removed"] and "al-1" not in gp.albums()["albums"]
    page = gp.albums(limit=3)
    assert len(page["albums"]) == 3 and page["next"] == 3
    assert len(gp.albums(limit=3, offset=3)["albums"]) == 3


def test_graph_combines_cooccurrence_taxonomy_and_listenbrainz(tmp_path):
    kb, gp = _pipeline(tmp_path, None)
    asyncio.run(gp.build())
    g = gp.graph()
    assert g["fields"] == ["a", "b", "w", "co", "tx", "lb"]
    edges = {(e[0], e[1]): e for e in g["edges"]}
    key = ("alternative rock", "rock")
    assert key in edges and edges[key][2] > 0.3 and edges[key][4] == 1.0  # shared albums + parent link
    assert edges[key][3] > 0
    assert all(0 < e[2] <= 1 for e in g["edges"])
    nodes = {n["id"]: n for n in g["nodes"]}
    assert nodes["rock"]["family"] == "Rock"
    # ListenBrainz: Artist D (hip hop) lists Artist C (hip hop): same genre, so no self edge
    assert all(e[0] != e[1] for e in g["edges"])


def test_graph_listenbrainz_links_different_genres(tmp_path):
    kb, gp = _pipeline(tmp_path, None)
    _seed_artist(kb, "Artist D", [("hip hop", 1.0)], similar=[("Artist A", 1.0)])  # hip hop listeners also play rock artist A
    asyncio.run(gp.build())
    edges = {(e[0], e[1]): e for e in gp.graph()["edges"]}
    e = edges[("hip hop", "rock")]
    assert e[5] > 0 and e[4] == 0.0 and e[3] == 0.0


def test_needs_build_and_status(tmp_path):
    kb, gp = _pipeline(tmp_path, None)
    assert gp.needs_build() == "library or settings changed"
    asyncio.run(gp.build())
    assert gp.needs_build() is None
    st = gp.status()
    assert st["ready"] and not st["dirty"] and st["last_build"]["timings"]["total_s"] >= 0 and st["library"]["albums"] == len(ALBUMS)
    _seed_artist(kb, "Artist Z", [("jazz", 1.0)])
    kb.db.execute("UPDATE kb_artists SET tags_at=99 WHERE key='artist z'")
    kb.db.commit()
    assert gp.needs_build() == "artist enrichment changed"


def test_step_runs_after_enrichment_and_is_idle_when_done(tmp_path):
    kb, gp = _pipeline(tmp_path, None)

    async def run():
        assert await gp.step() is True  # builds
        assert await gp.step() is False

    asyncio.run(run())


# --- Subsonic sync + API ---

@respx.mock
def test_sync_library_pages_albums_and_detects_changes(tmp_path):
    kb = _kb(tmp_path)
    gp = GenrePipeline(kb, None, vendored=SYN)
    from stereo_radio.clients.subsonic import SubsonicClient
    from stereo_radio.models import SubsonicAuth
    sub = SubsonicClient("http://navidrome.test")
    rows = [{"value": "Rock", "songCount": 3, "albumCount": 3}]
    respx.get("http://navidrome.test/rest/getGenres").mock(return_value=httpx.Response(200, json={"subsonic-response": {"status": "ok", "genres": {"genre": rows}}}))

    def pages(req):
        off = int(req.url.params["offset"])
        al = [_album(i, f"A{i}", "X", ["Rock"]) for i in range(off, min(off + 2, 5))]
        return httpx.Response(200, json={"subsonic-response": {"status": "ok", "albumList2": {"album": al}}})

    respx.get("http://navidrome.test/rest/getAlbumList2").mock(side_effect=pages)

    async def run():
        auth = SubsonicAuth(**SUB)
        orig = sub.all_albums
        sub.all_albums = lambda a: orig(a, page=2)
        assert await gp.sync_library(sub, auth) is True
        assert gp._db.execute("SELECT COUNT(*) FROM gn_albums").fetchone()[0] == 5
        assert await gp.sync_library(sub, auth) is False  # checked within the hour
        assert await gp.sync_library(sub, auth, force=True) is True
        gp._set(sync_checked_at=0)
        assert await gp.sync_library(sub, auth) is False  # fingerprint unchanged
        await sub.aclose()

    asyncio.run(run())


def _app_with_pipeline(client):
    gp = client.app.state.services.genres
    gp._vendored = SYN
    gp._tax = None
    return gp


def test_api_requires_auth(client):
    for path in ("/v1/genres/clean", "/v1/genres/albums", "/v1/genres/graph", "/v1/genres/status"):
        assert client.get(path).status_code == 401
    assert client.post("/v1/genres/rebuild").status_code == 401


def test_api_not_ready_then_ready(client):
    gp = _app_with_pipeline(client)
    r = client.get("/v1/genres/clean", headers=AUTH)
    assert r.status_code == 200 and r.json()["ready"] is False
    assert client.get("/v1/genres/albums", headers=AUTH).json()["ready"] is False
    gp.ingest_library(GENRE_ROWS, ALBUMS)
    asyncio.run(gp.build())
    clean = client.get("/v1/genres/clean", headers=AUTH).json()
    assert clean["ready"] and clean["raw"]["Hip-Hop"]["to"] == ["hip hop"]
    al = client.get("/v1/genres/albums", headers=AUTH).json()
    assert al["ready"] and al["albums"]["al-5"]["f"] == ["Hip hop"] and al["full"] is True
    g = client.get("/v1/genres/graph", headers=AUTH).json()
    assert g["nodes"] and g["edges"]
    st = client.get("/v1/genres/status", headers=AUTH).json()
    assert st["ready"] and st["state"] == "idle"
    assert client.get("/v1/knowledge", headers=AUTH).json()["genres"]["ready"] is True


def test_api_rebuild_starts_background_build(client):
    gp = _app_with_pipeline(client)
    gp.ingest_library(GENRE_ROWS, ALBUMS)
    r = client.post("/v1/genres/rebuild", headers=AUTH)
    assert r.status_code == 202 and r.json()["started"] is True
    import time
    for _ in range(50):
        if gp.status()["ready"]:
            break
        time.sleep(0.1)
    assert gp.status()["ready"] and gp.status()["last_build"]["reason"] == "manual"
