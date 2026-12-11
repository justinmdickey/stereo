"""Pure mixing rules for source stations (artist / album / playlist radio). No I/O.

A source station alternates between two kinds of slot:

- a *home* slot plays a song from the source itself (the artist's songs, the album, the playlist), drawn at
  random but weighted (popular songs of an artist come up more often);
- a *neighbour* slot plays something similar: sound-alikes of several seeds, songs by similar artists, songs
  of the same genre and era, and (album/playlist stations) other songs by the source's own artists.

Rules: the first song is home, then roughly 1 song in 4 or 5 is home (3 or 4 neighbours between home songs),
never two home songs in a row, no repeats until the source is exhausted, then the oldest are allowed again.
"""

from __future__ import annotations

import math
import random
from collections import deque
from dataclasses import dataclass, field
from typing import Sequence

from .selection import Candidate, MetaResolver, Picked, artist_key

HOME = "home"
# Neighbour pools, cycled in this order (rotated per call so a batch doesn't always start with the same one).
NEIGHBOUR_CYCLE = ("similar", "kin", "similar", "genre", "kin", "similar", "affinity")
HOME_EVERY = (3, 4)  # neighbours between two home songs: 3 or 4 => home share 1 in 4 or 1 in 5


@dataclass(frozen=True)
class MixState:
    recent_ids: Sequence[str] = ()  # previous picks of this station, newest first (all of them, not just 200)
    recent_is_home: Sequence[bool] = ()  # parallel to recent_ids
    recent_artists: Sequence[str] = ()  # artists of previous picks, newest first
    home_ids: frozenset[str] = frozenset()  # every song of the source
    home_artists: frozenset[str] = frozenset()  # artist_keys of the source's artists
    negative_ids: frozenset[str] = frozenset()
    excluded_artists: frozenset[str] = frozenset()
    excluded_genres: frozenset[str] = frozenset()
    artist_gap: int = 4  # neighbour songs: same artist not within this many previous picks
    home_artist_gap: int = 0  # home songs: same, 0 = no limit (an artist station is all one artist)


def _norm(s: str | None) -> str:
    return (s or "").strip().lower()


def _weighted_order(cands: Sequence[Candidate], rng: random.Random) -> list[Candidate]:
    """Random order where a heavier candidate tends to come first (Efraimidis-Spirakis)."""
    keyed = []
    for c in cands:
        w = max(c.weight, 1e-6)
        keyed.append((-math.log(1.0 - rng.random()) / w, c))
    keyed.sort(key=lambda kc: kc[0])
    return [c for _, c in keyed]


def home_gap_target(rng: random.Random) -> int:
    return rng.choice(HOME_EVERY)


def mix_source(
    home: Sequence[Candidate],
    neighbours: dict[str, Sequence[Candidate]],
    meta_fn: MetaResolver,
    state: MixState,
    count: int,
    seed: int | str,
) -> list[Picked]:
    """Pick up to ``count`` songs following the rules in the module docstring. Deterministic given ``seed``.

    May return fewer than ``count`` when the neighbour pools run dry right after a home song (the caller tops up
    from its random fallback, which is never home)."""
    if count <= 0:
        return []
    rng = random.Random(seed)
    used = set(state.recent_ids)
    flags = list(state.recent_is_home)
    # Songs since the last home pick; a fresh station (no picks) starts on a home song.
    since = next((i for i, f in enumerate(flags) if f), None)
    if since is None:
        since = 99 if not flags else len(flags)
    last_home = bool(flags and flags[0])
    target = home_gap_target(rng)

    home_pool = _weighted_order([c for c in dict.fromkeys(home) if c.song_id not in state.negative_ids], rng)
    home_fresh = [c for c in home_pool if c.song_id not in used]
    if not home_fresh and home_pool:
        # Source exhausted: allow repeats, but not the songs just played.
        keep = max(0, min(len(home_pool) - 1, 40))
        recent = set([sid for sid, f in zip(state.recent_ids, flags) if f][:keep])
        home_fresh = [c for c in home_pool if c.song_id not in recent]

    pools: dict[str, list[Candidate]] = {}
    for name, cands in neighbours.items():
        seen: set[str] = set()
        out: list[Candidate] = []
        for c in cands:
            if c.song_id in seen or c.song_id in state.home_ids or c.song_id in state.negative_ids:
                continue
            seen.add(c.song_id)
            out.append(c)
        rng.shuffle(out)
        out.sort(key=lambda c: -c.weight)  # skipped/disliked leads sink
        pools[name] = out

    cycle = deque(NEIGHBOUR_CYCLE)
    cycle.rotate(-(len(used) % len(NEIGHBOUR_CYCLE)))

    window = [artist_key(a) for a in state.recent_artists if a]
    picked: list[Picked] = []
    picked_ids: set[str] = set()

    def ok(cand: Candidate, is_home: bool) -> Picked | None:
        if cand.song_id in picked_ids or (not is_home and cand.song_id in used):
            return None
        info = meta_fn(cand.song_id)
        if info is None:
            return None
        key = artist_key(info.artist)
        if key in state.excluded_artists or _norm(info.artist) in state.excluded_artists:
            return None
        if info.genre and _norm(info.genre) in state.excluded_genres:
            return None
        if not is_home and key in state.home_artists and cand.source != "affinity":
            return None  # the source's own artist only shows up through a home or affinity slot
        # The source's own artists may come back through the affinity pool sooner than a stranger could.
        gap = state.home_artist_gap if is_home else (min(2, state.artist_gap) if cand.source == "affinity" else state.artist_gap)
        if gap and key in window[:gap]:
            return None
        return Picked(song_id=cand.song_id, reason=cand.reason, info=info)

    def take_home() -> Picked | None:
        for i, cand in enumerate(home_fresh):
            if cand.song_id in picked_ids:
                continue
            p = ok(cand, True)
            if p:
                del home_fresh[i]
                return p
        return None

    def take_neighbour() -> Picked | None:
        for _ in range(len(cycle)):
            name = cycle[0]
            cycle.rotate(-1)
            pool = pools.get(name) or []
            while pool:
                cand = pool.pop(0)
                p = ok(cand, False)
                if p:
                    return p
        # Any pool not in the cycle (should not happen) before giving up.
        for pool in pools.values():
            while pool:
                p = ok(pool.pop(0), False)
                if p:
                    return p
        return None

    for _ in range(count):
        pick: Picked | None = None
        is_home = False
        if not last_home and since >= target:
            pick = take_home()
            is_home = pick is not None
        if pick is None:
            pick = take_neighbour()
        if pick is None and not last_home:
            pick = take_home()  # neighbours dry: a home song beats silence, never after a home song
            is_home = pick is not None
        if pick is None:
            break
        picked.append(pick)
        picked_ids.add(pick.song_id)
        window.insert(0, artist_key(pick.info.artist))
        if is_home:
            since, last_home, target = 0, True, home_gap_target(rng)
        else:
            since, last_home = since + 1, False
    return picked


@dataclass
class SourceInfo:
    """What a station stores about its source (JSON in stations.source)."""

    type: str
    id: str
    name: str
    home_artists: list[str] = field(default_factory=list)
    song_ids: list[str] = field(default_factory=list)
    seed_ids: list[str] = field(default_factory=list)
    weights: dict[str, float] = field(default_factory=dict)  # song_id -> home weight (popularity)
    similar_artists: list[str] = field(default_factory=list)
    genres: list[str] = field(default_factory=list)
    decade: int | None = None
