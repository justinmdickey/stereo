"""Configuration via environment variables only."""

from __future__ import annotations

import os
from dataclasses import dataclass


@dataclass(frozen=True)
class Settings:
    audiomuse_url: str
    audiomuse_token: str | None
    navidrome_url: str
    llm_url: str
    llm_model: str
    tts_url: str
    tts_voice: str
    tts_format: str
    station_token: str
    data_dir: str
    dj_every: int
    listenbrainz_token: str | None = None  # popularity rankings; never logged
    kb_enrich: bool = False  # background MusicBrainz/ListenBrainz enrichment (off in tests)
    stats_url: str | None = None  # stereo-stats base URL (taste prior); optional, the service works without it
    stats_token: str | None = None  # stats admin Bearer token; never logged
    stats_user: str = "justin"  # whose plays to read (the stats service is per Navidrome user)

    # Discover: Lidarr (optional; without both, requests answer 503 and the apps hide the Request button).
    lidarr_url: str | None = None
    lidarr_api_key: str | None = None  # never logged
    discover_ttl: float = 3 * 3600.0  # seconds a built discover page is reused
    mb_interval: float = 1.0  # seconds between MusicBrainz requests (their rule: at most one a second)

    # Requests: how often (seconds) to follow active requests in the background so "ready" is noticed with the app closed (0 = off).
    requests_poll: float = 0.0

    # AI playlists: bounds on the LLM tool loop.
    playlist_max_steps: int = 8
    playlist_timeout: float = 120.0  # wall clock for the whole draft, fallback included

    # Upstream timeouts (seconds).
    audiomuse_timeout: float = 15.0
    llm_timeout: float = 60.0
    tts_timeout: float = 30.0

    @property
    def dj_dir(self) -> str:
        return os.path.join(self.data_dir, "dj")

    @property
    def db_path(self) -> str:
        return os.path.join(self.data_dir, "stereo-radio.db")

    @property
    def kb_path(self) -> str:
        return os.path.join(self.data_dir, "knowledge.db")


def load_settings() -> Settings:
    token = os.environ.get("STATION_TOKEN", "")
    if not token:
        raise RuntimeError("STATION_TOKEN environment variable is required")
    return Settings(
        audiomuse_url=os.environ.get("AUDIOMUSE_URL", "http://audiomuse-flask:8000").rstrip("/"),
        audiomuse_token=os.environ.get("AUDIOMUSE_TOKEN") or None,
        navidrome_url=os.environ.get("NAVIDROME_URL", "http://navidrome:4533").rstrip("/"),
        llm_url=os.environ.get("LLM_URL", "http://host.docker.internal:8080/v1").rstrip("/"),
        llm_model=os.environ.get("LLM_MODEL", "Qwen4-35B-A3B"),
        tts_url=os.environ.get("TTS_URL", "http://kokoro:8880/v1").rstrip("/"),
        tts_voice=os.environ.get("TTS_VOICE", "am_michael"),
        tts_format=os.environ.get("TTS_FORMAT", "mp3"),
        station_token=token,
        data_dir=os.environ.get("DATA_DIR", "/data"),
        dj_every=max(1, int(os.environ.get("DJ_EVERY", "4"))),
        kb_enrich=os.environ.get("KB_ENRICH", "1") != "0",
        listenbrainz_token=os.environ.get("LISTENBRAINZ_TOKEN") or None,
        stats_url=(os.environ.get("STATS_URL") or "").rstrip("/") or None,
        stats_token=os.environ.get("STATS_TOKEN") or None,
        stats_user=os.environ.get("STATS_USER") or "",
        lidarr_url=(os.environ.get("LIDARR_URL") or "").rstrip("/") or None,
        lidarr_api_key=os.environ.get("LIDARR_API_KEY") or None,
        discover_ttl=float(os.environ.get("DISCOVER_TTL", str(3 * 3600))),
        requests_poll=float(os.environ.get("REQUESTS_POLL", "60")),
        playlist_max_steps=max(1, int(os.environ.get("PLAYLIST_MAX_STEPS", "8"))),
        playlist_timeout=float(os.environ.get("PLAYLIST_TIMEOUT", "120")),
    )