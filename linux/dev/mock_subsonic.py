#!/usr/bin/env python3
"""A tiny fake Subsonic/Navidrome server for headless UI work (screenshots, layout checks).

It speaks just enough of the API for the Linux app, serves generated cover art (some of it
deliberately NOT square, to prove the app squares it) and silent audio, and accepts any login.
No real library, no real credentials.

    python3 mock_subsonic.py [port]        # default 4599

Also emulates, in memory: savePlayQueue/getPlayQueue (GET or form POST; `changedBy` is the caller's `c`), and
stream's format/maxBitRate/timeOffset. A transcoded stream (format=opus, any maxBitRate) is served the way
Navidrome serves one: no Content-Length, Range ignored (so players see it as unseekable), starting at timeOffset
whole seconds. Every request is recorded; GET /rest/_requests returns the list as JSON (for tests).
Fake stereo-radio on the same port (Linux 0.14, run the app with STEREO_RADIO_URL=http://127.0.0.1:PORT): see radio().
ReplayGain (Linux 0.13): `replayGain` objects on the first two albums' songs, see replay_gain().
Lyrics (Linux 0.12): advertises the `songLyrics` extension (getOpenSubsonicExtensions) and answers getLyricsBySongId /
getLyrics for a few songs of the first album: so-1-2 synced, so-1-1 plain, so-1-3 only through the legacy getLyrics
(set MOCK_NO_SONGLYRICS=1 to drop the extension and getLyricsBySongId, so the app must use getLyrics). It also plays
LRCLIB under /lrclib/api/get and /lrclib/api/search (point the app at it with STEREO_LRCLIB_URL=http://127.0.0.1:PORT/lrclib):
so-1-4 has synced lyrics there, so-1-5 is instrumental, so-1-6 and every other song have none. GET
/rest/_requests also lists the LRCLIB calls (call "lrclib/get" or "lrclib/search").
    STEREO_SERVER=http://127.0.0.1:4599 STEREO_USER=demo STEREO_PASSWORD=demo ./stereo
"""
import io
import os
import json
import random
import struct
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, parse_qsl, urlparse

from PIL import Image, ImageDraw, ImageFilter

import mock_genres
import mock_stats

ALBUMS = [
    # sorts first (alphabeticalByName): long album title and long track titles for layout checks
    ("The Killers", "A Great and Very Long Album Title That Keeps Going (Deluxe Anniversary Edition, Remastered)", 2024, "Indie rock", ["An Extremely Long Track Title That Should Be Ellipsized Rather Than Collapse (feat. Somebody Else)", "Short", "Another Fairly Long Song Name With Parentheses (Acoustic Version)", "Mr. Brightside", "Smile Like You Mean It", "Somebody Told Me", "On Top", "Change Your Mind"]),
    ("The Killers", "Hot Fuss", 2004, "Indie rock", ["Jenny Was a Friend of Mine", "Mr. Brightside", "Smile Like You Mean It", "Somebody Told Me", "All These Things That I've Done", "Andy, You're a Star", "On Top", "Change Your Mind", "Believe Me Natalie", "Midnight Show", "Everything Will Be Alright"]),
    ("Switchfoot", "The Beautiful Letdown", 2003, "Rock", None),
    ("Phoebe Bridgers", "Punisher", 2020, "Indie folk", None),
    ("City and Colour", "Little Hell", 2011, "Folk", None),
    ("Free Throw", "Those Days Are Gone", 2014, "Emo", None),
    ("The Wonder Years", "The Greatest Generation", 2013, "Pop punk", None),
    ("Pink Floyd", "The Dark Side of the Moon", 1973, "Prog rock", None),
    ("Lucy Dacus", "Historian", 2018, "Indie rock", None),
    ("Mayday Parade", "A Lesson in Romantics", 2007, "Pop punk", None),
    ("The Killers", "Sam's Town", 2006, "Indie rock", None),
    ("Switchfoot", "Nothing Is Sound", 2005, "Rock", None),
    ("Phoebe Bridgers", "Stranger in the Alps", 2017, "Indie folk", None),
    ("Pink Floyd", "Wish You Were Here", 1975, "Prog rock", None),
    ("Lucy Dacus", "Home Video", 2021, "Indie rock", None),
    ("City and Colour", "Bring Me Your Love", 2008, "Folk", None),
    ("The Wonder Years", "Suburbia I've Given You All and Now I'm Nothing", 2011, "Pop punk", None),
    ("The Killers", "Day & Age", 2008, "Indie rock", None),
    ("The Killers", "Battle Born", 2012, "Indie rock", None),
    ("The Killers", "Wonderful Wonderful", 2017, "Indie rock", None),
    ("Mayday Parade", "Anywhere but Here", 2009, "Pop punk", None),
    ("Free Throw", "Bear Your Mind", 2015, "Emo", None),
    ("Switchfoot", "Hello Hurricane", 2009, "Rock", None),
    ("Pink Floyd", "Animals", 1977, "Prog rock", None),
    ("Lucy Dacus", "No Burden", 2016, "Indie rock", None),
]
HUES = [20, 215, 250, 160, 340, 25, 90, 210, 330, 40, 280, 120]

def replay_gain(ai, ti):
    """OpenSubsonic replayGain objects for some songs (Linux 0.13). First album: so-1-1 full tags, so-1-2 hot peak
    (needs clipping prevention), so-1-3 only a fallbackGain, so-1-4 and later none. Second album: trackGain/albumGain on all."""
    if ai == 0:
        return {
            0: {"trackGain": -6.5, "albumGain": -7.2, "trackPeak": 0.98, "albumPeak": 1.0, "baseGain": 0.0},
            1: {"trackGain": -0.5, "albumGain": -7.2, "trackPeak": 1.2, "albumPeak": 1.2},
            2: {"fallbackGain": -4.0},
        }.get(ti)
    if ai == 1:
        return {"trackGain": -5.0 + 0.5 * ti, "albumGain": -6.0, "trackPeak": 0.9, "albumPeak": 0.95}
    return None


