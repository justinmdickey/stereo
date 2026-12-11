"""Unit tests for the pure source-station mixing rules."""

from __future__ import annotations

from stereo_radio.selection import Candidate, SongInfo
from stereo_radio.source_mix import MixState, mix_source

META: dict[str, SongInfo] = {}
HOME = [f"h{i}" for i in range(12)]
for i, sid in enumerate(HOME):
    META[sid] = SongInfo(sid, f"Home {i}", "The Source", f"Album {i % 3}", "rock", 200, "c")
NEIGH = [f"n{i}" for i in range(60)]
for i, sid in enumerate(NEIGH):
    META[sid] = SongInfo(sid, f"Other {i}", f"Neighbour {i}", "X", "rock", 200, "c")


def meta_fn(sid):
    return META.get(sid)


def home_cands(ids=HOME, weights=None):
    return [Candidate(i, "home", "by The Source", weight=(weights or {}).get(i, 1.0)) for i in ids]


def neigh(ids=NEIGH):
    return {
        "similar": [Candidate(i, "similar", "s") for i in ids[0:30]],
        "kin": [Candidate(i, "kin", "k") for i in ids[30:60]],
        "genre": [], "affinity": [],
    }


def state(**kw):
    base = dict(home_ids=frozenset(HOME), home_artists=frozenset({"the source"}), home_artist_gap=0)
    base.update(kw)
    return MixState(**base)


def run(count=40, st=None, seed=1, **kw):
    picks = mix_source(home_cands(**kw), neigh(), meta_fn, st or state(), count, seed)
    return picks, [p.song_id in set(HOME) for p in picks]


def test_starts_home_and_share_is_one_in_four_or_five():
    picks, flags = run(count=45)
    assert flags[0] is True
    home_idx = [i for i, f in enumerate(flags) if f]
    gaps = [b - a - 1 for a, b in zip(home_idx, home_idx[1:])]
    assert gaps and all(g in (3, 4) for g in gaps)
    # Never two in a row.
    assert not any(a and b for a, b in zip(flags, flags[1:]))


def test_no_repeats_until_source_exhausted():
    picks, flags = run(count=60)
    home_ids = [p.song_id for p in picks if p.song_id in set(HOME)]
    assert len(home_ids) == len(set(home_ids))  # 12 home in 60 picks at 1-in-5 at most: no repeat yet
    assert len({p.song_id for p in picks}) == len(picks)


def test_exhausted_source_recycles_but_not_the_latest():
    used = ["n1", "n2", "n3", "n4", *reversed(HOME)]  # newest first; every home song already played
    st = state(recent_ids=used, recent_is_home=[False] * 4 + [True] * len(HOME))
    picks = mix_source(home_cands(), neigh(), meta_fn, st, 1, 3)
    assert picks and picks[0].song_id == "h0"  # only the oldest played home song is allowed back


def test_after_a_home_song_next_is_neighbour_even_if_due():
    st = state(recent_ids=["h1"], recent_is_home=[True], recent_artists=["The Source"])
    picks = mix_source(home_cands(), neigh(), meta_fn, st, 1, 5)
    assert picks[0].song_id not in HOME


def test_home_comes_due_after_enough_neighbours():
    ids = ["n1", "n2", "n3", "n4", "h1"]
    st = state(recent_ids=ids[::-1][:4] + ["h1"], recent_is_home=[False] * 4 + [True])
    picks = mix_source(home_cands(), neigh(), meta_fn, st, 1, 5)
    assert picks[0].song_id in HOME


def test_popular_songs_are_drawn_more_often():
    heavy = {"h0": 50.0}
    firsts = 0
    for seed in range(60):
        picks = mix_source(home_cands(weights=heavy), neigh(), meta_fn, state(), 1, seed)
        firsts += picks[0].song_id == "h0"
    assert firsts > 30  # vs ~5 of 60 with equal weights


def test_negatives_and_home_artist_leaks_are_excluded_from_neighbours():
    META["leak"] = SongInfo("leak", "Leak", "The Source", "Z", "rock", 1, "c")  # home artist, not in the source
    pools = neigh()
    pools["similar"].insert(0, Candidate("leak", "similar", "s"))
    pools["similar"].insert(0, Candidate("n0", "similar", "s"))
    st = state(negative_ids=frozenset({"n0"}), recent_ids=["h1"], recent_is_home=[True])
    picks = mix_source(home_cands(), pools, meta_fn, st, 3, 2)
    ids = [p.song_id for p in picks]
    assert "leak" not in ids and "n0" not in ids


def test_affinity_pool_allows_home_artist_songs_but_not_home_songs():
    pools = neigh()
    pools["affinity"] = [Candidate("leak", "affinity", "more from"), Candidate("h5", "affinity", "x")]
    META["leak"] = SongInfo("leak", "Leak", "The Source", "Z", "rock", 1, "c")
    picks = mix_source(home_cands(), pools, meta_fn, state(), 30, 4)
    ids = [p.song_id for p in picks]
    assert "leak" in ids
    # h5 may appear, but only through a home slot, never twice and never back to back.
    assert ids.count("h5") <= 1


def test_excluded_artist_and_dry_neighbours_never_two_home_in_a_row():
    st = state(excluded_artists=frozenset({"neighbour 3"}))
    pools = {"similar": [Candidate("n1", "similar", "s")], "kin": [], "genre": [], "affinity": []}
    picks = mix_source(home_cands(), pools, meta_fn, st, 6, 9)
    flags = [p.song_id in HOME for p in picks]
    assert not any(a and b for a, b in zip(flags, flags[1:]))
    assert len(picks) <= 3  # H N H, then neighbours are dry right after a home song: stop for the fallback


def test_artist_gap_applies_to_neighbours():
    for sid in ("a1", "a2", "a3"):
        META[sid] = SongInfo(sid, sid, "Same Band", "X", "rock", 1, "c")
    pools = {"similar": [Candidate(s, "similar", "s") for s in ("a1", "a2", "a3")], "kin": [], "genre": [], "affinity": []}
    picks = mix_source(home_cands(), pools, meta_fn, state(recent_ids=["h0"], recent_is_home=[True]), 5, 1)
    assert len([p for p in picks if p.song_id.startswith("a")]) == 1


def test_deterministic():
    a, _ = run(count=15, seed=7)
    b, _ = run(count=15, seed=7)
    assert [p.song_id for p in a] == [p.song_id for p in b]
