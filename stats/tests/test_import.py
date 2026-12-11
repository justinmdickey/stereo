import hashlib
import io
import json
import sqlite3
import zipfile

from stereo_stats import matching, navidrome, norm, spotify, store

from .conftest import ADMIN, AUTH, add_library, song


# ---------- normalisation and matching ----------


def test_normalisation():
    assert norm.norm_artist("The Beatles") == "beatles"
    assert norm.norm_artist("Beyoncé & Jay-Z") == "beyonce and jayz"
    assert norm.split_title("Yesterday - Remastered 2009") == ("yesterday", "")
    assert norm.split_title("Song (feat. Someone) [Deluxe]") == ("song", "")
    assert norm.split_title("Tune (Live at Wembley)") == ("tune", "live")
    assert norm.split_title("Tune - Acoustic") == ("tune", "acoustic")
    assert norm.split_title("Tune (Dave's Remix)") == ("tune", "remix daves")
    assert norm.norm_album("Dandelion (Deluxe Edition)") == "dandelion"


LIB = [
    song("L1", "Bottom Of Your Boots", "Ella Langley", "Dandelion", year=2026),
    song("L2", "Yesterday", "The Beatles", "Help! (Remastered)", year=1965),
    song("L3", "Yesterday", "The Beatles", "Anthology (Live)", year=1995, title_live=True),
    song("L4", "Love Me Do", "The Beatles", "Please Please Me", year=1963),
    song("L5", "Dont Stop Believin", "Journey", "Escape", year=1981),
    song("L6", "Mr. Brightside", "The Killers", "Hot Fuss", year=2004),
    song("L7", "Dreams", "Fleetwood Mac", "Rumours", year=1977),
]


def test_four_tiers_and_length_guard():
    idx = matching.LibIndex(LIB)
    m = idx.match("Ella Langley", "Bottom Of Your Boots", "Dandelion")
    assert (m.nd_id, m.tier) == ("L1", 1)
    m = idx.match("The Beatles", "Yesterday - Remastered 2009", "1")  # album differs -> tier 2, studio copy preferred by album sim
    assert m.tier == 2 and m.nd_id in ("L2", "L3")
    m = idx.match("Journey", "Don't Stop Believin'", "Escape (Deluxe)")
    assert m.tier in (1, 2)
    m = idx.match("Journey", "Dont Stop Believing", "Greatest Hits")  # one letter off: tier 3
    assert (m.nd_id, m.tier) == ("L5", 3)
    m = idx.match("Fleetwood Macc", "Dreams", "Rumours (Deluxe)")  # artist typo: tier 4
    assert (m.nd_id, m.tier) == ("L7", 4)
    # token_set_ratio("love", "love me do") is 100; the length guard must refuse it
    assert idx.match("The Beatles", "Love", "Singles") is None
    assert idx.match("The Beatles", "Love Me Do Too Much Now", "Singles") is None
    assert idx.match("Nobody", "Whatever", None) is None
    assert idx.match("Ella Langley", "Bottom Of Your Boots (Live)", "Dandelion") is None  # variant must agree


# ---------- Spotify fixture ----------

def srow(ts, uri, title, artist, album, ms, end="trackdone", **kw):
    r = {"ts": ts, "platform": "android", "ms_played": ms, "conn_country": "US", "ip_addr": "1.2.3.4", "username": "someone",
         "master_metadata_track_name": title, "master_metadata_album_artist_name": artist, "master_metadata_album_album_name": album,
         "spotify_track_uri": uri, "episode_name": None, "reason_start": "trackdone", "reason_end": end, "shuffle": False,
         "skipped": None, "offline": False, "offline_timestamp": None, "incognito_mode": False}
    r.update(kw)
    return r


