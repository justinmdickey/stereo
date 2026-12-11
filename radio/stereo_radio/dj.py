"""DJ segment generation: text via LLM (with canned fallback) + TTS audio."""

from __future__ import annotations

import logging
import os
import uuid
from typing import Any

from .clients.llm import LLMClient
from .clients.tts import TTSClient
from .store import Store

logger = logging.getLogger(__name__)

SYSTEM_PROMPT = (
    "You are the DJ of an internet radio station. You speak like a real, "
    "warm radio host: brief, natural, never cheesy. Reply ONLY with JSON."
)

CANNED_LINES = [
    "That's a good moment to breathe. Stay right here, more music coming up.",
    "Alright, let's settle in. The next few tracks are for you.",
    "One track at a time, that's how we roll. Coming up next, keep it locked.",
]


async def make_dj_text(
    llm: LLMClient,
    *,
    last_song: dict[str, Any] | None,
    next_song: dict[str, Any] | None,
    recent_callin: str | None,
) -> str:
    """2-3 short sentences, radio-host style, max ~45 words. Never raises."""
    bits = []
    if last_song:
        bits.append(f"Just played: {last_song.get('title', '?')} by {last_song.get('artist', '?')}.")
    if next_song:
        bits.append(f"Next up: {next_song.get('title', '?')} by {next_song.get('artist', '?')}.")
    if recent_callin:
        bits.append(f"A listener asked: {recent_callin!r} - acknowledge it briefly.")
    user = (
        "Write a 2-3 sentence DJ segment (max 45 words) mentioning what just "
        f"played and/or what is next.\nContext: {' '.join(bits) or 'No context.'}\n"
        'Return JSON: {"text": "..."}'
    )
    data = await llm.chat_json(SYSTEM_PROMPT, user)
    text = data.get("text") if isinstance(data, dict) else None
    if isinstance(text, str) and text.strip() and len(text.split()) <= 60:
        return text.strip()
    logger.info("Falling back to canned DJ line (invalid or missing LLM answer).")
    return CANNED_LINES[uuid.uuid4().int % len(CANNED_LINES)]


async def render_audio(tts: TTSClient, text: str, clip_id: str, dj_dir: str) -> str | None:
    """Synthesize text and store it under dj_dir/<clip_id>.mp3.

    Returns the file path, or None if TTS failed (client shows text only).
    """
    audio = await tts.speech(text)
    if audio is None:
        return None
    path = os.path.join(dj_dir, f"{clip_id}.mp3")
    try:
        os.makedirs(dj_dir, exist_ok=True)
        with open(path, "wb") as fh:
            fh.write(audio)
    except OSError as exc:
        logger.warning("Failed to write DJ clip %s: %s", path, exc)
        return None
    return path


def new_clip_id() -> str:
    return uuid.uuid4().hex[:12]


def record_clip(store: Store, clip_id: str, station_id: str, text: str, path: str | None) -> None:
    store.save_clip(clip_id, station_id, text, path)