artists = {}
albums = []
songs = {}
def add_album(ai, artist, name, year, genre, titles, genres=None):
    arid = artists.setdefault(artist, "ar-%d" % (len(artists) + 1))
    n = len(titles) if titles else random.Random(ai).randint(8, 12)
    titles = titles or ["%s %d" % (random.Random(ai * 31 + i).choice(["Night", "Echo", "Paper", "Glass", "Summer", "Static", "Harbor", "Ghost"]), i + 1) for i in range(n)]
    al = {"id": "al-%d" % (ai + 1), "name": name, "artist": artist, "artistId": arid, "year": year, "genre": genre, "genres": [{"name": g} for g in (genres or [genre])], "coverArt": "al-%d" % (ai + 1), "songCount": n, "song": []}
    total = 0
    for ti, t in enumerate(titles):
        dur = 150 + (ai * 17 + ti * 23) % 150
        total += dur
        s = {"id": "so-%d-%d" % (ai + 1, ti + 1), "title": t, "artist": artist, "artistId": arid, "album": name, "albumId": al["id"], "track": ti + 1, "duration": dur,
             "coverArt": al["id"], "suffix": "flac" if ai % 3 == 0 else "mp3", "bitRate": 1012 if ai % 3 == 0 else 320, "samplingRate": 44100 if ai % 3 == 0 else 48000, "playCount": (ai * 7 + ti * 13) % 90,
             "genre": genre, "year": year}
        if ai == 0 and ti in (1, 4):
            s["starred"] = "2026-01-01T00:00:00Z"
        # Per-user play history for the mixes: most songs of the first dozen albums were played, the oldest long ago;
        # later albums are mostly never played (so Deep cuts / New to you have something to show).
        if ai < 12 and (ai + ti) % 4 != 3:
            s["played"] = "%04d-%02d-%02dT10:00:00Z" % (2024 + (ai + ti) % 3, 1 + (ti * 5 + ai) % 12, 1 + (ti * 7) % 27)
        else:
            s["playCount"] = 0
        rg = replay_gain(ai, ti)
        if rg:
            s["replayGain"] = rg
        al["song"].append(s)
        songs[s["id"]] = s
    al["duration"] = total
    albums.append(al)


for _ai, (_artist, _name, _year, _genre, _titles) in enumerate(ALBUMS):
    add_album(_ai, _artist, _name, _year, _genre, _titles)

