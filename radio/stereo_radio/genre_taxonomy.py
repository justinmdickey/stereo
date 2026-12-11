"""The canonical genre taxonomy: MusicBrainz genres with their "subgenre of" tree, and the top-level families.

MusicBrainz's web service lists genres but does not expose their relationships, so the tree ships as a vendored
snapshot (``data/mb_genres.json``, CC0, rebuilt by ``scripts/refresh_genre_taxonomy.py``). It is cached in the
knowledge database and refreshed monthly (new genre names from the live list are added without a parent).
"""

from __future__ import annotations

import json
import re
import unicodedata
from collections import Counter, deque
from functools import lru_cache
from pathlib import Path
from typing import Any, Iterable

DATA_FILE = Path(__file__).parent / "data" / "mb_genres.json"

# Top-level families, in tie-break order (a genre under two roots at the same distance takes the earlier family).
# Each family lists the MusicBrainz genre names that act as its roots; roots missing from the taxonomy are ignored.
FAMILIES: dict[str, list[str]] = {
    "Metal": ["metal", "heavy metal"],
    "Punk": ["punk rock", "punk", "hardcore punk"],
    "Hip hop": ["hip hop"],
    "Electronic": ["electronic", "electronica", "dance", "edm", "disco", "house", "techno"],
    "Jazz": ["jazz"],
    "Blues": ["blues"],
    "Soul/R&B": ["soul", "r&b", "funk", "gospel"],
    "Reggae": ["reggae", "ska", "dancehall", "dub"],
    "Country": ["country", "bluegrass"],
    "Folk": ["folk", "singer-songwriter", "americana"],
    "Latin": ["latin", "salsa", "bossa nova", "tango", "samba", "reggaeton", "mpb"],
    "Classical": ["classical", "opera", "orchestral"],
    "Soundtrack": ["soundtrack", "musical"],
    "Spoken word": ["spoken word", "comedy", "poetry", "speech"],
    "Pop": ["pop"],
    "Rock": ["rock", "rock and roll"],
    "World": ["world music", "afrobeat", "highlife"],
}
# MusicBrainz's genre list leaves out a few things people tag. A small built-in set fills the gaps (flagged "extra").
EXTRA_GENRES: dict[str, list[str]] = {
    "soundtrack": [], "film score": ["soundtrack"], "video game music": ["soundtrack"],
    "audiobook": ["spoken word"], "podcast": ["spoken word"], "world music": [],
}
FAMILY_ORDER = list(FAMILIES)
OTHER = "Other"

_ROOT_FAMILY: dict[str, str] = {}
for _fam, _roots in FAMILIES.items():
    for _r in _roots:
        _ROOT_FAMILY.setdefault(_r, _fam)


def fold(s: str) -> str:
    """Lower-case, accent-free, punctuation-free form used for every comparison."""
    s = unicodedata.normalize("NFKD", s or "")
    s = "".join(c for c in s if not unicodedata.combining(c)).lower()
    s = s.replace("&", " and ").replace("'n'", " and ").replace("’n’", " and ")
    return re.sub(r"[\W_]+", " ", s).strip()


def label(name: str) -> str:
    """Display form: first letter upper-case, the rest as MusicBrainz writes it ("hip hop" -> "Hip hop")."""
    return name[:1].upper() + name[1:]


