"""Pure song-selection logic (no I/O). Deterministic given a seed.

Candidate pools:
- ``similar``: similar_tracks of the last 1-2 played/liked songs (~60% share)
- ``clap``: CLAP text search on the station's clap_query (~40% share)
- ``artist``: tracks of include_artists (only when set)
- ``random``: filtered getRandomSongs fallback when the pools run dry

Filters: recently played (last N picks), excluded artists/genres, skipped/
disliked songs, at most 1 song per artist in any 5 consecutive picks, and
down-weighting of candidates whose seed song was skipped/disliked.
"""

from __future__ import annotations

import re

import random
from dataclasses import dataclass
from typing import Callable, Protocol, Sequence

from .taste import Taste


@dataclass(frozen=True)
class SongInfo:
    """Cached song metadata (from Navidrome getSong)."""

    song_id: str
    title: str
    artist: str
    album: str | None = None
    genre: str | None = None
    duration_sec: int | None = None
    cover_art: str | None = None


@dataclass(frozen=True)
class Candidate:
    song_id: str
    source: str  # "similar" | "clap" | "kin" | "genre" | "artist" | "random"
    reason: str
    seed_id: str | None = None  # song the candidate came from (for down-weighting)
    weight: float = 1.0  # multiplicative; <1 down-weights (e.g. skipped seed)


@dataclass(frozen=True)
class Picked:
    song_id: str
    reason: str
    info: SongInfo


@dataclass(frozen=True)
class SelectionState:
    played_recent: frozenset[str] = frozenset()  # drop songs played in last 200 picks
    recent_artists: Sequence[str] = ()  # artists of recent picks (newest first)
    excluded_artists: frozenset[str] = frozenset()
    excluded_genres: frozenset[str] = frozenset()
    negative_ids: frozenset[str] = frozenset()  # skipped/disliked songs
    artist_gap: int = 4  # an artist may not repeat within this many previous picks
    quota: dict[str, int] | None = None  # picks per round per source; None = DEFAULT_QUOTA
    required_genres: frozenset[str] = frozenset()  # lower-cased; when set, every pick must carry one of them...
    genre_artists: frozenset[str] = frozenset()  # ...or be by one of these artist_keys (the genre's artists + close kin)
    taste: Taste | None = None  # the listener's prior: weighted-random order per pool, blocked artists dropped
    named_artists: frozenset[str] = frozenset()  # artists this station names: never blocked or penalised by taste
    lane_tags: frozenset[str] = frozenset()  # genre tags of what the station is anchored on; strangers' tags are discounted
    artist_cap: int = 0  # at most this many songs per artist in one call, unless the pools run dry (0 = no cap)


class MetaResolver(Protocol):
    def __call__(self, song_id: str) -> SongInfo | None: ...


def _norm(s: str | None) -> str:
    return (s or "").strip().lower()


_FEAT = re.compile(r"\s*(?:,|;|/|\s&\s|\sfeat\.?\s|\sfeaturing\s|\sft\.?\s|\swith\s)\s*", re.IGNORECASE)


_GENRE_SPLIT = re.compile(r"\s*[;,/|]\s*")


def genre_tags(genre: str | None) -> set[str]:
    """A song's genre field as lower-cased tags ("Pop; Dance" -> {"pop", "dance"})."""
    return {g.lower() for g in _GENRE_SPLIT.split(genre or "") if g.strip()}


def lead_artist(s: str | None) -> str:
    """The first credited artist as written ("Willie Nelson, Bonnie Raitt" -> "Willie Nelson")."""
    return _FEAT.split((s or "").strip(), maxsplit=1)[0].strip()


def artist_key(s: str | None) -> str:
    """The lead artist, lower-cased: "Willie Nelson, Bonnie Raitt" and "Willie Nelson Featuring X" are both
    "willie nelson", so duets count against the same artist for spacing and exclusions."""
    return _norm(_FEAT.split((s or "").strip(), maxsplit=1)[0])


# Per-round share of each source. "similar" = sounds like a recent song, "clap" = matches the vibe text,
# "kin" = songs by artists like the current/requested ones, "genre" = requested genres, "artist" = the requested
# artists themselves. Mixing them keeps the station from chaining sound-alikes back to back.
REPEAT_DECAY = 0.6  # per recent pick by the same artist (taste-weighted stations)
LANE_MISS = 0.25  # weight of a candidate whose genre tags share nothing with the station's anchors
DEFAULT_QUOTA = {"similar": 2, "clap": 1, "kin": 1, "genre": 1, "artist": 1}
SOURCES = ("artist", "kin", "genre", "similar", "clap")


