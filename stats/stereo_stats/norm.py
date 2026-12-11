"""Normalisation for matching (design 4.2): artist, title and album on both sides."""

from __future__ import annotations

import re
import unicodedata

_QUOTES = {"‘": "'", "’": "'", "“": '"', "”": '"', "`": "'"}

# Suffix groups that do not change the recording: dropped.
_NOISE_FULL = re.compile(
    r"^\s*((feat\.?|ft\.?|featuring|with)\b.*|.*\bremaster(ed)?\b.*|.*\b(deluxe|expanded)\b.*|bonus track.*|"
    r"(single|album|radio) (version|edit)|mono|stereo|explicit|clean|\d{4}\s+(mix|version))\s*$",
    re.I,
)
# Suffix groups that do change the recording: kept apart as `variant`.
_VARIANTS = [
    ("live", re.compile(r"\blive\b", re.I)),
    ("acoustic", re.compile(r"\bacoustic\b", re.I)),
    ("demo", re.compile(r"\bdemo\b", re.I)),
    ("instrumental", re.compile(r"\binstrumental\b", re.I)),
    ("companion version", re.compile(r"\bcompanion version\b", re.I)),
    ("rerecording", re.compile(r"\btaylor'?s version\b|\bre-?recorded\b", re.I)),
]
_REMIX = re.compile(r"\b(remix|rmx)\b", re.I)
_BRACKETS = re.compile(r"\s*[\(\[]([^\)\]]*)[\)\]]")
_FEAT_TAIL = re.compile(r"\s+(feat\.?|ft\.?|featuring)\s+.*$", re.I)


def fold(s: str | None) -> str:
    """NFKD with accents removed, lower case, & -> and, curly quotes straightened."""
    if not s:
        return ""
    for k, v in _QUOTES.items():
        s = s.replace(k, v)
    s = unicodedata.normalize("NFKD", s)
    s = "".join(c for c in s if not unicodedata.combining(c))
    return s.lower().replace("&", " and ")


def squash(s: str) -> str:
    """Punctuation out, spaces collapsed."""
    s = re.sub(r"[^\w\s]", "", s.replace("'", ""))
    return re.sub(r"\s+", " ", s).strip()


def norm_artist(name: str | None) -> str:
    n = squash(fold(name))
    if n.startswith("the "):
        n = n[4:]
    return n


def _classify(group: str) -> tuple[str, str] | None:
    """('variant', key) | ('noise', '') | None when the text is part of the title."""
    g = fold(group).strip()
    if not g:
        return ("noise", "")
    for key, rx in _VARIANTS:
        if rx.search(g):
            return ("variant", key)
    if _REMIX.search(g):
        rest = squash(_REMIX.sub("", g))
        return ("variant", ("remix " + rest).strip())
    if _NOISE_FULL.match(g):
        return ("noise", "")
    return None


def split_title(title: str | None) -> tuple[str, str]:
    """(normalised base title, variant). Variant is '' for the studio recording."""
    t = title or ""
    variants: list[str] = []

    def brackets(m: re.Match[str]) -> str:
        c = _classify(m.group(1))
        if c is None:
            return m.group(0)
        if c[0] == "variant":
            variants.append(c[1])
        return ""

    t = _BRACKETS.sub(brackets, t)
    if " - " in t:
        head, _, tail = t.rpartition(" - ")
        c = _classify(tail)
        if c is not None:
            if c[0] == "variant":
                variants.append(c[1])
            t = head
    t = _FEAT_TAIL.sub("", t)
    return squash(fold(t)), " ".join(sorted(set(variants)))


def norm_title(title: str | None) -> str:
    return split_title(title)[0]


def norm_album(name: str | None) -> str:
    """Album names: noise suffixes (deluxe, remaster...) dropped, everything else kept."""
    t = name or ""

    def brackets(m: re.Match[str]) -> str:
        c = _classify(m.group(1))
        return "" if c is not None and c[0] == "noise" else m.group(0)

    t = _BRACKETS.sub(brackets, t)
    if " - " in t:
        head, _, tail = t.rpartition(" - ")
        c = _classify(tail)
        if c is not None and c[0] == "noise":
            t = head
    return squash(fold(t))


def is_various(name: str | None) -> bool:
    return norm_artist(name) in ("various artists", "various")


def primary_artist(album_artist: str | None, artists: list[str] | None, artist: str | None = None) -> str:
    """Design 2.3: the album artist, or the first listed track artist for 'Various Artists'.
    Featured artists get no credit."""
    if album_artist and not is_various(album_artist):
        return album_artist
    if artists:
        return artists[0]
    return artist or album_artist or "Unknown Artist"
