#!/usr/bin/env python3
"""The REAL stereo-radio server over fakes, for screenshots and manual runs of the Requests feature (Android + Linux).

    cd radio && python3 ../linux/dev/run_radio_mock.py [radio_port=4410] [subsonic_port=4599] [lidarr_port=4598]

Needs `mock_subsonic.py` running on subsonic_port (the radio checks sign-ins and lists albums there). Starts the mock Lidarr
(linux/dev/mock_lidarr.py, seeded with a few requests) on lidarr_port, and replaces MusicBrainz with the tests' fake (invented
artists, no network). Point the apps at http://127.0.0.1:<radio_port> (Linux: STEREO_RADIO_URL). Albums Lidarr holds with files
are mapped onto the mock Subsonic's own albums so "Ready to play" has an album to open. Nothing leaves this machine.
"""

from __future__ import annotations

import os
import sys
import tempfile
import threading

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "..", "..", "radio"))

import uvicorn  # noqa: E402

import mock_lidarr  # noqa: E402
from stereo_radio.config import Settings  # noqa: E402
from stereo_radio.main import create_app  # noqa: E402
from tests.mock_lidarr import FakeImages, FakeMB, MockLidarr, seed_demo  # noqa: E402


class SubsonicView:
    """The real Subsonic client, except that albums Lidarr has files for are listed under the mock library's first album ids."""

    def __init__(self, real, lid: MockLidarr) -> None:
        self._real, self._lid = real, lid

    def __getattr__(self, name):
        return getattr(self._real, name)

    async def all_albums(self, auth, page=500, max_albums=100000):
        rows = await self._real.all_albums(auth, page, max_albums)
        if rows is None:
            return None
        have = [a for a in self._lid.albums.values() if a["statistics"]["trackFileCount"] > 0]
        out = list(rows)
        for i, a in enumerate(have):
            base = dict(rows[i % len(rows)])
            base.update(name=a["title"], artist=self._lid.artists[a["artistId"]]["artistName"], artists=[], displayArtist="")
            out.append(base)
        return out


def seed_requests(svc, lid: MockLidarr, user: str) -> None:
    """The signed-in user's own Requests rows (the radio keeps them per user); their status is then followed live from the mock Lidarr."""
    import time

    from tests.mock_lidarr import ALBUMS, ARTISTS

    now = time.time()
    for key in ("salt_lines", "lanterns", "engines", "glass", "hollow"):
        ak, title, *_rest = ALBUMS[key]
        a = lid.album_by_key(key)
        mb = lid.album_mbid(key)
        svc.store.req_upsert(user, "album", mb, name=title, artist=ARTISTS[ak]["name"], artist_mbid=ARTISTS[ak]["mbid"], monitor="album",
                             lidarr_artist_id=a["artistId"] if a else None, pending=[mb], requested_at=now - 600, searched_at=now - 300,
                             status="searching", status_changed_at=now - 300, albums=[], ready_at=None)


def main() -> None:
    radio_port = int(sys.argv[1]) if len(sys.argv) > 1 else 4410
    nd_port = int(sys.argv[2]) if len(sys.argv) > 2 else 4599
    lid_port = int(sys.argv[3]) if len(sys.argv) > 3 else 4598
    lid = MockLidarr()
    seed_demo(lid)
    threading.Thread(target=mock_lidarr.serve(lid, lid_port).serve_forever, daemon=True).start()
    settings = Settings(
        audiomuse_url="http://127.0.0.1:1", audiomuse_token=None, navidrome_url=f"http://127.0.0.1:{nd_port}", llm_url="http://127.0.0.1:1/v1",
        llm_model="none", tts_url="http://127.0.0.1:1/v1", tts_voice="x", tts_format="mp3", station_token="dev-token",
        data_dir=tempfile.mkdtemp(prefix="radio-mock-"), dj_every=4, lidarr_url=f"http://127.0.0.1:{lid_port}", lidarr_api_key="dev",
        requests_poll=10.0,
    )
    app = create_app(settings)
    svc = app.state.services
    svc.requests.subsonic = SubsonicView(svc.subsonic, lid)
    svc.requests.mb = FakeMB()
    svc.requests.discover = FakeImages()
    seed_requests(svc, lid, os.environ.get("MOCK_USER", "demo"))
    uvicorn.run(app, host="127.0.0.1", port=radio_port, log_level="warning")


if __name__ == "__main__":
    main()
