"""Fake /v1/genres/* of stereo-radio for the dev mock (invented data only).

It cleans the mock library's raw tags the way the real pipeline would: spelling variants collapse into one canonical
genre ("Hip-Hop", "Hip hop", "hip hop", "Hip-Hop/Rap", "Rap français" -> hip hop), junk is dropped, a few made-up words stay
unmapped, every genre gets a family and a parent, and the graph is parent/child + co-occurrence. Like the real server it
answers {"ready": false} to a request that carries no Subsonic u/t/s, and always when MOCK_GENRES_OFF=1 or the mock library
is not the MOCK_GENRE_MAP one. GET /dev/genres?bump=1 simulates a library change (version up, one album re-categorised) so
the apps' incremental refresh can be watched.
"""
import os
import re
import unicodedata
from collections import Counter, defaultdict

BASE_VERSION = 1765200000.0
STATE = {"version": BASE_VERSION, "changed": {}}  # changed: album id -> (genres, version)

FAMILY_OF_CLUSTER = ["Rock", "Punk", "Folk", "Electronic", "Hip hop", "Jazz", "Metal", "Classical", "Pop", "Reggae", "Latin", "Soundtrack", "Other"]
FAMILY_FIX = {"r&b": "Soul/R&B", "neo soul": "Soul/R&B", "funk": "Soul/R&B", "soul": "Soul/R&B", "gospel": "Soul/R&B", "disco": "Soul/R&B", "quiet storm": "Soul/R&B",
              "blues": "Blues", "delta blues": "Blues", "country": "Country", "bluegrass": "Country", "alt country": "Country", "americana": "Country", "newgrass": "Country",
              "comedy": "Spoken word", "podcast": "Spoken word", "audiobook": "Spoken word", "film score": "Soundtrack", "afrobeat": "World", "highlife": "World",
              "calypso": "World", "soca": "World", "celtic": "World", "folk rock": "Rock", "prog rock": "Rock", "post rock": "Rock", "stoner rock": "Rock", "pop punk": "Punk",
              "bossa nova": "Latin", "latin jazz": "Latin", "k pop": "Pop", "indie pop": "Pop"}
TAIL_FAMILY = {"zydeco": "World", "skiffle": "Folk", "shanty": "Folk", "sea shanty": "Folk", "yodel": "World", "klezmer": "World", "gamelan": "World", "throat singing": "World",
               "rebetiko": "World", "fado": "World", "polka": "World", "bagpipe": "World", "chanson": "World", "barbershop": "Pop", "dixieland": "Jazz", "ragtime": "Jazz",
               "vaudeville": "Pop", "krautrock": "Rock", "space rock": "Rock", "slowcore": "Rock", "western swing": "Country", "honky tonk": "Country", "zouk": "Latin",
               "samba": "Latin", "library music": "Soundtrack", "exotica": "Soundtrack", "mashup": "Pop", "phonk": "Hip hop", "grime": "Hip hop", "uk garage": "Electronic",
               "jungle": "Electronic", "eurodance": "Electronic", "big beat": "Electronic", "industrial": "Electronic", "glitch": "Electronic", "witch house": "Electronic",
               "drone": "Electronic", "dubstep": "Electronic", "trance": "Electronic", "electro": "Electronic", "breakbeat": "Electronic", "footwork": "Electronic", "nightcore": "Electronic", "latin": "Latin", "soundtrack": "Soundtrack", "spoken word": "Spoken word", "musical theatre": "Soundtrack", "oldies": "Pop", "ranchera": "Latin", "mod": "Rock", "noise": "Electronic", "field recordings": "Other", "math pop": "Pop", "psychobilly": "Punk"}
