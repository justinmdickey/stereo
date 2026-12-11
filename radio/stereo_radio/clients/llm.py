"""Client for the OpenAI-compatible LLM endpoint."""

from __future__ import annotations

import json
import logging
from typing import Any

import httpx

logger = logging.getLogger(__name__)


class LLMError(Exception):
    """An LLM call failed; the message never contains credentials."""


def redact_secrets(text: str, *secrets: str | None) -> str:
    out = str(text)
    for secret in secrets:
        if secret and len(secret) >= 4 and secret in out:
            out = out.replace(secret, "[redacted]")
    return out


class LLMClient:
    def __init__(self, base_url: str, model: str, timeout: float = 60.0, api_key: str | None = None) -> None:
        self._base_url = base_url
        self._model = model
        self._api_key = api_key or None  # per-request custom endpoints only; never logged, never stored
        headers = {"Authorization": f"Bearer {api_key}"} if api_key else {}
        self._client = httpx.AsyncClient(base_url=base_url, timeout=timeout, headers=headers)

    def redact(self, text: str) -> str:
        """Remove the API key (and any userinfo/query of the base URL) from text that may be shown or logged."""
        return redact_secrets(text, self._api_key, self._base_url)

    async def chat_messages(self, messages: list[dict[str, str]], json_mode: bool = True, temperature: float = 0.6) -> str:
        """One chat turn over a full message list. Returns the reply text; raises LLMError (key-free text) on failure."""
        payload: dict[str, Any] = {
            "model": self._model,
            "messages": messages,
            "temperature": temperature,
            "chat_template_kwargs": {"enable_thinking": False},
        }
        if json_mode:
            payload["response_format"] = {"type": "json_object"}
        try:
            resp = await self._client.post("/chat/completions", json=payload)
            resp.raise_for_status()
            content = resp.json()["choices"][0]["message"]["content"]
        except httpx.HTTPStatusError as exc:
            raise LLMError(f"LLM endpoint answered {exc.response.status_code}") from None
        except (httpx.HTTPError, ValueError, KeyError, IndexError, TypeError) as exc:
            raise LLMError(self.redact(f"LLM call failed ({type(exc).__name__})")) from None
        if not isinstance(content, str) or not content.strip():
            raise LLMError("LLM returned no text")
        return content

    async def aclose(self) -> None:
        await self._client.aclose()

    async def chat_json(self, system: str, user: str) -> dict[str, Any] | None:
        """Ask for a strict JSON object answer. Returns None on any failure."""
        payload = {
            "model": self._model,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user},
            ],
            "temperature": 0.7,
            "response_format": {"type": "json_object"},
            "chat_template_kwargs": {"enable_thinking": False},
        }
        try:
            resp = await self._client.post("/chat/completions", json=payload)
            resp.raise_for_status()
            body = resp.json()
            content = body["choices"][0]["message"]["content"]
        except (httpx.HTTPError, ValueError, KeyError, IndexError, TypeError) as exc:
            logger.warning("LLM chat_json failed: %s", exc)
            return None
        return self.parse_json(content)

    async def chat_text(self, system: str, user: str, max_words: int | None = None) -> str | None:
        """Free-form short answer. Returns None on any failure."""
        payload = {
            "model": self._model,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user},
            ],
            "temperature": 0.7,
            "chat_template_kwargs": {"enable_thinking": False},
        }
        try:
            resp = await self._client.post("/chat/completions", json=payload)
            resp.raise_for_status()
            body = resp.json()
            content = body["choices"][0]["message"]["content"]
        except (httpx.HTTPError, ValueError, KeyError, IndexError, TypeError) as exc:
            logger.warning("LLM chat_text failed: %s", exc)
            return None
        if not isinstance(content, str):
            return None
        text = content.strip()
        return text or None

    @staticmethod
    def parse_json(content: Any) -> dict[str, Any] | None:
        """Best-effort JSON object parsing; tolerant of code fences/preamble."""
        if isinstance(content, dict):
            return content
        if not isinstance(content, str):
            return None
        text = content.strip()
        if text.startswith("```"):
            text = text.strip("`")
            if text.lower().startswith("json"):
                text = text[4:]
        try:
            obj = json.loads(text)
        except ValueError:
            start, end = text.find("{"), text.rfind("}")
            if start == -1 or end <= start:
                return None
            try:
                obj = json.loads(text[start : end + 1])
            except ValueError:
                return None
        return obj if isinstance(obj, dict) else None