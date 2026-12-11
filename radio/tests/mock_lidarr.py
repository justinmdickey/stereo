"""An in-memory stand-in for Lidarr's v1 API, enough for the Requests feature. Shared by the radio tests (through respx)
and by linux/dev/mock_lidarr.py (a real HTTP server for screenshots). Every name is invented; nothing here is a key or an
address. Field names follow Lidarr's openapi.json (checked against live read-only responses)."""

from __future__ import annotations

import time
from typing import Any, Callable
from urllib.parse import parse_qs, urlparse

import httpx


def mbid(prefix: str, n: int) -> str:
    return f"{prefix}-0000-0000-0000-{n:012d}"


# artist: (n, name, type, disambiguation, genres, overview)
ARTISTS = {
    "static": dict(mbid=mbid("a0000001", 1), name="Harbour Static", type="Group", dis="indie rock band from Leeds", genres=["Indie Rock"],
                   overview="Four-piece known for tape-hiss guitars and slow-burn choruses. Not to be confused with the Norwegian ambient artist of the same name."),
    "static_no": dict(mbid=mbid("a0000001", 2), name="Harbour Static", type="Person", dis="ambient producer from Norway", genres=["Ambient"], overview=""),
    "hymns": dict(mbid=mbid("a0000001", 3), name="Velvet Orchard", type="Group", dis="", genres=["Folk"], overview="A folk trio."),
    "meridian": dict(mbid=mbid("a0000001", 4), name="The Quiet Meridian", type="Group", dis="", genres=["Post-Rock"], overview=""),
    "master": dict(mbid=mbid("a0000001", 5), name="Harbourmaster", type="Group", dis="folk duo", genres=["Folk"], overview=""),
}
# albums: key -> (artist key, title, type, date, findable)
ALBUMS = {
    "low_tide": ("static", "Low Tide Radio", "Album", "2017-03-10", True),
    "salt_lines": ("static", "Salt Lines", "Album", "2019-05-17", True),
    "lanterns": ("static", "Paper Lanterns", "Album", "2023-09-01", True),
    "ferry": ("static", "Ferry Light", "EP", "2015-11-20", True),
    "night_shift": ("static", "Night Shift", "Single", "2016-02-02", True),
    "gull": ("static", "Gull Song", "Single", "2014-07-07", True),
    "glass": ("hymns", "Glass Meadow", "Album", "2021-04-02", True),
    "hollow": ("hymns", "Hollow Radio", "Album", "2018-10-12", True),
    "engines": ("meridian", "Quiet Engines", "Album", "2020-01-24", False),
    "harbour_hymns": ("hymns", "Harbour Hymns", "Album", "2022-06-03", True),
    "ambient": ("static_no", "Fog Signals", "Album", "2020-02-02", True),
}


