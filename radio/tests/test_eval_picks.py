"""The evaluation harness (evaluation/run_eval.py) on a SYNTHETIC snapshot (invented artists), as a regression test: free-form stations must keep
leaning toward what the owner plays, away from what he skips, and stay in the seed's scene."""

from __future__ import annotations

import importlib.util
import sys
from pathlib import Path

EVAL = Path(__file__).resolve().parents[1] / "evaluation" / "run_eval.py"


def _run(monkeypatch, tmp_path, *flags):
    import gzip
    import json

    from tests.synth_snapshot import build

    path = tmp_path / "snapshot.json.gz"
    with gzip.open(path, "wt") as f:
        json.dump(build(), f)
    monkeypatch.setenv("EVAL_SNAPSHOT", str(path))
    spec = importlib.util.spec_from_file_location("run_eval", EVAL)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    monkeypatch.setattr(sys, "argv", ["run_eval.py", "--repeat", "2", *flags])
    _rows, summary = mod.main()
    return summary


def test_picks_avoid_skipped_artists_and_stay_in_the_scene(monkeypatch, tmp_path, capsys):
    s = _run(monkeypatch, tmp_path)
    # The older code scored skipped 0.07 and coherence 0.69 on this synthetic snapshot.
    assert s["skipped"] <= 0.02
    assert s["coherence"] >= 0.72
    assert s["played"] >= 0.20 and s["variety"] >= 0.30


def test_cold_start_without_stats_still_avoids_skipped_artists(monkeypatch, tmp_path, capsys):
    s = _run(monkeypatch, tmp_path, "--no-stats")
    assert s["skipped"] <= 0.02
    assert s["coherence"] >= 0.70
