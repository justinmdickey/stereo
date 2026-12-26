"""FastAPI app. Everything under BASE_PATH (default /stereo-stats), so the ingress needs no path rewriting."""

from __future__ import annotations

import asyncio
import gzip
import hmac
import json
import logging
import time
from concurrent.futures import ThreadPoolExecutor
from datetime import date, datetime, timezone
from typing import Annotated, Any, Callable, NamedTuple
from zoneinfo import ZoneInfo

import httpx
from fastapi import APIRouter, Depends, FastAPI, File, Header, HTTPException, Query, Request, Response, UploadFile
from fastapi.concurrency import run_in_threadpool
from pydantic import BaseModel, Field, ValidationError

from . import bundle, db, navidrome, spotify, stats, store, wrapped
from .config import Settings, load_settings

log = logging.getLogger("stereo_stats")
MAX_BATCH = 200
OWN_ONLY = {"X-Stereo-Spotify": "off"}


class _StripQuery(logging.Filter):
    """Access logs carry the caller's Subsonic token and salt in the query string: drop it."""

    def filter(self, record: logging.LogRecord) -> bool:
        a = record.args
        if isinstance(a, tuple) and len(a) >= 3 and isinstance(a[2], str) and "?" in a[2]:
            record.args = a[:2] + (a[2].split("?", 1)[0],) + a[3:]
        return True


logging.getLogger("uvicorn.access").addFilter(_StripQuery())


class Snapshot(BaseModel):
    title: str | None = None
    artist: str | None = None
    artists: list[str] = []
    album: str | None = None
    album_artist: str | None = None
    album_id: str | None = None
    artist_id: str | None = None
    album_artist_id: str | None = None
    year: int | None = None
    genres: list[str] = []
    duration_ms: int | None = None


class PlayEvent(BaseModel):
    id: str = Field(min_length=1, max_length=100)
    track_id: str = Field(min_length=1)
    started_at: str | int | float
    tz_offset_min: int = Field(default=0, ge=-14 * 60, le=14 * 60)
    ms_played: int = Field(ge=0)
    duration_ms: int | None = None
    end_reason: str | None = None
    context: dict[str, Any] | None = None
    shuffle: bool | None = None
    offline: bool | None = None
    client: str | None = None
    app_version: str | None = None
    snapshot: Snapshot | None = None


class View(NamedTuple):
    """Whose numbers, and which plays count: every read is for one View."""

    user: str
    spotify: bool  # False: leave out the imported Spotify history


class MatchRequest(BaseModel):
    spotify_uri: str
    nd_id: str | None = None
    not_in_library: bool = False
    undo: bool = False


class Services:
    """Outbound calls to Navidrome (mockable in tests)."""

    def __init__(self, base: str) -> None:
        self.base = base
        self._client: httpx.AsyncClient | None = None

    @property
    def client(self) -> httpx.AsyncClient:
        if self._client is None:
            self._client = httpx.AsyncClient(base_url=self.base, timeout=30)
        return self._client

    async def ping(self, u: str, t: str, s: str) -> bool:
        try:
            r = await self.client.get("/rest/ping", params={"u": u, "t": t, "s": s, "v": "1.16.1", "c": "stereo-stats", "f": "json"})
            return r.status_code == 200 and r.json().get("subsonic-response", {}).get("status") == "ok"
        except (httpx.HTTPError, ValueError):
            return False

    async def library_pages(self, u: str, t: str, s: str):
        """search3 with an empty query, 500 songs a page."""
        off = 0
        while True:
            r = await self.client.get("/rest/search3", params={
                "u": u, "t": t, "s": s, "v": "1.16.1", "c": "stereo-stats", "f": "json",
                "query": '""', "artistCount": 0, "albumCount": 0, "songCount": 500, "songOffset": off})
            r.raise_for_status()
            songs = r.json().get("subsonic-response", {}).get("searchResult3", {}).get("song") or []
            if not songs:
                return
            yield songs
            off += len(songs)