def fixture_rows():
    return [
        srow("2026-11-02T12:03:20Z", "spotify:track:1", "Bottom Of Your Boots", "Ella Langley", "Dandelion", 199000),      # tier 1
        srow("2026-11-02T12:10:00Z", "spotify:track:1", "Bottom Of Your Boots", "Ella Langley", "Dandelion", 8000, "fwdbtn"),  # skip
        srow("2026-11-03T01:00:00Z", "spotify:track:2", "Yesterday - Remastered 2009", "The Beatles", "1", 125000),        # tier 2
        srow("2026-11-03T01:10:00Z", "spotify:track:3", "Dont Stop Believing", "Journey", "Greatest Hits", 250000),        # tier 3
        srow("2026-11-03T02:10:00Z", "spotify:track:4", "Dreams", "Fleetwood Macc", "Rumours", 220000),              # tier 4
        srow("2026-11-03T03:10:00Z", "spotify:track:5", "Obscure Song", "Obscure Band", "Obscure LP", 180000),            # unmatched
        srow("2026-11-03T03:20:00Z", "spotify:track:6", "Love", "The Beatles", "Singles", 150000),                         # guard: unmatched
        srow("2026-11-04T10:00:00Z", None, None, None, None, 99000, episode_name="A Podcast", spotify_episode_uri="spotify:episode:9"),
        srow("2026-11-04T11:00:00Z", "spotify:track:1", "Bottom Of Your Boots", "Ella Langley", "Dandelion", 900),         # too short
        srow("2026-11-04T12:00:00Z", None, None, None, None, 50000),                                                        # no track name
        # offline play: ts is the sync time (Nov 6); offline_timestamp (ms) is the START of the play, Nov 5 21:00Z
        srow("2026-11-06T09:00:00Z", "spotify:track:1", "Bottom Of Your Boots", "Ella Langley", "Dandelion", 190000,
             offline=True, offline_timestamp=1_793_912_400_000),
    ]


def make_zip(path, rows, split=True):
    with zipfile.ZipFile(path, "w") as z:
        half = len(rows) // 2 if split else len(rows)
        z.writestr("my_spotify_data/Streaming_History_Audio_2026_0.json", json.dumps(rows[:half], indent=1))
        if split:
            z.writestr("my_spotify_data/Streaming_History_Audio_2026_1.json", json.dumps(rows[half:]))
        z.writestr("my_spotify_data/Streaming_History_Video_2026.json", json.dumps([{"ts": "x"}]))
    return path


def test_json_stream_reader_chunks():
    data = json.dumps([{"a": i, "t": "x" * 50} for i in range(500)])
    import stereo_stats.spotify as sp
    got = list(sp.iter_json_array(io.StringIO(data), chunk=37))
    assert len(got) == 500 and got[499]["a"] == 499
    assert list(sp.iter_json_array(io.StringIO("[]"))) == []


def test_offline_timestamp_is_play_start():
    r = srow("2026-11-06T09:00:00Z", "u", "t", "a", "b", 190000, offline=True, offline_timestamp=1_793_912_400_000)
    ts = spotify._parse_ts(r["ts"])
    assert spotify.play_start(r, ts, 190000) == 1_793_912_400  # the start itself, not minus ms_played
    r["offline_timestamp"] = 1_793_912_400  # seconds
    assert spotify.play_start(r, ts, 190000) == 1_793_912_400
    r["offline_timestamp"] = ts + 500  # later than ts: implausible, ignored
    assert spotify.play_start(r, ts, 190000) == ts - 190
    r["offline"] = False
    r["offline_timestamp"] = 1_793_912_400
    assert spotify.play_start(r, ts, 190000) == ts - 190


