"""Upstream clients for Discover: MusicBrainz, ListenBrainz and Lidarr.

MusicBrainz asks for at most one request a second and a User-Agent that names the app; the agent here carries no
personal details. Lidarr's key is sent as a header and is never logged (errors report the status code only).
"""

from __future__ import annotations

import asyncio
import logging
import time
from typing import Any

import httpx

logger = logging.getLogger(__name__)

MB_URL = "https://musicbrainz.org/ws/2"
LB_SIMILAR_URL = "https://labs.api.listenbrainz.org/similar-artists/json"
LB_ALGORITHM = "session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30"
USER_AGENT = "Stereo/0.1.0 (self-hosted)"
WIKIDATA_URL = "https://www.wikidata.org/w/api.php"
COMMONS_FILE = "https://commons.wikimedia.org/wiki/Special:FilePath/"
CAA_URL = "https://coverartarchive.org"


class MusicBrainzClient:
    def __init__(self, interval: float = 1.0, client: httpx.AsyncClient | None = None) -> None:
        self._interval = interval
        self._last = 0.0
        self._gate = asyncio.Lock()
        self._client = client or httpx.AsyncClient(timeout=20.0, headers={"User-Agent": USER_AGENT})

    async def aclose(self) -> None:
        await self._client.aclose()

    async def _get(self, url: str, params: dict[str, str], method: str = "GET", follow: bool = False) -> httpx.Response:
        """One request at a time, spaced by the interval (MusicBrainz, Wikidata and the Cover Art Archive share the gate;
        the pace is MusicBrainz's 1 request a second)."""
        async with self._gate:
            wait = self._last + self._interval - time.monotonic()
            if wait > 0:
                await asyncio.sleep(wait)
            try:
                return await self._client.request(method, url, params=params, follow_redirects=follow)
            finally:
                self._last = time.monotonic()

    async def release_groups(self, artist_mbid: str, types: str = "album|ep", pages: int = 1) -> list[dict[str, Any]]:
        """Release groups of an artist: [{id, title, primary, secondary: [..], date}]. ``types`` is MusicBrainz's ``type``
        filter; ``pages`` of 100 are read. Raises httpx.HTTPError."""
        out: list[dict[str, Any]] = []
        for page in range(max(1, pages)):
            resp = await self._get(f"{MB_URL}/release-group", {"artist": artist_mbid, "type": types, "limit": "100",
                                                                "offset": str(page * 100), "fmt": "json"})
            resp.raise_for_status()
            rows = resp.json().get("release-groups") or []
            for g in rows:
                if isinstance(g, dict) and g.get("id") and g.get("title"):
                    out.append({"id": g["id"], "title": g["title"], "primary": g.get("primary-type") or "",
                                "secondary": list(g.get("secondary-types") or []), "date": g.get("first-release-date") or ""})
            if len(rows) < 100:
                break
        return out

    async def search_artists(self, query: str, limit: int = 8) -> list[dict[str, Any]]:
        """MusicBrainz artist search: [{mbid, name, disambiguation, type, country, area, since}]. Raises httpx.HTTPError."""
        resp = await self._get(f"{MB_URL}/artist", {"query": query, "limit": str(limit), "fmt": "json"})
        resp.raise_for_status()
        out = []
        for a in resp.json().get("artists") or []:
            if not (isinstance(a, dict) and a.get("id") and a.get("name")):
                continue
            begin = ((a.get("life-span") or {}).get("begin") or "")[:4]
            out.append({"mbid": a["id"], "name": a["name"], "disambiguation": a.get("disambiguation") or "",
                        "type": a.get("type") or "", "country": a.get("country") or "",
                        "area": (a.get("area") or {}).get("name") or "", "since": begin})
        return out

    async def search_release_groups(self, query: str, limit: int = 8) -> list[dict[str, Any]]:
        """MusicBrainz release-group search: [{mbid, title, artist, artistMbid, primary, date}]. Raises httpx.HTTPError."""
        resp = await self._get(f"{MB_URL}/release-group", {"query": query, "limit": str(limit), "fmt": "json"})
        resp.raise_for_status()
        out = []
        for g in resp.json().get("release-groups") or []:
            if not (isinstance(g, dict) and g.get("id") and g.get("title")):
                continue
            credit = [c for c in g.get("artist-credit") or [] if isinstance(c, dict) and isinstance(c.get("artist"), dict)]
            if not credit:
                continue
            out.append({"mbid": g["id"], "title": g["title"], "artist": "".join((c.get("name") or c["artist"].get("name") or "") + (c.get("joinphrase") or "") for c in credit),
                        "artistMbid": credit[0]["artist"].get("id") or "", "primary": g.get("primary-type") or "",
                        "secondary": list(g.get("secondary-types") or []), "date": g.get("first-release-date") or ""})
        return out


    async def artist_image(self, artist_mbid: str) -> str | None:
        """A Wikimedia Commons image URL (about 256 px wide) for an artist, or None.

        MusicBrainz url-rels: a direct ``image`` relation wins, else the Wikidata item's P18 (image) claim. The URL is
        Commons' ``Special:FilePath`` with a width, which redirects to a thumbnail. Raises httpx.HTTPError."""
        resp = await self._get(f"{MB_URL}/artist/{artist_mbid}", {"inc": "url-rels", "fmt": "json"})
        resp.raise_for_status()
        wikidata = ""
        for rel in resp.json().get("relations") or []:
            res = ((rel or {}).get("url") or {}).get("resource") or ""
            kind = (rel or {}).get("type")
            if kind == "image":
                name = commons_file_name(res)
                if name:
                    return commons_thumb(name)
            elif kind == "wikidata" and "/wiki/Q" in res:
                wikidata = res.rsplit("/", 1)[-1]
        if not wikidata:
            return None
        wd = await self._get(WIKIDATA_URL, {"action": "wbgetclaims", "entity": wikidata, "property": "P18", "format": "json"})
        wd.raise_for_status()
        for claim in (wd.json().get("claims") or {}).get("P18") or []:
            value = (((claim or {}).get("mainsnak") or {}).get("datavalue") or {}).get("value")
            if isinstance(value, str) and value.strip():
                return commons_thumb(value.strip())
        return None

    async def has_cover(self, url: str) -> bool:
        """Whether a Cover Art Archive image URL exists (HEAD, redirects followed). False on any failure."""
        try:
            resp = await self._get(url, {}, method="HEAD", follow=True)
        except httpx.HTTPError:
            return False
        return resp.status_code == 200

    async def release_group_cover(self, rg_mbid: str, deep: bool = False) -> str | None:
        """A Cover Art Archive front-cover URL for a release group, or None. ``deep`` also tries up to three of its releases
        (one extra MusicBrainz call) for a release group the archive has no art for itself."""
        url = f"{CAA_URL}/release-group/{rg_mbid}/front-250"
        if await self.has_cover(url):
            return url
        if not deep:
            return None
        try:
            resp = await self._get(f"{MB_URL}/release-group/{rg_mbid}", {"inc": "releases", "fmt": "json"})
            resp.raise_for_status()
            ids = [r["id"] for r in resp.json().get("releases") or [] if isinstance(r, dict) and r.get("id")][:3]
        except (httpx.HTTPError, ValueError):
            return None
        for rid in ids:
            u = f"{CAA_URL}/release/{rid}/front-250"
            if await self.has_cover(u):
                return u
        return None