def _interleave(pools: dict[str, list[Candidate]], count: int, quota: dict[str, int] | None = None) -> list[Candidate]:
    """Deterministically interleave pools by per-round quota; ``random`` is appended last."""
    quota = quota or DEFAULT_QUOTA
    order: list[Candidate] = []
    remaining = {name: list(cands) for name, cands in pools.items() if cands}
    while any(remaining.get(n) and quota.get(n, 0) for n in SOURCES):
        for name in SOURCES:
            take = quota.get(name, 0)
            pool = remaining.get(name)
            if not pool or take == 0:
                continue
            n = min(take, len(pool))
            order.extend(pool[:n])
            del pool[:n]
    # Sources given no quota still come before random filler.
    for name in SOURCES:
        order.extend(remaining.get(name, []) if not quota.get(name, 0) else [])
    order.extend(remaining.get("random", []))
    return order


def select_tracks(
    candidates: Sequence[Candidate],
    meta_fn: MetaResolver,
    state: SelectionState,
    count: int,
    seed: int | str,
) -> list[Picked]:
    """Pick up to ``count`` songs. Deterministic given ``seed``.

    ``meta_fn`` resolves cached metadata for a song id (must be pure from the
    caller's perspective, e.g. backed by a dict/sqlite cache).
    """
    if count <= 0:
        return []
    rng = random.Random(seed)

    # Group by source, shuffle each pool for deterministic tie-breaking.
    pools: dict[str, list[Candidate]] = {name: [] for name in (*SOURCES, "random")}
    seen: set[str] = set()
    for cand in candidates:
        if cand.song_id in seen:
            continue
        seen.add(cand.song_id)
        pools.setdefault(cand.source, []).append(cand)
    taste = state.taste
    lane = state.lane_tags
    recent_counts: dict[str, int] = {}
    for a in state.recent_artists:
        recent_counts[artist_key(a)] = recent_counts.get(artist_key(a), 0) + 1
    for name, pool in pools.items():
        rng.shuffle(pool)
        if taste is None and not lane:
            # Stable-sort by weight so down-weighted candidates (e.g. seeds whose song was skipped) sink to the back.
            pool.sort(key=lambda c: -c.weight)
            continue

        def eff(c: Candidate) -> float:
            info = meta_fn(c.song_id)
            if info is None or name == "artist":
                return max(1e-6, c.weight)
            named = artist_key(info.artist) in state.named_artists
            bias = 1.0 if (taste is None or named) else taste.bias(artist_key(info.artist))
            own = genre_tags(info.genre)
            if lane and own and not (own & lane):
                bias = min(bias, 1.0) * LANE_MISS  # a neighbour from another scene: no taste boost either
            if taste is not None and not named:  # variety: the more an artist played lately, the less likely it plays again
                bias *= REPEAT_DECAY ** recent_counts.get(artist_key(info.artist), 0)
            return max(1e-6, c.weight * bias)

        # Weighted random order (Efraimidis-Spirakis): taste and closeness steer, they don't make the same few
        # artists win every time.
        pool.sort(key=lambda c: -(rng.random() ** (1.0 / eff(c))))

    ordered = _interleave(pools, count, state.quota)

    # Artist window: at most 1 song per artist in any 5 consecutive songs,
    # i.e. the artist must not appear in the previous 4 picks.
    gap = max(1, state.artist_gap)
    window = [artist_key(a) for a in state.recent_artists[:gap] if a]
    picked: list[Picked] = []
    per_artist: dict[str, int] = {}
    deferred: list[Candidate] = []

    def consider(cand: Candidate, capped: bool) -> None:
        if cand.song_id in state.played_recent or cand.song_id in state.negative_ids:
            return
        info = meta_fn(cand.song_id)
        if info is None:
            return
        key = artist_key(info.artist)
        if taste is not None and cand.source != "artist" and key not in state.named_artists and taste.blocked(key):
            return  # skipped over and over, never played: not on a station he didn't name the artist for
        if key in state.excluded_artists or _norm(info.artist) in state.excluded_artists:
            return
        if info.genre and _norm(info.genre) in state.excluded_genres:
            return
        # A requested genre is a hard rule: sound-alikes and similar artists must stay inside it.
        if (
            state.required_genres
            and cand.source != "genre"
            and not (genre_tags(info.genre) & state.required_genres)
            and key not in state.genre_artists
        ):
            return
        if key in window:
            return
        if capped and state.artist_cap and per_artist.get(key, 0) >= state.artist_cap:
            deferred.append(cand)  # his favourites must not take the whole batch: they wait for a second pass
            return
        picked.append(Picked(song_id=cand.song_id, reason=cand.reason, info=info))
        per_artist[key] = per_artist.get(key, 0) + 1
        window.insert(0, key)
        window[:] = window[:gap]

    for cand in ordered:
        if len(picked) >= count:
            break
        consider(cand, True)
    for cand in deferred:
        if len(picked) >= count:
            break
        consider(cand, False)
    return picked
