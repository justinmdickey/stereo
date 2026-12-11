"""The listener's taste as a prior for every free-form pick (pure, no I/O).

Two sources feed it:
- the stats service (optional): what he actually plays, as artist play counts and his most played songs;
- the radio's own history across *all* stations: what he skipped or disliked, and what he liked.

``Taste.bias(artist_key)`` is a multiplier for a candidate's weight: above 1 for artists he plays or liked, below 1
for artists he keeps skipping, and a mild discount for artists he has never played once a play history exists
(that is what random "filler" looks like). ``Taste.blocked(artist_key)`` is true for artists skipped over and over
with nothing in their favour; those are dropped from free-form stations (never from a station he asked for by name).
"""

from __future__ import annotations

import math
from dataclasses import dataclass, field

UNKNOWN_BIAS = 0.6  # never played, no feedback, while a play history exists: filler
SKIP_BASE = 0.5  # every net skip halves the artist's weight
BLOCK_SKIPS = 3  # this many net skips with nothing in the artist's favour = blocked
BLOCK_RATE = 0.4  # ...and at least this share of their picks was skipped
PLAY_GAIN = 0.6  # per doubling of plays
MAX_BOOST = 2.5
FLOOR = 0.05


@dataclass(frozen=True)
class ArtistFeedback:
    """Cross-station history for one artist."""

    picks: int = 0  # times the radio picked one of their songs
    skips: float = 0.0  # skipped or disliked, any station, aged: 1 under 30 days, 0.5 up to 90, then 0
    likes: int = 0


@dataclass(frozen=True)
class Taste:
    plays: dict[str, int] = field(default_factory=dict)  # artist_key -> plays (stats service)
    feedback: dict[str, ArtistFeedback] = field(default_factory=dict)  # artist_key -> history
    top_song_ids: tuple[str, ...] = ()  # his most played songs (Navidrome ids), best first

    @property
    def has_history(self) -> bool:
        return bool(self.plays)

    def net_skips(self, key: str) -> float:
        fb = self.feedback.get(key)
        if not fb:
            return 0.0
        return max(0.0, fb.skips - 2 * fb.likes - math.log2(1 + self.plays.get(key, 0)))

    def blocked(self, key: str) -> bool:
        fb = self.feedback.get(key)
        return (
            fb is not None
            and self.net_skips(key) >= BLOCK_SKIPS
            and fb.skips >= BLOCK_RATE * max(1, fb.picks)  # skipped often, not just picked often
            and self.plays.get(key, 0) == 0
        )

    def bias(self, key: str) -> float:
        if not key:
            return 1.0
        plays = self.plays.get(key, 0)
        fb = self.feedback.get(key)
        w = 1.0
        if plays:
            w *= min(MAX_BOOST, 1.0 + PLAY_GAIN * math.log2(1 + plays))
        elif self.has_history and not (fb and fb.likes):
            w *= UNKNOWN_BIAS
        if fb and fb.likes:
            w *= min(2.0, 1.0 + 0.5 * fb.likes)
        w *= SKIP_BASE ** self.net_skips(key)
        return max(FLOOR, w)

    def anchor_artists(self, n: int = 20) -> list[str]:
        return sorted(self.plays, key=lambda k: -self.plays[k])[:n]


EMPTY = Taste()
