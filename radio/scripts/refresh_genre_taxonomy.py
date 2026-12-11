#!/usr/bin/env python3
"""Rebuild stereo_radio/data/mb_genres.json, the vendored MusicBrainz genre taxonomy.

Why a script: the MusicBrainz web service lists genres (``/ws/2/genre/all``) but does NOT expose genre-to-genre
relationships (``inc=genre-rels`` is ignored; checked 2026-12). The relationships ("subgenre of", "influenced genres",
"fusion of") are only on the website's genre pages, so this reads the list from the API and each genre page once.
MusicBrainz asks for at most one request a second; this waits 1.1 s between requests, so a full refresh (~2,200
genres) takes about 40 minutes. It is resumable (``--cache`` keeps pages already read) and needs only the stdlib.

    python3 scripts/refresh_genre_taxonomy.py [--out stereo_radio/data/mb_genres.json] [--cache /tmp/mbgenre-cache.json]

MusicBrainz core data is CC0. The User-Agent names the project only, no personal details.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import time
import urllib.request
from datetime import date
from pathlib import Path

UA = "stereo-radio-taxonomy-refresh/1.0 (self-hosted music radio; one-off script)"
GAP = 1.1
API = "https://musicbrainz.org/ws/2/genre/all?fmt=json&limit=100&offset={}"
PAGE = "https://musicbrainz.org/genre/{}"

# relationship rows on a genre page (the page splits them over several tables; headers seen 2026-12)
HEADERS = {"subgenre of": "parents", "subgenres": "children", "influenced genres": "influences_out", "influenced by": "influences_in",
           "fusion of": "fusion_of", "has fusion genres": "fusion_genres"}


def get(url: str) -> str:
    for attempt in range(6):
        time.sleep(GAP)
        try:
            req = urllib.request.Request(url, headers={"User-Agent": UA})
            with urllib.request.urlopen(req, timeout=30) as r:
                return r.read().decode("utf-8", "replace")
        except Exception as e:  # noqa: BLE001
            wait = 30 * (attempt + 1)
            print(f"  {url}: {e}; waiting {wait}s", file=sys.stderr)
            time.sleep(wait)
    raise SystemExit(f"giving up on {url}")


def parse_rels(html: str) -> dict[str, list[str]]:
    """{field: [genre ids]} from every relationship row after the page's "Relationships" heading."""
    out: dict[str, list[str]] = {}
    sect = html.split('<h2 class="relationships">', 1)
    if len(sect) < 2:
        return out
    for th, td in re.findall(r"<th>([^<]*?):</th><td[^>]*>(.*?)</td>", sect[1], re.S):
        field = HEADERS.get(th.strip().lower())
        if field:
            out[field] = re.findall(r'href="/genre/([0-9a-f-]{36})"', td)
    return out


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=str(Path(__file__).resolve().parents[1] / "stereo_radio/data/mb_genres.json"))
    ap.add_argument("--cache", default="/tmp/mbgenre-cache.json")
    a = ap.parse_args()
    cache_p = Path(a.cache)
    cache: dict = json.loads(cache_p.read_text()) if cache_p.exists() else {"list": None, "rels": {}}
    if not cache["list"]:
        genres, off = [], 0
        while True:
            body = json.loads(get(API.format(off)))
            genres += [(g["id"], g["name"]) for g in body["genres"]]
            off += 100
            if off >= body["genre-count"]:
                break
        cache["list"] = genres
        cache_p.write_text(json.dumps(cache))
    genres = cache["list"]
    for i, (gid, name) in enumerate(genres):
        if gid in cache["rels"]:
            continue
        cache["rels"][gid] = parse_rels(get(PAGE.format(gid)))
        if i % 50 == 0:
            print(f"{i}/{len(genres)} {name}", file=sys.stderr)
            cache_p.write_text(json.dumps(cache))
    cache_p.write_text(json.dumps(cache))
    names = {gid: name for gid, name in genres}
    rel = {gid: cache["rels"].get(gid, {}) for gid, _ in genres}
    parents: dict[str, set[str]] = {gid: set(r.get("parents", [])) for gid, r in rel.items()}
    influences: dict[str, set[str]] = {gid: set(r.get("influences_out", [])) | set(r.get("influences_in", [])) for gid, r in rel.items()}
    fusion: dict[str, set[str]] = {gid: set(r.get("fusion_of", [])) for gid, r in rel.items()}
    for gid, r in rel.items():  # the same fact is on both pages; take either side
        for child in r.get("children", []):
            if child in parents:
                parents[child].add(gid)
        for other in r.get("influences_out", []):
            if other in influences:
                influences[other].add(gid)
        for other in r.get("fusion_genres", []):
            if other in fusion:
                fusion[other].add(gid)
    out: dict[str, dict] = {}
    for gid, name in sorted(genres, key=lambda x: x[1]):
        entry = {"id": gid}
        for field, table in (("parents", parents), ("influences", influences), ("fusion_of", fusion)):
            vals = sorted({names[x] for x in table[gid] if x in names and x != gid})
            if vals:
                entry[field] = vals
        out[name] = entry
    doc = {"source": "MusicBrainz genre list + website genre pages (CC0)", "fetched": date.today().isoformat(), "genres": out}
    Path(a.out).write_text(json.dumps(doc, ensure_ascii=False, indent=0, sort_keys=False) + "\n")
    print(f"wrote {len(out)} genres to {a.out}")


if __name__ == "__main__":
    main()