def commons_file_name(resource: str) -> str:
    """'https://commons.wikimedia.org/wiki/File:A_b.jpg' -> 'A_b.jpg' ('' for any other link)."""
    from urllib.parse import unquote
    if "commons.wikimedia.org/wiki/File:" not in resource:
        return ""
    return unquote(resource.split("File:", 1)[1].split("?", 1)[0]).strip()


def commons_thumb(name: str, width: int = 256) -> str:
    from urllib.parse import quote
    return f"{COMMONS_FILE}{quote(name.replace(' ', '_'))}?width={width}"


class ListenBrainzClient:
    def __init__(self, client: httpx.AsyncClient | None = None) -> None:
        self._client = client or httpx.AsyncClient(timeout=20.0, headers={"User-Agent": USER_AGENT})

    async def aclose(self) -> None:
        await self._client.aclose()

    async def similar_artists(self, mbid: str) -> list[dict[str, Any]]:
        """[{mbid, name, score}] best first. Raises httpx.HTTPError."""
        resp = await self._client.get(LB_SIMILAR_URL, params={"artist_mbids": mbid, "algorithm": LB_ALGORITHM})
        resp.raise_for_status()
        body = resp.json()
        rows = body if isinstance(body, list) else []
        out = [{"mbid": r["artist_mbid"], "name": r.get("name") or "", "score": float(r.get("score") or 0)}
               for r in rows if isinstance(r, dict) and r.get("artist_mbid") and r.get("name")]
        return sorted(out, key=lambda r: -r["score"])


