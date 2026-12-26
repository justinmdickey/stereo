"""Configuration via environment variables only."""

from __future__ import annotations

import os
from dataclasses import dataclass


@dataclass(frozen=True)
class Settings:
    stats_token: str  # Bearer token for admin/import calls; never logged
    navidrome_url: str
    data_dir: str
    tz: str  # house zone: used for imported rows and for "today"
    base_path: str = "/stereo-stats"
    auth_cache_seconds: int = 600
    library_refresh_seconds: int = 86400

    @property
    def db_path(self) -> str:
        return os.path.join(self.data_dir, "stats.db")

    @property
    def bundle_cache_path(self) -> str:
        """Beside the database, not in it: it can be deleted at any time and stays out of the backup."""
        return os.path.join(self.data_dir, "bundle-cache.db")


def load_settings(require_token: bool = True) -> Settings:
    token = os.environ.get("STATS_TOKEN", "")
    if require_token and not token:
        raise RuntimeError("STATS_TOKEN environment variable is required")
    return Settings(
        stats_token=token,
        navidrome_url=os.environ.get("NAVIDROME_URL", "http://navidrome.navidrome.svc.cluster.local:4533").rstrip("/"),
        data_dir=os.environ.get("DATA_DIR", "/data"),
        tz=os.environ.get("STATS_TZ", "America/New_York"),
        base_path=os.environ.get("BASE_PATH", "/stereo-stats").rstrip("/"),
    )
