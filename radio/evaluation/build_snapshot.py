"""Freeze a reproducible evaluation snapshot from the live data (run once, inside the stereo-radio container).

    docker cp stereo-radio.db / stats.db into the container, then
    python3 build_snapshot.py --sr-db sr.db --stats-db stats.db --out snapshot.json.gz

Inputs (all read-only): a copy of the radio DB (stations, events, song_meta), a copy of the stats service DB
(plays, library mirror) and the live AudioMuse (``AUDIOMUSE_URL``/``AUDIOMUSE_TOKEN`` env). Output (private: real artist names and listening; keep it OUT of git, e.g. ~/stereo-radio-eval/): a gzip'd JSON with
a ~3000 song sample of the library (real artists and genres, anonymised titles), real AudioMuse neighbours
among them, the real CLAP results for the evaluation vibes, the listener's played artists and the radio's skip
history. Nothing secret is stored. Titles and ids are anonymised; artist names and genres are real.
"""

from __future__ import annotations

import argparse
import asyncio
import collections
import gzip
import json
import os
import random
import re
import sqlite3

import httpx

LEAD = re.compile(r"\s*(?:,|;|/|\s&\s|\sfeat\.?\s|\sfeaturing\s|\sft\.?\s|\swith\s)\s*", re.I)


def lead(a: str | None) -> str:
    return LEAD.split((a or "").strip(), maxsplit=1)[0].strip().lower()


# The evaluation seeds. Song seeds are the owner's most played songs; vibes reuse the rules the real LLM produced
# for the same words in the live stations table.
VIBES = {
    "midwest emo": "b806955eac2e",
    "folk country": "acdf372e2945",
    "rainy day": "9d47ea0a346e",
    "sad indie": "062e5baf6ded",
    "emo boy anthems": "cbf7b0a2b186",
}
SONG_SEEDS = ["59ITaSzhLrBTAvv8oDobem", "0COXrXrVeyQu7DX61tuoDQ", "3f2y2E59jGKFCP3LB31EMf", "6ZesKIb6qanut2graA2mYD"]


async def main(args: argparse.Namespace) -> None:
    rnd = random.Random(7)
    sr = sqlite3.connect(f"file:{args.sr_db}?mode=ro", uri=True)
    st = sqlite3.connect(f"file:{args.stats_db}?mode=ro", uri=True)
    lib = {r[0]: {"artist": r[1], "genre": "; ".join(json.loads(r[2] or "[]")) or None}
           for r in st.execute("select nd_id, artist, genres from library_song")}
    played = {lead(n): p for n, p in st.execute(
        "select a.name, count(*) from artist a join track t on t.artist_id=a.id join play p on p.track_id=t.id group by a.id")}
    skipped_stats = {lead(n): int(s) for n, s in st.execute(
        "select a.name, sum(p.skipped) from artist a join track t on t.artist_id=a.id join play p on p.track_id=t.id group by a.id")
        if s}
    # Radio history: picks, negatives (skips and dislikes), by station.
    picks = sr.execute("select station_id, song_id from events where kind='song' and song_id is not null").fetchall()
    negs = sr.execute("select station_id, song_id from events where kind='negative'").fetchall()
    rules = {k: json.loads(v) for k, v in sr.execute("select id, rules from stations")}
    hist_ids = {s for _, s in picks} | {s for _, s in negs}
    top_songs = [r[0] for r in st.execute(
        "select t.nd_id from play p join track t on t.id=p.track_id where t.nd_id is not null group by t.id order by count(*) desc, t.id limit 40")]

    h = {"Authorization": f"Bearer {os.environ['AUDIOMUSE_TOKEN']}"} if os.environ.get("AUDIOMUSE_TOKEN") else {}
    base = os.environ["AUDIOMUSE_URL"]
    sem = asyncio.Semaphore(8)
    async with httpx.AsyncClient(base_url=base, headers=h, timeout=60) as http:
        async def get(path, **params):
            async with sem:
                r = await http.get(path, params=params)
                return r.json() if r.status_code == 200 else []

        clap_q = {v: rules[sid]["clap_query"] for v, sid in VIBES.items()}
        clap_raw = {}
        for v, q in clap_q.items():
            r = await http.post("/api/clap/search", json={"query": q, "limit": 100})
            clap_raw[v] = [x["item_id"] for x in r.json().get("results", [])]
        # Sample: everything the owner plays, the radio's own history, CLAP hits, then a few songs per other artist.
        sample: dict[str, None] = {}
        by_artist = collections.defaultdict(list)
        for sid, m in lib.items():
            by_artist[lead(m["artist"])].append(sid)
        for a in played:
            for sid in rnd.sample(by_artist[a], min(60, len(by_artist[a]))):
                sample[sid] = None
        for sid in [*hist_ids, *top_songs, *SONG_SEEDS, *(i for v in clap_raw.values() for i in v)]:
            if sid in lib:
                sample[sid] = None
        for a, ids in by_artist.items():
            for sid in rnd.sample(ids, min(6, len(ids))):
                sample[sid] = None
        ids = list(sample)
        idx = {sid: i for i, sid in enumerate(ids)}
        print("sample", len(ids), "of", len(lib))

        async def sim(sid):
            rows = await get("/api/similar_tracks", item_id=sid, n=300)
            keep = sorted(((idx[x["item_id"]], round(x.get("distance", 0), 4)) for x in rows if x["item_id"] in idx and x["item_id"] != sid),
                          key=lambda p: p[1])[:30]
            return keep

        sims = await asyncio.gather(*(sim(s) for s in ids))
        artists = sorted({lead(lib[s]["artist"]) for s in ids})
        names = {lead(lib[s]["artist"]): lib[s]["artist"] for s in ids}

        async def simart(a):
            rows = await get("/api/similar_artists", artist=names[a], n=25)
            return [r["artist"] for r in rows]

        simartists = dict(zip(artists, await asyncio.gather(*(simart(a) for a in artists))))

    snap = {
        "songs": [[lib[s]["artist"], lib[s]["genre"], f"Track {i}"] for i, s in enumerate(ids)],
        "similar": sims,
        "similar_artists": {names[a]: v for a, v in simartists.items()},
        "clap": {v: [idx[i] for i in clap_raw[v] if i in idx] for v in VIBES},
        "vibe_rules": {v: {k: rules[sid].get(k) for k in ("clap_query", "energy", "genres", "scene_artists", "artists", "include_artists", "exclude_artists", "exclude_genres")}
                       for v, sid in VIBES.items()},
        "song_seeds": [idx[s] for s in SONG_SEEDS],
        "played": played,
        "skipped_stats": skipped_stats,
        "top_songs": [idx[s] for s in top_songs if s in idx],
        "history": {"picks": [[sid, idx[s]] for sid, s in picks if s in idx],
                    "negatives": [[sid, idx[s]] for sid, s in negs if s in idx]},
    }
    with gzip.open(args.out, "wt") as f:
        json.dump(snap, f, separators=(",", ":"))
    print("wrote", args.out, os.path.getsize(args.out))


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--sr-db", required=True)
    ap.add_argument("--stats-db", required=True)
    ap.add_argument("--out", required=True)
    asyncio.run(main(ap.parse_args()))