ALIAS = {"hip hop rap": "hip hop", "rap francais": "hip hop", "hip hop": "hip hop", "alt rock": "alt rock", "alternative rock": "alt rock", "alt  rock": "alt rock",
         "alternatif et inde": "alt rock", "electronica": "electronic", "elektronisch": "electronic", "r b soul": "r&b", "r and b": "r&b", "rnb": "r&b", "r b": "r&b",
         "rock and roll": "rock", "rock & roll": "rock", "rock roll": "rock", "singer songwriter": "singer-songwriter", "drum n bass": "drum & bass", "drum and bass": "drum & bass",
         "dnb": "drum & bass", "film scores": "film score", "soundtracks": "soundtrack", "bande originale de film": "soundtrack", "musique classique": "classical",
         "chicago blues": "blues", "texas blues": "blues", "lofi": "lo-fi indie", "lo fi": "lo-fi indie", "dreampop": "dream pop", "pop punk": "pop punk",
         "postpunk": "post-punk", "post punk": "post-punk", "synth pop": "synthpop", "progressive rock": "prog rock", "prog rock": "prog rock", "lofi hip hop": "lo-fi hip hop",
         "lo fi hip hop": "lo-fi hip hop", "indie rock": "indie rock", "nashville sound": "country", "outlaw country": "country", "progressive country": "country",
         "hardcore hip hop": "hip hop", "chicago drill": "hip hop", "drill": "hip hop", "deep house": "house", "psytrance": "trance", "progressive trance": "trance",
         "techno": "techno", "alt  country": "alt country"}
JUNK = {"www.mp3-ogg.ru", "other", "unknown", "genre", "should be public domain", "2012", "(none)", "mp3-download.com"}
PARENT = {"indie rock": "rock", "garage rock": "rock", "alt rock": "rock", "grunge": "alt rock", "shoegaze": "indie rock", "dream pop": "shoegaze", "post-punk": "punk",
          "math rock": "rock", "jangle pop": "indie rock", "power pop": "pop", "surf rock": "rock", "lo-fi indie": "indie rock", "noise pop": "indie pop",
          "pop punk": "punk", "emo": "punk", "midwest emo": "emo", "screamo": "emo", "post-hardcore": "hardcore", "skate punk": "punk", "street punk": "punk",
          "melodic hardcore": "hardcore", "easycore": "pop punk", "ska punk": "punk", "hardcore": "punk", "indie folk": "folk", "freak folk": "indie folk",
          "appalachian folk": "folk", "folk rock": "folk", "alt country": "country", "bluegrass": "country", "newgrass": "bluegrass", "americana": "country",
          "house": "electronic", "ambient": "electronic", "synthwave": "electronic", "drum & bass": "electronic", "idm": "electronic", "downtempo": "electronic",
          "dub techno": "house", "vaporwave": "electronic", "chillwave": "synthwave", "trap": "hip hop", "boom bap": "hip hop", "lo-fi hip hop": "hip hop",
          "conscious hip hop": "hip hop", "neo soul": "soul", "quiet storm": "soul", "r&b": "soul", "soul": "soul", "funk": "soul", "gospel": "soul",
          "bebop": "jazz", "cool jazz": "jazz", "fusion": "jazz", "swing": "jazz", "smooth jazz": "jazz", "hard bop": "jazz", "latin jazz": "jazz", "jazz funk": "jazz",
          "delta blues": "blues", "doom": "metal", "prog metal": "metal", "thrash": "metal", "sludge": "metal", "black metal": "metal", "death metal": "metal",
          "metalcore": "metal", "post-metal": "sludge", "prog rock": "rock", "post-rock": "rock", "stoner rock": "rock", "baroque": "classical", "piano": "classical",
          "chamber music": "classical", "neoclassical": "classical", "opera": "classical", "minimalism": "classical", "choral": "classical", "orchestral": "classical",
          "synthpop": "pop", "dance pop": "pop", "electropop": "pop", "art pop": "pop", "bedroom pop": "pop", "k-pop": "pop", "teen pop": "pop", "indie pop": "pop",
          "hyperpop": "pop", "dub": "reggae", "ska": "reggae", "dancehall": "reggae", "rocksteady": "reggae", "salsa": "latin", "cumbia": "latin", "reggaeton": "latin",
          "bachata": "latin", "tango": "latin", "flamenco": "latin", "bolero": "latin", "mariachi": "latin", "bossa nova": "latin", "trance": "electronic", "techno": "electronic"}
LABELS = {"r&b": "R&B", "idm": "IDM", "k-pop": "K-pop", "uk garage": "UK garage"}


