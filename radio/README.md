# stereo-radio

The brain of an AI radio station for a self-hosted music app. A station keeps
choosing songs from the user's library (Navidrome), leans on AudioMuse-AI for
similarity and text-to-music (CLAP) search, drops in a short spoken DJ segment
every few songs (LLM-written, Kokoro TTS), and reacts to listener "call-ins"
like *"more like Pinegrove, no hip hop tonight"* or *"pick it up"*.

## Stack

Python 3.12, FastAPI, httpx (async), pydantic v2, SQLite (stdlib `sqlite3`),
pytest + respx for tests.

## Configuration (env vars only)

| Variable | Default | Notes |
| --- | --- | --- |
| `STATION_TOKEN` | *(required)* | Clients send `Authorization: Bearer <token>` on every endpoint except `/healthz` |
| `AUDIOMUSE_URL` | `http://audiomuse-flask:8000` | AudioMuse-AI similarity engine |
| `AUDIOMUSE_TOKEN` | *(none)* | Optional bearer token for AudioMuse |
| `LISTENBRAINZ_TOKEN` | *(none)* | ListenBrainz user token; enables `/v1/popularity` (free account, Settings page) |
| `NAVIDROME_URL` | `http://navidrome:4533` | OpenSubsonic server. **No credentials are stored**; the app sends its own Subsonic auth params (`u`, `t`, `s`) on every request and they are forwarded as query params with `v=1.16.1`, `c=stereo-radio`, `f=json` |
| `LLM_URL` | `http://host.docker.internal:8080/v1` | OpenAI-compatible chat endpoint |
| `LLM_MODEL` | `Qwen4-35B-A3B` | |
| `TTS_URL` | `http://kokoro:8880/v1` | OpenAI-compatible speech endpoint |
| `TTS_VOICE` | `am_michael` | |
| `TTS_FORMAT` | `mp3` | |
| `STATS_URL` | *(none)* | Optional. stereo-stats base URL (e.g. `https://music.example.com/stereo-stats`). The radio asks it for the caller's play counts with the same Subsonic auth the app sends, as a taste prior for free-form stations. Without it the radio still learns from its own skips and likes |
| `STATS_TOKEN`, `STATS_USER` | *(none)* | Optional fallback: an admin Bearer token and the user to read, used only when a request carries no Subsonic auth. Keep the token in `.env`, never in git |
| `LIDARR_URL`, `LIDARR_API_KEY` | *(none)* | Optional. Lidarr's base URL (e.g. `http://lidarr.lan:8686`) and API key, for Discover's Request button. Unset: `POST /v1/discover/request` answers 503 `Lidarr not configured` and `GET /v1/discover` says `canRequest: false` (the apps hide the button). Keep the key in `.env`; it is only sent as the `X-Api-Key` header and never logged |
| `REQUESTS_POLL` | `60` | Seconds between background checks of active Requests (so "ready" is noticed with the app closed); `0` turns it off. Needs no Lidarr webhook: it only reads Lidarr |
| `DISCOVER_TTL` | `10800` | Seconds a built Discover page is reused (3 h) |
| `PLAYLIST_MAX_STEPS`, `PLAYLIST_TIMEOUT` | `8`, `120` | AI playlist drafts: most LLM turns per draft, and the wall-clock seconds for the LLM phase (a deterministic fallback follows) |
| `DJ_EVERY` | `4` | Insert a DJ segment after every N songs played |
| `DATA_DIR` | `/data` | SQLite DB + DJ clips under `<DATA_DIR>/dj/` |

Timeouts: AudioMuse 15 s, LLM 60 s, TTS 30 s. Upstream failures are logged and
handled gracefully (a request never crashes because an upstream is down).

## API

All endpoints are JSON and require `Authorization: Bearer $STATION_TOKEN`,
except `GET /healthz`.

Subsonic auth block used in request bodies (forwarded, never stored):

```json
{"u": "appuser", "t": "hash", "s": "sessionkey"}
```

### `GET /healthz`

```bash
curl http://localhost:8000/healthz
# {"ok":true}
```

### `POST /v1/stations` — start a station