# MOCK_GENRE_MAP=1 (Linux 0.17 / Android 0.18 Genre map + bigger Library grids): made-up artists and albums tagged with
# genres from thirteen clusters of related genres, so the Library grids scroll and the map has communities. Shaped like
# a real, messy library (Genre map 2): ~190 raw tags, many of them spelling variants of one genre ("Hip-Hop" /
# "Hip hop" / "hip hop", "Alt rock" / "Alternative Rock", "Drum & Bass" / "Drum and Bass"), a long tail of rare genres
# that overlap the big ones only once or twice, a few stray cross-cluster tags, and a handful that share nothing at
# all. The albums above are untouched.
if os.environ.get("MOCK_GENRE_MAP"):
    CLUSTERS = [
        ["Rock", "Indie rock", "Garage rock", "Post-punk", "Shoegaze", "Dream pop", "Noise pop", "Alt rock", "Grunge", "Math rock", "Jangle pop", "Power pop", "Surf rock", "Lo-fi indie"],
        ["Pop punk", "Emo", "Post-hardcore", "Punk", "Hardcore", "Midwest emo", "Skate punk", "Screamo", "Ska punk", "Street punk", "Easycore", "Melodic hardcore"],
        ["Folk", "Indie folk", "Singer-songwriter", "Americana", "Country", "Bluegrass", "Alt country", "Freak folk", "Celtic", "Appalachian folk", "Folk rock", "Newgrass"],
        ["Electronic", "House", "Ambient", "Synthwave", "Drum & Bass", "IDM", "Downtempo", "Dub techno", "Vaporwave", "Chillwave"],
        ["Hip-Hop", "Trap", "Boom bap", "R&B", "Neo soul", "Funk", "Soul", "Lo-fi hip hop", "Conscious hip hop", "Gospel", "Disco", "Quiet storm"],
        ["Jazz", "Bebop", "Cool jazz", "Fusion", "Blues", "Swing", "Bossa nova", "Smooth jazz", "Hard bop", "Latin jazz", "Jazz funk", "Delta blues"],
        ["Metal", "Doom", "Prog metal", "Thrash", "Prog rock", "Post-rock", "Sludge", "Black metal", "Stoner rock", "Death metal", "Metalcore", "Post-metal"],
        ["Classical", "Baroque", "Piano", "Chamber music", "Neoclassical", "Opera", "Minimalism", "Film score", "Choral", "Orchestral"],
        ["Pop", "Synthpop", "Dance pop", "Electropop", "Art pop", "Bedroom pop", "K-pop", "Teen pop", "Indie pop", "Hyperpop"],
        ["Reggae", "Dub", "Ska", "Dancehall", "Rocksteady", "Afrobeat", "Highlife", "Calypso", "Soca"],
        ["Salsa", "Cumbia", "Reggaeton", "Bachata", "Tango", "Flamenco", "Bolero", "Mariachi"],
        ["Video game music", "Chiptune", "Anime", "Study beats", "Nature sounds", "Meditation"],
        ["Holiday", "Christmas", "Children's music", "Comedy", "Podcast", "Audiobook"],
    ]
    # tag spellings a messy library would carry for the same genre; each album picks one now and then
    VARIANTS = {
        "Hip-Hop": ["Hip hop", "hip hop", "Hip-hop"], "Alt rock": ["Alternative Rock", "Alternative rock", "alt-rock"],
        "Drum & Bass": ["Drum and Bass", "drum n bass", "DnB"], "R&B": ["R and B", "RnB", "R&b"],
        "Indie rock": ["Indie Rock", "indie-rock"], "Post-punk": ["Post punk", "Postpunk"], "Singer-songwriter": ["Singer/Songwriter", "singer songwriter"],
        "Electronic": ["electronic", "Electronica"], "Lo-fi hip hop": ["Lofi hip hop", "Lo-Fi Hip-Hop"], "Prog rock": ["Progressive Rock", "prog-rock"],
        "Synthpop": ["Synth-pop", "Synth pop"], "Soundtrack": ["soundtrack", "Soundtracks"], "Dream pop": ["Dreampop"], "Pop punk": ["Pop-Punk", "pop punk"],
    }
    # rare tags: one or two albums each, tied to a big genre only by that album (or only by its artist); a few more
    # share nothing with anything
    TAIL = ["Zydeco", "Skiffle", "Shanty", "Yodel", "Klezmer", "Gamelan", "Throat singing", "Rebetiko", "Fado", "Polka", "Bagpipe", "Chanson",
            "Barbershop", "Dixieland", "Ragtime", "Vaudeville", "Krautrock", "Math pop", "Glitch", "Witch house", "Drone", "Noise", "Field recordings",
            "Sea shanty", "Western swing", "Honky tonk", "Zouk", "Samba", "Space rock", "Library music", "Exotica", "Mashup", "Slowcore", "Phonk", "Grime", "UK garage", "Jungle", "Eurodance", "Big beat", "Industrial", "Psychobilly"]
    # Genre map 3: tags a real library carries on one or two albums whose artist has nothing else in the library, so album
    # and artist overlap cannot place them: sub-genres of a bigger one ("Chicago Blues"), loose family members, aliases
    # and translations, junk tags, and a few made-up words that nothing can place.
    ONEOFFS = ["Gothic Rock", "Techno", "Dubstep", "Electro", "Chicago Blues", "Alt. Rock", "Progressive Trance", "Breakbeat", "Lo-Fi", "Rock & Roll", "Oldies",
               "Film Scores", "Soundtrack", "Nashville Sound", "Progressive Country", "Hardcore Hip Hop", "Chicago Drill", "Footwork", "Breakbeat Hardcore",
               "Avant-Garde Pop", "Blue-Eyed Soul", "Latin", "Mod", "Ranchera", "Spoken Word", "Musical Theatre", "Nightcore", "P.Funk", "Trance", "Drill",
               "Psytrance", "Deep House", "Acid Jazz", "Texas Blues", "Outlaw Country", "Neo Psychedelia", "Cold Wave", "Neue Deutsche Welle", "Bubblegum Pop", "Surf Punk",
               "Alternatif et Indé", "Альтернативная музыка", "Электронная музыка", "Musique classique", "Rap français", "Bande originale de film", "Elektronisch",
               "Electronica", "Hip-Hop/Rap", "Alt Rock", "Rock and Roll", "Singer/Songwriter", "R&B/Soul", "Drum n Bass",
               "www.mp3-ogg.ru", "Other", "Unknown", "Genre", "Should Be Public Domain", "2012", "(none)", "mp3-download.com",
               "Qwixotic", "Blorptronic", "Zanthem", "Mulligrub", "Fnordwave"]
    ISLANDS = ["Nursery rhymes", "Bird song", "Rain on a roof", "Sermons", "Ring tones", "Test tones"]
    rnd = random.Random(7)
    A = ["Paper", "Glass", "Harbor", "Velvet", "Static", "Copper", "Lantern", "Hollow", "Midnight", "Cedar", "Quiet", "Neon", "Marble", "Salt", "Orchard", "Ember"]
    B = ["Foxes", "Rivers", "Parade", "Signals", "Choir", "Weather", "Engines", "Gardens", "Harbors", "Kites", "Mirrors", "Tides", "Orbit", "Hours", "Bells"]
    names = []
    while len(names) < 90:
        n = "%s %s" % (rnd.choice(A), rnd.choice(B))
        if n not in names:
            names.append(n)

    def spell(g):
        return rnd.choice(VARIANTS[g]) if g in VARIANTS and rnd.random() < 0.35 else g

    NA = 440
    for ai in range(NA):
        ci = min(int(rnd.random() ** 1.5 * len(CLUSTERS)), len(CLUSTERS) - 1)
        cl = CLUSTERS[ci]
        pool = cl[:4] if rnd.random() < 0.55 else cl
        gs = rnd.sample(pool, min(len(pool), rnd.choice([1, 2, 2, 3])))
        if rnd.random() < 0.22:
            gs.append(rnd.choice(rnd.choice(CLUSTERS)))
        gs = list(dict.fromkeys(spell(g) for g in gs))
        # artists mostly stay in their own corner of the library, a few roam
        artist = names[rnd.randrange(len(names))] if rnd.random() < 0.08 else names[(ci * 7 + rnd.randrange(7)) % len(names)]
        title = "%s %s" % (rnd.choice(A), rnd.choice(["Letters", "Summer", "Songs", "Rooms", "Days", "Maps", "Windows", "Stories"]))
        add_album(len(ALBUMS) + ai, artist, "%s %d" % (title, ai + 1), 1995 + rnd.randint(0, 29), gs[0], None, gs)
    k = len(ALBUMS) + NA
    for ti, t in enumerate(TAIL):
        # a rare genre rides on one album of a big genre; every third one only meets it through the artist
        host = rnd.choice(rnd.choice(CLUSTERS[:9]))
        if ti % 3 == 2:
            add_album(k, names[ti % len(names)], "%s Sessions" % t, 2000 + ti % 24, t, None, [t]); k += 1
            add_album(k, names[ti % len(names)], "%s Again" % host, 2001 + ti % 23, host, None, [host]); k += 1
        else:
            add_album(k, names[(ti * 5) % len(names)], "%s and %s" % (t, host), 2000 + ti % 24, t, None, [t, host]); k += 1
    for ti, t in enumerate(ONEOFFS):
        add_album(k, "One-off %d" % ti, "%s (single)" % t, 2005 + ti % 20, t, None, [t]); k += 1
    for ti, t in enumerate(ISLANDS):
        add_album(k, "Solo %d" % ti, "%s" % t, 2010 + ti, t, None, [t]); k += 1

PLAYLISTS = [("pl-1", "Road trip", 48), ("pl-2", "Pop-punk Sunday", 112), ("pl-3", "Coffee shop", 64), ("pl-4", "Gym", 37), ("pl-5", "Dad rock", 91), ("pl-6", "Late night drive", 55)]