def test_spotify_import_round_trip(client, conn, tmp_path):
    add_library(conn, LIB)
    z = make_zip(tmp_path / "export.zip", fixture_rows())
    rep = spotify.import_spotify(conn, z, "justin", "America/New_York")
    assert rep["rows_read"] == 11 and rep["rows_added"] == 8  # 11 - podcast - too short - no name
    assert rep["dropped"] == {"podcast_or_audiobook": 1, "too_short": 1, "no_track_name": 1}
    assert rep["tiers"] == {"tier1": 1, "tier2": 1, "tier3": 1, "tier4": 1, "unmatched": 2}
    # idempotent: re-running adds nothing
    again = spotify.import_spotify(conn, z, "justin", "America/New_York")
    assert again["rows_added"] == 0 and again["rows_duplicate"] == 8
    assert conn.execute("SELECT COUNT(*) FROM play").fetchone()[0] == 8
    # nothing private is stored
    cols = {r[1] for r in conn.execute("PRAGMA table_info(play)")}
    assert not ({"ip_addr", "conn_country", "username", "user_agent_decrypted"} & cols)
    dump = " ".join(str(tuple(r)) for r in conn.execute("SELECT * FROM play"))
    assert "1.2.3.4" not in dump
    # offline play placed at its real start: Nov 5 21:00Z = 16:00 local (EST)
    off = conn.execute("SELECT started_at, local_day, local_hour FROM play WHERE offline=1").fetchone()
    assert (off["started_at"], off["local_day"], off["local_hour"]) == (1_793_912_400, "2026-11-05", 16)
    # skip derived from reason_end; counted by the 30 s rule
    sk = conn.execute("SELECT counted, skipped, end_reason FROM play WHERE ms_played=8000").fetchone()
    assert tuple(sk) == (0, 1, "skipped")
    # stats over the API
    p = {**AUTH, "range": "2026-11"}
    s = client.get("/stereo-stats/v1/stats/summary", params=p).json()
    assert s["totals"]["plays"] == 7 and s["totals"]["artists"] == 5
    songs = {i["title"]: i for i in client.get("/stereo-stats/v1/stats/top/songs", params={**p, "limit": 20}).json()["items"]}
    assert songs["Bottom Of Your Boots"]["plays"] == 2 and songs["Bottom Of Your Boots"]["in_library"]
    assert songs["Obscure Song"]["in_library"] is False and songs["Obscure Song"]["nd_song_id"] is None  # "Not in library", kept
    # unmatched genres/decades exclude them, everything else counts
    assert {g["name"] for g in s["top_genres"]} == {"Rock"}
    cov = client.get("/stereo-stats/v1/stats/coverage", params=AUTH).json()
    assert cov["spotify"] == "imported" and cov["plays_per_source"] == {"spotify": 8} and cov["pending_rematch"] == 2
    un = client.get("/stereo-stats/v1/import/unmatched", params=AUTH).json()["items"]
    assert {i["title"] for i in un} == {"Obscure Song", "Love"}


def test_rematch_merges_after_library_grows(conn, tmp_path):
    z = make_zip(tmp_path / "e.zip", fixture_rows())
    spotify.import_spotify(conn, z, "justin", "America/New_York")  # empty library: all unmatched
    n_before = conn.execute("SELECT COUNT(*) FROM track WHERE nd_id IS NULL").fetchone()[0]
    add_library(conn, LIB)
    res = spotify.rematch(conn)
    assert res["merged"] >= 4
    assert conn.execute("SELECT COUNT(*) FROM track WHERE nd_id IS NULL").fetchone()[0] == n_before - res["merged"] == 2
    row = conn.execute("SELECT t.nd_id, COUNT(*) n FROM play p JOIN track t ON t.id=p.track_id WHERE t.nd_id='L1'").fetchone()
    assert row["n"] == 3
    # hand-set "not in library" survives rematch
    assert spotify.rematch(conn)["merged"] == 0


def test_manual_pin_and_not_in_library(client, conn, tmp_path):
    add_library(conn, LIB)
    spotify.import_spotify(conn, make_zip(tmp_path / "e.zip", fixture_rows()), "justin", "America/New_York")
    r = client.post("/stereo-stats/v1/import/match", headers=ADMIN, params={"user": "justin"}, json={"spotify_uri": "spotify:track:5", "nd_id": "L6"})
    assert r.json()["status"] == "pinned"
    assert conn.execute("SELECT COUNT(*) FROM play p JOIN track t ON t.id=p.track_id WHERE t.nd_id='L6'").fetchone()[0] == 1
    r = client.post("/stereo-stats/v1/import/match", headers=ADMIN, params={"user": "justin"}, json={"spotify_uri": "spotify:track:6", "not_in_library": True})
    assert r.json()["status"] == "not_in_library"
    assert client.post("/stereo-stats/v1/import/match", headers=ADMIN, params={"user": "justin"}, json={"spotify_uri": "nope", "nd_id": "L6"}).status_code == 404
    assert client.post("/stereo-stats/v1/import/rematch", headers=ADMIN, params={"user": "justin"}).json()["merged"] == 0


def test_spotify_upload_endpoint(client, conn, tmp_path):
    add_library(conn, LIB)
    z = make_zip(tmp_path / "e.zip", fixture_rows())
    r = client.post("/stereo-stats/v1/import/spotify", headers=ADMIN, params={"user": "justin"}, files={"files": ("export.zip", z.read_bytes())})
    assert r.status_code == 200 and r.json()["rows_added"] == 8
    r = client.post("/stereo-stats/v1/import/spotify", params=AUTH, files={"files": ("export.zip", z.read_bytes())})
    assert r.status_code == 401


# ---------- Navidrome copy ----------