```bash
curl -X POST http://localhost:8000/v1/stations \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"seed_song_id": "sr-123", "vibe": "rainy tuesday focus", "subsonic": {"u":"u","t":"t","s":"s"}}'
# {"station_id": "ab12cd34ef56", "vibe": "rainy tuesday focus"}
```

`seed_song_id` and `vibe` are both optional; with neither, the station seeds
from a random starred song.

Artist, album and playlist radio: send `"seed": {"type": "artist"|"album"|"playlist", "id": "<navidrome id>"}`
instead; the response adds `title` ("The Killers Radio") and `source`. About 1 song in 4-5 comes from the source,
the rest from similar music. Contract and rules: `docs/design.md`, "Artist Radio (shared)"; code in
`stereo_radio/source_mix.py` and `main.py` (`resolve_source`, `source_batch`).

### `POST /v1/stations/{id}/next` — what plays now

```bash
curl -X POST http://localhost:8000/v1/stations/ab12cd34ef56/next \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"count": 5, "recently_played": [], "subsonic": {"u":"u","t":"t","s":"s"}}'
```

```json
{"items": [
  {"type": "song", "id": "s1", "title": "Goodness", "artist": "Pinegrove",
   "album": "Cardinal", "coverArt": "al-1", "durationSec": 301,
   "reason": "sounds like Goodness"},
  {"type": "dj", "id": "9f2c1a", "text": "That was a good one...",
   "audio_url": "/v1/dj/9f2c1a.mp3", "durationSec": null}
]}
```

A `dj` item appears after every `DJ_EVERY` songs (counter persisted per
station). If TTS fails, `audio_url` is `null` and the client shows text only.

### `POST /v1/stations/{id}/callin` — listener talks to the DJ

```bash
curl -X POST http://localhost:8000/v1/stations/ab12cd34ef56/callin \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"text": "more like Pinegrove, no hip hop tonight", "subsonic": {"u":"u","t":"t","s":"s"}}'
# {"reply": "Pinegrove it is — hip hop is out for tonight.",
#  "vibe": "mellow acoustic indie folk",
#  "rules": {"clap_query": "warm mellow indie folk, acoustic guitar",
#            "include_artists": ["Pinegrove"], "genres": [], "exclude_artists": [],
#            "exclude_genres": ["hip hop"], "energy": "lower"}}
```

Optional `"now_playing_id"` names the song the listener means by "this": "Less like this" skips it and rules
its lead artist out, "More like this" makes it a seed.

Rules merge with what's already there: later call-ins win for vibe/energy/clap query; naming artists or genres
replaces both request lists; exclusions accumulate ("no hip hop tonight" stays until changed). A starting vibe
goes through the same reading, so "willie nelson" or "90s emo" works as a station name.

How picks are mixed (per round): requested artists 1, artists like them 2, requested genres 2, sounds-like 1,
vibe match 1; with no requests: sounds-like 2 (seeded from any of the last 5 songs, not just the newest), vibe
match 1, artists like the one just played 1. Artists (duets count as the lead artist) never repeat within 6 songs.
Artist names are checked against the library (search3); genres map onto its genre tags (getGenres).

### `POST /v1/stations/{id}/feedback`

```bash
curl -X POST http://localhost:8000/v1/stations/ab12cd34ef56/feedback \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"song_id": "s9", "action": "skipped"}'   # played | skipped | liked | disliked
# 204 No Content
```

Skips/dislikes exclude the song and down-weight its seed; likes become seeds.

### `GET /v1/stations/{id}` — station state

Returns `{station_id, vibe, rules, recent_history}`.

### `POST /v1/playlists/draft` — AI playlist draft

Builds a draft playlist from the caller's own library for a prompt (and/or a seed song); writes nothing (the app saves it with
Subsonic `createPlaylist`). Same auth as stations (Bearer token or `?u=&t=&s=`) plus the `subsonic` block. Body, response and
rules: `docs/design.md`, "AI playlists (shared)"; code in `stereo_radio/playlist_draft.py`.

```bash
curl -X POST http://localhost:8000/v1/playlists/draft -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"prompt": "upbeat 2000s indie", "length": {"minutes": 90}, "subsonic": {"u":"u","t":"t","s":"s"}}'
```