def cover_png(cid, size):
    """A soft two-tone gradient with a glow; every third cover is landscape, to test squaring."""
    key = int(cid.split("-")[1]) if "-" in cid else 0
    if cid.startswith("pl-"):
        key += 3
    if cid.startswith("so-"):
        key = int(cid.split("-")[1])
    hue = HUES[key % len(HUES)]
    w, h = (size, size) if key % 3 else (size, int(size * 0.66))
    if key % 5 == 4:
        w, h = int(size * 0.7), size
    img = Image.new("RGB", (w, h))
    px = img.load()
    import colorsys
    for y in range(h):
        for x in range(w):
            t = y / max(1, h - 1)
            r, g, b = colorsys.hsv_to_rgb(((hue + 20 * t) % 360) / 360, 0.55, 0.62 - 0.38 * t)
            px[x, y] = (int(r * 255), int(g * 255), int(b * 255))
    glow = Image.new("RGB", (w, h), (0, 0, 0))
    d = ImageDraw.Draw(glow)
    d.ellipse([w * 0.1, h * 0.05, w * 0.7, h * 0.6], fill=(120, 90, 60))
    glow = glow.filter(ImageFilter.GaussianBlur(max(2, w // 6)))
    img = Image.blend(img, Image.composite(glow, img, glow.convert("L")), 0.35)
    buf = io.BytesIO()
    img.save(buf, "PNG")
    return buf.getvalue()


def wav(seconds):
    rate = 8000
    data = b"\x00\x00" * (rate * seconds)
    hdr = b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 2, 2, 16) + b"data" + struct.pack("<I", len(data))
    return hdr + data


def ok(**kw):
    return {"subsonic-response": dict({"status": "ok", "version": "1.16.1", "type": "navidrome", "openSubsonic": True}, **kw)}


def album_brief(a):
    return {k: v for k, v in a.items() if k != "song"}


def _synced(lines, step=6, first=4):
    return [{"start": (first + i * step) * 1000, "value": t} for i, t in enumerate(lines)]


LYRICS_TEXT = [
    "The streetlights hum a quiet tune", "and every window's turning blue", "I walk the long way home tonight", "with nothing left to prove",
    "", "Hold the line, hold the line", "we were never meant to run", "Hold the line, hold the line", "till the morning finds the sun",
    "", "A paper boat on a glass sea", "carries all the things we said", "if you ever think of me", "remember how the evening bled",
    "", "Hold the line, hold the line", "we were never meant to run", "Hold the line, hold the line", "till the morning finds the sun",
    "And when the last light fades away", "we'll still be here, we'll still be here",
]
# song id -> structuredLyrics list (getLyricsBySongId)
SERVER_LYRICS = {
    "so-1-2": [
        {"displayArtist": "The Killers", "displayTitle": "Short", "lang": "eng", "synced": False, "line": [{"value": t} for t in LYRICS_TEXT]},
        {"displayArtist": "The Killers", "displayTitle": "Short", "lang": "eng", "synced": True, "offset": 0, "line": _synced(LYRICS_TEXT)},
    ],
    "so-1-1": [{"displayArtist": "The Killers", "displayTitle": "An Extremely Long Track Title", "lang": "eng", "synced": False, "line": [{"value": t} for t in LYRICS_TEXT[:14]]}],
}
LEGACY_BY_TITLE = {"Another Fairly Long Song Name With Parentheses (Acoustic Version)": "Only the old endpoint has this one\nline two of the legacy lyrics\n\nand a second verse"}
LRCLIB_SYNCED = "[ti:Mr. Brightside]\n[length:2:50]\n" + "\n".join("[%02d:%05.2f]%s" % ((4 + i * 6) // 60, (4 + i * 6) % 60, t) for i, t in enumerate(LYRICS_TEXT) if t)
LRCLIB = {
    "Mr. Brightside": {"id": 1, "trackName": "Mr. Brightside", "artistName": "The Killers", "albumName": "A Great and Very Long Album Title", "duration": 219.0,
                       "instrumental": False, "plainLyrics": "\n".join(LYRICS_TEXT), "syncedLyrics": LRCLIB_SYNCED},
    "Smile Like You Mean It": {"id": 2, "trackName": "Smile Like You Mean It", "artistName": "The Killers", "albumName": "x", "duration": 150.0,
                               "instrumental": True, "plainLyrics": None, "syncedLyrics": None},
}


PLAY_QUEUE = {"ids": [], "current": None, "position": 0, "changed": None, "changedBy": None}
REQUESTS = []
RADIO = {}
RADIO_POS = {}
LAST_DRAFT = {}   # GET /dev/last_draft_request: the last draft request, key shown only as presence
DISCOVER = {"can_request": True, "requested": set(), "calls": [], "hidden": [], "rolls": 0}  # fake Discover (docs/design.md, "Discover")
SAVED_PLAYLISTS = {}  # id -> song ids created through createPlaylist
mock_stats.LIB.update(artists=artists, albums=albums)


def wav_from(seconds, offset):
    """A WAV of `seconds`, starting `offset` s in, with an unknown (streamed) length."""
    rate = 8000
    n = max(0, seconds - offset)
    hdr = b"RIFF" + struct.pack("<I", 0xFFFFFFFF) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 2, 2, 16) + b"data" + struct.pack("<I", 0xFFFFFFFF)
    return hdr + b"\x00\x00" * (rate * n)


class Quiet(ThreadingHTTPServer):
    def handle_error(self, request, client_address):
        pass  # clients cancel cover/stream requests all the time


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def send(self, body, ctype="application/json", code=200):
        if not isinstance(body, bytes):
            body = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Accept-Ranges", "bytes")
        self.end_headers()
        self.wfile.write(body)

    def stats(self, body=b""):
        u = urlparse(self.path)
        code, data, headers = mock_stats.handle(u.path, parse_qs(u.query), self.command, body, mock_stats.LIB)
        raw = json.dumps(data).encode() if data is not None else b""
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        for k, v in headers.items():
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(raw)

    def draft(self, body):
        """Fake POST /v1/playlists/draft (AI playlists, docs/design.md). ~1.5 s delay. A prompt containing "fail" gets 502,
        one containing "fallback" gets source "fallback" with a warning. Length {songs}|{minutes}, exclude_ids are
        skipped, seed.song_id leads the list. The request is recorded for GET /dev/last_draft_request, with the llm
        key shown only as a boolean."""
        import time
        llm = body.get("llm")
        LAST_DRAFT.clear()
        LAST_DRAFT.update({
            "prompt": body.get("prompt"), "length": body.get("length"), "seed": body.get("seed"),
            "exclude_ids": body.get("exclude_ids") or [], "has_subsonic": bool(body.get("subsonic")),
            "has_llm": llm is not None,
            "llm": None if llm is None else {"base_url": llm.get("base_url"), "model": llm.get("model"), "has_api_key": bool(llm.get("api_key"))},
        })
        time.sleep(1.5)
        prompt = (body.get("prompt") or "").lower()
        if "fail" in prompt:
            return self.send({"detail": "could not build a playlist"}, code=502)
        length = body.get("length") or {}
        want = int(length["songs"]) if length.get("songs") else max(1, int(length.get("minutes", 50)) * 60 // 200)
        want = min(want, 12 if not length.get("songs") or want > 12 else want, len(songs))
        skip = set(body.get("exclude_ids") or [])
        pool = [s for s in songs.values() if s["id"] not in skip]
        random.Random(len(skip) + len(prompt)).shuffle(pool)
        seed = (body.get("seed") or {}).get("song_id")
        if seed in songs:
            pool = [songs[seed]] + [s for s in pool if s["id"] != seed]
        pool = pool[: min(want, 12)]
        reasons = ["bright guitars, steady tempo", "same scene as the opener", "a sing-along chorus", "slower, for the middle stretch", "builds energy", "fits the year you asked for"]
        out = [{"id": s["id"], "title": s["title"], "artist": s["artist"], "album": s["album"], "coverArt": s["coverArt"],
                "durationSec": s["duration"], "reason": reasons[i % len(reasons)]} for i, s in enumerate(pool)]
        fb = "fallback" in prompt
        return self.send({"title": "Road Trip Mix" if not fb else "Mix from your taste", "source": "fallback" if fb else "llm",
                          "warning": "The model gave no usable answer, so this draft comes from similarity and your taste." if fb else None,
                          "totalSec": sum(o["durationSec"] or 0 for o in out), "songs": out})

    def discover(self, body, base):
        """Fake GET /v1/discover and POST /v1/discover/request (made-up names only). Shelves: two "Because you play",
        "More from artists you have", "New releases", "Wishlist". The page takes ~1 s. Requests take 1 s, record in
        GET /dev/last_discover_request, and mark the item requested; an mbid starting "ffffffff" fails with 502 and one
        starting "eeeeeeee" with 503. GET /dev/discover?can_request=0|1 toggles `canRequest`; ?reset=1 clears requests.
        Covers are served from /dev/cover/N.png (real URLs would be coverartarchive.org)."""
        import time
        parts = urlparse(self.path).path.strip("/").split("/")
        if parts == ["v1", "discover", "request"] and self.command == "POST":
            DISCOVER["calls"].append({"kind": body.get("kind"), "mbid": body.get("mbid"), "name": body.get("name")})
            time.sleep(1.0)
            mbid = str(body.get("mbid") or "")
            if mbid.startswith("ffffffff"):
                return self.send({"detail": "Lidarr could not take that request"}, code=502)
            if mbid.startswith("eeeeeeee") or not DISCOVER["can_request"]:
                return self.send({"detail": "Lidarr not configured"}, code=503)
            DISCOVER["requested"].add((body.get("kind"), mbid))
            return self.send({"status": "requested", "lidarr": "added"})
        q = dict(parse_qsl(urlparse(self.path).query))
        if parts == ["v1", "discover", "hide"] and self.command == "POST":
            DISCOVER["hidden"] = [h for h in DISCOVER["hidden"] if (h["kind"], h["name"]) != (body.get("kind"), body.get("name"))]
            DISCOVER["hidden"].insert(0, {"kind": body.get("kind"), "name": body.get("name"), "artist": body.get("artist"), "mbid": body.get("mbid"), "hiddenAt": 1})
            return self.send({"hidden": True, "hiddenCount": len(DISCOVER["hidden"])})
        if parts == ["v1", "discover", "unhide"] and self.command == "POST":
            n = len(DISCOVER["hidden"])
            DISCOVER["hidden"] = [h for h in DISCOVER["hidden"] if (h["kind"], h["name"]) != (body.get("kind"), body.get("name"))]
            return self.send({"removed": n - len(DISCOVER["hidden"]), "hiddenCount": len(DISCOVER["hidden"])})
        if parts == ["v1", "discover", "hidden"]:
            return self.send({"items": DISCOVER["hidden"]})
        if q.get("refresh") == "true":
            DISCOVER["rolls"] += 1  # a re-roll: a different draw (the mock rotates the artists)
        time.sleep(1.0)

        def mb(n):
            return "%08x-0000-4000-8000-%012x" % (n, n)

        def art(n, name, seed, photo=None):
            return {"kind": "artist", "name": name, "artist": name, "mbid": mb(n), "year": None, "coverUrl": None,
                    "imageUrl": "%s/dev/cover/%d.png" % (base, photo) if photo is not None else None,
                    "reason": "Because you like %s" % seed, "listenUrl": "https://listenbrainz.org/artist/%s/" % mb(n)}

        def alb(n, name, artist, year, reason):
            return {"kind": "album", "name": name, "artist": artist, "mbid": mb(n), "year": year, "reason": reason,
                    "coverUrl": "%s/dev/cover/%d.png" % (base, n % 9), "listenUrl": "https://musicbrainz.org/release-group/" + mb(n)}

        seeds = ["Velvet Lanterns", "Quiet Engines", "Harbor Choir", "Midnight Cartographers", "Slow Orchard"]
        pool = ["Copper Tide and the Lantern Keepers", "Low Meridian", "The Paper Orchard Collective", "Ninth Harbor Radio Club",
                "Saltwater Choir of Eastgate", "Marigold Parade", "Static Orchard", "The Long Way Round Band", "Fennel and Frost",
                "Tin Roof Sparrows", "Hollow Static Ensemble", "Marigold Sun", "Glass Cartographers of the North", "Paper Kites at Noon",
                "Winter Radio Club", "Lowland Brass", "Ember Street Quartet", "Cold Harbor Hymn", "Night Ferry", "Silver Moth Society",
                "Amber Static", "Northern Lamp", "Kettle Drum Parade", "The Quiet Lanterns", "Orchard Row", "Pale Signal", "Granite Sparrow",
                "Velvet Tide", "Stone Meridian", "Honey Cartographers"]
        rot = (DISCOVER["rolls"] * 7) % len(pool)
        order = pool[rot:] + pool[:rot]
        hid = {h["name"] for h in DISCOVER["hidden"]}
        arts = []
        for i, nm in enumerate(order):
            if nm in hid:
                continue
            arts.append(art(10 + (pool.index(nm)), nm, seeds[(i + DISCOVER["rolls"]) % len(seeds)], photo=(pool.index(nm) % 9) if pool.index(nm) % 3 != 2 else None))
        shelves = [
            {"id": "artists", "title": "Artists you might like", "kind": "artist", "items": arts[:24]},
            {"id": "missing", "title": "More from artists you have", "kind": "album",
             "items": [alb(30, "Lanterns at Noon: The Complete Sessions", "Velvet Lanterns", 2016, "Not in your library yet, by Velvet Lanterns"),
                       alb(31, "Spare Parts for Broken Machines", "Quiet Engines", 2019, "Not in your library yet, by Quiet Engines"),
                       alb(32, "Winter Radio Transmissions", "Velvet Lanterns", 2013, "Not in your library yet, by Velvet Lanterns"),
                       alb(0xffffffff, "Broken Request Demo", "Quiet Engines", 2011, "Request fails with a 502")]},
            {"id": "new", "title": "New releases", "kind": "album",
             "items": [alb(40, "Second Daylight", "Velvet Lanterns", 2026, "New from Velvet Lanterns"),
                       alb(41, "Rust and Honey", "Quiet Engines", 2026, "New from Quiet Engines"),
                       alb(42, "A Very Long Album Title That Keeps Going", "The Extraordinarily Named Quartet", 2025, "New from The Extraordinarily Named Quartet"),
                       alb(43, "Small Hours", "Velvet Lanterns", 2025, "New from Velvet Lanterns"),
                       alb(44, "Paper Moons", "Quiet Engines", 2024, "New from Quiet Engines"),
                       alb(45, "Harbor Lights", "Velvet Lanterns", 2024, "New from Velvet Lanterns"),
                       alb(46, "Third Daylight", "Velvet Lanterns", 2026, "New from Velvet Lanterns")]},
            {"id": "wishlist", "title": "Wishlist", "kind": "song",
             "items": [{"kind": "song", "name": "Borrowed Time", "artist": "Nobody Known", "mbid": "", "year": None, "coverUrl": None,
                        "reason": "7 plays on Spotify, not in your library", "listenUrl": "https://open.spotify.com/track/example"}]},
        ]
        for sh in shelves:
            sh["items"] = [it for it in sh["items"] if not (it["kind"] == "album" and it["name"] in hid)]
            for it in sh["items"]:
                it["requested"] = (it["kind"], it["mbid"]) in DISCOVER["requested"]
        return self.send({"canRequest": DISCOVER["can_request"], "shelves": shelves, "hiddenCount": len(DISCOVER["hidden"])})

    def radio(self, raw):
        """Fake stereo-radio (Linux 0.14): POST /v1/stations with `seed` {type, id} (ar-N, al-N, pl-N; an id ending
        in -none is an empty source, 404), POST /v1/stations/{id}/next, GET /v1/stations/{id}, POST .../feedback.
        Calls are listed in /rest/_requests as call "radio/<verb>" with the seed in params."""
        path = urlparse(self.path).path
        body = json.loads(raw.decode() or "{}") if self.command == "POST" else {}
        parts = path.strip("/").split("/")
        if parts[:2] == ["v1", "genres"] and self.command == "GET":
            q = dict(parse_qsl(urlparse(self.path).query))
            auth = all(q.get(k) for k in ("u", "t", "s"))
            REQUESTS.append({"method": "GET", "call": "radio/genres/" + parts[-1], "params": {"auth": auth, "since": q.get("since"), "offset": q.get("offset")}})
            g = globals()
            res = mock_genres.respond(path, q, albums, g.get("CLUSTERS", []), g.get("TAIL", []), g.get("ONEOFFS", []), auth)
            if res is not None:
                return self.send(res)
        if parts == ["v1", "playlists", "draft"] and self.command == "POST":
            return self.draft(body)
        if parts[:2] == ["v1", "discover"]:
            return self.discover(body, "http://" + (self.headers.get("Host") or "127.0.0.1:4599"))
        if parts == ["v1", "stations"] and self.command == "POST":
            seed = body.get("seed")
            REQUESTS.append({"method": "POST", "call": "radio/create", "params": {"seed": seed}})
            if not seed:
                st = {"station_id": "st-free", "vibe": body.get("vibe"), "title": None, "source": None}
                RADIO[st["station_id"]] = []
                return self.send(st)
            kind, sid = seed.get("type"), str(seed.get("id"))
            if kind not in ("artist", "album", "playlist"):
                return self.send({"detail": "bad seed type"}, code=422)
            if sid.endswith("-none"):
                return self.send({"detail": "no songs"}, code=404)
            if kind == "artist":
                name = next((n for n, i in artists.items() if i == sid), None)
                pool = [s for s in songs.values() if s["artistId"] == sid]
            elif kind == "album":
                al = next((a for a in albums if a["id"] == sid), None)
                name, pool = (al["name"], al["song"]) if al else (None, [])
            else:
                pl = next((p for p in PLAYLISTS if p[0] == sid), None)
                name, pool = (pl[1], random.Random(1).sample(list(songs.values()), 14)) if pl else (None, [])
            if not name or not pool:
                return self.send({"detail": "not found"}, code=404)
            stid = "st-%s-%s" % (kind, sid)
            RADIO[stid] = pool
            return self.send({"station_id": stid, "vibe": None, "title": name + " Radio",
                              "source": {"type": kind, "id": sid, "name": name, "home_artists": [], "song_count": len(pool)}})
        if len(parts) >= 3 and parts[:2] == ["v1", "stations"]:
            stid = parts[2]
            if stid not in RADIO:
                return self.send({"detail": "unknown station"}, code=404)
            if len(parts) == 3:
                return self.send({"station_id": stid, "vibe": None, "rules": None})
            if parts[3] == "next":
                REQUESTS.append({"method": "POST", "call": "radio/next", "params": {"station": stid, "count": body.get("count")}})
                pool = RADIO[stid] or list(songs.values())
                n = RADIO_POS.get(stid, 0)
                RADIO_POS[stid] = n + body.get("count", 5)
                items = []
                for i in range(body.get("count", 5)):
                    s = pool[(n + i) % len(pool)]
                    items.append({"type": "song", "id": s["id"], "title": s["title"], "artist": s["artist"], "album": s["album"], "coverArt": s["coverArt"],
                                  "durationSec": s["duration"], "reason": "by " + s["artist"] if i % 2 == 0 else "sounds like " + s["artist"]})
                return self.send({"items": items})
            if parts[3] == "feedback":
                REQUESTS.append({"method": "POST", "call": "radio/feedback", "params": {"song": body.get("song_id"), "action": body.get("action")}})
                self.send_response(204)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
        return self.send({"detail": "not found"}, code=404)

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n)
        if self.path.startswith("/v1/"):
            return self.radio(raw)
        if self.path.startswith("/stereo-stats/"):
            return self.stats(raw)
        form = parse_qs(raw.decode())
        self.handle_api(form)

    def lrclib(self, path, q):
        REQUESTS.append({"method": "GET", "call": "lrclib/" + path.rsplit("/", 1)[-1], "params": {k: [v] for k, v in q.items()}, "ua": self.headers.get("User-Agent")})
        hit = LRCLIB.get(q.get("track_name", ""))
        if path.endswith("/get"):
            if not hit:
                return self.send({"code": 404, "name": "TrackNotFound", "message": "Failed to find specified track"}, code=404)
            return self.send(hit)
        return self.send([hit] if hit else [])

    def do_GET(self):
        if self.path.startswith("/dev/last_draft_request"):
            return self.send(LAST_DRAFT)
        if self.path.startswith("/dev/last_discover_request"):
            return self.send(DISCOVER["calls"])
        if self.path.startswith("/dev/discover"):
            q = dict(parse_qsl(urlparse(self.path).query))
            if "can_request" in q:
                DISCOVER["can_request"] = q["can_request"] != "0"
            if q.get("reset"):
                DISCOVER["requested"].clear()
                DISCOVER["calls"].clear()
                DISCOVER["hidden"].clear()
                DISCOVER["rolls"] = 0
            return self.send({"can_request": DISCOVER["can_request"]})
        if self.path.startswith("/dev/genres"):
            q = dict(parse_qsl(urlparse(self.path).query))
            if q.get("bump"):
                mock_genres.bump()
            return self.send({"version": mock_genres.STATE["version"]})
        if self.path.startswith("/dev/cover/"):
            return self.send(cover_png("al-%s" % (urlparse(self.path).path.rsplit("/", 1)[-1].split(".")[0]), 300), "image/png")
        if self.path.startswith("/v1/"):
            return self.radio(b"")
        if self.path.startswith("/stereo-stats/"):
            return self.stats()
        self.handle_api({})

    def handle_api(self, form):
        u = urlparse(self.path)
        multi = {k: list(v) for k, v in parse_qs(u.query).items()}
        for k, v in form.items():
            multi.setdefault(k, []).extend(v)
        q = {k: v[0] for k, v in multi.items()}
        m = u.path.rsplit("/", 1)[-1].replace(".view", "")
        if m != "_requests" and m not in ("getCoverArt",):
            REQUESTS.append({"method": self.command, "call": m, "params": {k: v for k, v in multi.items() if k not in ("u", "t", "s", "p")}})
        if m == "_requests":
            return self.send(REQUESTS)
        if m == "savePlayQueue":
            PLAY_QUEUE.update(
                ids=multi.get("id", []),
                current=q.get("current"),
                position=int(q.get("position", 0)),
                changed=time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime()),
                changedBy=q.get("c"),
            )
            return self.send(ok())
        if m == "getPlayQueue":
            if not PLAY_QUEUE["ids"]:
                return self.send(ok())
            entries = [songs[i] for i in PLAY_QUEUE["ids"] if i in songs]
            pq = {"entry": entries, "position": PLAY_QUEUE["position"], "username": q.get("u", "demo"), "changed": PLAY_QUEUE["changed"], "changedBy": PLAY_QUEUE["changedBy"]}
            if PLAY_QUEUE["current"]:
                pq["current"] = PLAY_QUEUE["current"]
            return self.send(ok(playQueue=pq))
        if u.path.startswith("/lrclib/"):
            return self.lrclib(u.path, q)
        if m == "getOpenSubsonicExtensions":
            exts = [{"name": "transcodeOffset", "versions": [1]}, {"name": "formPost", "versions": [1]}]
            if not os.environ.get("MOCK_NO_SONGLYRICS"):
                exts.append({"name": "songLyrics", "versions": [1]})
            return self.send(ok(openSubsonicExtensions=exts))
        if m == "getLyricsBySongId":
            if os.environ.get("MOCK_NO_SONGLYRICS"):
                return self.send({"subsonic-response": {"status": "failed", "version": "1.16.1", "error": {"code": 0, "message": "not implemented"}}})
            lst = SERVER_LYRICS.get(q.get("id"), [])
            return self.send(ok(lyricsList={"structuredLyrics": lst} if lst else {}))
        if m == "getLyrics":
            title = q.get("title", "")
            text = LEGACY_BY_TITLE.get(title)
            if not text and q.get("title") == "Short":
                text = "\n".join(LYRICS_TEXT)
            return self.send(ok(lyrics={"artist": q.get("artist", ""), "title": title, "value": text} if text else {"artist": q.get("artist", ""), "title": title}))
        if m == "ping":
            return self.send(ok())
        if m == "getArtists":
            idx = {}
            for name, aid in sorted(artists.items()):
                n = sum(1 for a in albums if a["artistId"] == aid)
                idx.setdefault(name[0].upper(), []).append({"id": aid, "name": name, "albumCount": n, "coverArt": aid})
            return self.send(ok(artists={"index": [{"name": k, "artist": v} for k, v in sorted(idx.items())]}))
        if m == "getArtist":
            name = next(n for n, i in artists.items() if i == q["id"])
            return self.send(ok(artist={"id": q["id"], "name": name, "coverArt": q["id"], "album": [album_brief(a) for a in albums if a["artistId"] == q["id"]]}))
        if m == "getAlbum":
            a = next(a for a in albums if a["id"] == q["id"])
            return self.send(ok(album=a))
        if m == "getAlbumList2":
            kind, size, off = q.get("type", "newest"), int(q.get("size", 20)), int(q.get("offset", 0))
            lst = list(albums)
            if kind == "newest":
                lst.sort(key=lambda a: -a["year"])
            elif kind == "alphabeticalByName":
                lst.sort(key=lambda a: a["name"].lower())
            elif kind == "alphabeticalByArtist":
                lst.sort(key=lambda a: a["artist"].lower())
            elif kind == "frequent":
                lst.sort(key=lambda a: -sum(s["playCount"] for s in a["song"]))
            elif kind == "recent":
                lst = [a for a in lst if a["song"] and "played" in a["song"][0]][::-1]
            elif kind == "byYear":
                lst = [a for a in lst if int(q.get("fromYear", 0)) <= a["year"] <= int(q.get("toYear", 9999))]
            elif kind == "starred":
                lst = lst[:2]
            elif kind == "byGenre":
                lst = [a for a in lst if q.get("genre") in [x["name"] for x in a["genres"]]]
            elif kind == "random":
                random.shuffle(lst)
            return self.send(ok(albumList2={"album": [album_brief(a) for a in lst[off:off + size]]}))
        if m == "getGenres":
            g = {}
            for a in albums:
                for gn in [x["name"] for x in a["genres"]]:
                    e = g.setdefault(gn, {"value": gn, "albumCount": 0, "songCount": 0})
                    e["albumCount"] += 1
                    e["songCount"] += a["songCount"]
            return self.send(ok(genres={"genre": list(g.values())}))
        if m == "getRandomSongs":
            pool = [s for s in songs.values() if not q.get("genre") or s["genre"] == q["genre"]] or list(songs.values())
            return self.send(ok(randomSongs={"song": random.sample(pool, min(len(pool), int(q.get("size", 20))))}))
        if m == "getStarred2":
            return self.send(ok(starred2={"song": [s for s in songs.values() if s.get("starred")]}))
        if m == "search3":
            query, off, n = q.get("query", "").lower(), int(q.get("songOffset", 0)), int(q.get("songCount", 20))
            every = sorted(songs.values(), key=lambda s: s["title"].lower())
            hit = [s for s in every if query in s["title"].lower() or query in s["artist"].lower() or query in s["album"].lower()]
            res = {"song": hit[off:off + n]}
            if int(q.get("albumCount", 0)):
                res["album"] = [album_brief(a) for a in albums if query and (query in a["name"].lower() or query in a["artist"].lower())][: int(q["albumCount"])]
            if int(q.get("artistCount", 0)):
                res["artist"] = [{"id": i, "name": nm, "albumCount": 2, "coverArt": i} for nm, i in artists.items() if query and query in nm.lower()][: int(q["artistCount"])]
            return self.send(ok(searchResult3=res))
        if m == "createPlaylist":
            ids = multi.get("songId", [])
            pid = "pl-new-%d" % (len(SAVED_PLAYLISTS) + 1)
            PLAYLISTS.append((pid, q.get("name", "New"), len(ids)))
            SAVED_PLAYLISTS[pid] = ids
            return self.send(ok(playlist={"id": pid, "name": q.get("name", "New"), "songCount": len(ids), "duration": len(ids) * 200, "coverArt": "al-1"}))
        if m == "deletePlaylist":
            pid = q.get("id")
            k = next((k for k, p in enumerate(PLAYLISTS) if p[0] == pid), None)
            if k is None or pid == "pl-4":  # pl-4 stands for a playlist the server refuses to delete (rollback shots)
                msg = "Playlist not found" if k is None else "Not allowed"
                return self.send({"subsonic-response": {"status": "failed", "version": "1.16.1", "error": {"code": 70 if k is None else 50, "message": msg}}})
            del PLAYLISTS[k]
            SAVED_PLAYLISTS.pop(pid, None)
            return self.send(ok())
        if m == "getPlaylists":
            return self.send(ok(playlists={"playlist": [{"id": i, "name": n, "songCount": c, "duration": c * 200, "coverArt": "al-%d" % (k + 1)} for k, (i, n, c) in enumerate(PLAYLISTS)]}))
        if m == "getPlaylist" and q.get("id") in SAVED_PLAYLISTS:
            k = next(k for k, p in enumerate(PLAYLISTS) if p[0] == q["id"])
            ents = [songs[i] for i in SAVED_PLAYLISTS[q["id"]] if i in songs]
            return self.send(ok(playlist={"id": q["id"], "name": PLAYLISTS[k][1], "songCount": len(ents), "duration": len(ents) * 200, "coverArt": "al-1", "entry": ents}))
        if m == "getPlaylist":
            k = next(k for k, p in enumerate(PLAYLISTS) if p[0] == q["id"])
            entries = random.Random(k).sample(list(songs.values()), 14)
            return self.send(ok(playlist={"id": PLAYLISTS[k][0], "name": PLAYLISTS[k][1], "songCount": 14, "duration": 14 * 200, "coverArt": "al-%d" % (k + 1), "entry": entries}))
        if m == "getCoverArt" and q.get("id", "").startswith("ar-") and int(q["id"].split("-")[1]) % 2 == 0:
            # Every second artist has no image on the server (Navidrome would send its placeholder; 404 here), so
            # screenshots show both the photo and the initials fallback.
            self.send_response(404)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if m == "getCoverArt":
            return self.send(cover_png(q.get("id", "al-1"), int(q.get("size", 300))), "image/png")
        if m == "stream":
            s = songs.get(q.get("id"))
            dur = s["duration"] if s else 30
            if q.get("format") == "opus" or (q.get("format") not in (None, "raw") and q.get("maxBitRate")):
                # Transcoded: chunked-style (no length), no ranges, begins at timeOffset.
                body = wav_from(dur, int(q.get("timeOffset", 0)))
                self.send_response(200)
                self.send_header("Content-Type", "audio/x-wav")
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(body)
                self.close_connection = True
                return
            body = wav(dur)
            rng = self.headers.get("Range")
            if rng and rng.startswith("bytes="):  # souphttpsrc seeks with Range requests
                a, _, b = rng[6:].partition("-")
                a = int(a or 0)
                b = int(b) if b else len(body) - 1
                part = body[a:b + 1]
                self.send_response(206)
                self.send_header("Content-Type", "audio/wav")
                self.send_header("Content-Range", "bytes %d-%d/%d" % (a, a + len(part) - 1, len(body)))
                self.send_header("Content-Length", str(len(part)))
                self.end_headers()
                self.wfile.write(part)
                return
            return self.send(body, "audio/wav")
        return self.send(ok())  # star, unstar, scrobble, playlist edits …


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 4599
    Quiet(("127.0.0.1", port), H).serve_forever()