class MockLidarr:
    def __init__(self, clock: Callable[[], float] = time.time, lazy_albums: bool = False) -> None:
        self.clock = clock
        self.lazy = lazy_albums  # POST /artist adds the artist now and its albums on refresh() (like the real one)
        self.artists: dict[int, dict[str, Any]] = {}
        self.albums: dict[int, dict[str, Any]] = {}
        self.queue: list[dict[str, Any]] = []
        self.history: list[dict[str, Any]] = []
        self.commands: list[dict[str, Any]] = []
        self.calls: list[tuple[str, str]] = []  # (METHOD, path) of every request, for assertions
        self.bodies: list[tuple[str, str, Any]] = []
        self.defer = False  # searches wait in `pending_search` until run_searches() (a real search takes a while)
        self.pending_search: list[int] = []
        self.down = False
        self.lookup_down = False  # lookups fail, the rest works (Lidarr's metadata server is down)
        self._ids = {"artist": 0, "album": 0}
        self._unloaded: dict[int, str] = {}
        self.roots = [{"id": 1, "name": "Music", "path": "/music", "defaultMetadataProfileId": 1}, {"id": 2, "name": "Archive", "path": "/archive", "defaultMetadataProfileId": 1}]
        self.qualities = [{"id": 1, "name": "Any"}, {"id": 2, "name": "Lossless"}]
        self.metas = [{"id": 1, "name": "Standard"}, {"id": 2, "name": "Everything"}]

    # --- seeding ---

    def _next(self, kind: str) -> int:
        self._ids[kind] += 1
        return self._ids[kind]

    def add_artist_direct(self, key: str, monitor: str = "all", q: int = 1, root: str = "/music", meta: int = 1) -> int:
        a = ARTISTS[key]
        aid = self._next("artist")
        self.artists[aid] = {"id": aid, "foreignArtistId": a["mbid"], "artistName": a["name"], "monitored": True, "monitorNewItems": "all",
                             "qualityProfileId": q, "metadataProfileId": meta, "rootFolderPath": root, "path": f"{root}/{a['name']}",
                             "artistType": a["type"], "disambiguation": a["dis"], "genres": a["genres"], "overview": a["overview"], "images": []}
        for k, (ak, *_rest) in ALBUMS.items():
            if ak == key:
                self._add_album_row(aid, k, monitored=(monitor == "all"))
        return aid

    def _add_album_row(self, aid: int, key: str, monitored: bool) -> int:
        ak, title, kind, date, _find = ALBUMS[key]
        lid = self._next("album")
        self.albums[lid] = {"id": lid, "artistId": aid, "foreignAlbumId": self.album_mbid(key), "title": title, "albumType": kind,
                            "secondaryTypes": [], "releaseDate": date + "T00:00:00Z", "monitored": monitored, "lastSearchTime": None,
                            "statistics": {"trackFileCount": 0, "trackCount": 10, "totalTrackCount": 10, "percentOfTracks": 0}, "_key": key}
        return lid

    @staticmethod
    def album_mbid(key: str) -> str:
        return mbid("b0000001", list(ALBUMS).index(key) + 1)

    def album_by_key(self, key: str) -> dict[str, Any] | None:
        return next((a for a in self.albums.values() if a["_key"] == key), None)

    def set_files(self, key: str, tracks: int = 10) -> None:
        a = self.album_by_key(key)
        a["statistics"] = {**a["statistics"], "trackFileCount": tracks, "percentOfTracks": 100}

    def put_in_queue(self, key: str, size: int = 100_000_000, left: int = 58_000_000, state: str = "downloading", status: str = "downloading") -> None:
        a = self.album_by_key(key)
        self.queue.append({"id": 900 + len(self.queue), "albumId": a["id"], "artistId": a["artistId"], "size": size, "sizeleft": left,
                           "status": status, "trackedDownloadState": state, "trackedDownloadStatus": "ok", "title": a["title"]})

    def add_history(self, key: str, event: str) -> None:
        a = self.album_by_key(key)
        iso = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(self.clock()))
        self.history.append({"id": 700 + len(self.history), "albumId": a["id"], "artistId": a["artistId"], "eventType": event, "date": iso})

    def refresh(self) -> None:
        """Lidarr finishes loading the albums of artists added with lazy_albums."""
        for aid, key in list(self._unloaded.items()):
            for k, (ak, *_r) in ALBUMS.items():
                if ak == key:
                    self._add_album_row(aid, k, monitored=False)
            del self._unloaded[aid]

    # --- shapes ---

    def _artist_out(self, a: dict[str, Any]) -> dict[str, Any]:
        return {k: v for k, v in a.items() if not k.startswith("_")}

    def _album_out(self, a: dict[str, Any]) -> dict[str, Any]:
        art = self.artists[a["artistId"]]
        return {**{k: v for k, v in a.items() if not k.startswith("_")}, "artist": self._artist_out(art)}

    def _lookup_artist(self, key: str) -> dict[str, Any]:
        a = ARTISTS[key]
        for e in self.artists.values():
            if e["foreignArtistId"] == a["mbid"]:
                return self._artist_out(e)
        return {"foreignArtistId": a["mbid"], "artistName": a["name"], "artistType": a["type"], "disambiguation": a["dis"], "genres": a["genres"],
                "overview": a["overview"], "monitored": False, "qualityProfileId": 0, "metadataProfileId": 0, "images": [], "remotePoster": None}

    def _lookup_album(self, key: str) -> dict[str, Any]:
        ak, title, kind, date, _f = ALBUMS[key]
        for e in self.albums.values():
            if e["_key"] == key:
                return self._album_out(e)
        return {"foreignAlbumId": self.album_mbid(key), "title": title, "albumType": kind, "secondaryTypes": [], "releaseDate": date + "T00:00:00Z",
                "monitored": False, "artistId": 0, "artist": self._lookup_artist(ak)}

    # --- HTTP-ish entry ---

    def handle(self, method: str, url: str, body: Any = None) -> tuple[int, Any]:
        u = urlparse(url)
        path = u.path.split("/api/v1", 1)[-1]
        q = {k: v[0] for k, v in parse_qs(u.query).items()}
        self.calls.append((method, path))
        if method != "GET":
            self.bodies.append((method, path, body))
        if self.down:
            return 503, {"message": "down"}
        try:
            return self._route(method, path, q, body)
        except KeyError:
            return 404, {"message": "not found"}

    def _match(self, term: str, key: str, name: str, mb: str) -> bool:
        if term.startswith("lidarr:"):
            return term[7:].lower() == mb.lower()
        return term.lower() in name.lower()

    def _route(self, method: str, path: str, q: dict[str, str], body: Any) -> tuple[int, Any]:
        if path.startswith(("/artist/lookup", "/album/lookup")) and self.lookup_down:
            return 503, {"message": "metadata server down"}
        if method == "GET" and path == "/artist/lookup":
            return 200, [self._lookup_artist(k) for k, a in ARTISTS.items() if self._match(q["term"], k, a["name"], a["mbid"])]
        if method == "GET" and path == "/album/lookup":
            out = []
            for k, (ak, title, *_r) in ALBUMS.items():
                if self._match(q["term"], k, title, self.album_mbid(k)):
                    out.append(self._lookup_album(k))
            return 200, out
        if method == "GET" and path == "/artist":
            return 200, [self._artist_out(a) for a in self.artists.values()]
        if method == "GET" and path == "/album":
            rows = list(self.albums.values())
            if "artistId" in q:
                rows = [a for a in rows if a["artistId"] == int(q["artistId"])]
            if "foreignAlbumId" in q:
                rows = [a for a in rows if a["foreignAlbumId"] == q["foreignAlbumId"]]
            return 200, [self._album_out(a) for a in rows]
        if method == "POST" and path == "/artist":
            mb = body["foreignArtistId"]
            if any(a["foreignArtistId"] == mb for a in self.artists.values()):
                return 400, [{"errorMessage": "This artist has already been added"}]
            if body.get("rootFolderPath") not in {r["path"] for r in self.roots} or body.get("qualityProfileId") not in {x["id"] for x in self.qualities} \
                    or body.get("metadataProfileId") not in {x["id"] for x in self.metas}:
                return 400, [{"errorMessage": "Metadata profile does not exist"}]
            key = next(k for k, a in ARTISTS.items() if a["mbid"] == mb)
            aid = self._next("artist")
            self.artists[aid] = {**{k: v for k, v in body.items() if k != "addOptions"}, "id": aid, "path": f"{body['rootFolderPath']}/{body['artistName']}"}
            opt = body.get("addOptions") or {}
            if self.lazy:
                self._unloaded[aid] = key
            else:
                mon = opt.get("monitor", "all")
                pick = set(opt.get("albumsToMonitor") or [])
                for k, (ak, *_r) in ALBUMS.items():
                    if ak == key:
                        on = mon == "all" or (mon == "none" and self.album_mbid(k) in pick)
                        self._add_album_row(aid, k, monitored=on)
                if opt.get("searchForMissingAlbums"):
                    self._search([a["id"] for a in self.albums.values() if a["artistId"] == aid and a["monitored"]])
            return 201, self._artist_out(self.artists[aid])
        if method == "PUT" and path.startswith("/artist/"):
            self.artists[int(path.rsplit("/", 1)[1])].update({k: v for k, v in body.items() if k != "addOptions"})
            return 202, {}
        if method == "PUT" and path == "/album/monitor":
            for i in body["albumIds"]:
                self.albums[i]["monitored"] = bool(body["monitored"])
            return 202, {}
        if method == "POST" and path == "/album":
            mb = body["foreignAlbumId"]
            key = next(k for k in ALBUMS if self.album_mbid(k) == mb)
            ak = ALBUMS[key][0]
            aid = next((i for i, a in self.artists.items() if a["foreignArtistId"] == ARTISTS[ak]["mbid"]), None)
            if aid is None:
                aid = self._next("artist")
                a = ARTISTS[ak]
                self.artists[aid] = {"id": aid, "foreignArtistId": a["mbid"], "artistName": a["name"], "monitored": True, "qualityProfileId": 1,
                                     "metadataProfileId": 1, "rootFolderPath": "/music", "artistType": a["type"], "disambiguation": a["dis"],
                                     "genres": a["genres"], "overview": "", "images": []}
            lid = self._add_album_row(aid, key, monitored=True)
            if (body.get("addOptions") or {}).get("searchForNewAlbum"):
                self._search([lid])
            return 201, self._album_out(self.albums[lid])
        if method == "POST" and path == "/command":
            self.commands.append(body)
            if body.get("name") == "AlbumSearch":
                self._search(body.get("albumIds") or [])
            return 201, {"id": len(self.commands), "name": body.get("name")}
        if method == "GET" and path == "/queue":
            return 200, {"page": 1, "pageSize": 200, "totalRecords": len(self.queue), "records": self.queue}
        if method == "GET" and path == "/history":
            return 200, {"page": 1, "pageSize": 300, "totalRecords": len(self.history), "records": sorted(self.history, key=lambda h: h["date"], reverse=True)}
        if method == "GET" and path == "/rootfolder":
            return 200, self.roots
        if method == "GET" and path == "/qualityprofile":
            return 200, self.qualities
        if method == "GET" and path == "/metadataprofile":
            return 200, self.metas
        return 404, {"message": "not found"}

    def run_searches(self) -> None:
        ids, self.pending_search = self.pending_search, []
        self._do_search(ids)

    def _search(self, ids: list[int]) -> None:
        if self.defer:
            self.pending_search += ids
        else:
            self._do_search(ids)

    def _do_search(self, ids: list[int]) -> None:
        """An AlbumSearch: stamps lastSearchTime; a findable album is grabbed (it enters the queue)."""
        iso = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(self.clock()))
        for i in ids:
            a = self.albums[i]
            a["lastSearchTime"] = iso
            if ALBUMS[a["_key"]][4] and a["statistics"]["trackFileCount"] == 0 and not any(q["albumId"] == i for q in self.queue):
                self.put_in_queue(a["_key"], left=100_000_000)
                self.add_history(a["_key"], "grabbed")