class LidarrError(Exception):
    """A Lidarr call failed; the message never includes the URL, headers or key."""


class LidarrOptionError(LidarrError):
    """The caller asked for a root folder or profile Lidarr does not have."""


class LidarrClient:
    def __init__(self, base_url: str | None, api_key: str | None, timeout: float = 30.0, client: httpx.AsyncClient | None = None) -> None:
        self._base = base_url
        self._key = api_key
        self._client = client or httpx.AsyncClient(base_url=base_url or "http://lidarr.invalid", timeout=timeout)

    @property
    def enabled(self) -> bool:
        return bool(self._base and self._key)

    async def aclose(self) -> None:
        await self._client.aclose()

    async def _req(self, method: str, path: str, **kw: Any) -> Any:
        try:
            resp = await self._client.request(method, f"/api/v1{path}", headers={"X-Api-Key": self._key or ""}, **kw)
            resp.raise_for_status()
            return resp.json() if resp.content else None
        except httpx.HTTPStatusError as exc:
            raise LidarrError(f"lidarr answered {exc.response.status_code} for {method} {path}") from None
        except (httpx.HTTPError, ValueError) as exc:
            raise LidarrError(f"lidarr unreachable ({type(exc).__name__})") from None

    async def _defaults(self) -> dict[str, Any]:
        """The first root folder, quality profile and metadata profile Lidarr has (its own lists)."""
        roots = await self._req("GET", "/rootfolder")
        quality = await self._req("GET", "/qualityprofile")
        meta = await self._req("GET", "/metadataprofile")
        if not (roots and quality and meta):
            raise LidarrError("lidarr has no root folder or profile configured")
        root = roots[0]
        return {"rootFolderPath": root["path"], "qualityProfileId": quality[0]["id"],
                "metadataProfileId": root.get("defaultMetadataProfileId") or meta[0]["id"]}

    async def library(self) -> dict[str, list[dict[str, Any]]]:
        """What Lidarr already has or wants (read only): {albums: [{mbid, title, artist, files, monitored}],
        artists: [{mbid, name, monitored}]}. ``files`` is the number of downloaded tracks. Raises LidarrError."""
        albums, artists = [], []
        for a in await self._req("GET", "/album") or []:
            if not isinstance(a, dict) or not a.get("foreignAlbumId"):
                continue
            stats = a.get("statistics") or {}
            ar = a.get("artist") or {}
            albums.append({"mbid": a["foreignAlbumId"], "title": a.get("title") or "", "artist": ar.get("artistName") or "",
                           "files": int(stats.get("trackFileCount") or 0), "monitored": bool(a.get("monitored"))})
        for a in await self._req("GET", "/artist") or []:
            if isinstance(a, dict) and a.get("foreignArtistId"):
                artists.append({"mbid": a["foreignArtistId"], "name": a.get("artistName") or "", "monitored": bool(a.get("monitored"))})
        return {"albums": albums, "artists": artists}

    async def add_artist(self, mbid: str) -> str:
        """Add an artist monitored and search for its albums. Returns 'added' or 'exists'."""
        found = await self._req("GET", "/artist/lookup", params={"term": f"lidarr:{mbid}"})
        if not found:
            raise LidarrError("lidarr does not know this artist")
        artist = found[0]
        if artist.get("id"):
            return "exists"
        d = await self._defaults()
        body = {**artist, **d, "monitored": True, "addOptions": {"monitor": "all", "searchForMissingAlbums": True}}
        await self._req("POST", "/artist", json=body)
        return "added"

    async def add_album(self, mbid: str) -> str:
        """Add or monitor one album (release group) and trigger a search. Returns 'added' or 'monitored'."""
        found = await self._req("GET", "/album/lookup", params={"term": f"lidarr:{mbid}"})
        if not found:
            raise LidarrError("lidarr does not know this album")
        album = found[0]
        if album.get("id"):  # the artist is already in Lidarr: monitor the album and search
            await self._req("PUT", f"/album/{album['id']}", json={**album, "monitored": True})
            await self._req("POST", "/command", json={"name": "AlbumSearch", "albumIds": [album["id"]]})
            return "monitored"
        d = await self._defaults()
        artist = {**(album.get("artist") or {}), **d, "monitored": True, "addOptions": {"monitor": "none", "searchForMissingAlbums": False}}
        body = {**album, "monitored": True, "artist": artist, "addOptions": {"searchForNewAlbum": True}}
        await self._req("POST", "/album", json=body)
        return "added"


    # --- Requests (search, preview, add with a monitor choice, status) ---

    async def lookup_artists(self, term: str) -> list[dict[str, Any]]:
        return [a for a in await self._req("GET", "/artist/lookup", params={"term": term}) or [] if isinstance(a, dict) and a.get("foreignArtistId")]

    async def lookup_albums(self, term: str) -> list[dict[str, Any]]:
        return [a for a in await self._req("GET", "/album/lookup", params={"term": term}) or [] if isinstance(a, dict) and a.get("foreignAlbumId")]

    async def artists(self) -> list[dict[str, Any]]:
        return [a for a in await self._req("GET", "/artist") or [] if isinstance(a, dict)]

    async def albums_of(self, artist_id: int) -> list[dict[str, Any]]:
        return [a for a in await self._req("GET", "/album", params={"artistId": artist_id}) or [] if isinstance(a, dict)]

    async def albums_by_mbid(self, mbids: list[str]) -> list[dict[str, Any]]:
        out = []
        for m in mbids:
            out += [a for a in await self._req("GET", "/album", params={"foreignAlbumId": m}) or [] if isinstance(a, dict)]
        return out

    async def queue(self) -> list[dict[str, Any]]:
        body = await self._req("GET", "/queue", params={"pageSize": 200, "includeUnknownArtistItems": "false"})
        return [r for r in (body or {}).get("records") or [] if isinstance(r, dict)]

    async def history(self, size: int = 300) -> list[dict[str, Any]]:
        body = await self._req("GET", "/history", params={"pageSize": size, "sortKey": "date", "sortDirection": "descending"})
        return [r for r in (body or {}).get("records") or [] if isinstance(r, dict)]

    async def options(self) -> dict[str, Any]:
        """What the More options sheet offers: root folders, quality profiles, metadata profiles, and the default of each."""
        roots = await self._req("GET", "/rootfolder") or []
        quality = await self._req("GET", "/qualityprofile") or []
        meta = await self._req("GET", "/metadataprofile") or []
        d = await self.defaults(roots, quality, meta)
        return {"rootFolders": [{"path": r["path"], "name": r.get("name") or r["path"]} for r in roots],
                "qualityProfiles": [{"id": q["id"], "name": q.get("name") or str(q["id"])} for q in quality],
                "metadataProfiles": [{"id": m["id"], "name": m.get("name") or str(m["id"])} for m in meta],
                "defaults": d}

    _DEFAULTS_TTL = 3600.0

    async def defaults(self, roots: list | None = None, quality: list | None = None, meta: list | None = None) -> dict[str, Any]:
        """Root folder, quality profile and metadata profile that most existing Lidarr artists use (cached an hour),
        falling back to Lidarr's first of each when it has no artists. Ids that no longer exist are not used."""
        cached = getattr(self, "_defaults_cache", None)
        if cached and time.monotonic() - cached[0] < self._DEFAULTS_TTL:
            return dict(cached[1])
        roots = roots if roots is not None else await self._req("GET", "/rootfolder") or []
        quality = quality if quality is not None else await self._req("GET", "/qualityprofile") or []
        meta = meta if meta is not None else await self._req("GET", "/metadataprofile") or []
        if not (roots and quality and meta):
            raise LidarrError("lidarr has no root folder or profile configured")
        paths, qids, mids = {r["path"] for r in roots}, {q["id"] for q in quality}, {m["id"] for m in meta}
        from collections import Counter
        tally = Counter((a.get("rootFolderPath"), a.get("qualityProfileId"), a.get("metadataProfileId"))
                        for a in await self.artists() if a.get("rootFolderPath") in paths and a.get("qualityProfileId") in qids
                        and a.get("metadataProfileId") in mids)
        if tally:
            root, q, m = tally.most_common(1)[0][0]
        else:
            root, q, m = roots[0]["path"], quality[0]["id"], roots[0].get("defaultMetadataProfileId") or meta[0]["id"]
            if m not in mids:
                m = meta[0]["id"]
        out = {"rootFolderPath": root, "qualityProfileId": q, "metadataProfileId": m}
        self._defaults_cache = (time.monotonic(), out)
        return dict(out)

    async def _resolve_options(self, override: dict[str, Any] | None) -> dict[str, Any]:
        d = await self.defaults()
        if not override:
            return d
        o = {k: v for k, v in override.items() if v not in (None, "")}
        if o:
            opts = await self.options()
            if "rootFolderPath" in o and o["rootFolderPath"] not in {r["path"] for r in opts["rootFolders"]}:
                raise LidarrOptionError("unknown root folder")
            if "qualityProfileId" in o and o["qualityProfileId"] not in {q["id"] for q in opts["qualityProfiles"]}:
                raise LidarrOptionError("unknown quality profile")
            if "metadataProfileId" in o and o["metadataProfileId"] not in {m["id"] for m in opts["metadataProfiles"]}:
                raise LidarrOptionError("unknown metadata profile")
        return {**d, **o}

    async def monitor_albums(self, ids: list[int], monitored: bool = True) -> None:
        if ids:
            await self._req("PUT", "/album/monitor", json={"albumIds": ids, "monitored": monitored})

    async def search_albums(self, ids: list[int]) -> None:
        if ids:
            await self._req("POST", "/command", json={"name": "AlbumSearch", "albumIds": ids})

    async def request_artist(self, mbid: str, monitor: str, album_mbids: list[str] | None = None,
                             options: dict[str, Any] | None = None) -> dict[str, Any]:
        """Get an artist's albums wanted. ``monitor``: all | new | album | pick (album and pick need ``album_mbids``).

        New artist: POST /artist (monitor all / future / none), with the chosen albums monitored once Lidarr has loaded them.
        Artist already in Lidarr: nothing is re-added; the chosen albums are monitored (PUT /album/monitor) and searched.
        Returns {artistId, existed, pending: [album mbids Lidarr has not loaded yet], searched: [album ids]}."""
        album_mbids = list(album_mbids or [])
        found = await self.lookup_artists(f"lidarr:{mbid}")
        if not found:
            raise LidarrError("lidarr does not know this artist")
        artist = found[0]
        existed = bool(artist.get("id"))
        pick = monitor in ("album", "pick")
        if not existed:
            d = await self._resolve_options(options)
            add = {"monitor": {"all": "all", "new": "future"}.get(monitor, "none"),
                   "searchForMissingAlbums": monitor == "all", "monitored": True}
            if pick:
                add["albumsToMonitor"] = album_mbids
            body = {**artist, **d, "monitored": True, "monitorNewItems": "none" if pick else "all", "addOptions": add}
            created = await self._req("POST", "/artist", json=body) or {}
            artist_id = created.get("id")
            if monitor in ("all", "new"):
                return {"artistId": artist_id, "existed": False, "pending": [], "searched": []}
            if not artist_id:
                return {"artistId": None, "existed": False, "pending": album_mbids, "searched": []}
        else:
            artist_id = artist["id"]
            if not artist.get("monitored") or monitor == "new":
                await self._req("PUT", f"/artist/{artist_id}", json={**artist, "monitored": True,
                                                                     "monitorNewItems": "none" if pick else "all"})
        if monitor == "new":
            return {"artistId": artist_id, "existed": existed, "pending": [], "searched": []}
        have = {a["foreignAlbumId"]: a for a in await self.albums_of(artist_id) if a.get("foreignAlbumId")}
        want = list(have) if monitor == "all" else album_mbids
        ids, pending = [], []
        for m in want:
            a = have.get(m)
            if a is None:
                pending.append(m)
            elif int((a.get("statistics") or {}).get("trackFileCount") or 0) == 0:
                ids.append(a["id"])
        if ids:
            await self.monitor_albums(ids, True)
            await self.search_albums(ids)
        if existed and pending:  # an artist Lidarr already has, with an album outside its list: add that album on its own
            still = []
            for m in pending:
                try:
                    await self.add_album(m)
                except LidarrError:
                    still.append(m)
            pending = still
        return {"artistId": artist_id, "existed": existed, "pending": pending, "searched": ids}

    async def finish_pending(self, artist_id: int, album_mbids: list[str]) -> list[str]:
        """Monitor and search albums that Lidarr had not loaded when the artist was added; returns those still missing."""
        have = {a["foreignAlbumId"]: a for a in await self.albums_of(artist_id) if a.get("foreignAlbumId")}
        ids = [have[m]["id"] for m in album_mbids if m in have and int((have[m].get("statistics") or {}).get("trackFileCount") or 0) == 0]
        if ids:
            await self.monitor_albums(ids, True)
            await self.search_albums(ids)
        return [m for m in album_mbids if m not in have]
