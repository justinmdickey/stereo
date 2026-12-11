"""Client for Navidrome via the OpenSubsonic API.

No credentials are stored: the app sends its own Subsonic token-auth query
params (u, t, s) on every station request and we forward them verbatim
(overriding v=1.16.1, c=stereo-radio, f=json).
"""

from __future__ import annotations

import logging
from typing import Any

import httpx

from ..models import SubsonicAuth

logger = logging.getLogger(__name__)


class SubsonicClient:
    def __init__(self, base_url: str, timeout: float = 15.0) -> None:
        self._base_url = base_url
        self._client = httpx.AsyncClient(base_url=base_url, timeout=timeout)

    async def aclose(self) -> None:
        await self._client.aclose()

    async def _call(self, auth: SubsonicAuth, op: str, extra: dict[str, Any] | None = None) -> dict[str, Any] | None:
        params: dict[str, Any] = auth.query_params()
        params.update(extra or {})
        try:
            resp = await self._client.get(f"/rest/{op}", params=params)
            resp.raise_for_status()
            body = resp.json()
        except (httpx.HTTPError, ValueError) as exc:
            logger.warning("Subsonic %s failed: %s", op, exc)
            return None
        sr = body.get("subsonic-response") if isinstance(body, dict) else None
        if not isinstance(sr, dict) or sr.get("status") != "ok":
            logger.warning("Subsonic %s error response: %s", op, body)
            return None
        return sr

    async def get_song(self, auth: SubsonicAuth, song_id: str) -> dict[str, Any] | None:
        """getSong -> {id, title, artist, album, genre, duration, coverArt, ...}"""
        sr = await self._call(auth, "getSong", {"id": song_id})
        song = sr.get("song") if sr else None
        return song if isinstance(song, dict) else None

    async def get_random_songs(self, auth: SubsonicAuth, count: int = 20) -> list[dict[str, Any]]:
        sr = await self._call(auth, "getRandomSongs", {"size": str(count)})
        # Subsonic: {"randomSongs": {"song": [...]}}
        block = (sr.get("randomSongs") or sr.get("random") or {}) if sr else {}
        songs = block.get("song") or block.get("songs") if isinstance(block, dict) else None
        if not isinstance(songs, list):
            return []
        return [s for s in songs if isinstance(s, dict) and s.get("id")]

    async def get_starred2(self, auth: SubsonicAuth) -> list[dict[str, Any]]:
        """Starred songs (fallback / seeding source)."""
        sr = await self._call(auth, "getStarred2")
        # getStarred2 answers {"starred2": {...}} (getStarred uses "starred").
        starred = (sr.get("starred2") or sr.get("starred")) if sr else None
        songs = starred.get("song") if isinstance(starred, dict) else None
        if not isinstance(songs, list):
            return []
        return [s for s in songs if isinstance(s, dict) and s.get("id")]

    async def ping(self, auth: SubsonicAuth) -> bool:
        """True when Navidrome accepts these credentials (used as station auth)."""
        return await self._call(auth, "ping") is not None

    async def search_artists(self, auth: SubsonicAuth, query: str, count: int = 5) -> list[dict[str, Any]]:
        """search3 artists -> [{id, name, ...}] best match first."""
        sr = await self._call(auth, "search3", {"query": query, "artistCount": str(count), "albumCount": "0", "songCount": "0"})
        res = sr.get("searchResult3") if sr else None
        artists = res.get("artist") if isinstance(res, dict) else None
        if not isinstance(artists, list):
            return []
        return [a for a in artists if isinstance(a, dict) and a.get("name")]

    async def get_genres(self, auth: SubsonicAuth) -> list[str]:
        sr = await self._call(auth, "getGenres")
        genres = sr.get("genres", {}).get("genre") if sr else None
        if not isinstance(genres, list):
            return []
        return [g["value"] for g in genres if isinstance(g, dict) and g.get("value") and g.get("songCount", 1)]

    async def genre_rows(self, auth: SubsonicAuth) -> list[dict[str, Any]] | None:
        """getGenres rows [{value, songCount, albumCount}] (every raw tag, empty ones too); None on failure."""
        sr = await self._call(auth, "getGenres")
        if sr is None:
            return None
        genres = (sr.get("genres") or {}).get("genre")
        return [g for g in genres or [] if isinstance(g, dict) and g.get("value")]

    async def all_albums(self, auth: SubsonicAuth, page: int = 500, max_albums: int = 100000) -> list[dict[str, Any]] | None:
        """Every album with its raw genre tags (getAlbumList2 pages); None when any page fails (no partial snapshots)."""
        out: list[dict[str, Any]] = []
        while len(out) < max_albums:
            sr = await self._call(auth, "getAlbumList2", {"type": "alphabeticalByName", "size": str(page), "offset": str(len(out))})
            if sr is None:
                return None
            rows = (sr.get("albumList2") or {}).get("album")
            rows = [a for a in rows or [] if isinstance(a, dict) and a.get("id")]
            out += rows
            if len(rows) < page:
                break
        return out

    async def songs_by_genre(self, auth: SubsonicAuth, genre: str, count: int = 50, offset: int = 0) -> list[dict[str, Any]]:
        sr = await self._call(auth, "getSongsByGenre", {"genre": genre, "count": str(count), "offset": str(offset)})
        songs = sr.get("songsByGenre", {}).get("song") if sr else None
        if not isinstance(songs, list):
            return []
        return [s for s in songs if isinstance(s, dict) and s.get("id")]

    async def get_artists(self, auth: SubsonicAuth) -> list[dict[str, Any]]:
        """Every library artist: [{id, name, albumCount, musicBrainzId?}]."""
        sr = await self._call(auth, "getArtists")
        index = sr.get("artists", {}).get("index") if sr else None
        out: list[dict[str, Any]] = []
        for group in index if isinstance(index, list) else []:
            for a in (group.get("artist") or []) if isinstance(group, dict) else []:
                if isinstance(a, dict) and a.get("name"):
                    out.append(a)
        return out

    async def artist_album_ids(self, auth: SubsonicAuth, artist_id: str) -> list[str]:
        sr = await self._call(auth, "getArtist", {"id": artist_id})
        albums = sr.get("artist", {}).get("album") if sr else None
        return [a["id"] for a in albums or [] if isinstance(a, dict) and a.get("id")]

    async def album_songs(self, auth: SubsonicAuth, album_id: str) -> list[dict[str, Any]]:
        sr = await self._call(auth, "getAlbum", {"id": album_id})
        songs = sr.get("album", {}).get("song") if sr else None
        return [s for s in songs or [] if isinstance(s, dict) and s.get("id")]


    async def get_artist(self, auth: SubsonicAuth, artist_id: str) -> dict[str, Any] | None:
        """getArtist -> {id, name, album: [...]} or None."""
        sr = await self._call(auth, "getArtist", {"id": artist_id})
        artist = sr.get("artist") if sr else None
        return artist if isinstance(artist, dict) else None

    async def get_album(self, auth: SubsonicAuth, album_id: str) -> dict[str, Any] | None:
        """getAlbum -> {id, name, artist, year, song: [...]} or None."""
        sr = await self._call(auth, "getAlbum", {"id": album_id})
        album = sr.get("album") if sr else None
        return album if isinstance(album, dict) else None

    async def get_playlist(self, auth: SubsonicAuth, playlist_id: str) -> dict[str, Any] | None:
        """getPlaylist -> {id, name, entry: [songs]} or None."""
        sr = await self._call(auth, "getPlaylist", {"id": playlist_id})
        pl = sr.get("playlist") if sr else None
        return pl if isinstance(pl, dict) else None

    async def similar_artist_names(self, auth: SubsonicAuth, artist_id: str, count: int = 20) -> list[str]:
        """getArtistInfo2 similarArtist names that are in the library (empty when the server has no agent)."""
        sr = await self._call(auth, "getArtistInfo2", {"id": artist_id, "count": str(count), "includeNotPresent": "false"})
        info = sr.get("artistInfo2") if sr else None
        sim = info.get("similarArtist") if isinstance(info, dict) else None
        return [a["name"] for a in sim or [] if isinstance(a, dict) and a.get("name")]

    async def search_songs(self, auth: SubsonicAuth, query: str, count: int = 30) -> list[dict[str, Any]]:
        sr = await self._call(auth, "search3", {"query": query, "artistCount": "0", "albumCount": "0", "songCount": str(count)})
        res = sr.get("searchResult3") if sr else None
        songs = res.get("song") if isinstance(res, dict) else None
        return [s for s in songs or [] if isinstance(s, dict) and s.get("id")]

    async def albums_by_year(self, auth: SubsonicAuth, start: int, end: int, count: int = 20) -> list[dict[str, Any]]:
        """getAlbumList2 type=byYear (fromYear/toYear; a reversed range lists newest first)."""
        sr = await self._call(auth, "getAlbumList2", {"type": "byYear", "fromYear": str(start), "toYear": str(end), "size": str(count)})
        albums = sr.get("albumList2", {}).get("album") if sr else None
        return [a for a in albums or [] if isinstance(a, dict) and a.get("id")]

    async def starred_artists_albums(self, auth: SubsonicAuth) -> tuple[list[str], list[str]]:
        """(starred artist names, artist names of starred albums), from getStarred2."""
        sr = await self._call(auth, "getStarred2")
        starred = (sr.get("starred2") or sr.get("starred")) if sr else None
        if not isinstance(starred, dict):
            return [], []
        artists = [a["name"] for a in starred.get("artist") or [] if isinstance(a, dict) and a.get("name")]
        albums = [a["artist"] for a in starred.get("album") or [] if isinstance(a, dict) and a.get("artist")]
        return artists, albums

    async def artist_album_names(self, auth: SubsonicAuth, artist_id: str) -> list[str]:
        sr = await self._call(auth, "getArtist", {"id": artist_id})
        albums = sr.get("artist", {}).get("album") if sr else None
        return [a.get("name") or a.get("title") or "" for a in albums or [] if isinstance(a, dict)]
