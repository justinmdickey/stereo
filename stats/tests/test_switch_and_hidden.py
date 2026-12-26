"""Plays that do not count: the imported Spotify ones when the app says `spotify=0`, and hidden batches always."""

import json
import sqlite3

import pytest

from stereo_stats import cli, db, hidden, spotify, store
from stereo_stats.app import create_app

from .conftest import ADMIN, AUTH, NOW, add_library, event, song
from .test_import import make_zip, srow

P = "/stereo-stats/v1"
OFF = {**AUTH, "spotify": 0}
PATHS = ["stats/coverage", "stats/summary?range=all", "stats/summary?range=2025", "stats/top/songs?range=all", "stats/top/artists?range=all&sort=time", "stats/top/genres?range=all",
         "stats/item/song/s1", "stats/item/artist/ar-Ann", "stats/bundle", "wrapped", "wrapped/2025", "wrapped/2025-03", "wrapped/2026"]


def old_rows():
    return [srow(f"2025-03-{d:02d}T12:03:20Z", "spotify:track:1", "Alpha", "Ann", "LP", 199000) for d in range(1, 11)] + [
        srow("2025-04-01T12:03:20Z", "spotify:track:2", "Lullaby", "Sleepy", "Night", 180000)]


@pytest.fixture()
def both(client, conn, tmp_path):
    """Ten Spotify plays of a library song and one of another in 2025, then two plays by Stereo."""
    add_library(conn, [song("s1", "Alpha", "Ann", "LP"), song("s2", "Beta", "Bob", "EP")])
    spotify.import_spotify(conn, make_zip(tmp_path / "z.zip", old_rows()), "justin", "America/New_York")
    client.post(f"{P}/plays", params=AUTH, json=[event("a", "s1", "2026-12-06T15:00:00Z"), event("b", "s2", "2026-12-07T15:00:00Z")])
    return client


def strip(d):
    if isinstance(d, dict):
        return {k: strip(v) for k, v in d.items() if k not in ("generated_at", "etag")}
    return [strip(v) for v in d] if isinstance(d, list) else d


def answers(client, who):
    out = {}
    for p in PATHS:
        path, _, q = p.partition("?")
        r = client.get(f"{P}/{path}", params={**who, **dict(x.split("=") for x in q.split("&") if x)})
        assert r.status_code == 200, p
        out[p] = strip(r.json())
    return out


def forget_imports(answers):
    """What says when an import ran, not what was played."""
    for k in ("spotify", "spotify_last_run", "pending_rematch"):
        answers["stats/coverage"].pop(k, None)
    return answers


def test_off_is_as_if_spotify_had_never_been_imported(both, conn):
    on, off = answers(both, AUTH), answers(both, OFF)
    assert on["stats/summary?range=all"]["totals"]["plays"] == 13 and off["stats/summary?range=all"]["totals"]["plays"] == 2
    assert off["stats/coverage"]["first_play_day"] == "2026-12-06" and off["stats/coverage"]["plays_per_source"] == {"app": 2}
    assert off["stats/coverage"]["spotify"] == "imported" and off["stats/coverage"]["spotify_switch"] is True  # or the setting would hide itself
    assert off["stats/item/song/s1"]["first_play"] == "2026-12-06" and [y["year"] for y in off["wrapped"]["years"]] == [2026]
    assert off["wrapped/2025"]["cards"] == [] and "2025" not in off["stats/bundle"]["ranges"]
    assert answers(both, AUTH) == on  # asking one way leaves nothing behind for the other
    before = conn.execute("SELECT COUNT(*) FROM play").fetchone()[0]
    assert before == 13
    conn.execute("DELETE FROM play WHERE source='spotify'")
    assert forget_imports(answers(both, AUTH)) == forget_imports(off)


def test_the_two_settings_have_their_own_etag(both):
    on, off = (both.get(f"{P}/stats/bundle", params=w).json()["etag"] for w in (AUTH, OFF))
    assert on != off
    assert both.get(f"{P}/stats/bundle", params={**OFF, "have": on}).status_code == 200
    assert both.get(f"{P}/stats/bundle", params={**OFF, "have": off}).status_code == 304


def test_an_answer_without_spotify_says_so(both):
    """The app trusts an answer to `spotify=0` only with this header: an older server would send the mixed numbers."""
    have = both.get(f"{P}/stats/bundle", params=OFF).json()["etag"]
    for p in [*PATHS, f"stats/bundle?have={have}"]:
        path, _, q = p.partition("?")
        more = dict(x.split("=") for x in q.split("&") if x)
        assert both.get(f"{P}/{path}", params={**OFF, **more}).headers.get("x-stereo-spotify") == "off", p
        assert "x-stereo-spotify" not in both.get(f"{P}/{path}", params={**AUTH, **more}).headers, p


