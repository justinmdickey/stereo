"""Offline evaluation of Stereo FM's picks against a frozen snapshot of the owner's real data.
The snapshot is private and kept outside the repo: set EVAL_SNAPSHOT or put it at ~/stereo-radio-eval/snapshot.json.gz.

    python3 evaluation/run_eval.py [--radio-dir ..] [--no-stats] [--json out.json]

Every upstream is faked from ``snapshot.json.gz`` (see build_snapshot.py): the library, AudioMuse's real
neighbours and CLAP results, the LLM's real station rules, the stats service. For each of 10 seeds a fresh station
is started and asked for its first 30 picks (three /next batches of 10, no feedback). Scores per seed:

- played     share of picks by artists he plays (stats service)
- heldout    the same, only for the half of his played artists the stats fake did NOT reveal to the radio
- skipped    share of picks by artists he demonstrably skips (>= 3 skips/dislikes across the radio's stations,
             >= 40% of their picks skipped, never played)
- coherence  share of picks whose genre tags intersect the seed's reference genres (REFERENCE below)
- variety    distinct artists / 30, and the most picks any one artist got

Run it against any checkout with ``--radio-dir`` (it only uses the HTTP API), so before/after is the same script.
"""

from __future__ import annotations

import argparse
import collections
import gzip
import json
import os
import re
import statistics
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent

LEAD = re.compile(r"\s*(?:,|;|/|\s&\s|\sfeat\.?\s|\sfeaturing\s|\sft\.?\s|\swith\s)\s*", re.I)


def lead(a):
    return LEAD.split((a or "").strip(), maxsplit=1)[0].strip().lower()


def tags(genre):
    return {g.lower() for g in re.split(r"\s*[;,/|]\s*", genre or "") if g.strip()}


# Reference genre tags (lower-case) a pick must share one of to count as coherent. Song seeds use the tags found on
# the seed artist's own songs plus the family below; vibes use the family they name.
FAMILY = {
    "country": {"country", "contemporary country", "country rock", "folk", "americana", "bluegrass", "alt-country", "folk rock", "singer/songwriter"},
    "emo": {"emo", "punk", "pop punk", "punk rock", "post-hardcore", "alternative rock", "indie rock", "midwest emo", "emo pop", "screamo", "indie", "rock"},
    "indie": {"indie", "indie rock", "indie pop", "indie folk", "folk", "singer/songwriter", "alternative", "dream pop", "alternative rock", "emo", "pop"},
    "rap": {"hip hop", "rap", "hip-hop", "r&b", "emo rap", "pop", "trap"},
    "mellow": {"indie", "indie folk", "folk", "ambient", "singer/songwriter", "indie pop", "dream pop", "acoustic", "indie rock", "classical", "electronic"},
}
VIBE_FAMILY = {"midwest emo": "emo", "emo boy anthems": "emo", "folk country": "country", "rainy day": "mellow", "sad indie": "indie"}
SEED_FAMILY = ["country", "emo", "emo", "rap"]  # a country artist, two emo/pop-punk bands, a rap artist (the owner's top songs)


def snapshot_path() -> Path:
    """The snapshot holds real listening data, so it lives outside the repo (EVAL_SNAPSHOT or ~/stereo-radio-eval/)."""
    return Path(os.environ.get("EVAL_SNAPSHOT") or Path.home() / "stereo-radio-eval" / "snapshot.json.gz")


def load_snapshot():
    path = snapshot_path()
    if not path.exists():
        sys.exit(f"snapshot not found at {path}: build it with build_snapshot.py or point EVAL_SNAPSHOT at one")
    with gzip.open(path, "rt") as f:
        return json.load(f)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--radio-dir", default=str(HERE.parent))
    ap.add_argument("--no-stats", action="store_true", help="do not offer the stats service (cold start)")
    ap.add_argument("--json", help="write the numbers here")
    ap.add_argument("--picks", type=int, default=30)
    ap.add_argument("--repeat", type=int, default=6, help="stations per seed (station ids are a counter, so runs reproduce); scores are averaged")
    args = ap.parse_args()
    sys.path.insert(0, args.radio_dir)
    os.environ.setdefault("STATION_TOKEN", "eval")

    import itertools
    import uuid

    # Station ids seed the picker's randomness; make them a counter so a run is reproducible.
    counter = itertools.count(1)
    real_uuid4 = uuid.uuid4
    uuid.uuid4 = lambda: uuid.UUID(int=(next(counter) * 2654435761) << 80)
    try:
        return _run(args)
    finally:
        uuid.uuid4 = real_uuid4


