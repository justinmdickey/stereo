"""Spotify -> library matching, four tiers (design 4.2). One lookup per distinct Spotify track."""

from __future__ import annotations

import json
import sqlite3
from dataclasses import dataclass
from typing import Any

from rapidfuzz import fuzz, process

from . import norm as N

TITLE_MIN = 92
ARTIST_MIN = 90
LEN_GUARD = 0.75  # token_set_ratio scores a subset title ("love" in "love me do") as 100; reject big length gaps
CONF = {1: 1.0, 2: 0.95, 3: 0.85, 4: 0.80}


@dataclass
class Match:
    nd_id: str
    tier: int
    confidence: float


def len_ok(a: str, b: str) -> bool:
    if not a or not b:
        return False
    return min(len(a), len(b)) / max(len(a), len(b)) >= LEN_GUARD


def title_close(a: str, b: str) -> float:
    """token_set_ratio with the length guard; 0 when the guard rejects."""
    if not len_ok(a, b):
        return 0.0
    return fuzz.token_set_ratio(a, b)


class LibIndex:
    def __init__(self, songs: list[dict[str, Any]]) -> None:
        self.by_key: dict[tuple[str, str, str], list[dict]] = {}
        self.by_artist: dict[str, list[dict]] = {}
        for s in songs:
            tnorm, variant = N.split_title(s["title"])
            names = set()
            if s.get("album_artist") and not N.is_various(s["album_artist"]):
                names.add(N.norm_artist(s["album_artist"]))
            for a in s.get("artists") or []:
                names.add(N.norm_artist(a))
            if s.get("artist"):
                names.add(N.norm_artist(s["artist"]))
            names.discard("")
            e = {
                "nd_id": s["nd_id"], "title": tnorm, "variant": variant, "album": N.norm_album(s.get("album")),
                "year": s.get("year") or 9999, "live": "live" in (s.get("album") or "").lower(),
            }
            for n in names:
                self.by_key.setdefault((n, tnorm, variant), []).append(e)
                self.by_artist.setdefault(n, []).append(e)
        self.artist_norms = list(self.by_artist)

    @classmethod
    def from_db(cls, c: sqlite3.Connection) -> "LibIndex":
        rows = []
        for r in c.execute("SELECT * FROM library_song"):
            d = dict(r)
            d["artists"] = json.loads(d["artists"] or "[]")
            rows.append(d)
        return cls(rows)

    def match(self, artist: str, title: str, album: str | None) -> Match | None:
        an = N.norm_artist(artist)
        tnorm, variant = N.split_title(title)
        alb = N.norm_album(album)
        cands = self.by_key.get((an, tnorm, variant), [])
        if cands:
            same = [e for e in cands if e["album"] == alb]
            if same:
                best = min(same, key=lambda e: (e["live"], e["year"]))
                return Match(best["nd_id"], 1, CONF[1])
            best = max(cands, key=lambda e: (fuzz.ratio(e["album"], alb), not e["live"], -e["year"]))
            return Match(best["nd_id"], 2, CONF[2])
        best3 = self._best_title(self.by_artist.get(an, []), tnorm, variant, alb)
        if best3:
            return Match(best3, 3, CONF[3])
        if an and self.artist_norms:
            for _, _score, idx in process.extract(an, self.artist_norms, scorer=fuzz.ratio, score_cutoff=ARTIST_MIN, limit=5):
                other = self.artist_norms[idx]
                if other == an:
                    continue
                best4 = self._best_title(self.by_artist[other], tnorm, variant, alb)
                if best4:
                    return Match(best4, 4, CONF[4])
        return None

    @staticmethod
    def _best_title(cands: list[dict], tnorm: str, variant: str, alb: str) -> str | None:
        best: tuple[float, float, dict] | None = None
        for e in cands:
            if e["variant"] != variant:
                continue
            sc = title_close(tnorm, e["title"])
            if sc >= TITLE_MIN:
                key = (sc, fuzz.ratio(e["album"], alb))
                if best is None or key > best[:2]:
                    best = (sc, key[1], e)
        return best[2]["nd_id"] if best else None
