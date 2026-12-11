"""Requests: find music that is not in the library, ask Lidarr for it, and follow it until it can be played.

Everything about Lidarr goes through this server (the apps never see its URL or key). The apps send the listener's own
Subsonic sign-in, as for Discover; it is used to ask Navidrome what the library holds (owned detection, "ready to play").

A request is one row in ``lidarr_requests``: an artist (all albums, or only new releases) or a single album. Its status
is worked out from Lidarr's queue, history and album list, and "ready" additionally needs the album to be visible in
Navidrome. The moment an album turns ready is stored (``readyAt``) so a client can post one notification for it.
"""

from __future__ import annotations

import asyncio
import logging
import time
from datetime import datetime, timezone
from typing import Any, Awaitable, Callable

import httpx

from .clients.discover import LidarrError
from .discover import CACHE_LIDARR, IMAGE_TTL, Owned, artist_aliases, cover_url, parse_date, title_key
from .models import SubsonicAuth

log = logging.getLogger("stereo_radio.requests")

LIST_TTL = 5.0  # seconds a built Requests list is reused
LOOKUP_TTL = 600.0
DISCOGRAPHY_TTL = 24 * 3600.0
ND_TTL = 30.0
MIN_QUERY = 2
MAX_RESULTS = 10
SEARCHING_WINDOW = 5.0  # clock slack between this server and Lidarr, seconds
GRAB_WINDOW = 30 * 60.0  # a grab with nothing in the queue counts as downloading for this long

STATUS_TEXT = {
    "searching": "Searching",
    "downloading": "Downloading",
    "importing": "Importing",
    "ready": "Ready to play",
    "notfound": "No release found yet",
    "failed": "Failed",
    "watching": "Watching for new releases",
}
ACTIVE = {"searching", "downloading", "importing", "watching"}
PROBLEMS = {"notfound", "failed"}
FINAL_TYPES = {"Album": "Album", "EP": "EP", "Single": "Single"}


class RequestError(Exception):
    """A request the caller got wrong (maps to HTTP 422)."""


def _parse_iso(s: str | None) -> float | None:
    if not s:
        return None
    try:
        return datetime.fromisoformat(s.replace("Z", "+00:00")).astimezone(timezone.utc).timestamp()
    except ValueError:
        return None


class NdIndex:
    """The Navidrome library as lookups: (artist, title) or release-group MBID -> album id, and the artist names it has."""

    def __init__(self, rows: list[dict[str, Any]]) -> None:
        self._by_key: dict[str, str] = {}
        self._by_mbid: dict[str, str] = {}
        self._artists: set[str] = set()
        for a in rows:
            names = [a.get("artist") or "", a.get("displayArtist") or ""] + [x.get("name") or "" for x in a.get("artists") or [] if isinstance(x, dict)]
            title = a.get("name") or a.get("title") or ""
            aid = str(a.get("id"))
            mbid = a.get("musicBrainzId") or a.get("mbid")
            if mbid:
                self._by_mbid[mbid.lower()] = aid
            tk = title_key(title)
            for n in names:
                for al in artist_aliases(n):
                    self._artists.add(al)
                    if tk:
                        self._by_key.setdefault(f"{al}|{tk}", aid)

    def find(self, artist: str, title: str, mbid: str | None = None) -> str | None:
        if mbid and mbid.lower() in self._by_mbid:
            return self._by_mbid[mbid.lower()]
        tk = title_key(title)
        for al in artist_aliases(artist):
            hit = self._by_key.get(f"{al}|{tk}")
            if hit:
                return hit
        return None

    def has_artist(self, name: str) -> bool:
        return bool(artist_aliases(name) & self._artists)


def short_overview(text: str, limit: int = 320) -> str:
    t = " ".join((text or "").split())
    if len(t) <= limit:
        return t
    cut = t[:limit]
    end = max(cut.rfind(". "), cut.rfind("! "), cut.rfind("? "))
    return cut[: end + 1] if end > limit * 0.5 else cut.rsplit(" ", 1)[0] + "…"