def norm(tag):
    tag = unicodedata.normalize("NFKD", tag).encode("ascii", "ignore").decode()
    return re.sub(r"\s+", " ", re.sub(r"[^a-z0-9&()]+", " ", tag.lower())).strip()


def label_of(key):
    return LABELS.get(key) or (key[:1].upper() + key[1:])


def build(albums, clusters, tail, oneoffs):
    """The cleaned data for the mock library: (clean, albums, graph) payload builders."""
    tail = list(tail) + list(TAIL_FAMILY)
    cluster_of = {}
    for ci, cl in enumerate(clusters):
        for t in cl:
            cluster_of.setdefault(norm(t), ci)
    known = set(cluster_of) | {norm(t) for t in tail}
    # raw tag -> canonical list + stage
    def canon_of(tag):
        n = norm(tag)
        if tag.lower() in JUNK or n in {norm(j) for j in JUNK}:
            return [], "junk"
        if n in ALIAS:
            return [ALIAS[n]], "alias"
        if n in known:
            return [n], "exact"
        words = n.split()
        for k in range(len(words), 0, -1):  # "chicago blues" -> blues: the longest known tail
            tail_key = " ".join(words[-k:])
            if tail_key in known or tail_key in ALIAS:
                return [ALIAS.get(tail_key, tail_key)], "token"
        return [], "unmapped"
    # keys the mock uses for canonical genres: the cluster spelling with hyphens kept
    spell = {}
    for cl in clusters:
        for t in cl:
            spell.setdefault(norm(t), t.lower())
    for t in tail:
        spell.setdefault(norm(t), t.lower())
    def ckey(c):
        return spell.get(norm(c), c.lower())
    def family_of(key):
        k = norm(key)
        if k in FAMILY_FIX or key in FAMILY_FIX:
            return FAMILY_FIX.get(key) or FAMILY_FIX[k]
        if k in TAIL_FAMILY:
            return TAIL_FAMILY[k]
        if k in cluster_of:
            return FAMILY_OF_CLUSTER[cluster_of[k]]
        p = PARENT.get(key)
        return family_of(p) if p else "Other"

    raw = {}
    tag_albums = defaultdict(int)
    tag_songs = defaultdict(int)
    for a in albums:
        for g in a["genres"]:
            tag_albums[g["name"]] += 1
            tag_songs[g["name"]] += a["songCount"]
    for tag in tag_albums:
        to, stage = canon_of(tag)
        raw[tag] = {"to": [ckey(c) for c in to], "stage": stage, "conf": 0.9 if stage != "token" else 0.65, "albums": tag_albums[tag], "songs": tag_songs[tag]}
    # categories per album: own canonical genres; an album with none borrows its artist's
    own = {}
    by_artist = defaultdict(Counter)
    for a in albums:
        g = []
        for x in a["genres"]:
            for c in raw[x["name"]]["to"]:
                if c not in g:
                    g.append(c)
        own[a["id"]] = g
        for c in g:
            by_artist[a["artistId"]][c] += 1
    cats = {}
    for a in albums:
        g, borrowed = own[a["id"]][:3], 0
        if not g and by_artist[a["artistId"]]:
            g, borrowed = [c for c, _ in by_artist[a["artistId"]].most_common(2)], 1
        cats[a["id"]] = (g, borrowed)

    canon = {}
    def ensure(key):
        if key in canon:
            return
        p = PARENT.get(key)
        parents = [ckey(p)] if p else []
        canon[key] = {"label": label_of(key), "family": family_of(key), "parents": parents, "ancestors": [], "albums": 0, "songs": 0}
        for q in parents:
            ensure(q)
    for a in albums:
        g, _ = cats[a["id"]]
        for c in g:
            ensure(c)
            canon[c]["albums"] += 1
            canon[c]["songs"] += a["songCount"]
    for k, c in canon.items():
        anc, p = [], c["parents"][:1]
        while p and p[0] not in anc and len(anc) < 8:
            anc.append(p[0])
            p = canon[p[0]]["parents"][:1] if p[0] in canon else []
        c["ancestors"] = anc
    fams = defaultdict(lambda: {"albums": 0, "songs": 0})
    for c in canon.values():
        fams[c["family"]]["albums"] += c["albums"]
        fams[c["family"]]["songs"] += c["songs"]

    # graph over genres that have albums: parent/child 1.0, siblings 0.5, plus library co-occurrence
    members = defaultdict(set)
    for aid, (g, _) in cats.items():
        for c in g:
            members[c].add(aid)
    ids = sorted(k for k, c in canon.items() if c["albums"] > 0)
    edges = defaultdict(list)
    for i, a in enumerate(ids):
        for b in ids[i + 1:]:
            sa, sb = members[a], members[b]
            co = len(sa & sb) / ((len(sa) * len(sb)) ** 0.5) if sa and sb else 0.0
            pa, pb = canon[a]["parents"], canon[b]["parents"]
            tx = 1.0 if (b in pa or a in pb) else 0.5 if (pa and pb and pa[0] == pb[0]) else 0.0
            w = 0.4 * tx + 0.35 * co
            if w >= 0.1:
                edges[a].append((w, b, co, tx))
                edges[b].append((w, a, co, tx))
    keep = set()
    for a, lst in edges.items():
        for w, b, co, tx in sorted(lst, reverse=True)[:10]:
            keep.add((min(a, b), max(a, b), round(w, 3), round(co, 3), tx, 0.0))
    graph = {"nodes": [{"id": k, "family": canon[k]["family"], "albums": canon[k]["albums"]} for k in ids],
             "edges": sorted(keep), "fields": ["a", "b", "w", "co", "tx", "lb"], "weights": {"tx": 0.4, "co": 0.35, "lb": 0.25}}
    clean = {"raw": raw, "canonical": canon, "families": dict(fams),
             "stages": dict(Counter(r["stage"] for r in raw.values())), "note": "invented mock data"}
    return clean, cats, graph


