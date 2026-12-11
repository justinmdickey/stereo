"""Shared test fixtures: app with all upstreams mocked (never real calls)."""

from __future__ import annotations

import os
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

os.environ.setdefault("STATION_TOKEN", "test-token")

from fastapi.testclient import TestClient  # noqa: E402

from stereo_radio.config import Settings  # noqa: E402
from stereo_radio.main import create_app  # noqa: E402

TEST_TOKEN = "test-token"
AUTH = {"Authorization": f"Bearer {TEST_TOKEN}"}


@pytest.fixture()
def settings(tmp_path: Path) -> Settings:
    return Settings(
        audiomuse_url="http://audiomuse.test",
        audiomuse_token=None,
        navidrome_url="http://navidrome.test",
        llm_url="http://llm.test/v1",
        llm_model="test-model",
        tts_url="http://tts.test/v1",
        tts_voice="am_michael",
        tts_format="mp3",
        station_token=TEST_TOKEN,
        data_dir=str(tmp_path),
        dj_every=4,
    )


@pytest.fixture()
def client(settings: Settings):
    app = create_app(settings)
    with TestClient(app) as c:
        yield c

# The station now makes extra upstream calls (LLM read of a starting vibe, artist search, genres, similar
# artists). Tests mock only the calls they care about; anything else gets an empty 200 that the clients treat
# as "no data", instead of respx failing the request.
import respx as _respx

_respx.mock._assert_all_mocked = False
