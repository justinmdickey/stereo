"""A small made-up evaluation snapshot (invented artists, no real listening data) for testing the harness."""

from __future__ import annotations

import random

SCENES = {"Country": "Country", "Punk": "Punk", "Rap": "Rap; Hip Hop", "Indie": "Indie", "Pop": "Pop"}
PER_SCENE, SONGS_PER = 6, 6


def build() -> dict:
    rnd = random.Random(3)
    songs, scene_of = [], []
    for scene, genre in SCENES.items():
        for a in range(PER_SCENE):
            for t in range(SONGS_PER):
                songs.append([f"{scene} Act {a + 1}", genre, f"Track {len(songs)}"])
                scene_of.append(scene)
    n = len(songs)
    similar = []
    for i in range(n):
        near = [j for j in range(n) if scene_of[j] == scene_of[i] and j != i]
        far = [j for j in range(n) if scene_of[j] != scene_of[i]]
        rows = [(j, round(0.02 + 0.003 * k, 4)) for k, j in enumerate(rnd.sample(near, 12))]
        rows += [(j, round(0.07 + 0.003 * k, 4)) for k, j in enumerate(rnd.sample(far, 18))]  # a pop-ish wandering tail
        similar.append(sorted(rows, key=lambda r: r[1]))
    artists = sorted({s[0] for s in songs})

    def idx(artist, k=0):
        return [i for i, s in enumerate(songs) if s[0] == artist][k]

    sim_art = {a: [b for b in artists if b != a and b.split()[0] == a.split()[0]][:4] for a in artists}
    vibes = {"midwest emo": "Punk", "emo boy anthems": "Punk", "folk country": "Country", "rainy day": "Indie", "sad indie": "Indie"}
    vibe_rules = {v: {"clap_query": f"synthetic {v}", "energy": "same", "genres": [g] if v != "rainy day" else [], "scene_artists": [],
                      "artists": [], "include_artists": [], "exclude_artists": [], "exclude_genres": []} for v, g in vibes.items()}
    clap = {v: [i for i in range(n) if scene_of[i] == g][:40] for v, g in vibes.items()}
    played = {"Country Act 1": 20, "Country Act 2": 6, "Punk Act 1": 12, "Punk Act 2": 9, "Rap Act 1": 7, "Indie Act 1": 4}
    played = {k.lower(): v for k, v in played.items()}
    bad = ["Pop Act 1", "Pop Act 2", "Indie Act 5"]
    history = {"picks": [], "negatives": []}
    for st, a in enumerate(bad):
        for k in range(5):
            history["picks"].append([f"h{st}", idx(a, k)])
            if k < 4:
                history["negatives"].append([f"h{st}", idx(a, k)])
    return {
        "songs": songs, "similar": similar, "similar_artists": sim_art, "clap": clap, "vibe_rules": vibe_rules,
        "song_seeds": [idx("Country Act 3"), idx("Punk Act 3"), idx("Punk Act 4"), idx("Rap Act 2")],
        "played": played, "skipped_stats": {},
        "top_songs": [idx("Country Act 1", 1), idx("Punk Act 1", 1), idx("Rap Act 1", 1), idx("Punk Act 2", 1)],
        "history": history,
    }