def test_off_changes_nothing_for_writes_and_imports(both, conn):
    assert both.post(f"{P}/plays", params=OFF, json=[event("c")]).json()["accepted"] == ["c"]
    assert [i["title"] for i in both.get(f"{P}/import/unmatched", params=OFF).json()["items"]] == ["Lullaby"]


def test_a_reader_cannot_change_plays(both, settings):
    c = db.reader(settings.db_path)
    with pytest.raises(sqlite3.OperationalError):
        c.execute("DELETE FROM play")
    c.close()


# ---------- hidden ----------


def ids(conn, where):
    return [r["id"] for r in conn.execute(f"SELECT p.id FROM play p JOIN track t ON t.id=p.track_id WHERE {where}")]


@pytest.mark.parametrize("who", [AUTH, OFF])
def test_hidden_plays_count_nowhere(both, conn, who):
    shown = answers(both, who)
    etag = both.get(f"{P}/stats/bundle", params=who).json()["etag"]
    pick = ids(conn, "t.title='Alpha'")  # both a Spotify and a Stereo play
    hidden.hide(conn, "justin", "bed", pick)
    assert both.get(f"{P}/stats/bundle", params={**who, "have": etag}).status_code == 200
    gone = answers(both, who)
    assert gone != shown and "Alpha" not in json.dumps({k: v for k, v in gone.items() if "item" not in k})
    assert gone["stats/item/song/s1"]["plays_all_time"] == 0 and gone["stats/item/song/s1"]["first_play"] is None
    assert hidden.unhide(conn, "bed")["shown"] == len(pick)
    assert answers(both, who) == shown
    hidden.hide(conn, "justin", "bed", pick)
    conn.execute("DELETE FROM play WHERE hidden_batch IS NOT NULL")
    assert answers(both, who) == gone  # exactly as if they were not there


def test_hidden_songs_are_not_wished_for(both, conn):
    hidden.hide(conn, "justin", "bed", ids(conn, "t.title='Lullaby'"))
    assert both.get(f"{P}/import/unmatched", params=AUTH).json()["items"] == []


def test_importing_again_does_not_bring_them_back(both, conn, tmp_path):
    hidden.hide(conn, "justin", "bed", ids(conn, "p.source='spotify'"))
    r = both.post(f"{P}/import/spotify", params={"user": "justin"}, headers=ADMIN, files=[("files", ("z.zip", make_zip(tmp_path / "y.zip", old_rows()).read_bytes()))])
    assert (r.json()["rows_added"], r.json()["rows_duplicate"]) == (0, 11)
    assert both.get(f"{P}/stats/summary", params={**AUTH, "range": "all"}).json()["totals"]["plays"] == 2


def test_rematch_keeps_them_hidden(both, conn):
    hidden.hide(conn, "justin", "bed", ids(conn, "t.title='Lullaby'"))
    add_library(conn, [song("s9", "Lullaby", "Sleepy", "Night")])
    assert both.post(f"{P}/import/rematch", params={"user": "justin"}, headers=ADMIN).json()["merged"] == 1
    assert both.get(f"{P}/stats/item/song/s9", params=AUTH).json()["plays_all_time"] == 0
    assert conn.execute("SELECT hidden_batch FROM play p JOIN track t ON t.id=p.track_id WHERE t.nd_id='s9'").fetchone()[0] == "bed"


def test_a_better_source_for_a_hidden_listen_is_hidden_too(both, conn, tmp_path):
    hidden.hide(conn, "justin", "bed", ids(conn, "p.local_day='2025-03-01' OR t.title='Lullaby'"))
    # the app sends the same listen late: it replaces the Spotify row
    both.post(f"{P}/plays", params=AUTH, json=[event("late", "s1", "2025-03-01T12:00:05Z", ms=195000)])
    # and the same after a merge: the app's own copy of the song had its own row
    both.post(f"{P}/plays", params=AUTH, json=[event("late2", "s9", "2025-04-01T12:00:30Z", snapshot={"title": "Lulaby", "artist": "Sleepy", "album": "Night"})])
    a, b = (conn.execute("SELECT track_id FROM play p JOIN track t ON t.id=p.track_id WHERE t.title=?", (t,)).fetchone()[0] for t in ("Lullaby", "Lulaby"))
    store.merge_track(conn, a, b)
    got = conn.execute("SELECT source_key, hidden_batch FROM play WHERE local_day IN ('2025-03-01','2025-04-01') ORDER BY local_day").fetchall()
    assert [tuple(r) for r in got] == [("app:late", "bed"), ("app:late2", "bed")]
    spotify.import_spotify(conn, make_zip(tmp_path / "y.zip", old_rows()), "justin", "America/New_York")
    assert both.get(f"{P}/stats/summary", params={**AUTH, "range": "2025"}).json()["totals"]["plays"] == 9