def _run(args):
    import dataclasses
    import random

    import httpx
    import respx
    from fastapi.testclient import TestClient

    from stereo_radio.config import Settings
    from stereo_radio.main import create_app
    from stereo_radio.store import Store

    snap = load_snapshot()
    songs = [{"id": f"s{i}", "title": t, "artist": a, "album": f"{a} - album", "genre": g, "duration": 200, "coverArt": f"c{i}"}
             for i, (a, g, t) in enumerate(snap["songs"])]
    by_artist = collections.defaultdict(list)
    for s in songs:
        by_artist[lead(s["artist"])].append(s)
    artist_ids = {a: f"a{i}" for i, a in enumerate(sorted(by_artist))}
    played = dict(snap["played"])
    ranked_played = sorted(played, key=lambda a: (-played[a], a))
    revealed = {a: played[a] for a in ranked_played[::2]}  # the stats fake shows half of his artists
    heldout_set = {a for a in played if a not in revealed}
    neg_by_artist, pick_by_artist = collections.Counter(), collections.Counter()
    for _st, i in snap["history"]["negatives"]:
        neg_by_artist[lead(songs[i]["artist"])] += 1
    for _st, i in snap["history"]["picks"]:
        pick_by_artist[lead(songs[i]["artist"])] += 1
    skipped_set = {a for a, n in neg_by_artist.items() if n >= 3 and n / max(1, pick_by_artist[a]) >= 0.4 and a not in played}

    def J(body, code=200):
        return httpx.Response(code, json=body)

    def sub(body):
        return J({"subsonic-response": {"status": "ok", **body}})

    def similar_tracks(req):
        i = int(req.url.params["item_id"][1:])
        rows = [{"item_id": f"s{j}", "title": songs[j]["title"], "author": songs[j]["artist"], "album": songs[j]["album"], "distance": d}
                for j, d in snap["similar"][i]]
        return J(random.Random(i).sample(rows, len(rows)))  # AudioMuse returns them unordered

    def clap(req):
        q = json.loads(req.content)["query"]
        for vibe, rules in snap["vibe_rules"].items():
            if rules["clap_query"] == q:
                return J({"query": q, "count": 0, "results": [{"item_id": f"s{j}", "title": songs[j]["title"], "author": songs[j]["artist"]} for j in snap["clap"][vibe][:100]]})
        return J({"results": []})

    def similar_artists(req):
        name = req.url.params["artist"]
        return J([{"artist": a, "artist_id": a, "divergence": 0.1} for a in snap["similar_artists"].get(name, [])])

    def artist_tracks(req):
        return J([{"item_id": s["id"], "title": s["title"], "author": s["artist"]} for s in by_artist.get(lead(req.url.params["artist"]), [])])

    def llm(req):
        body = json.loads(req.content)
        text = " ".join(m["content"] for m in body["messages"])
        if "You tune an AI radio" in text:
            vibe = re.search(r"Listener says: '(.*?)'\n", text).group(1)
            r = snap["vibe_rules"].get(vibe, {})
            data = {"reply": "ok", "vibe": vibe, "clap_query": r.get("clap_query"), "artists": r.get("artists") or r.get("include_artists") or [],
                    "exclude_artists": r.get("exclude_artists") or [], "genres": r.get("genres") or [], "mood_genres": [],
                    "scene_artists": r.get("scene_artists") or [], "exclude_genres": r.get("exclude_genres") or [], "energy": r.get("energy") or "same"}
            return J({"choices": [{"message": {"content": json.dumps(data)}}]})
        return J({"choices": [{"message": {"content": json.dumps({"text": "On the radio."})}}]})

    def get_song(req):
        sid = req.url.params["id"]
        i = int(sid[1:]) if sid.startswith("s") and sid[1:].isdigit() else -1
        return sub({"song": songs[i]}) if 0 <= i < len(songs) else J({"subsonic-response": {"status": "failed", "error": {"message": "nf"}}})

    genres_all = collections.Counter(g for s in songs for g in tags(s["genre"]))

    def songs_by_genre(req):
        g = req.url.params["genre"].lower()
        hits = [s for s in songs if g in tags(s["genre"])]
        random.Random(g).shuffle(hits)
        off, cnt = int(req.url.params.get("offset", 0)), int(req.url.params["count"])
        return sub({"songsByGenre": {"song": hits[off:off + cnt]}})

    def search3(req):
        q = lead(req.url.params["query"])
        return sub({"searchResult3": {"artist": [{"id": artist_ids[a], "name": by_artist[a][0]["artist"]} for a in by_artist if q in a][:5]}})

    def get_artist(req):
        a = next((a for a, i in artist_ids.items() if i == req.url.params["id"]), None)
        return sub({"artist": {"id": artist_ids.get(a), "name": a, "album": [{"id": f"al-{artist_ids[a]}"}]}}) if a else J({"subsonic-response": {"status": "failed"}})

    def get_album(req):
        a = next((a for a, i in artist_ids.items() if f"al-{i}" == req.url.params["id"]), None)
        return sub({"album": {"id": req.url.params["id"], "song": by_artist[a]}}) if a else J({"subsonic-response": {"status": "failed"}})

    def random_songs(req):
        n = int(req.url.params["size"])
        return sub({"randomSongs": {"song": random.Random(n).sample(songs, n)}})

    top_ids = [i for i in snap["top_songs"] if lead(songs[i]["artist"]) in revealed]

    def starred(req):
        return sub({"starred2": {"song": [songs[i] for i in snap["top_songs"][:30]]}})

    def stats_top(req):
        kind = req.url.path.rsplit("/", 1)[1]
        if kind == "artists":
            return J({"items": [{"name": by_artist[a][0]["artist"], "plays": n} for a, n in revealed.items()]})
        return J({"items": [{"title": songs[i]["title"], "artist": songs[i]["artist"], "plays": 1, "nd_song_id": f"s{i}"} for i in top_ids]})

    seeds = [{"name": f"song: {songs[i]['artist']}", "body": {"seed_song_id": f"s{i}"}, "ref": FAMILY[SEED_FAMILY[n]]} for n, i in enumerate(snap["song_seeds"])]
    seeds += [{"name": f"vibe: {v}", "body": {"vibe": v}, "ref": FAMILY[VIBE_FAMILY[v]]} for v in snap["vibe_rules"]]
    seeds += [{"name": "random starred", "body": {}, "ref": None}]

    AUTH = {"Authorization": "Bearer eval"}
    SUB = {"u": "u", "t": "t", "s": "s"}
    rows = []
    runs = [(sc, rep) for sc in seeds for rep in range(args.repeat)]
    raw = []
    for sc, _rep in runs:
        with tempfile.TemporaryDirectory() as d:
            fields = {f.name for f in dataclasses.fields(Settings)}
            kw = dict(audiomuse_url="http://am.test", audiomuse_token=None, navidrome_url="http://nd.test", llm_url="http://llm.test/v1",
                      llm_model="m", tts_url="http://tts.test/v1", tts_voice="v", tts_format="mp3", station_token="eval", data_dir=d, dj_every=1000)
            if "stats_url" in fields and not args.no_stats:
                kw.update(stats_url="http://stats.test", stats_token="t", stats_user="justin")
            settings = Settings(**kw)
            # The radio's earlier life: other stations' picks and skips, as recorded in the live database.
            st = Store(settings.db_path)
            idmap = {}
            for kind in ("picks", "negatives"):
                for sid, i in snap["history"][kind]:
                    if sid not in idmap:
                        idmap[sid] = st.create_station(None)
                    s = songs[i]
                    st.save_meta(s["id"], s["title"], s["artist"], s["album"], s["genre"], 200, s["coverArt"])
                    if kind == "picks":
                        st.add_song_event(idmap[sid], s["id"], s["artist"], "history")
                    else:
                        st.add_negative(idmap[sid], s["id"])
            st.close()
            with respx.mock(assert_all_called=False, assert_all_mocked=False) as m:
                m.get("http://am.test/api/similar_tracks").mock(side_effect=similar_tracks)
                m.post("http://am.test/api/clap/search").mock(side_effect=clap)
                m.get("http://am.test/api/similar_artists").mock(side_effect=similar_artists)
                m.get("http://am.test/api/artist_tracks").mock(side_effect=artist_tracks)
                m.post("http://llm.test/v1/chat/completions").mock(side_effect=llm)
                m.get("http://nd.test/rest/getSong").mock(side_effect=get_song)
                m.get("http://nd.test/rest/getRandomSongs").mock(side_effect=random_songs)
                m.get("http://nd.test/rest/getStarred2").mock(side_effect=starred)
                m.get("http://nd.test/rest/getSongsByGenre").mock(side_effect=songs_by_genre)
                m.get("http://nd.test/rest/getGenres").mock(return_value=sub({"genres": {"genre": [{"value": g.title(), "songCount": n} for g, n in genres_all.items()]}}))
                m.get("http://nd.test/rest/search3").mock(side_effect=search3)
                m.get("http://nd.test/rest/getArtist").mock(side_effect=get_artist)
                m.get("http://nd.test/rest/getAlbum").mock(side_effect=get_album)
                m.get("http://stats.test/v1/stats/top/artists").mock(side_effect=stats_top)
                m.get("http://stats.test/v1/stats/top/songs").mock(side_effect=stats_top)
                with TestClient(create_app(settings)) as c:
                    body = {**sc["body"], "subsonic": SUB}
                    sid = c.post("/v1/stations", json=body, headers=AUTH).json()["station_id"]
                    picked = []
                    for _ in range(args.picks // 10):
                        r = c.post(f"/v1/stations/{sid}/next", json={"count": 10, "subsonic": SUB}, headers=AUTH).json()
                        picked += [i for i in r["items"] if i["type"] == "song"]
        arts = [lead(p["artist"]) for p in picked]
        n = max(1, len(picked))
        ref = sc["ref"]
        if ref is None:
            ref = None
        elif sc["name"].startswith("song:"):
            ref = ref | tags(" ; ".join(x["genre"] or "" for x in by_artist[lead(sc["name"][6:])]))
        cohere = None if ref is None else sum(1 for p in picked if tags(next(x["genre"] for x in songs if x["id"] == p["id"])) & ref) / n
        raw.append({
            "seed": sc["name"], "n": len(picked),
            "played": sum(a in played for a in arts) / n,
            "heldout": sum(a in heldout_set for a in arts) / n,
            "skipped": sum(a in skipped_set for a in arts) / n,
            "coherence": cohere,
            "variety": len(set(arts)) / n,
            "max_per_artist": max(collections.Counter(arts).values()) if arts else 0,
        })
    for sc in seeds:
        mine = [r for r in raw if r["seed"] == sc["name"]]
        rows.append({k: (mine[0][k] if k == "seed" else None if mine[0][k] is None else statistics.mean(r[k] for r in mine)) for k in mine[0]})

    def mean(k):
        v = [r[k] for r in rows if r[k] is not None]
        return statistics.mean(v) if v else None

    summary = {k: mean(k) for k in ("played", "heldout", "skipped", "coherence", "variety", "max_per_artist")}
    print(f"{'seed':32} {'n':>3} {'played':>7} {'heldout':>8} {'skipped':>8} {'cohere':>7} {'variety':>8} {'max/art':>8}")
    for r in rows:
        co = "-" if r["coherence"] is None else f"{r['coherence']:.2f}"
        print(f"{r['seed'][:32]:32} {r['n']:>3} {r['played']:>7.2f} {r['heldout']:>8.2f} {r['skipped']:>8.2f} {co:>7} {r['variety']:>8.2f} {r['max_per_artist']:>8}")
    print(f"{'MEAN':32} {'':>3} {summary['played']:>7.2f} {summary['heldout']:>8.2f} {summary['skipped']:>8.2f} {summary['coherence']:>7.2f} {summary['variety']:>8.2f} {summary['max_per_artist']:>8.1f}")
    print("skipped-artist set:", sorted(skipped_set), "| played artists:", len(played), "revealed:", len(revealed))
    if args.json:
        Path(args.json).write_text(json.dumps({"rows": rows, "summary": summary}, indent=1))
    return rows, summary


if __name__ == "__main__":
    main()