class Taxonomy:
    def __init__(self, genres: dict[str, dict[str, Any]]) -> None:
        genres = {**genres, **{n: {"parents": p, "extra": True} for n, p in EXTRA_GENRES.items() if n not in genres}}
        self.genres = genres
        self.names = set(genres)
        self.parents_of: dict[str, list[str]] = {n: [p for p in g.get("parents", []) if p in genres] for n, g in genres.items()}
        self.children_of: dict[str, list[str]] = {n: [] for n in genres}
        for n, ps in self.parents_of.items():
            for p in ps:
                self.children_of[p].append(n)
        self.influences_of: dict[str, list[str]] = {n: [x for x in g.get("influences", []) if x in genres] for n, g in genres.items()}
        self.fusions_of: dict[str, list[str]] = {n: [x for x in g.get("fusion_of", []) if x in genres] for n, g in genres.items()}
        self.by_fold: dict[str, str] = {}
        self.by_compact: dict[str, str] = {}
        for n in sorted(genres):
            self.by_fold.setdefault(fold(n), n)
            self.by_compact.setdefault(fold(n).replace(" ", ""), n)
        self._anc: dict[str, dict[str, int]] = {}
        self._fam: dict[str, str] = {}

    def has(self, name: str) -> bool:
        return name in self.names

    def resolve(self, name: str) -> str | None:
        """The canonical spelling of ``name`` when it is exactly a genre (case/punctuation aside), else None."""
        if name in self.names:
            return name
        return self.by_fold.get(fold(name))

    def ancestors(self, name: str) -> dict[str, int]:
        """Every ancestor with its distance (BFS, nearest first)."""
        if name in self._anc:
            return self._anc[name]
        out: dict[str, int] = {}
        q = deque([(name, 0)])
        while q:
            n, d = q.popleft()
            for p in self.parents_of.get(n, []):
                if p not in out and p != name:
                    out[p] = d + 1
                    q.append((p, d + 1))
        self._anc[name] = out
        return out

    def _root_family(self, name: str) -> tuple[tuple[int, int], str] | None:
        """(distance, order) and family of the nearest family root at or above ``name`` along "subgenre of" links."""
        best: tuple[tuple[int, int], str] | None = None
        for n, d in {name: 0, **self.ancestors(name)}.items():
            f = _ROOT_FAMILY.get(n)
            if f is not None:
                key = (d, FAMILY_ORDER.index(f))
                if best is None or key < best[0]:
                    best = (key, f)
        return best

    def family(self, name: str) -> str:
        """The top-level family: the nearest family root at or above the genre (ties by FAMILY_ORDER). A genre with
        no root above it (MusicBrainz leaves some without a parent) falls back to, in order: its name ending in a root
        ("blues rock" -> rock), then the nearest of its fusion partners that has one."""
        if name in self._fam:
            return self._fam[name]
        hit = self._root_family(name)
        if hit is None:
            toks = fold(name).split()
            for i in range(1, len(toks)):  # longest proper suffix that is a root
                f = _ROOT_FAMILY.get(" ".join(toks[i:]))
                if f:
                    hit = ((99, FAMILY_ORDER.index(f)), f)
                    break
        if hit is None:
            near = [self._root_family(x) for x in self.fusions_of.get(name, []) if x != name]
            near = [h for h in near if h]
            hit = min(near, key=lambda h: h[0]) if near else None
        if hit is None:  # last resort: the family most of its influence partners share (at least two, 60%)
            votes = Counter(h[1] for h in (self._root_family(x) for x in self.influences_of.get(name, []) if x != name) if h)
            if votes:
                fam, n = votes.most_common(1)[0]
                if n >= 2 and n >= 0.6 * sum(votes.values()):
                    hit = ((98, FAMILY_ORDER.index(fam)), fam)
        self._fam[name] = hit[1] if hit else OTHER
        return self._fam[name]

    def siblings(self, name: str) -> set[str]:
        out: set[str] = set()
        for p in self.parents_of.get(name, []):
            out.update(self.children_of[p])
        out.discard(name)
        return out


def load_vendored(path: Path | None = None) -> dict[str, Any]:
    p = path or DATA_FILE
    return json.loads(p.read_text(encoding="utf-8"))


@lru_cache(maxsize=1)
def vendored_taxonomy() -> Taxonomy:
    return Taxonomy(load_vendored()["genres"])


def taxonomy_from_rows(rows: Iterable[Any]) -> Taxonomy:
    genres: dict[str, dict[str, Any]] = {}
    for r in rows:
        g: dict[str, Any] = {"id": r["mbid"]}
        for field in ("parents", "influences", "fusion_of"):
            v = json.loads(r[field] or "[]")
            if v:
                g[field] = v
        genres[r["name"]] = g
    return Taxonomy(genres)