def artist_hint(disambiguation: str, genres: list[str], area: str, country: str, since: str) -> str:
    """One line that tells same-named artists apart: 'indie rock · Leeds, GB · since 2014'."""
    parts = []
    first = disambiguation or (genres[0].lower() if genres else "")
    if first:
        parts.append(first)
    place = ", ".join(x for x in (area, country) if x)
    if place:
        parts.append(place)
    if since:
        parts.append(f"since {since}")
    return " · ".join(parts)


def album_status(album: dict[str, Any] | None, queue: list[dict[str, Any]], events: list[dict[str, Any]], searched_at: float,
                 in_nd: bool | None) -> tuple[str, int | None]:
    """(status, progress) for one album from Lidarr's own records. ``in_nd``: True/False for "Navidrome lists it", None = unknown.

    ready: tracks imported and Navidrome lists the album. importing: imported (or a download finished) but not playable yet.
    downloading: in Lidarr's queue. failed: a failed download or import. notfound: a search ran after the request and
    nothing was grabbed. searching: otherwise (the search has not finished yet)."""
    stats = (album or {}).get("statistics") or {}
    if int(stats.get("trackFileCount") or 0) > 0:
        return ("importing", None) if in_nd is False else ("ready", None)
    if queue:
        states = [(q.get("trackedDownloadState") or "", q.get("status") or "") for q in queue]
        if any(st in ("downloadFailed", "importFailed", "importBlocked") or s == "failed" for st, s in states):
            return "failed", None
        if all(st in ("importPending", "importing", "imported") for st, _ in states):
            return "importing", 100
        size = sum(int(q.get("size") or 0) for q in queue)
        left = sum(int(q.get("sizeleft") or 0) for q in queue)
        pct = max(0, min(99, round(100 * (size - left) / size))) if size else 0
        return "downloading", pct
    newest = max(events, key=lambda e: (e.get("date") or "", e.get("id") or 0), default=None)
    if newest:
        when = _parse_iso(newest.get("date")) or 0
        if when >= searched_at - SEARCHING_WINDOW:
            kind = newest.get("eventType") or ""
            if kind == "downloadFailed":
                return "failed", None
            if kind == "grabbed" and time.time() - when < GRAB_WINDOW:
                return "downloading", 0
    if album is not None and album.get("monitored") is False:
        return "notfound", None
    last = _parse_iso((album or {}).get("lastSearchTime"))
    if last is not None and last >= searched_at - SEARCHING_WINDOW:
        return "notfound", None
    return "searching", None


def aggregate(statuses: list[tuple[str, int | None]]) -> tuple[str, int | None]:
    """One status for a request that covers several albums."""
    if not statuses:
        return "searching", None
    kinds = [s for s, _ in statuses]
    for first in ("downloading", "searching", "importing"):
        if first in kinds:
            if first == "downloading":
                ps = [p or 0 for s, p in statuses if s == "downloading"]
                return "downloading", round(sum(ps) / len(ps))
            return first, None
    if "ready" in kinds:
        return "ready", None
    if "failed" in kinds:
        return "failed", None
    return "notfound", None


