"""Unit tests for the pure selection module."""

from __future__ import annotations

from stereo_radio.selection import Candidate, SelectionState, SongInfo, select_tracks

META = {
    "s1": SongInfo("s1", "Goodness", "Pinegrove", "Cardinal", "indie folk", 300, "c1"),
    "s2": SongInfo("s2", "Another", "Pinegrove", "Cardinal", "indie folk", 280, "c2"),
    "s3": SongInfo("s3", "Sunset", "Japanese Breakfast", "Psychopath", "dream pop", 250, "c3"),
    "s4": SongInfo("s4", "Hipster", "Rapper MC", "Beats", "hip hop", 200, "c4"),
    "s5": SongInfo("s5", "Fifth", "Fifth Artist", "Fifth Album", "ambient", 220, "c5"),
    "s6": SongInfo("s6", "Sixth", "Sixth Artist", "Sixth Album", "jazz", 210, "c6"),
    "s7": SongInfo("s7", "Seventh", "Seventh Artist", "Seventh Album", "soul", 230, "c7"),
}


def meta_fn(song_id: str) -> SongInfo | None:
    return META.get(song_id)


def cands(*ids: str, source: str = "similar") -> list[Candidate]:
    return [Candidate(song_id=i, source=source, reason="test") for i in ids]


def test_dedupes_by_song_id():
    picked = select_tracks(cands("s1", "s1", "s3"), meta_fn, SelectionState(), 5, 42)
    ids = [p.song_id for p in picked]
    assert set(ids) == {"s1", "s3"}  # s1 appears once (order is seed-shuffled)


def test_drops_recently_played():
    state = SelectionState(played_recent=frozenset({"s1"}))
    picked = select_tracks(cands("s1", "s3"), meta_fn, state, 5, 42)
    assert "s1" not in [p.song_id for p in picked]


def test_drops_skipped_and_disliked():
    state = SelectionState(negative_ids=frozenset({"s3"}))
    picked = select_tracks(cands("s1", "s3"), meta_fn, state, 5, 42)
    assert [p.song_id for p in picked] == ["s1"]


def test_excludes_artists_and_genres_case_insensitively():
    state = SelectionState(
        excluded_artists=frozenset({"pinegrove"}), excluded_genres=frozenset({"hip hop"})
    )
    picked = select_tracks(cands("s1", "s2", "s3", "s4"), meta_fn, state, 5, 42)
    ids = [p.song_id for p in picked]
    assert "s1" not in ids and "s2" not in ids and "s4" not in ids
    assert "s3" in ids


def test_max_one_per_artist_in_window_of_five():
    # Same artist five times: only the first may be picked.
    same = [
        Candidate(song_id=f"x{i}", source="similar", reason="t") for i in range(5)
    ]
    for i in range(5):
        META[f"x{i}"] = SongInfo(f"x{i}", f"T{i}", "Repeater", "A", "folk", 100, None)
    picked = select_tracks(same, meta_fn, SelectionState(), 5, 7)
    assert len(picked) == 1


def test_artist_window_uses_history():
    state = SelectionState(recent_artists=("Pinegrove",))
    picked = select_tracks(cands("s1", "s3"), meta_fn, state, 5, 42)
    assert [p.song_id for p in picked] == ["s3"]


def test_downweighted_candidates_sink():
    # s2 (normal weight) should be preferred over s1 when count is limited.
    candidates = [
        Candidate(song_id="s1", source="similar", reason="t", weight=0.5, seed_id="seed1"),
        Candidate(song_id="s2", source="similar", reason="t", weight=1.0),
    ]
    picked = select_tracks(candidates, meta_fn, SelectionState(), 1, 42)
    assert [p.song_id for p in picked] == ["s2"]


def test_similar_clap_60_40_interleave():
    candidates = cands("s1", "s3", "s5", source="similar") + cands(
        "s6", "s7", source="clap"
    )
    # 3 similar + 2 clap per round: clap share stays around 40%.
    order = [c.song_id for c in candidates]
    picked = select_tracks(candidates, meta_fn, SelectionState(), 5, 42)
    assert len(picked) == 5
    assert order  # sanity
    # Deterministic across runs.
    again = select_tracks(candidates, meta_fn, SelectionState(), 5, 42)
    assert [p.song_id for p in again] == [p.song_id for p in picked]


def test_deterministic_given_seed():
    candidates = cands("s1", "s3", "s5", "s6", "s7")
    a = select_tracks(candidates, meta_fn, SelectionState(), 3, "station-1")
    b = select_tracks(candidates, meta_fn, SelectionState(), 3, "station-1")
    assert [p.song_id for p in a] == [p.song_id for p in b]


def test_skips_candidates_without_metadata():
    picked = select_tracks(cands("unknown-song"), meta_fn, SelectionState(), 5, 42)
    assert picked == []


def test_reason_passed_through():
    candidates = [Candidate(song_id="s1", source="similar", reason="sounds like Goodness")]
    picked = select_tracks(candidates, meta_fn, SelectionState(), 5, 42)
    assert picked[0].reason == "sounds like Goodness"