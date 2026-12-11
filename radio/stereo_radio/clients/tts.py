"""Client for the OpenAI-compatible TTS endpoint (kokoro)."""

from __future__ import annotations

import logging

import httpx

logger = logging.getLogger(__name__)


class TTSClient:
    def __init__(self, base_url: str, voice: str = "am_michael", fmt: str = "mp3", timeout: float = 30.0) -> None:
        self._voice = voice
        self._fmt = fmt
        self._client = httpx.AsyncClient(base_url=base_url, timeout=timeout)

    async def aclose(self) -> None:
        await self._client.aclose()

    async def speech(self, text: str) -> bytes | None:
        """Synthesize text; returns audio bytes or None on failure."""
        payload = {
            "model": "kokoro",
            "input": text,
            "voice": self._voice,
            "response_format": self._fmt,
        }
        try:
            resp = await self._client.post("/audio/speech", json=payload)
            resp.raise_for_status()
            data = resp.content
        except httpx.HTTPError as exc:
            logger.warning("TTS speech failed: %s", exc)
            return None
        return data if data else None