class FakeMB:
    def __init__(self, fail: bool = False) -> None:
        self.fail = fail

    async def search_artists(self, query, limit=8):
        if self.fail:
            raise httpx.ConnectError("x")
        if query.startswith("arid:"):
            key = next(k for k, a in ARTISTS.items() if a["mbid"] == query[5:])
            hits = [key]
        else:
            hits = [k for k, a in ARTISTS.items() if query.lower() in a["name"].lower()]
        extra = {"static": ("GB", "Leeds", "2014"), "static_no": ("NO", "Oslo", "2011")}
        return [{"mbid": ARTISTS[k]["mbid"], "name": ARTISTS[k]["name"], "disambiguation": ARTISTS[k]["dis"], "type": ARTISTS[k]["type"],
                 "country": extra.get(k, ("", "", ""))[0], "area": extra.get(k, ("", "", ""))[1], "since": extra.get(k, ("", "", ""))[2]} for k in hits]

    async def search_release_groups(self, query, limit=8):
        if self.fail:
            raise httpx.ConnectError("x")
        return [{"mbid": MockLidarr.album_mbid(k), "title": v[1], "artist": ARTISTS[v[0]]["name"], "artistMbid": ARTISTS[v[0]]["mbid"],
                 "primary": v[2], "secondary": [], "date": v[3]} for k, v in ALBUMS.items() if query.lower() in v[1].lower()]

    async def release_groups(self, mbid, types="album|ep", pages=1):
        if self.fail:
            raise httpx.ConnectError("x")
        return [{"id": MockLidarr.album_mbid(k), "title": v[1], "primary": v[2], "secondary": [], "date": v[3]}
                for k, v in ALBUMS.items() if ARTISTS[v[0]]["mbid"] == mbid]

    async def aclose(self):
        pass


class FakeImages:
    async def _artist_image(self, mbid):
        return f"https://img.test/{mbid}.jpg"




def seed_demo(lid: MockLidarr) -> None:
    """The state the screenshots show (invented names): one artist Lidarr already had, three requests at different stages."""
    lid.add_artist_direct("hymns", monitor="all")
    for k in ("glass", "hollow"):
        lid.set_files(k)
    lid.add_artist_direct("static", monitor="none")
    lid.add_artist_direct("meridian", monitor="none")
    for k in ("salt_lines", "lanterns", "engines"):
        lid.album_by_key(k)["monitored"] = True
    lid.put_in_queue("salt_lines", size=100_000_000, left=58_000_000)
    lid.add_history("salt_lines", "grabbed")
    lid.album_by_key("engines")["lastSearchTime"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(lid.clock() + 5))
    lid.album_by_key("lanterns")["lastSearchTime"] = None