def song_from_subsonic(d: dict[str, Any]) -> dict[str, Any]:
    names = [a["name"] for a in d.get("artists") or [] if a.get("name")]
    if not names and d.get("artist"):
        names = [d["artist"]]
    aa = d.get("albumArtists") or []
    genres = [g["name"] for g in d.get("genres") or [] if g.get("name")] or ([d["genre"]] if d.get("genre") else [])
    return {
        "nd_id": d["id"], "title": d.get("title"), "artist": d.get("artist"), "artists": names, "album": d.get("album"),
        "album_artist": (aa[0].get("name") if aa else None) or d.get("displayAlbumArtist") or d.get("albumArtist"),
        "album_id": d.get("albumId"), "artist_id": d.get("artistId"), "album_artist_id": aa[0].get("id") if aa else None,
        "duration_ms": int(d["duration"]) * 1000 if d.get("duration") else None, "year": d.get("year") or None, "genres": genres,
    }


def parse_started(v: str | int | float) -> int:
    if isinstance(v, (int, float)):
        return int(v / 1000 if v > 1e11 else v)
    return int(datetime.fromisoformat(v.replace("Z", "+00:00")).astimezone(timezone.utc).timestamp())


def create_app(settings: Settings | None = None, services: Services | None = None, now: Callable[[], float] = time.time) -> FastAPI:
    cfg = settings or load_settings()
    db.init(cfg.db_path)
    svc = services or Services(cfg.navidrome_url)
    zone = ZoneInfo(cfg.tz)
    verified: dict[tuple[str, str, str], float] = {}
    cache: dict[tuple, Any] = {}
    refreshing = {"on": False}
    built: dict[View, tuple[str, bytes]] = {}  # the last bundle of each view: (etag, gzipped)
    building: dict[tuple[View, str], asyncio.Future] = {}
    builder = ThreadPoolExecutor(1, "bundle")  # one at a time, for the memory

    def today() -> date:
        return datetime.fromtimestamp(now(), tz=zone).date()

    def conn():
        return db.connect(cfg.db_path)

    # ----- auth -----

    def bearer_ok(authorization: str | None) -> bool:
        if authorization and authorization.startswith("Bearer "):
            return hmac.compare_digest(authorization[7:].strip().encode(), cfg.stats_token.encode())
        return False

    async def kick_library(u: str, t: str, s: str) -> None:
        if refreshing["on"]:
            return
        c = conn()
        try:
            last = float(store.get_meta(c, "library_synced_at") or 0)
        finally:
            c.close()
        if now() - last < cfg.library_refresh_seconds:
            return
        refreshing["on"] = True
        try:
            songs: list[dict] = []
            async for page in svc.library_pages(u, t, s):
                songs += [song_from_subsonic(x) for x in page]

            def apply() -> None:
                cc = conn()
                try:
                    store.replace_library(cc, songs, int(now()))
                    cc.execute("BEGIN")
                    spotify.rematch(cc)
                    cc.execute("COMMIT")
                finally:
                    cc.close()

            if songs:
                await asyncio.get_running_loop().run_in_executor(None, apply)
        except Exception:  # never let a refresh break a request
            log.exception("library refresh failed")
        finally:
            refreshing["on"] = False

    async def who(
        authorization: Annotated[str | None, Header()] = None,
        u: str | None = None, t: str | None = None, s: str | None = None, user: str | None = None,
    ) -> str:
        """The stats user. Own Navidrome sign-in (?u&t&s, checked with ping, cached 10 min), or the admin Bearer token
        with ?user= naming whose data."""
        if authorization and authorization.startswith("Bearer "):
            if not bearer_ok(authorization):
                raise HTTPException(401, "invalid bearer token")
            if not user:
                raise HTTPException(400, "admin calls name the user with ?user=")
            return user
        if u and t and s:
            key = (u, t, s)
            tnow = time.monotonic()
            if verified.get(key, 0) <= tnow:
                if not await svc.ping(u, t, s):
                    raise HTTPException(401, "navidrome rejected these credentials")
                if len(verified) > 1000:
                    verified.clear()
                verified[key] = tnow + cfg.auth_cache_seconds
            asyncio.create_task(kick_library(u, t, s))
            return u
        raise HTTPException(401, "missing credentials")

    async def admin(authorization: Annotated[str | None, Header()] = None, user: str | None = None) -> str:
        if not bearer_ok(authorization):
            raise HTTPException(401, "bearer token required")
        if not user:
            raise HTTPException(400, "?user= is required")
        return user

    async def view(response: Response, user: str = Depends(who), spotify: bool = True) -> View:
        """`?spotify=0` leaves out the imported Spotify plays. Without it everything counts, as before the switch existed.
        The answer says so in a header: a server from before the switch would ignore the parameter, and the app must notice."""
        if not spotify:
            response.headers.update(OWN_ONLY)
        return View(user, spotify)

    Who = Depends(who)
    Seen = Depends(view)
    Admin = Depends(admin)

    def cached(v: View, kind: str, c, fn: Callable[[stats.Ctx], Any], *key: Any) -> Any:
        """`c` must be a reader made with `v.spotify`."""
        fp = stats.fingerprint(c, v.user)
        k = (v, kind, key, fp, today().isoformat())
        if k not in cache:
            for old in [o for o in list(cache) if o[0] == v and o[3:] != k[3:]]:  # a play or a day later nothing asks for these
                cache.pop(old, None)
            if len(cache) > 400:
                cache.clear()
            cache[k] = fn(stats.Ctx(c, v.user, today()))
        return cache[k]

    def bad(e: Exception) -> HTTPException:
        return HTTPException(422, str(e))

    r = APIRouter(prefix=cfg.base_path)

    @r.get("/healthz")
    async def healthz() -> dict[str, str]:
        return {"status": "ok"}

    # ----- ingest -----

    @r.post("/v1/plays")
    async def plays_endpoint(request: Request, user: str = Who) -> dict[str, Any]:
        try:
            raw = await request.json()
        except ValueError:
            raise HTTPException(400, "body must be JSON")
        items = raw.get("plays") if isinstance(raw, dict) else raw
        if not isinstance(items, list):
            raise HTTPException(400, "send a list of play events, or {\"plays\": [...]}")
        if len(items) > MAX_BATCH:
            raise HTTPException(413, f"at most {MAX_BATCH} events per batch")
        out: dict[str, list] = {"accepted": [], "duplicate": [], "dropped": [], "rejected": []}
        c = conn()
        try:
            c.execute("BEGIN IMMEDIATE")
            for it in items:
                eid = it.get("id") if isinstance(it, dict) else None
                try:
                    ev = PlayEvent.model_validate(it)
                    started = parse_started(ev.started_at)
                except (ValidationError, ValueError, TypeError) as e:
                    out["rejected"].append({"id": eid, "reason": f"invalid event: {str(e).splitlines()[0][:120]}"})
                    continue
                if started > now() + 86400:
                    out["rejected"].append({"id": ev.id, "reason": "started_at is more than 24 h in the future"})
                    continue
                snap = ev.snapshot.model_dump() if ev.snapshot else None
                tid = store.resolve_app_track(c, ev.track_id, snap)
                if tid is None:
                    out["rejected"].append({"id": ev.id, "reason": "unknown track and no snapshot"})
                    continue
                dur = ev.duration_ms or (snap or {}).get("duration_ms")
                ctx = ev.context or {}
                res = store.insert_play(
                    c, user=user, track_id=tid, started_at=started, ms_played=ev.ms_played, duration_ms=dur,
                    end_reason=ev.end_reason, context_type=ctx.get("type"), context_name=ctx.get("name"), shuffle=ev.shuffle,
                    offline=ev.offline, client=ev.client, source="app", source_key=f"app:{ev.id}", tz_offset_min=ev.tz_offset_min,
                )
                out["accepted" if res == "added" else res].append(ev.id)
            c.execute("COMMIT")
        except Exception:
            c.execute("ROLLBACK")
            raise
        finally:
            c.close()
        return out

    # ----- stats -----

    def read(v: View, kind: str, fn: Callable[[stats.Ctx], Any], *key: Any) -> Any:
        c = db.reader(cfg.db_path, v.spotify)
        try:
            return cached(v, kind, c, fn, *key)
        except stats.BadRange as e:
            raise bad(e)
        finally:
            c.close()

    @r.get("/v1/stats/coverage")
    def coverage(v: View = Seen) -> Any:
        return {**read(v, "coverage", stats.coverage), "spotify_switch": True}  # the apps offer the setting only when this is here

    @r.get("/v1/stats/summary")
    def summary(range: str = "30d", frm: Annotated[str | None, Query(alias="from")] = None, to: str | None = None, v: View = Seen) -> Any:
        return read(v, "summary", lambda x: stats.summary(x, range, frm, to), range, frm, to)

    @r.get("/v1/stats/top/{kind}")
    def top(kind: str, range: str = "30d", sort: str = "plays", limit: int = 50, offset: int = 0, frm: Annotated[str | None, Query(alias="from")] = None, to: str | None = None, v: View = Seen) -> Any:
        limit = max(1, min(limit, 500))
        return read(v, "top", lambda x: stats.top(x, kind, range, sort, limit, max(0, offset), frm, to), kind, range, sort, limit, offset, frm, to)

    @r.get("/v1/stats/item/{kind}/{ident}")
    def item(kind: str, ident: str, range: str = "all", frm: Annotated[str | None, Query(alias="from")] = None, to: str | None = None, v: View = Seen) -> Any:
        res = read(v, "item", lambda x: stats.item(x, kind, ident, range, frm, to), kind, ident, range, frm, to)
        if res is None:
            raise HTTPException(404, "no such item")
        return res

    def bundle_etag(v: View) -> str:
        c = db.reader(cfg.db_path, v.spotify)
        try:
            return bundle.etag_of(c, v.user, today(), v.spotify)
        finally:
            c.close()

    def build_bundle(v: View) -> tuple[str, bytes]:
        c = db.reader(cfg.db_path, v.spotify)
        try:
            built[v] = bundle.build(c, v.user, today(), v.spotify, cfg.bundle_cache_path)
            return built[v]
        finally:
            c.close()

    @r.get("/v1/stats/bundle")
    async def stats_bundle(request: Request, have: str | None = None, v: View = Seen) -> Response:
        """Built once however many ask: the others wait for the same task, without holding a worker thread. The task is not
        tied to a request, so a client that gave up finds the answer ready when it asks again."""
        etag = await run_in_threadpool(bundle_etag, v)
        own = {} if v.spotify else OWN_ONLY
        if have and have.strip('"') == etag:
            return Response(status_code=304, headers={"ETag": f'"{etag}"', **own})
        ready = built.get(v)
        if ready is None or ready[0] != etag:
            task = building.get((v, etag))
            if task is None:
                task = building[v, etag] = asyncio.ensure_future(asyncio.get_running_loop().run_in_executor(builder, build_bundle, v))
                task.add_done_callback(lambda _: building.pop((v, etag), None))
            ready = await asyncio.shield(task)
        etag, body = ready
        headers = {"ETag": f'"{etag}"', "Vary": "Accept-Encoding", **own}
        if "gzip" in request.headers.get("accept-encoding", ""):
            headers["Content-Encoding"] = "gzip"
        else:
            body = await run_in_threadpool(gzip.decompress, body)
        return Response(body, media_type="application/json", headers=headers)

    @r.get("/v1/wrapped")
    def wrapped_list(v: View = Seen) -> Any:
        return read(v, "wrapped", wrapped.listing)

    @r.get("/v1/wrapped/{period}")
    def wrapped_deck(period: str, v: View = Seen) -> Any:
        return read(v, "deck", lambda x: wrapped.deck(x, period), period)

    # ----- imports (Bearer) -----

    @r.post("/v1/import/spotify")
    async def import_spotify(files: list[UploadFile] = File(...), user: str = Admin) -> Any:
        uploads = [(f.filename or "upload.json", await f.read()) for f in files]

        def run() -> Any:
            c = conn()
            try:
                return spotify.import_spotify_uploads(c, uploads, user, cfg.tz)
            finally:
                c.close()

        try:
            return await asyncio.get_running_loop().run_in_executor(None, run)
        except ValueError as e:
            raise HTTPException(422, str(e))

    @r.post("/v1/import/navidrome")
    async def import_navidrome(request: Request, user: str = Admin) -> Any:
        rows = navidrome.parse_csv((await request.body()).decode("utf-8", "replace"))
        c = conn()
        try:
            return navidrome.import_scrobbles(c, rows, user, cfg.tz)
        finally:
            c.close()

    @r.get("/v1/import/unmatched")
    def unmatched(limit: int = 100, user: str = Who) -> Any:
        """About the import itself (and Discover's wishlist), so it always reads the Spotify plays, but not hidden ones."""
        c = db.reader(cfg.db_path)
        try:
            rows = c.execute(
                "SELECT a.ext_id uri, a.meta, t.id tid, TOTAL(p.counted) plays, TOTAL(p.ms_played) ms FROM track_alias a "
                "JOIN track t ON t.id=a.track_id JOIN play p ON p.track_id=t.id AND p.user=? "
                "WHERE a.source='spotify' AND t.nd_id IS NULL GROUP BY a.ext_id ORDER BY plays DESC, a.ext_id LIMIT ?",
                (user, max(1, min(limit, 1000))),
            ).fetchall()
            return {"items": [{"spotify_uri": x["uri"], "plays": int(x["plays"]), "ms": int(x["ms"]), **(json.loads(x["meta"]) if x["meta"] else {})} for x in rows]}
        finally:
            c.close()

    @r.post("/v1/import/match")
    def match(body: MatchRequest, user: str = Admin) -> Any:
        c = conn()
        try:
            c.execute("BEGIN IMMEDIATE")
            a = c.execute("SELECT track_id FROM track_alias WHERE source='spotify' AND ext_id=?", (body.spotify_uri,)).fetchone()
            if not a:
                c.execute("ROLLBACK")
                raise HTTPException(404, "unknown spotify uri")
            if body.undo:
                c.execute("UPDATE track_alias SET manual=0 WHERE source='spotify' AND ext_id=?", (body.spotify_uri,))
                result = {"status": "unpinned"}
            elif body.not_in_library:
                c.execute("UPDATE track_alias SET manual=2 WHERE source='spotify' AND ext_id=?", (body.spotify_uri,))
                result = {"status": "not_in_library"}
            elif body.nd_id:
                lib = store.library_track(c, body.nd_id)
                if lib is None:
                    c.execute("ROLLBACK")
                    raise HTTPException(404, "unknown navidrome song id")
                c.execute("UPDATE track_alias SET manual=1, confidence=1 WHERE source='spotify' AND ext_id=?", (body.spotify_uri,))
                store.merge_track(c, a["track_id"], lib)  # the whole Spotify-only track moves (plays do not remember their uri)
                result = {"status": "pinned", "track_id": lib}
            else:
                c.execute("ROLLBACK")
                raise HTTPException(422, "give nd_id, or not_in_library")
            c.execute("COMMIT")
            return result
        finally:
            c.close()

    @r.post("/v1/import/rematch")
    def rematch(user: str = Admin) -> Any:
        c = conn()
        try:
            c.execute("BEGIN IMMEDIATE")
            res = spotify.rematch(c)
            c.execute("COMMIT")
            return res
        finally:
            c.close()

    app = FastAPI(title="stereo-stats", docs_url=None, redoc_url=None, openapi_url=None)
    app.include_router(r)

    @app.get("/healthz")
    async def root_health() -> dict[str, str]:
        return {"status": "ok"}

    return app