The LLM answers in a JSON protocol and calls grounded tools (artist/genre/year/text search, AudioMuse similarity, the
listener's top artists and songs); only ids a tool returned, or that Navidrome confirms, are kept. At most `PLAYLIST_MAX_STEPS`
turns and `PLAYLIST_TIMEOUT` seconds; if the model fails or its answer is unusable, a deterministic draft (seed similarity, text
match, taste) is returned with `source: "fallback"`. An optional `llm: {base_url, model, api_key}` uses an OpenAI-compatible
endpoint for that one request: the key is held in memory only, never logged or stored, and scrubbed from errors (422 bodies do
not echo the request). Note the server calls whatever `base_url` the authenticated caller names.

### `GET /v1/popularity?artist=NAME[&mbid=MBID]` — what people play most

An artist's albums and songs ranked by ListenBrainz listen counts, cached for a week. Lists are empty without
`LISTENBRAINZ_TOKEN` or when the artist can't be matched to MusicBrainz.

```
# {"artist": "Tigers Jaw", "albums": [{"name": "Tigers Jaw", "listens": 781595, "mbid": "..."}, ...],
#  "songs": [{"name": "Plane vs Tank vs Submarine", "album": "Tigers Jaw", "listens": 140971}, ...]}
```

### `GET /v1/discover?u=&t=&s=[&refresh=true]` — music he doesn't own

Same auth as stations (Subsonic params required: the library is compared album by album, by release-group MBID or normalised artist + title;
Lidarr files count as owned, monitored-only as `requested`). Shelves: `artists` "Artists you might like" (24, each with a "Because you like X"
reason and an `imageUrl`), `missing` (24 studio albums), `new` (last 90 days) and `wishlist` (only with `STATS_URL`). Seeds mix long-term and recent
top artists and starred, spread over genre families. A normal open is cached 3 hours (`DISCOVER_TTL`); `refresh=true` (alias `reroll=true`)
re-rolls by weighted sampling and prefers items not shown in the last 14 days. Top level: `canRequest`, `hiddenCount`, `generatedAt`.
Item: `kind`, `name`, `artist`, `mbid`, `year`, `reason`, `coverUrl`, `imageUrl`, `listenUrl`, `requested`. Artist photos come from
MusicBrainz url-rels, Wikidata P18 and Commons (else a Cover Art Archive cover), cached long-term. MusicBrainz is called at most once a second with
the User-Agent `Stereo/0.1.0 (self-hosted)`. A failing upstream gives a shorter page, not an error. New tables `discover_hidden` and
`discover_seen` are created automatically.

`POST /v1/discover/hide?u=` / `unhide` take `{"kind": "artist"|"album", "name", "artist"?, "mbid"?}`; `GET /v1/discover/hidden?u=` lists them.

### `POST /v1/discover/request` — send it to Lidarr

`{"kind": "artist"|"album", "mbid": "<MusicBrainz artist or release-group id>", "name": "optional"}`. An artist is added monitored with
the first root folder and quality profile Lidarr lists (its metadata profile is the root folder's default, else the first) and
a search for its albums; an album is added or monitored and searched. On success the item is stored as requested (`discover_requests`)
and shows `requested: true` from then on. 503 `Lidarr not configured`, 502 when Lidarr refuses (details only in the server log, never the key).
The wishlist's songs have no MBID and cannot be requested.

### Requests — `/v1/requests/*`

Find music the library lacks and get it through Lidarr, which only this server talks to (same `LIDARR_URL` / `LIDARR_API_KEY`; without
them every endpoint answers 503 `Lidarr not configured`). Auth is the same as Discover: Bearer, or the app's Subsonic `?u=&t=&s=`; the
Subsonic credentials are used to ask Navidrome what the library holds, and `u` names the listener the requests belong to.

| Endpoint | What |
| --- | --- |
| `GET /v1/requests/search?q=` | Lidarr artist + album lookup (MusicBrainz data, country/first year merged in), each result with `state` = `library` / `requested` / `none` and a one-line `hint` that tells same-named artists apart. When Lidarr's metadata server is down: MusicBrainz search, `lidarrOk: false` and a plain `message`. |
| `GET /v1/requests/artist/{mbid}` | name, image (Discover's image chain), overview, `albums[]` (Album / EP / Single, newest first, with `state`). |
| `GET /v1/requests/options` | root folders, quality and metadata profiles, and the defaults (what most Lidarr artists use). |
| `POST /v1/requests/artist?u=` | `{mbid, name, monitor: all|new|album|pick, albums: [{mbid,title}], options?: {rootFolderPath, qualityProfileId, metadataProfileId}}`. An artist Lidarr already has is not re-added: the chosen albums are monitored (`PUT /album/monitor`) and searched (`AlbumSearch`). Repeating a request changes nothing (`already: true`). |
| `POST /v1/requests/album?u=` | `{mbid, title, artist, artistMbid?, options?}` — one album. |
| `GET /v1/requests` | the listener's requests with `status` (`searching`, `downloading` + `progress`, `importing`, `ready`, `notfound`, `failed`, `watching`), `statusText`, `albumId` (Navidrome id once ready), `readyAt`, `canRetry`; cached 5 s; `now` is the server clock. |
| `POST /v1/requests/{id}/retry?u=` | monitors and searches again. |
| `POST /v1/requests/{id}/dismiss?u=` | removes it from the list only; nothing in Lidarr is touched. |

New table `lidarr_requests` (created if missing). `ready` means imported by Lidarr **and** listed by Navidrome. Discover's `+` also
adds a row here.

### Genre pipeline — `/v1/genres/*`

Cleans the library's raw genre tags (case/punctuation duplicates, abbreviations, translations, junk, one-offs) into a
canonical MusicBrainz genre set, gives every album a cleaned genre list rolled up to a top-level family, and precomputes a
genre similarity graph. **Non-destructive**: it never writes to the music files or Navidrome; results live in `knowledge.db`
and are served by the endpoints below. Same auth as the other endpoints (Bearer token, or the app's `?u=&t=&s=`). Passing
`u`/`t`/`s` also lets the server (re)read the library (`getGenres` + every album, at most hourly; a changed `getGenres`
fingerprint triggers a rebuild). With Bearer only, it works from the last snapshot. No snapshot yet: every endpoint answers
`{"ready": false, ...}`; call once with `u`/`t`/`s` and poll `/v1/genres/status`.

How a raw tag is decided, in order (the deciding stage is returned with every tag):

| stage | what |
| --- | --- |
| `junk` | URLs/domains, Other/Unknown/numbers, "public domain"... mapped to nothing |
| `alias` | case/punctuation/`&`-and, abbreviations (`Alt.` `R&B`), a hand-kept alias and translation table (French, German, Spanish, Russian, Japanese...) |
| `exact` / `near` | the tag is a MusicBrainz genre (`near` = a close misspelling, unique and >= 0.9 similar) |
| `token` | the tag ends in or is made of genre names: `Chicago Blues` -> `blues`; `Rock/Pop` -> `rock` + `pop` |
| `llm` / `llm_junk` | one batched Qwen call for the rest. It may only answer with names from the taxonomy (exact match, anything else is dropped and logged); `null` = junk. Answers are cached per tag, so only new tags are ever asked again |
| `unmapped` | nobody could say (LLM down, or its answer was rejected) |

A tag maps to at most two canonical genres, each with a confidence.

**Taxonomy.** MusicBrainz's web service lists genres (`/ws/2/genre/all`) but does **not** expose genre-to-genre
relationships (`inc=genre-rels` is ignored; checked 2026-12), so the "subgenre of" tree ships as a vendored snapshot,
`stereo_radio/data/mb_genres.json` (MusicBrainz core data is CC0), cached in the `gn_taxonomy` table. Refresh it with
`python3 scripts/refresh_genre_taxonomy.py` (reads the list from the API and each genre page, 1 request / 1.1 s, ~1 hour,
stdlib only, resumable). Monthly the server also asks MusicBrainz for genre names newer than the snapshot (added without
a parent until the snapshot is refreshed). MusicBrainz leaves a few things people tag out of its list (soundtrack,
audiobook, world music); `EXTRA_GENRES` in `genre_taxonomy.py` adds them, flagged `extra`.

**Families**: Rock, Metal, Punk, Electronic, Hip hop, Jazz, Blues, Soul/R&B, Reggae, Country, Folk, Latin, Classical,
Soundtrack, Spoken word, Pop, World, else Other. A genre takes the family of its nearest ancestor-or-self root (`FAMILIES`
in `genre_taxonomy.py`); a tie goes to the family earlier in that list (so `pop punk` is Punk). A genre MusicBrainz left without a
parent falls back to its name's last words (`blues rock` -> rock), then its fusion partners, then the family most of its influence
partners share. What is still left is `Other` (mostly obscure regional genres).

**Albums.** An album's cleaned set is its own mapped tags; when it has none, or only one-off tags (a raw tag on <= 2 albums),
its artist's MusicBrainz genres are added too (up to 3, weight >= 0.3, the specific genre kept over its parent). `a: 1` marks
albums that borrowed from the artist.

Runs inside the knowledge background loop once artist enrichment is idle, and again when the library's tags, the artist
enrichment or the taxonomy change. Timings of the last build are in the status. No new environment variables: it uses the
existing `LLM_*` settings (no `LLM_URL` reachable = the LLM stage is skipped and those tags stay `unmapped`).

#### `GET /v1/genres/clean`

```json
{"ready": true, "version": 1765200000.0,
 "stages": {"junk": 3, "alias": 41, "exact": 80, "near": 2, "token": 30, "llm": 9, "llm_junk": 1, "unmapped": 2},
 "raw": {"Hip-Hop": {"to": ["hip hop"], "stage": "alias", "conf": 0.98, "albums": 12, "songs": 140},
         "Chicago Blues": {"to": ["blues"], "stage": "token", "conf": 0.65, "albums": 1, "songs": 12},
         "www.example.ru": {"to": [], "stage": "junk", "conf": 0.0, "albums": 1, "songs": 9}},
 "canonical": {"hip hop": {"label": "Hip hop", "family": "Hip hop", "parents": [], "ancestors": [], "albums": 14, "songs": 160},
               "indie rock": {"label": "Indie rock", "family": "Rock", "parents": ["rock"], "ancestors": ["rock"], "albums": 30, "songs": 410}},
 "families": {"Rock": {"albums": 80, "songs": 900}},
 "note": "songs are counted per album: a song counts toward every genre of its album"}
```

`canonical` also lists every ancestor of a library genre (with `albums: 0` when the library has none directly), so the tree
is complete. To match "everything blues", take a genre and its descendants (`ancestors` makes that a lookup).

#### `GET /v1/genres/albums[?since=VERSION&limit=N&offset=M]`

```json
{"ready": true, "version": 1765200000.0, "full": true,
 "albums": {"al-1": {"g": ["blues", "blues rock"], "f": ["Blues", "Rock"], "a": 0}},
 "removed": []}
```

`g` cleaned genres (own tags first, then artist-borrowed), `f` their families (no repeats), `a` 1 = some genres came from the
artist. `since` takes a `version` from an earlier answer and returns only albums whose cleaning changed, plus `removed` ids.
`limit`/`offset` page the answer (`next` is the next offset while more remain).

#### `GET /v1/genres/graph`

```json
{"version": 1765200000.0, "fields": ["a", "b", "w", "co", "tx", "lb"], "weights": {"tx": 0.4, "co": 0.35, "lb": 0.25},
 "nodes": [{"id": "rock", "family": "Rock", "albums": 80}],
 "edges": [["alternative rock", "rock", 0.82, 0.55, 1.0, 0.3]]}
```

Undirected edges between genres the library has (`a` < `b`), `w` 0..1 = 0.40 `tx` + 0.35 `co` + 0.25 `lb`: `tx` taxonomy
(parent/child 1.0, decaying 0.8 per skipped level when the direct parent is not in the library; siblings 0.5; influence 0.3),
`co` library co-occurrence (cosine over shared albums and shared artists), `lb` ListenBrainz similar artists across genres.
Edges under 0.1 are dropped and each genre keeps its top 10.

#### `GET /v1/genres/status` and `POST /v1/genres/rebuild`

`status`: `{"state": "idle|syncing|mapping|llm|categorising|graph|building", "ready", "dirty", "library": {...},
"taxonomy": {...}, "llm": {"pending_tags", ...}, "last_build": {"timings": {"map_s", "llm_s", "albums_s", "graph_s", "total_s"},
"stages": {...}, "albums_from_artist": N, ...}}` (also under `genres` in `GET /v1/knowledge`). `POST /v1/genres/rebuild`
(202) runs now in the background; optional query `u`/`t`/`s` re-reads the library first, `force_llm=true` forgets cached LLM
answers, `refresh_taxonomy=true` also asks MusicBrainz for new genre names.

**App side (API note).** Fetch `/v1/genres/clean` once for the raw -> canonical map and the tree, `/v1/genres/albums` for
album categories (keep `version`, pass it as `since`; do a full fetch now and then), `/v1/genres/graph` for the genre map's
edges. Always send `u`/`t`/`s` so the server notices library changes. Navidrome itself is untouched: the apps keep their raw
`genre` strings and translate them through `raw` (an unknown raw tag means the pipeline has not seen it yet, treat it as
unmapped).

### `GET /v1/dj/{clip}.mp3` — DJ audio

Returns the synthesized MP3 for a DJ segment.

## Run

### With Docker Compose

```bash
export STATION_TOKEN=change-me
docker compose up --build
# API on http://localhost:8033
```

(See `docker-compose.yaml`; it mounts a volume at `/data`.)

### Locally

```bash
python3 -m venv .venv
.venv/bin/pip install -r requirements.txt
STATION_TOKEN=dev DATA_DIR=/tmp/stereo-radio \
  .venv/bin/uvicorn --factory stereo_radio.main:create_app --port 8000
```

### Tests

```bash
python3 -m venv .venv && .venv/bin/pip install -r requirements.txt && .venv/bin/pytest -q
```

All upstreams (AudioMuse, Navidrome, LLM, TTS) are mocked with respx; tests
never touch the network.

## Layout

```
stereo_radio/
  config.py      # env-var configuration
  models.py      # pydantic request/response models
  genres.py      # genre pipeline: library snapshot, build, payloads (genre_map.py stages, genre_taxonomy.py tree/families,
                 # genre_aliases.py alias + translation table, data/mb_genres.json vendored MusicBrainz tree)
  clients/       # audiomuse.py, subsonic.py, llm.py, tts.py (httpx async)
  selection.py   # pure, deterministic song-selection logic
  dj.py          # DJ text (LLM + canned fallback) and TTS audio
  store.py       # SQLite state (stations, history, seeds, metadata cache)
  main.py        # FastAPI app (factory: create_app)
```
## Running it

`docker-compose.yaml` builds and runs the service on port 8410. Put `STATION_TOKEN`, `NAVIDROME_URL` and any other
settings from the table above in `radio/.env` (not in git), then `docker compose up -d --build`. Machine-specific
additions (for example joining AudioMuse's docker network) go in `compose.override.yaml`, also git-ignored.
In the apps, set Settings › Radio station server to `http://<host>:8410`.

## Taste prior and evaluation

Free-form stations (Stereo FM: a seed song, a vibe, a call-in or nothing) weight every candidate by `stereo_radio/taste.py`:
artists you play (stats service) are boosted, artists skipped or disliked on **any** station are halved per net skip and
dropped after repeated skips (skips older than 30 days count half, older than 90 days not at all; a like unblocks at once; never on a station that names the artist), and with a play history strangers get a mild
discount instead of free filler. A skipped song never seeds a "sounds like" search, AudioMuse neighbours are ordered
nearest first, a neighbour from another scene (its genre tags share nothing with the seed's) is discounted, and no artist
takes more than a quarter of a batch. Without `STATS_*` only the skip/like memory applies.

`evaluation/run_eval.py` replays 10 seeds against a frozen snapshot of the real data (library sample, AudioMuse neighbours,
CLAP results, plays, skip history). The snapshot is private and kept outside the repo (`EVAL_SNAPSHOT`, default
`~/stereo-radio-eval/snapshot.json.gz`, built by `build_snapshot.py` inside the container); the tests use a synthetic one) and
prints played / skipped / coherence / variety per seed. It only uses the HTTP API, so `--radio-dir <other checkout>` scores
an older version. Numbers and method: `REPORT.md`, "Why picks were off".
