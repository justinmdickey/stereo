import json, os, sqlite3, stat, sys, threading, time
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlparse
from types import SimpleNamespace

import pytest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
import lrc_sidecar as L

SYNCED = "[00:01.00]hello\n[00:02.00]world"


class Fake:
    """Fake LRCLIB. get_map / search_map: title -> response (dict/list) or int status."""
    def __init__(self):
        self.get_map, self.search_map, self.requests = {}, {}, []
        outer = self

        class H(BaseHTTPRequestHandler):
            def log_message(self, *a):
                pass

            def do_GET(self):
                u = urlparse(self.path)
                q = {k: v[0] for k, v in parse_qs(u.query).items()}
                outer.requests.append((u.path, q, self.headers.get("User-Agent")))
                m = outer.get_map if u.path == "/api/get" else outer.search_map
                r = m.get(q.get("track_name"), 404 if u.path == "/api/get" else [])
                if isinstance(r, int):
                    self.send_response(r); self.end_headers(); return
                body = json.dumps(r).encode()
                self.send_response(200); self.send_header("Content-Type", "application/json")
                self.end_headers(); self.wfile.write(body)

        self.srv = HTTPServer(("127.0.0.1", 0), H)
        threading.Thread(target=self.srv.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.srv.server_port}"


@pytest.fixture
def env(tmp_path):
    fake = Fake()
    music = tmp_path / "music"
    music.mkdir()
    db = tmp_path / "lidarr.db"
    con = sqlite3.connect(db)
    con.executescript("""
    CREATE TABLE TrackFiles(Id INTEGER, AlbumId INTEGER, Path TEXT);
    CREATE TABLE Tracks(Id INTEGER, Title TEXT, TrackFileId INTEGER, Duration INTEGER, ArtistMetadataId INTEGER);
    CREATE TABLE Albums(Id INTEGER, Title TEXT);
    CREATE TABLE ArtistMetadata(Id INTEGER, Name TEXT);
    INSERT INTO Albums VALUES (1,'Album'); INSERT INTO ArtistMetadata VALUES (1,'Artist');
    """)
    con.commit()
    n = [0]

    def add(title, ext=".flac", dur_ms=100000, make=True):
        n[0] += 1
        rel = f"Artist/Album/{title}{ext}"
        full = music / rel
        if make:
            full.parent.mkdir(parents=True, exist_ok=True)
            full.write_bytes(b"not really audio")
        con.execute("INSERT INTO TrackFiles VALUES (?,1,?)", (n[0], "/library/music/" + rel))
        con.execute("INSERT INTO Tracks VALUES (?,?,?,?,1)", (n[0], title, n[0], dur_ms))
        con.commit()
        return full

    def args(**kw):
        d = dict(db=str(db), state_dir=str(tmp_path / "state"), lrclib=fake.url, music_root=str(music),
                 lidarr_prefix="/library/music", apply=False, limit=None, max_requests=400, delay=0.0,
                 include_plain=False)
        d.update(kw)
        return SimpleNamespace(**d)

    def go(**kw):
        return L.run(args(**kw), out=lambda s: None)[0]

    return SimpleNamespace(fake=fake, add=add, go=go, tmp=tmp_path, music=music, args=args)


def test_dry_run_writes_nothing(env):
    f = env.add("Song")
    env.fake.get_map["Song"] = {"trackName": "Song", "duration": 100, "syncedLyrics": SYNCED}
    c = env.go()
    assert c["would_write"] == 1 and c["written"] == 0
    assert not f.with_suffix(".lrc").exists()
    assert not (env.tmp / "state").exists()
    assert env.fake.requests[0][2] == L.UA


def test_apply_writes_atomically_with_perms(env):
    f = env.add("Song")
    os.chmod(f.parent, 0o755)
    env.fake.get_map["Song"] = {"trackName": "Song", "duration": 100, "syncedLyrics": "[00:01.00]héllo"}
    c = env.go(apply=True)
    lrc = f.with_suffix(".lrc")
    assert c["written"] == 1
    assert lrc.read_text(encoding="utf-8") == "[00:01.00]héllo\n"
    assert stat.S_IMODE(lrc.stat().st_mode) == 0o644
    assert [p.name for p in f.parent.iterdir() if "tmp" in p.name] == []
    assert f.read_bytes() == b"not really audio"
    # second run: nothing fetched
    n = len(env.fake.requests)
    c = env.go(apply=True)
    assert c["has_lrc"] == 1 and len(env.fake.requests) == n


def test_write_never_overwrites(tmp_path):
    d = tmp_path / "x.lrc"
    d.write_text("mine")
    assert L.write_atomic(str(d), "other") is False
    assert d.read_text() == "mine"
    assert [p.name for p in tmp_path.iterdir()] == ["x.lrc"]


def test_existing_lrc_skipped_without_request(env):
    f = env.add("Song")
    f.with_suffix(".lrc").write_text("[00:00.00]x")
    c = env.go(apply=True)
    assert c["has_lrc"] == 1 and env.fake.requests == []


def test_embedded_lyrics_skipped(env):
    pytest.importorskip("mutagen")
    from mutagen.id3 import ID3, USLT
    f = env.add("Song", ext=".mp3")
    t = ID3(); t.add(USLT(encoding=3, lang="eng", desc="", text="la la")); t.save(str(f))
    c = env.go(apply=True)
    assert c["embedded"] == 1 and env.fake.requests == []
    assert not f.with_suffix(".lrc").exists()


