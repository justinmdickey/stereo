import itertools

import pytest

from stereo_stats import store

from .conftest import add_library, song

T0 = 1_700_000_000


def put(conn, tid, source, start, ms, key):
    return store.insert_play(conn, user="justin", track_id=tid, started_at=start, ms_played=ms, source=source, source_key=key,
                             tz_offset_min=0, duration_ms=200000, ms_estimated=1 if source == "navidrome" else 0)


@pytest.fixture()
def tid(conn):
    add_library(conn, [song("s1", "Alpha", "Ann", "LP"), song("s2", "Beta", "Ann", "LP")])
    return store.library_track(conn, "s1")


def test_overlap_keeps_best_source_in_any_order(conn, tid):
    # one listen seen by all three: app 187 s real, spotify's row ends at ts, navidrome estimates 200 s centred on the scrobble
    rows = {
        "app": (T0, 187000, "a"),
        "spotify": (T0 + 3, 184000, "s"),
        "navidrome": (T0 + 90 - 100, 200000, "n"),
    }
    for order in itertools.permutations(rows):
        conn.execute("DELETE FROM play")
        for src in order:
            st, ms, k = rows[src]
            put(conn, tid, src, st, ms, k)
        left = conn.execute("SELECT source FROM play").fetchall()
        assert [r["source"] for r in left] == ["app"], order


def test_spotify_beats_navidrome_both_directions(conn, tid):
    put(conn, tid, "navidrome", T0 - 100, 200000, "n1")
    put(conn, tid, "spotify", T0, 190000, "s1")
    assert [r["source"] for r in conn.execute("SELECT source FROM play")] == ["spotify"]
    conn.execute("DELETE FROM play")
    put(conn, tid, "spotify", T0, 190000, "s2")
    assert put(conn, tid, "navidrome", T0 - 100, 200000, "n2") == "duplicate"


def test_touching_within_60s_is_same_listen_but_beyond_is_not(conn, tid):
    put(conn, tid, "spotify", T0, 100000, "s1")  # ends T0+100
    conn.execute("DELETE FROM play")
    put(conn, tid, "spotify", T0, 100000, "s1")
    assert put(conn, tid, "navidrome", T0 + 100 + 61, 100000, "n1") == "added"  # a genuine later replay
    assert conn.execute("SELECT COUNT(*) FROM play").fetchone()[0] == 2


def test_different_songs_at_once_are_both_kept(conn, tid):
    t2 = store.library_track(conn, "s2")
    put(conn, tid, "app", T0, 150000, "a")
    put(conn, t2, "spotify", T0 + 10, 150000, "s")
    assert conn.execute("SELECT COUNT(*) FROM play").fetchone()[0] == 2


def test_other_user_not_deduped(conn, tid):
    put(conn, tid, "app", T0, 150000, "a")
    store.insert_play(conn, user="anna", track_id=tid, started_at=T0, ms_played=150000, source="spotify", source_key="x", tz_offset_min=0)
    assert conn.execute("SELECT COUNT(*) FROM play").fetchone()[0] == 2
