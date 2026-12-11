"""Client for AudioMuse-AI (music similarity engine).

Endpoint shapes taken from the Flask source in ref/:
- GET /api/similar_tracks?item_id=&n=  -> list of {item_id, title, author,
  album, distance} (ref/app_ivf.py, get_similar_tracks_endpoint docstring).
- POST /api/clap/search {"query": str, "limit": int} ->
  {"query": ..., "results": [...], "count": N} where results carry item_id
  plus song fields (ref/app_clap_search.py, clap_search_api).
- GET /api/similar_artists?artist=&n= -> list of {artist, artist_id,
  divergence} (ref/app_artist_similarity.py).
- GET /api/artist_tracks?artist= -> list of {item_id, title, author}
  (ref/app_artist_similarity.py, get_artist_tracks_endpoint).
"""

from __future__ import annotations

import logging
from typing import Any

import httpx

logger = logging.getLogger(__name__)


class AudioMuseClient:
    def __init__(self, base_url: str, token: str | None = None, timeout: float = 15.0) -> None:
        self._base_url = base_url
        headers: dict[str, str] = {}
        if token:
            headers["Authorization"] = f"Bearer {token}"
        self._client = httpx.AsyncClient(base_url=base_url, headers=headers, timeout=timeout)

    async def aclose(self) -> None:
        await self._client.aclose()

    async def _get(self, path: str, params: dict[str, Any]) -> Any | None:
        try:
            resp = await self._client.get(path, params=params)
            if resp.status_code == 404:
                # Song not analysed yet (AudioMuse is still working through the library): just no candidates.
                logger.debug("AudioMuse GET %s: not analysed yet", path)
                return None
            resp.raise_for_status()
            return resp.json()
        except (httpx.HTTPError, ValueError) as exc:
            logger.warning("AudioMuse GET %s failed: %s", path, exc)
            return None

    async def _post(self, path: str, json: dict[str, Any]) -> Any | None:
        try:
            resp = await self._client.post(path, json=json)
            resp.raise_for_status()
            return resp.json()
        except (httpx.HTTPError, ValueError) as exc:
            logger.warning("AudioMuse POST %s failed: %s", path, exc)
            return None

    async def similar_tracks(self, item_id: str, n: int = 30) -> list[dict[str, Any]]:
        """Songs that sound like item_id (a Navidrome song id)."""
        data = await self._get("/api/similar_tracks", {"item_id": item_id, "n": n})
        if not isinstance(data, list):
            return []
        return [row for row in data if isinstance(row, dict) and row.get("item_id")]

    async def clap_search(self, query: str, limit: int = 30) -> list[dict[str, Any]]:
        """Text query -> songs matching the description."""
        data = await self._post("/api/clap/search", {"query": query, "limit": limit})
        if not isinstance(data, dict) or not isinstance(data.get("results"), list):
            return []
        return [row for row in data["results"] if isinstance(row, dict) and row.get("item_id")]

    async def similar_artists(self, artist: str, n: int = 10) -> list[dict[str, Any]]:
        data = await self._get("/api/similar_artists", {"artist": artist, "n": n})
        if not isinstance(data, list):
            return []
        return [row for row in data if isinstance(row, dict) and row.get("artist")]

    async def artist_tracks(self, artist: str) -> list[dict[str, Any]]:
        data = await self._get("/api/artist_tracks", {"artist": artist})
        if not isinstance(data, list):
            return []
        return [row for row in data if isinstance(row, dict) and row.get("item_id")]