class RequestsService:
    def __init__(self, *, store: Any, subsonic: Any, mb: Any, lidarr: Any, discover: Any | None = None, poll_seconds: float = 0.0) -> None:
        self.store, self.subsonic, self.mb, self.lidarr, self.discover = store, subsonic, mb, lidarr, discover
        self._nd: dict[str, tuple[float, NdIndex | None]] = {}
        self._lists: dict[str, tuple[float, dict[str, Any]]] = {}
        self._creds: dict[str, dict[str, str]] = {}
        self._lock = asyncio.Lock()
        self._poll = poll_seconds
        self._task: asyncio.Task | None = None

    @property
    def enabled(self) -> bool:
        return bool(getattr(self.lidarr, "enabled", False))

    # --- background polling ---

    def remember(self, sub: dict[str, str]) -> None:
        """Keep the caller's Subsonic sign-in in memory (never stored) so the poller can check Navidrome."""
        if sub.get("u") and sub.get("t") and sub.get("s"):
            self._creds[sub["u"]] = dict(sub)

    def start(self) -> None:
        if self._poll > 0 and self.enabled and self._task is None:
            self._task = asyncio.create_task(self._loop())

    async def aclose(self) -> None:
        if self._task:
            self._task.cancel()

    async def _loop(self) -> None:
        while True:
            await asyncio.sleep(self._poll)
            for user in self.store.req_users():
                sub = self._creds.get(user)
                if not sub or not any(r["status"] in ACTIVE or r["pending"] for r in self.store.req_list(user)):
                    continue
                try:
                    await self.list(user, sub, fresh=True)
                except asyncio.CancelledError:
                    raise
                except Exception as exc:  # noqa: BLE001
                    log.warning("requests poll failed (%s)", type(exc).__name__)

    # --- what the library holds ---

    async def nd_index(self, sub: dict[str, str] | None, max_age: float = ND_TTL) -> NdIndex | None:
        if not sub:
            return None
        hit = self._nd.get(sub["u"])
        if hit and time.monotonic() - hit[0] < max_age:
            return hit[1]
        try:
            rows = await self.subsonic.all_albums(SubsonicAuth(**sub))
        except Exception as exc:  # noqa: BLE001
            log.warning("requests: library album list failed (%s)", type(exc).__name__)
            rows = None
        idx = NdIndex(rows) if rows is not None else (hit[1] if hit else None)
        self._nd[sub["u"]] = (time.monotonic(), idx)
        return idx

    async def _lidarr_library(self) -> tuple[Owned, Owned, set[str]]:
        """(albums Lidarr has files for, albums it only wants, monitored artist MBIDs); empty when Lidarr is down."""
        have, want, artists = Owned(), Owned(), set()
        data = self.store.cache_get("lidarr:library", CACHE_LIDARR)
        if data is None:
            try:
                data = await self.lidarr.library()
            except LidarrError:
                return have, want, artists
            self.store.cache_put("lidarr:library", data)
        for a in data.get("albums", []):
            if a.get("files", 0) > 0:
                have.add(a["title"], [a["artist"]], a["mbid"])
            elif a.get("monitored"):
                want.add(a["title"], [a["artist"]], a["mbid"])
        artists = {a["mbid"].lower() for a in data.get("artists", []) if a.get("monitored")}
        return have, want, artists

    def _forget_lidarr(self, artist_mbid: str | None = None) -> None:
        self.store.cache_drop("lidarr:library")
        if artist_mbid:
            self.store.cache_drop(f"reqprev:{artist_mbid}")
        self._lists.clear()

    # --- search ---

    async def _enrich(self, query: str) -> dict[str, dict[str, Any]]:
        """MusicBrainz country, area and first year for the artists the query finds (best effort, 4 s)."""
        key = f"reqmb:{query.lower()}"
        hit = self.store.cache_get(key, DISCOGRAPHY_TTL)
        if hit is None:
            try:
                hit = await asyncio.wait_for(self.mb.search_artists(query, 12), 4.0)
            except (httpx.HTTPError, ValueError, asyncio.TimeoutError):
                return {}
            self.store.cache_put(key, hit)
        return {a["mbid"]: a for a in hit}

    @staticmethod
    def _artist_item(a: dict[str, Any], mb: dict[str, Any] | None) -> dict[str, Any]:
        mb = mb or {}
        genres = [g for g in a.get("genres") or [] if isinstance(g, str)]
        dis = a.get("disambiguation") or mb.get("disambiguation") or ""
        area, country, since = mb.get("area") or "", mb.get("country") or "", mb.get("since") or ""
        poster = next((i.get("remoteUrl") for i in a.get("images") or [] if i.get("coverType") == "poster" and str(i.get("remoteUrl") or "").startswith("http")), None)
        return {"mbid": a["foreignArtistId"], "name": a.get("artistName") or "", "disambiguation": dis,
                "type": a.get("artistType") or mb.get("type") or "", "country": country, "area": area, "since": since,
                "genres": genres[:3], "hint": artist_hint(dis, genres, area, country, since), "imageUrl": a.get("remotePoster") or poster,
                "inLidarr": bool(a.get("id"))}

    @staticmethod
    def _album_item(a: dict[str, Any]) -> dict[str, Any]:
        ar = a.get("artist") or {}
        d = parse_date((a.get("releaseDate") or "")[:10])
        sec = [x for x in a.get("secondaryTypes") or [] if isinstance(x, str)]
        kind = a.get("albumType") or "Album"
        return {"mbid": a["foreignAlbumId"], "title": a.get("title") or "", "artist": ar.get("artistName") or "",
                "artistMbid": ar.get("foreignArtistId") or "", "type": kind if not sec else f"{kind} · {', '.join(sec)}",
                "year": d.year if d else None, "coverUrl": cover_url(a["foreignAlbumId"])}

    async def search(self, sub: dict[str, str], q: str) -> dict[str, Any]:
        q = " ".join((q or "").split())
        out: dict[str, Any] = {"query": q, "artists": [], "albums": [], "lidarrOk": True, "message": None}
        if len(q) < MIN_QUERY:
            return out
        lookup = self.store.cache_get(f"reqsearch:{q.lower()}", 120.0)
        message = None
        if lookup is None:
            try:
                arts, albs = await asyncio.gather(self.lidarr.lookup_artists(q), self.lidarr.lookup_albums(q))
            except LidarrError:
                arts = albs = None
            if arts is None:
                lookup, message = await self._mb_lookup(q), "Lookup is slow right now. Showing what MusicBrainz knows."
                out["lidarrOk"] = False
            else:
                mbm = await self._enrich(q)
                lookup = {"artists": [self._artist_item(a, mbm.get(a["foreignArtistId"])) for a in arts[:MAX_RESULTS]],
                          "albums": [self._album_item(a) for a in albs[:MAX_RESULTS]]}
                self.store.cache_put(f"reqsearch:{q.lower()}", lookup)
        out["message"] = message
        out["artists"], out["albums"] = await self._overlay(sub, lookup["artists"], lookup["albums"])
        return out

    async def _mb_lookup(self, q: str) -> dict[str, Any]:
        try:
            arts, albs = await asyncio.gather(self.mb.search_artists(q, MAX_RESULTS), self.mb.search_release_groups(q, MAX_RESULTS))
        except (httpx.HTTPError, ValueError):
            return {"artists": [], "albums": []}
        artists = [{"mbid": a["mbid"], "name": a["name"], "disambiguation": a["disambiguation"], "type": a["type"],
                    "country": a["country"], "area": a["area"], "since": a["since"], "genres": [],
                    "hint": artist_hint(a["disambiguation"], [], a["area"], a["country"], a["since"]), "imageUrl": None, "inLidarr": False}
                   for a in arts]
        albums = []
        for g in albs:
            d = parse_date(g["date"])
            year = d.year if d else (int(g["date"][:4]) if g["date"][:4].isdigit() else None)
            albums.append({"mbid": g["mbid"], "title": g["title"], "artist": g["artist"], "artistMbid": g["artistMbid"],
                           "type": g["primary"] or "Album", "year": year, "coverUrl": cover_url(g["mbid"])})
        return {"artists": artists, "albums": albums}

    async def _overlay(self, sub: dict[str, str] | None, artists: list[dict[str, Any]], albums: list[dict[str, Any]]):
        """Add ``state`` to each result: library (Navidrome or Lidarr has it), requested (wanted, nothing downloaded yet), none."""
        nd = await self.nd_index(sub)
        have, want, lid_artists = await self._lidarr_library()
        ours = [r for r in self.store.req_list(sub["u"] if sub else None)]
        our_artists = {r["mbid"] for r in ours if r["kind"] == "artist"} | {r["artist_mbid"] for r in ours if r["kind"] == "album" and r["artist_mbid"]}
        our_albums = {r["mbid"] for r in ours if r["kind"] == "album"}
        outa = []
        for a in artists:
            state = "library" if nd is not None and nd.has_artist(a["name"]) else (
                "requested" if a["mbid"] in our_artists or a["mbid"].lower() in lid_artists else "none")
            outa.append({**a, "state": state})
        outb = []
        for a in albums:
            lib = (nd is not None and nd.find(a["artist"], a["title"], a["mbid"]) is not None) or have.has(a["artist"], a["title"], a["mbid"])
            state = "library" if lib else ("requested" if a["mbid"] in our_albums or want.has(a["artist"], a["title"], a["mbid"]) else "none")
            outb.append({**a, "state": state})
        return outa, outb

    # --- artist preview ---

    async def _image(self, mbid: str, fallback: str | None) -> str | None:
        hit = self.store.cache_get(f"img:{mbid}", IMAGE_TTL)
        if hit is not None and hit.get("url"):
            return hit["url"]
        if hit is None and self.discover is not None:
            try:
                url = await asyncio.wait_for(self.discover._artist_image(mbid), 6.0)  # noqa: SLF001 - Discover's image chain
            except (httpx.HTTPError, ValueError, asyncio.TimeoutError):
                url = None
            else:
                if url:
                    self.store.cache_put(f"img:{mbid}", {"url": url})
                    return url
        return fallback

    async def _discography(self, mbid: str, lidarr_albums: list[dict[str, Any]] | None) -> tuple[list[dict[str, Any]], str | None]:
        key = f"rgsall:{mbid}"
        rows = self.store.cache_get(key, DISCOGRAPHY_TTL)
        message = None
        if rows is None:
            try:
                rows = await self.mb.release_groups(mbid, "album|ep|single", 3)
                self.store.cache_put(key, rows)
            except (httpx.HTTPError, ValueError):
                rows = None
        if rows is None:  # MusicBrainz is down: Lidarr's own list when it has the artist
            if lidarr_albums:
                rows = [{"id": a["foreignAlbumId"], "title": a.get("title") or "", "primary": a.get("albumType") or "Album",
                         "secondary": [x for x in a.get("secondaryTypes") or [] if isinstance(x, str)],
                         "date": (a.get("releaseDate") or "")[:10]} for a in lidarr_albums if a.get("foreignAlbumId")]
            else:
                rows, message = [], "Could not load the discography right now."
        items = []
        for g in rows:
            kind = FINAL_TYPES.get(g["primary"])
            if kind is None or g["secondary"]:
                continue
            d = parse_date(g["date"])
            year = d.year if d else (int(g["date"][:4]) if g["date"][:4].isdigit() else None)
            items.append({"mbid": g["id"], "title": g["title"], "type": kind, "year": year, "date": g["date"], "coverUrl": cover_url(g["id"])})
        items.sort(key=lambda i: i["date"] or "0000", reverse=True)
        return items, message

    async def artist_preview(self, sub: dict[str, str], mbid: str) -> dict[str, Any]:
        base = self.store.cache_get(f"reqprev:{mbid}", LOOKUP_TTL)
        if base is None:
            lidarr_albums, artist, lookup_ok = None, None, True
            try:
                found = await self.lidarr.lookup_artists(f"lidarr:{mbid}")
                artist = found[0] if found else None
                if artist and artist.get("id"):
                    lidarr_albums = await self.lidarr.albums_of(artist["id"])
            except LidarrError:
                lookup_ok = False
            mbm = await self._enrich(f"arid:{mbid}")
            if artist is None:
                m = mbm.get(mbid)
                if m is None:
                    raise LookupError("artist not found")
                artist = {"foreignArtistId": mbid, "artistName": m["name"], "artistType": m["type"], "disambiguation": m["disambiguation"]}
            item = self._artist_item(artist, mbm.get(mbid))
            albums, message = await self._discography(mbid, lidarr_albums)
            item["imageUrl"] = await self._image(mbid, item["imageUrl"])
            base = {**item, "overview": short_overview(artist.get("overview") or ""), "albums": albums,
                    "lidarrId": artist.get("id") or None,
                    "message": message or (None if lookup_ok else "Lookup is slow right now.")}
            self.store.cache_put(f"reqprev:{mbid}", base)
        arts, albs = await self._overlay(sub, [base], [{"mbid": a["mbid"], "title": a["title"], "artist": base["name"], "artistMbid": mbid, **a} for a in base["albums"]])
        item = dict(arts[0])
        item.update({"overview": base["overview"], "message": base["message"], "lidarrId": base["lidarrId"],
                     "albums": [{k: v for k, v in b.items() if k not in ("artist", "artistMbid", "date")} for b in albs]})
        return item

    # --- add ---

    async def options(self) -> dict[str, Any]:
        return await self.lidarr.options()

    def _active(self, row: dict[str, Any] | None, retry_ok: bool = True) -> bool:
        return bool(row) and not row["dismissed"] and not (retry_ok and row["status"] in PROBLEMS)

    async def add_artist(self, user: str, mbid: str, name: str, monitor: str, albums: list[dict[str, str]],
                         options: dict[str, Any] | None = None) -> dict[str, Any]:
        """monitor: all | new | album | pick. Returns {ids: [request ids], created: n, already: bool, lidarr: added|existing}."""
        if monitor in ("album", "pick"):
            if not albums:
                raise RequestError("choose at least one album")
            if monitor == "album" and len(albums) != 1:
                raise RequestError("choose one album")
        rows_new: list[dict[str, str]] = []
        existing_ids: list[int] = []
        if monitor in ("all", "new"):
            row = self.store.req_get(user, "artist", mbid)
            if row and not row["dismissed"] and (row["monitor"] == "all" or monitor == "new"):
                existing_ids.append(row["id"])
            else:
                rows_new.append({"mbid": mbid})
        else:
            for a in albums:
                row = self.store.req_get(user, "album", a["mbid"])
                if self._active(row):
                    existing_ids.append(row["id"])
                else:
                    rows_new.append(a)
        if not rows_new:
            return {"ids": existing_ids, "created": 0, "already": True, "lidarr": "existing"}
        asked = [a["mbid"] for a in rows_new] if monitor in ("album", "pick") else []
        res = await self.lidarr.request_artist(mbid, monitor, asked, options)  # LidarrError propagates
        ids = list(existing_ids)
        now = time.time()
        if monitor in ("all", "new"):
            r = self.store.req_upsert(user, "artist", mbid, name=name or mbid, artist=name, artist_mbid=mbid, monitor=monitor,
                                      lidarr_artist_id=res.get("artistId"), pending=[], requested_at=now, searched_at=now,
                                      status="watching" if monitor == "new" else "searching", status_changed_at=now, albums=[], ready_at=None)
            ids.append(r["id"])
        else:
            for a in rows_new:
                r = self.store.req_upsert(user, "album", a["mbid"], name=a.get("title") or a["mbid"], artist=name, artist_mbid=mbid,
                                          monitor=monitor, lidarr_artist_id=res.get("artistId"),
                                          pending=[a["mbid"]] if a["mbid"] in res.get("pending", []) else [],
                                          requested_at=now, searched_at=now, status="searching", status_changed_at=now, albums=[], ready_at=None)
                ids.append(r["id"])
        self._forget_lidarr(mbid)
        return {"ids": ids, "created": len(rows_new), "already": False, "lidarr": "existing" if res.get("existed") else "added"}

    async def add_album(self, user: str, mbid: str, title: str, artist: str, artist_mbid: str | None,
                        options: dict[str, Any] | None = None) -> dict[str, Any]:
        if not artist_mbid:
            found = await self.lidarr.lookup_albums(f"lidarr:{mbid}")
            if not found:
                raise LidarrError("lidarr does not know this album")
            ar = found[0].get("artist") or {}
            artist_mbid, artist = ar.get("foreignArtistId"), artist or ar.get("artistName") or ""
            title = title or found[0].get("title") or ""
        if not artist_mbid:
            raise LidarrError("lidarr does not know this album's artist")
        return await self.add_artist(user, artist_mbid, artist, "album", [{"mbid": mbid, "title": title}], options)

    def record_discover(self, user: str, kind: str, mbid: str, name: str | None) -> None:
        """A Discover '+' went straight to Lidarr: put it in the Requests list too (idempotent)."""
        if self.store.req_get(user, kind, mbid) and not self.store.req_get(user, kind, mbid)["dismissed"]:
            return
        now = time.time()
        if kind == "artist":
            self.store.req_upsert(user, "artist", mbid, name=name or mbid, artist=name, artist_mbid=mbid, monitor="all",
                                  requested_at=now, searched_at=now, status="searching", status_changed_at=now)
        else:
            self.store.req_upsert(user, "album", mbid, name=name or mbid, artist=None, artist_mbid=None, monitor="album",
                                  requested_at=now, searched_at=now, status="searching", status_changed_at=now)
        self._lists.clear()

    # --- the list ---

    async def list(self, user: str, sub: dict[str, str] | None, fresh: bool = False) -> dict[str, Any]:
        if sub:
            self.remember(sub)
        hit = self._lists.get(user)
        if hit and not fresh and time.monotonic() - hit[0] < LIST_TTL:
            return hit[1]
        async with self._lock:
            hit = self._lists.get(user)
            if hit and not fresh and time.monotonic() - hit[0] < LIST_TTL:
                return hit[1]
            body = await self._build(user, sub)
            self._lists[user] = (time.monotonic(), body)
            return body

    async def _build(self, user: str, sub: dict[str, str] | None) -> dict[str, Any]:
        rows = self.store.req_list(user)
        now = time.time()
        body: dict[str, Any] = {"now": int(now), "lidarrOk": True, "message": None, "items": []}
        if not rows:
            return body
        nd = await self.nd_index(sub, 10.0)
        for r in rows:
            try:
                await self._prepare(r)
            except LidarrError:
                pass  # the status pass below reports Lidarr being unreachable
        try:
            queue = await self.lidarr.queue()
            history = await self.lidarr.history()
        except LidarrError:
            queue = history = None
            body["lidarrOk"] = False
            body["message"] = "Lidarr is not answering. Showing the last known status."
        by_album_q: dict[int, list[dict[str, Any]]] = {}
        by_album_h: dict[int, list[dict[str, Any]]] = {}
        for q in queue or []:
            by_album_q.setdefault(q.get("albumId"), []).append(q)
        for h in history or []:
            by_album_h.setdefault(h.get("albumId"), []).append(h)
        artist_cache: dict[int, list[dict[str, Any]]] = {}
        for r in rows:
            if queue is not None:
                try:
                    await self._refresh_row(r, nd, by_album_q, by_album_h, artist_cache, now)
                except LidarrError:
                    body["lidarrOk"] = False
                    body["message"] = "Lidarr is not answering. Showing the last known status."
            body["items"].append(self._item(r))
        return body

    async def _prepare(self, r: dict[str, Any]) -> None:
        """Before the status pass: find the artist id of a request made while Lidarr was still loading the artist, and
        monitor + search the albums it had not loaded yet (so the status pass sees the search it started)."""
        if r["status"] in ("watching",) or (r["status"] == "ready" and not r["pending"]):
            return
        changed: dict[str, Any] = {}
        if r["lidarr_artist_id"] is None:
            if r["kind"] == "album":
                found = await self.lidarr.albums_by_mbid([r["mbid"]])
                if found:
                    changed["lidarr_artist_id"] = found[0].get("artistId")
            else:
                art = await self.lidarr.lookup_artists(f"lidarr:{r['mbid']}")
                if art and art[0].get("id"):
                    changed["lidarr_artist_id"] = art[0]["id"]
            r.update(changed)
        if r["lidarr_artist_id"] is not None and r["pending"]:
            changed["pending"] = r["pending"] = await self.lidarr.finish_pending(r["lidarr_artist_id"], r["pending"])
        if changed:
            self.store.req_update(r["id"], **changed)

    async def _refresh_row(self, r: dict[str, Any], nd: NdIndex | None, qmap, hmap, artist_cache, now: float) -> None:
        if r["status"] == "ready" and r["ready_at"] and now - r["ready_at"] > 600 and not r["pending"]:
            return  # settled: no more Lidarr calls for it
        if r["status"] == "watching":
            return
        aid = r["lidarr_artist_id"]
        if aid is None:
            albums = await self.lidarr.albums_by_mbid([r["mbid"]]) if r["kind"] == "album" else []
        else:
            if aid not in artist_cache:
                artist_cache[aid] = await self.lidarr.albums_of(aid)
            albums = artist_cache[aid]
        if r["kind"] == "album":
            albums = [a for a in albums if a.get("foreignAlbumId") == r["mbid"]]
        else:
            albums = [a for a in albums if a.get("monitored") or int((a.get("statistics") or {}).get("trackFileCount") or 0) > 0]
        prev = {a["mbid"]: a for a in r["albums"]}
        out, statuses = [], []
        targets: list[tuple[str, str, dict[str, Any] | None]] = [(a["foreignAlbumId"], a.get("title") or "", a) for a in albums]
        if r["kind"] == "album" and not targets:
            targets = [(r["mbid"], r["name"], None)]
        for mbid, title, a in targets:
            aid_ = (a or {}).get("id")
            artist_name = ((a or {}).get("artist") or {}).get("artistName") or r["artist"] or ""
            nd_id = nd.find(artist_name, title, mbid) if nd is not None else None
            in_nd = None if nd is None else nd_id is not None
            st, pct = album_status(a, qmap.get(aid_, []), hmap.get(aid_, []), r["searched_at"], in_nd)
            was = prev.get(mbid, {})
            ready_at = was.get("readyAt")
            if st == "ready" and not ready_at:
                ready_at = int(now)
            if st != "ready":
                ready_at = None
            out.append({"mbid": mbid, "title": title, "status": st, "progress": pct, "navidromeId": nd_id, "readyAt": ready_at})
            statuses.append((st, pct))
        status, _ = aggregate(statuses)
        upd: dict[str, Any] = {"albums": out, "pending": r["pending"], "lidarr_artist_id": r["lidarr_artist_id"]}
        if status != r["status"]:
            upd.update(status=status, status_changed_at=now)
        ready_times = [a["readyAt"] for a in out if a["readyAt"]]
        upd["ready_at"] = max(ready_times) if ready_times else None
        self.store.req_update(r["id"], **upd)
        r.update(upd)
        r["status"] = status

    def _item(self, r: dict[str, Any]) -> dict[str, Any]:
        albums = r["albums"]
        ready = [a for a in albums if a["status"] == "ready"]
        status = r["status"]
        progress = None
        if status == "downloading":
            ps = [a.get("progress") or 0 for a in albums if a["status"] == "downloading"]
            progress = round(sum(ps) / len(ps)) if ps else 0
        text = STATUS_TEXT.get(status, status)
        if status == "downloading":
            text = f"Downloading {progress}%"
        if r["kind"] == "artist" and len(albums) > 1 and status != "watching":
            text += f" · {len(ready)} of {len(albums)} ready" if ready and status != "ready" else (f" · {len(ready)} albums" if status == "ready" else "")
        first_ready = next((a for a in ready if a.get("navidromeId")), None)
        return {"id": r["id"], "kind": r["kind"], "mbid": r["mbid"], "name": r["name"], "artist": r["artist"],
                "artistMbid": r["artist_mbid"], "monitor": r["monitor"], "status": status, "statusText": text,
                "progress": progress, "canRetry": status in PROBLEMS, "requestedAt": int(r["requested_at"]),
                "readyAt": int(r["ready_at"]) if r["ready_at"] else None,
                "coverUrl": cover_url(r["mbid"]) if r["kind"] == "album" else None,
                "albumId": first_ready["navidromeId"] if first_ready else None,
                "albums": albums if r["kind"] == "artist" else [], "albumCount": len(albums), "readyCount": len(ready)}

    # --- retry / dismiss ---

    async def retry(self, user: str, rid: int) -> dict[str, Any]:
        r = self.store.req_by_id(user, rid)
        if r is None:
            raise LookupError("request not found")
        aid = r["lidarr_artist_id"]
        ids: list[int] = []
        if r["kind"] == "album":
            found = await self.lidarr.albums_by_mbid([r["mbid"]])
            ids = [a["id"] for a in found if int((a.get("statistics") or {}).get("trackFileCount") or 0) == 0]
            if not found and r["artist_mbid"]:  # Lidarr lost it: ask again from the top
                await self.lidarr.request_artist(r["artist_mbid"], "album", [r["mbid"]], None)
        else:
            if aid is None:
                art = await self.lidarr.lookup_artists(f"lidarr:{r['mbid']}")
                aid = art[0].get("id") if art else None
            if aid is None:
                await self.lidarr.request_artist(r["mbid"], r["monitor"] if r["monitor"] in ("all", "new") else "all", [], None)
            else:
                ids = [a["id"] for a in await self.lidarr.albums_of(aid)
                       if a.get("monitored") and int((a.get("statistics") or {}).get("trackFileCount") or 0) == 0]
        if ids:
            await self.lidarr.monitor_albums(ids, True)
            await self.lidarr.search_albums(ids)
        now = time.time()
        self.store.req_update(rid, searched_at=now, status="searching", status_changed_at=now, lidarr_artist_id=aid)
        self._lists.clear()
        return {"status": "searching", "searched": len(ids)}

    def dismiss(self, user: str, rid: int) -> bool:
        ok = self.store.req_dismiss(user, rid)
        self._lists.clear()
        return ok