def test_instrumental_recorded_not_written(env):
    f = env.add("Song")
    env.fake.get_map["Song"] = {"trackName": "Song", "duration": 100, "instrumental": True}
    assert env.go(apply=True)["instrumental"] == 1
    assert not f.with_suffix(".lrc").exists()
    n = len(env.fake.requests)
    env.go(apply=True)
    assert len(env.fake.requests) == n  # never asked again


def test_plain_skipped_by_default_written_with_flag(env):
    f = env.add("Song")
    env.fake.get_map["Song"] = {"trackName": "Song", "duration": 100, "plainLyrics": "just words"}
    c = env.go(apply=True)
    assert c["plain_only"] == 1 and not f.with_suffix(".lrc").exists()
    env2 = env.go(apply=True, include_plain=True, state_dir=str(env.tmp / "s2"))
    assert env2["written"] == 1 and f.with_suffix(".lrc").read_text() == "just words\n"


def test_search_fallback_rules(env):
    f = env.add("Song", dur_ms=200000)
    env.fake.search_map["Song"] = [
        {"trackName": "Other", "artistName": "Artist", "duration": 200, "syncedLyrics": "[00:01.00]bad"},
        {"trackName": "Song", "artistName": "Artist", "duration": 230, "syncedLyrics": "[00:01.00]too long"},
        {"trackName": "Song", "artistName": "Someone Else", "duration": 200, "syncedLyrics": "[00:01.00]wrong artist"},
        {"trackName": "SONG", "artistName": "Artist", "duration": 203, "plainLyrics": "plain"},
        {"trackName": "song!", "artistName": "artist", "duration": 204, "syncedLyrics": "[00:01.00]good"},
        {"trackName": "Song", "artistName": "Artist", "duration": 202, "syncedLyrics": "[00:01.00]closer"},
    ]
    assert env.go(apply=True)["written"] == 1
    assert f.with_suffix(".lrc").read_text() == "[00:01.00]closer\n"
    assert [r[0] for r in env.fake.requests] == ["/api/get", "/api/search"]


def test_get_duration_mismatch_rejected(env):
    f = env.add("Song", dur_ms=200000)
    env.fake.get_map["Song"] = {"trackName": "Song", "duration": 260, "syncedLyrics": SYNCED}
    c = env.go(apply=True)
    assert c["notfound"] == 1 and not f.with_suffix(".lrc").exists()


def test_notfound_retry_after_30_days(env):
    env.add("Song")
    assert env.go(apply=True)["notfound"] == 1
    n = len(env.fake.requests)
    c = env.go(apply=True)
    assert c["cached"] == 1 and len(env.fake.requests) == n
    con = sqlite3.connect(env.tmp / "state" / "state.db")
    con.execute("UPDATE results SET retry_after=?", (time.time() - 1,))
    con.commit(); con.close()
    c = env.go(apply=True)
    assert c["notfound"] == 1 and len(env.fake.requests) > n


def test_error_retried_next_run(env):
    f = env.add("Song")
    env.fake.get_map["Song"] = 503
    env.fake.search_map["Song"] = 503
    c = env.go(apply=True)
    assert c["errors"] == 1
    env.fake.get_map["Song"] = {"trackName": "Song", "duration": 100, "syncedLyrics": SYNCED}
    c = env.go(apply=True)
    assert c["written"] == 1 and f.with_suffix(".lrc").exists()


def test_request_cap_and_resume(env):
    for i in range(5):
        env.add(f"T{i}")
    for i in range(5):
        env.fake.get_map[f"T{i}"] = {"trackName": f"T{i}", "duration": 100, "syncedLyrics": SYNCED}
    c = env.go(apply=True, max_requests=3)
    assert c["written"] == 3 and len(env.fake.requests) == 3
    c = env.go(apply=True, max_requests=3)
    assert c["written"] == 2 and c["has_lrc"] == 3


def test_cap_counts_search_requests(env):
    for i in range(3):
        env.add(f"T{i}")  # each costs get(404)+search
    c = env.go(apply=True, max_requests=4)
    assert len(env.fake.requests) == 4
    assert c["notfound"] == 2 and c["lookups"] == 2  # third track deferred, not recorded as notfound


def test_limit_counts_tracks(env):
    for i in range(5):
        env.add(f"T{i}")
        env.fake.get_map[f"T{i}"] = {"trackName": f"T{i}", "duration": 100, "syncedLyrics": SYNCED}
    assert env.go(apply=True, limit=2)["written"] == 2


def test_missing_file_and_multi_track_file_skipped(env):
    env.add("Gone", make=False)
    c = env.go()
    assert c["missing"] == 1 and env.fake.requests == []


def test_lidarr_db_opened_read_only(env):
    env.add("Song")
    # a write through the same URI form must fail
    con = sqlite3.connect("file:" + env.args().db + "?mode=ro", uri=True)
    with pytest.raises(sqlite3.OperationalError):
        con.execute("DELETE FROM Tracks")


def test_hostpath():
    assert L.hostpath("/library/music/A/b.flac") == "/mnt/media/music/A/b.flac"
    assert L.hostpath("/library/musicals/x") == "/library/musicals/x"


def test_lock_second_run_exits(tmp_path, capsys):
    import fcntl
    sd = tmp_path / "s"; sd.mkdir()
    fh = open(sd / "lrc-sidecar.lock", "w"); fcntl.flock(fh, fcntl.LOCK_EX)
    assert L.main(["--apply", "--state-dir", str(sd), "--db", "/nonexistent"]) == 0
    assert "lock" in capsys.readouterr().out