def test_hide_command(both, conn, settings, tmp_path, capsys):
    f = tmp_path / "ids.json"

    def run(*a):
        code = cli.main(["--db", settings.db_path, *a])
        out = capsys.readouterr()
        return code, json.loads(out.out) if out.out else out.err

    def count():
        return conn.execute("SELECT COUNT(*) FROM play WHERE hidden_batch IS NOT NULL").fetchone()[0]

    pick = ids(conn, "p.local_day LIKE '2025-03%'")
    f.write_text(json.dumps(pick + pick[:2]))
    hide = ("hide", "--user", "justin", "--batch", "bed", "--ids", str(f))
    assert run(*hide, "--dry-run") == (0, {"batch": "bed", "dry_run": True, "ids": 10, "hidden": 10, "already_in_this_batch": 0, "already_in_another_batch": 0}) and count() == 0
    assert run(*hide)[1]["hidden"] == 10 and count() == 10
    assert run(*hide)[1] == {"batch": "bed", "dry_run": False, "ids": 10, "hidden": 0, "already_in_this_batch": 10, "already_in_another_batch": 0}
    f.write_text(json.dumps([pick[0], *ids(conn, "p.source='app'")]))
    assert run("hide", "--user", "justin", "--batch", "two", "--ids", str(f))[1] == {"batch": "two", "dry_run": False, "ids": 3, "hidden": 2, "already_in_this_batch": 0, "already_in_another_batch": 1}
    assert [(b["batch"], b["plays"]) for b in run("hidden")[1]] == [("bed", 10), ("two", 2)]
    assert run("unhide", "--batch", "bed", "--dry-run")[1]["shown"] == 10 and count() == 12
    assert run("unhide", "--batch", "bed")[1]["shown"] == 10 and count() == 2
    assert run("unhide", "--batch", "bed")[1]["shown"] == 0
    rest = ids(conn, "p.local_day LIKE '2025-04%'")
    for bad in ([*rest, 999999], {"a": 1}, ["1"], [True], [1.5]):  # all or nothing
        f.write_text(json.dumps(bad))
        code, err = run("hide", "--user", "justin", "--batch", "x", "--ids", str(f))
        assert code == 1 and err.startswith("error: ") and count() == 2
    f.write_text(json.dumps(rest))
    code, err = run("hide", "--user", "anna", "--batch", "x", "--ids", str(f))
    assert code == 1 and "1 belong to another user" in err and count() == 2


def test_an_older_database_gets_the_column_and_an_older_server_can_still_use_it(settings, services):
    old = db.SCHEMA.replace(db.HIDDEN_COLUMN, "")
    assert old != db.SCHEMA
    c = sqlite3.connect(settings.db_path)
    c.executescript(old.replace("CREATE INDEX IF NOT EXISTS play_own_day", "-- "))
    # word for word what the server before this one runs for a play
    insert = ("INSERT INTO play(user, track_id, started_at, ms_played, ms_estimated, counted, skipped, end_reason, context_type,"
              " context_name, shuffle, offline, client, source, source_key, local_day, local_hour, local_dow, tz_offset_min) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
    row = ("justin", 1, NOW - 9000, 200000, 0, 1, 0, "finished", None, None, 0, 0, "x", "app", "k1", "2026-12-07", 12, 0, -300)
    c.execute("INSERT INTO artist VALUES (1,'A','a',NULL)")
    c.execute("INSERT INTO track(id,artist_id,title,norm) VALUES (1,1,'T','t')")
    c.execute(insert, row)
    c.commit()
    for _ in range(2):  # and starting again is fine
        create_app(settings, services, now=lambda: NOW)
    c.executescript(old)
    c.execute(insert, (*row[:14], "k2", *row[15:]))
    c.commit()
    assert c.execute("SELECT COUNT(*) FROM play WHERE hidden_batch IS NULL").fetchone()[0] == 2
    c.close()