_CACHE = {}


def respond(path, query, albums, clusters, tail, oneoffs, has_auth):
    """The JSON for GET /v1/genres/<kind>, or None for an unknown path."""
    kind = path.rsplit("/", 1)[-1]
    if kind not in ("clean", "albums", "graph", "status"):
        return None
    on = bool(os.environ.get("MOCK_GENRE_MAP")) and not os.environ.get("MOCK_GENRES_OFF")
    ready = on and has_auth
    ver = STATE["version"]
    if kind == "status":
        return {"state": "idle", "ready": ready, "dirty": False}
    if not ready:
        return {"ready": False, "status": {"state": "idle", "ready": False}} if kind != "graph" else {"ready": False, "nodes": [], "edges": []}
    if "data" not in _CACHE:
        _CACHE["data"] = build(albums, clusters, tail, oneoffs)
    clean, cats, graph = _CACHE["data"]
    if kind == "clean":
        return dict(clean, ready=True, version=ver)
    if kind == "graph":
        return dict(graph, ready=True, version=ver)
    since = float(query.get("since") or 0)
    limit = int(query.get("limit") or 0) or None
    offset = int(query.get("offset") or 0)
    fam = lambda g: list(dict.fromkeys(clean["canonical"][c]["family"] for c in g))  # noqa: E731
    rows = {}
    for aid in sorted(cats):
        g, b = cats[aid]
        ch = STATE["changed"].get(aid)
        if ch:
            g, b = ch[0], 0
        if since and not (ch and ch[1] > since):
            continue
        rows[aid] = {"g": g, "f": fam(g), "a": b}
    ids = list(rows)
    nxt = None
    if limit:
        if offset + limit < len(ids):
            nxt = offset + limit
        ids = ids[offset:offset + limit]
    out = {"ready": True, "version": ver, "full": not since, "albums": {i: rows[i] for i in ids}, "removed": []}
    if nxt is not None:
        out["next"] = nxt
    return out


def bump(first_album="al-3", to=("jazz",)):
    """A library change: the version goes up and one album is re-categorised."""
    STATE["version"] += 60.0
    STATE["changed"][first_album] = (list(to), STATE["version"])
    return STATE["version"]