def make_nd_copy(path):
    c = sqlite3.connect(path)
    c.executescript("""
    CREATE TABLE user(id TEXT PRIMARY KEY, user_name TEXT);
    CREATE TABLE media_file(id TEXT PRIMARY KEY, title TEXT, artist TEXT, artist_id TEXT, album TEXT, album_id TEXT,
        album_artist TEXT, album_artist_id TEXT, duration REAL, year INTEGER, original_year INTEGER, tags TEXT, participants TEXT, missing INTEGER DEFAULT 0);
    CREATE TABLE scrobbles(media_file_id TEXT, user_id TEXT, submission_time INTEGER);
    INSERT INTO user VALUES ('u1','justin'),('u2','anna');
    INSERT INTO media_file(id,title,artist,artist_id,album,album_id,album_artist,album_artist_id,duration,year,original_year,tags,participants) VALUES
     ('m1','Bottom Of Your Boots','Ella Langley','ar1','Dandelion','al1','Ella Langley','ar1',199.08,2026,0,
      '{"genre":[{"id":"g1","value":"Country"}]}','{"artist":[{"id":"ar1","name":"Ella Langley"},{"id":"ar9","name":"Cameo"}]}'),
     ('m2','Song Two','Ann','ar2','LP','al2','Ann','ar2',100.0,2001,1999,'{"genre":[{"value":"Rock"},{"value":"Pop"}]}',NULL);
    INSERT INTO scrobbles(media_file_id,user_id,submission_time) VALUES ('m1','u1',1796600000),('m2','u1',1796603600),('m1','u2',1796610000),('gone','u1',1796620000);
    """)
    c.commit()
    c.close()


def test_navidrome_import_round_trip_read_only(client, conn, tmp_path):
    p = tmp_path / "navidrome-copy.db"
    make_nd_copy(p)
    before = hashlib.sha256(p.read_bytes()).hexdigest()
    nd = navidrome.open_copy(p)
    try:
        assert navidrome.load_library(nd, conn) == 2
        rows = navidrome.read_scrobbles(nd, "justin")
        try:
            nd.execute("INSERT INTO scrobbles VALUES ('m1','u1',1)")
            raise AssertionError("copy must be read-only")
        except sqlite3.OperationalError:
            pass
    finally:
        nd.close()
    assert len(rows) == 3
    rep = navidrome.import_scrobbles(conn, rows, "justin", "America/New_York")
    assert rep["rows_added"] == 2 and rep["rows_dropped"] == 1
    assert navidrome.import_scrobbles(conn, rows, "justin", "America/New_York")["rows_added"] == 0
    r = conn.execute("SELECT started_at, ms_played, ms_estimated, counted FROM play WHERE source_key LIKE 'nd:%' ORDER BY started_at").fetchone()
    assert (r["started_at"], r["ms_played"], r["ms_estimated"], r["counted"]) == (1796599900, 199080, 1, 1)
    assert hashlib.sha256(p.read_bytes()).hexdigest() == before  # never written
    # metadata came from media_file: original year, genres, album artist as primary
    t = conn.execute("SELECT t.year, t.genres, ar.name FROM track t JOIN artist ar ON ar.id=t.artist_id WHERE t.nd_id='m2'").fetchone()
    assert (t["year"], json.loads(t["genres"]), t["ar"] if False else t["name"]) == (1999, ["Rock", "Pop"], "Ann")
    s = client.get("/stereo-stats/v1/stats/summary", params={**AUTH, "range": "all"}).json()
    assert s["totals"]["plays"] == 2 and s["history_starts"] == "2026-12-06"


def test_csv_endpoint_and_cli(client, conn, tmp_path, settings):
    add_library(conn, [song("m1", "A", "Ann", "LP", dur=100000)])
    csv = "id,username,media_file_id,submission_time\nsc1,justin,m1,1796600000\nsc2,justin,m1,1796700000\n"
    r = client.post("/stereo-stats/v1/import/navidrome", headers=ADMIN, params={"user": "justin"}, content=csv)
    assert r.json()["rows_added"] == 2
    from stereo_stats import cli
    p = tmp_path / "nd.db"
    make_nd_copy(p)
    import os
    os.environ["DATA_DIR"] = str(tmp_path / "clidata")
    os.makedirs(os.environ["DATA_DIR"])
    assert cli.main(["import", "navidrome", "--nd-db", str(p), "--user", "justin"]) == 0
    assert cli.main(["import", "spotify", str(make_zip(tmp_path / "z.zip", fixture_rows())), "--user", "justin", "--nd-db", str(p)]) == 0
    assert cli.main(["rematch"]) == 0
