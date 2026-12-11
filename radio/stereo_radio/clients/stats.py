"""Optional client for the stereo-stats service (what the listener plays). Every failure degrades to "no taste data".

Auth: the same Subsonic credentials (u/t/s) the app sends with each radio request; stereo-stats checks them against
Navidrome and answers for that user. ``token`` + ``user`` (admin Bearer) is an optional fallback for when a request
carries no credentials.
"""

from __future__ import annotations

import logging
import time
from typing import Any

import httpx

from ..selection import artist_key

logger = logging.getLogger(__name__)

TTL = 900.0  # seconds a profile is reused


class StatsClient:
    def __init__(self, base_url: str | None, token: str | None = None, user: str | None = None, timeout: float = 5.0) -> None:
        self._base = base_url
        self._token = token
        self._user = user
        self._cache: dict[str, tuple[float, dict[str, int], tuple[str, ...]]] = {}
        self._range_cache: dict[str, tuple[float, dict[str, int]]] = {}
        self._client = httpx.AsyncClient(base_url=base_url or "http://stats.invalid", timeout=timeout)

    @property
    def enabled(self) -> bool:
        return bool(self._base)

    async def aclose(self) -> None:
        await self._client.aclose()

    async def _top(self, kind: str, limit: int, params: dict[str, Any], headers: dict[str, str]) -> list[dict]:
        resp = await self._client.get(f"/v1/stats/top/{kind}", params={**params, "range": "all", "limit": limit}, headers=headers)
        resp.raise_for_status()
        items = resp.json().get("items")
        return [i for i in items if isinstance(i, dict)] if isinstance(items, list) else []

    async def profile(self, subsonic: dict[str, str] | None = None) -> tuple[dict[str, int], tuple[str, ...]]:
        """(artist_key -> plays, most played song ids) for the caller. Cached 15 minutes; stale data beats none.

        ``subsonic`` is the caller's {u, t, s}; it is never stored or logged (only the user name keys the cache)."""
        if not self._base:
            return {}, ()
        if subsonic and subsonic.get("u") and subsonic.get("t") and subsonic.get("s"):
            who, params, headers = subsonic["u"], {k: subsonic[k] for k in ("u", "t", "s")}, {}
        elif self._token and self._user:
            who, params, headers = self._user, {"user": self._user}, {"Authorization": f"Bearer {self._token}"}
        else:
            return {}, ()
        hit = self._cache.get(who)
        now = time.monotonic()
        if hit and now - hit[0] < TTL:
            return hit[1], hit[2]
        try:
            artists = await self._top("artists", 300, params, headers)
            songs = await self._top("songs", 60, params, headers)
        except (httpx.HTTPError, ValueError) as exc:
            # Not the exception text: httpx puts the request URL (with the token and salt) in it.
            status = exc.response.status_code if isinstance(exc, httpx.HTTPStatusError) else type(exc).__name__
            logger.warning("stats service unavailable (%s)", status)
            return (hit[1], hit[2]) if hit else ({}, ())
        plays: dict[str, int] = {}
        for a in artists:
            key = artist_key(str(a.get("name") or ""))
            if key and int(a.get("plays") or 0) > 0:
                plays[key] = plays.get(key, 0) + int(a["plays"])
        top = tuple(s["nd_song_id"] for s in songs if s.get("nd_song_id"))
        self._cache[who] = (now, plays, top)
        return plays, top

    async def artist_plays(self, subsonic: dict[str, str] | None, rng: str) -> dict[str, int]:
        """artist_key -> plays within a stats range ("30d", "6m", ...), for Discover's recent-taste seeds. {} on any failure."""
        if not self._base:
            return {}
        if subsonic and subsonic.get("u") and subsonic.get("t") and subsonic.get("s"):
            who, params, headers = subsonic["u"], {k: subsonic[k] for k in ("u", "t", "s")}, {}
        elif self._token and self._user:
            who, params, headers = self._user, {"user": self._user}, {"Authorization": f"Bearer {self._token}"}
        else:
            return {}
        ck = f"{who}|{rng}"
        hit = self._range_cache.get(ck)
        now = time.monotonic()
        if hit and now - hit[0] < TTL:
            return hit[1]
        try:
            resp = await self._client.get("/v1/stats/top/artists", params={**params, "range": rng, "limit": 100}, headers=headers)
            resp.raise_for_status()
            items = resp.json().get("items")
        except (httpx.HTTPError, ValueError) as exc:
            status = exc.response.status_code if isinstance(exc, httpx.HTTPStatusError) else type(exc).__name__
            logger.warning("stats range unavailable (%s)", status)
            return hit[1] if hit else {}
        plays: dict[str, int] = {}
        for a in items if isinstance(items, list) else []:
            if isinstance(a, dict):
                key = artist_key(str(a.get("name") or ""))
                if key and int(a.get("plays") or 0) > 0:
                    plays[key] = plays.get(key, 0) + int(a["plays"])
        self._range_cache[ck] = (now, plays)
        return plays

    async def unmatched(self, subsonic: dict[str, str] | None = None, limit: int = 30) -> list[dict]:
        """Spotify-history tracks that matched nothing in the library (``/v1/import/unmatched``), most played first.

        [] when stats is off, has no credentials for this caller, or fails."""
        if not self._base:
            return []
        if subsonic and subsonic.get("u") and subsonic.get("t") and subsonic.get("s"):
            params, headers = {k: subsonic[k] for k in ("u", "t", "s")}, {}
        elif self._token and self._user:
            params, headers = {"user": self._user}, {"Authorization": f"Bearer {self._token}"}
        else:
            return []
        try:
            resp = await self._client.get("/v1/import/unmatched", params={**params, "limit": limit}, headers=headers)
            resp.raise_for_status()
            items = resp.json().get("items")
        except (httpx.HTTPError, ValueError) as exc:
            status = exc.response.status_code if isinstance(exc, httpx.HTTPStatusError) else type(exc).__name__
            logger.warning("stats unmatched unavailable (%s)", status)
            return []
        return [i for i in items if isinstance(i, dict)] if isinstance(items, list) else []
