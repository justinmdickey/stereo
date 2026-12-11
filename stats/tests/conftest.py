from __future__ import annotations

import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from fastapi.testclient import TestClient  # noqa: E402

from stereo_stats import db, store  # noqa: E402
from stereo_stats.app import Services, create_app  # noqa: E402
from stereo_stats.config import Settings  # noqa: E402

TOKEN = "test-token"
ADMIN = {"Authorization": f"Bearer {TOKEN}"}
AUTH = {"u": "justin", "t": "tok", "s": "salt"}
NOW = 1796688000  # 2026-12-08 00:00:00 UTC = 2026-12-07 19:00 in New York


class FakeServices(Services):
    def __init__(self) -> None:
        super().__init__("http://navidrome.test")
        self.good = {("justin", "tok", "salt"), ("anna", "tok", "salt")}
        self.pages: list[list[dict]] = []

    async def ping(self, u, t, s):
        return (u, t, s) in self.good

    async def library_pages(self, u, t, s):
        for p in self.pages:
            yield p


@pytest.fixture()
def settings(tmp_path) -> Settings:
    return Settings(stats_token=TOKEN, navidrome_url="http://navidrome.test", data_dir=str(tmp_path), tz="America/New_York")


@pytest.fixture()
def services() -> FakeServices:
    return FakeServices()


@pytest.fixture()
def client(settings, services):
    app = create_app(settings, services, now=lambda: NOW)
    with TestClient(app) as c:
        yield c


@pytest.fixture()
def conn(settings):
    db.init(settings.db_path)
    c = db.connect(settings.db_path)
    yield c
    c.close()


def song(nd_id, title, artist, album, album_artist=None, artists=None, year=2020, genres=("Rock",), dur=200000, **kw):
    d = {
        "nd_id": nd_id, "title": title, "artist": artist, "artists": list(artists or [artist]), "album": album,
        "album_artist": album_artist or artist, "album_id": f"al-{album}", "artist_id": f"ar-{artist}",
        "album_artist_id": f"ar-{album_artist or artist}", "duration_ms": dur, "year": year, "genres": list(genres),
    }
    d.update(kw)
    return d


def add_library(conn, songs):
    store.replace_library(conn, songs, NOW)


def event(eid, track_id="s1", started="2026-12-07T15:00:00Z", ms=180000, tz=-300, **kw):
    e = {"id": eid, "track_id": track_id, "started_at": started, "tz_offset_min": tz, "ms_played": ms, "duration_ms": 200000,
         "end_reason": "finished", "client": "Stereo Android"}
    e.update(kw)
    return e
