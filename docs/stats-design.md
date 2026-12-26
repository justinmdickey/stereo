# Stats and Wrapped: design and data architecture

Status: **design only, nothing built** (2026-12-07). A later round builds from this file. It does not change
`docs/design.md`; the shared decisions listed under "What goes into design.md" move there when Phase 1 ships.

Mockups: the "Stats: phone", "Wrapped: story cards" and "Stats and Wrapped: Linux desktop" rows of the
Stereo style guide canvas (private design boards; section 5 lists them by name).

## 1. What exists today (checked 2026-12-07)

- **Navidrome has no history before 2026-12-05.** `annotation` holds 83 plays on 68 songs, every `play_date`
  between Dec 5 and Dec 7. `scrobbles` holds the same 83 plays as rows. `user_props` is empty (no ListenBrainz or
  Last.fm link). So "all time" from Navidrome is three days. **Everything older can only come from the Spotify
  export**, and that is the main source for past periods ("top artists from November").
- **What Navidrome 0.65.0 exposes** (read from the v0.65.0 source, commit `b2debbb`):
  - Subsonic: `playCount` and `played` on songs, albums and artists; `getAlbumList2?type=frequent|recent`. No top
    songs by play count (`getTopSongs` is Last.fm data), no history, no time ranges.
  - Native REST: `/api/song|album|artist?_sort=play_count&_order=DESC` (all-time counters only), and
    **`GET /api/scrobble`**, which does expose the `scrobbles` table for the signed-in user: fields `id`,
    `mediaFileId`, `submissionTime` (unix seconds), filters `from` and `to` (inclusive), sort `submission_time`,
    paging `_start`/`_end`. It returns raw rows, not counts; a client would have to join and aggregate itself.
    Route: `server/nativeapi/native_api.go` (`rx(r, "/scrobble", api.ds.Scrobble(), false)`); repository:
    `persistence/scrobble_repository.go`. The native API takes a JWT from `POST /auth/login` (username and
    password), not the Subsonic `u/t/s` token. (Header name `x-nd-authorization: Bearer` is from memory; confirm
    when used.)
  - A scrobble row is written when a client sends `scrobble(submission=true)`; `time` sets `submission_time`
    (`EnableScrobbleHistory`, default on). There is no duration, no skip, no client name in it.
  - Genres are in `tag` (`tag_name='genre'`, 203 values) and on each song's `tags` JSON; songs also carry `year`,
    `original_year`, `duration`, `participants` (all credited artists) and MusicBrainz ids.
- **Stereo scrobbles at 50 % of a track**, once per play, from both apps. Radio DJ breaks (`dj:` ids) are never
  scrobbled.
- Three Navidrome accounts exist. All 83 plays are the owner's.

## 2. Architecture decision

**A small stats service, `stereo-stats`, with its own play log. The apps send it every play and read every stat
from it. Navidrome stays the music server and is only read.**

Why not the apps calling Navidrome directly: it has three days of data, no durations, no skips, no time-ranged
counts, and cannot hold Spotify history (writing to its DB is ruled out). The only useful Navidrome source is the
`scrobbles` table, used once as a backfill (section 2.6).

Why not a mix (Navidrome for all-time, service for ranges): two sources that disagree on what a play is. One log,
one definition.

### 2.1 Where it runs

- Code: new top-level `stats/` in this repo. Python 3.12, FastAPI, SQLite: the same stack as `radio/`, so the
  same test and build habits apply. It copies `require_auth` and the small Subsonic client from
  `radio/stereo_radio` (about 60 lines) rather than importing across packages.
- Deploy: **the home cluster**, namespace `navidrome`, via the Flux repo, one replica, a 1 Gi
  `local-path` PVC for `/data/stats.db`. The cluster is always on, sits next to Navidrome and its volumes are in the
  nightly backup. The radio host is a desktop that gets rebooted and used for training, and its
  Docker volumes are not backed up; a listening history that cannot be rebuilt should not live there.
  Requests: 10m CPU / 64 Mi (the cluster is tight on CPU requests, not on load).
- Address: served under the Navidrome host by an extra ingress path,
  `https://music.example.com/stereo-stats/…`. The apps derive it from the server URL they already have,
  so **there is no new setting**, and stats are reachable exactly where music is (LAN and tailnet). A hidden
  override (`stats_url`) exists for testing.
- Privacy: listening data never leaves his boxes. No third-party calls. The Spotify importer drops `ip_addr`,
  `user_agent_decrypted`, `conn_country` and the account name. Share images are rendered on the device.

### 2.2 Auth

Same scheme as stereo-radio:

- **App calls**: the caller's Navidrome sign-in as Subsonic query params `?u=&t=&s=`, checked with `ping` against
  Navidrome (in-cluster URL) and cached 10 minutes. The verified `u` is the stats user; **every row and every
  query is scoped to it**, so the other two accounts get their own stats without seeing his.
- **Admin calls** (imports, rematch): `Authorization: Bearer $STATS_TOKEN`, a SOPS secret. Admin calls name the
  user explicitly (`?user=`).
- Access logs strip query strings, as in stereo-radio.

### 2.3 What counts as a play

- Every listen of **2 s or more** is stored as a row with its real `ms_played`. Shorter ones are dropped.
- **Counted play**: `ms_played >= 30 s`, or the whole track when the track is shorter than 30 s. This is
  Spotify's rule, so the imported years and the Stereo years are counted the same way.
- **Skip**: a stored listen that is not a counted play and ended because the user moved on (`end_reason` in
  `skipped`, `replaced`).
- **Listening time** is the sum of `ms_played` over all stored rows, counted or not.
- Navidrome's own counters keep the apps' 50 % scrobble rule. The two numbers may differ slightly; Stats never
  shows Navidrome's.
- **Artist credit**: a play counts for the song's *primary* artist: the album artist, or the first listed track
  artist when the album artist is "Various Artists". Featured artists are shown on the song but do not get the
  play. (Spotify's export only has the album artist, so this is also the only rule that works for both sources.)

### 2.4 Capturing plays from the apps (online and offline)

Both apps record one **play event** per listen and deliver it through a durable local outbox. This is the path
for everything from Phase 1 on.

```json
{
  "id": "0b7e…",                 // UUID made on the device; makes delivery idempotent
  "track_id": "5BVr3AP7…",       // Navidrome song id
  "started_at": "2026-12-07T21:46:12Z",   // device clock when playback of this song began
  "tz_offset_min": -300,         // device UTC offset at that moment
  "ms_played": 187400,           // audio actually played; pauses excluded
  "duration_ms": 199080,
  "end_reason": "finished",      // finished | skipped | replaced | stopped | error | app_closed
  "context": {"type": "album", "id": "…", "name": "Dandelion"},   // album | playlist | artist | radio | mix | search | queue
  "shuffle": false,
  "offline": false,              // true when it played from a download with no connection
  "client": "Stereo Android",    // same names as savePlayQueue: "Stereo Android" | "Stereo Desktop"
  "app_version": "0.9.0",
  "snapshot": {"title": "Bottom Of Your Boots", "artist": "Ella Langley", "artists": ["Ella Langley"],
               "album": "Dandelion", "album_artist": "Ella Langley", "album_id": "…", "artist_id": "…",
               "year": 2026, "genres": ["Country"]}
}
```

Rules:

- **The time of a play is when it happened, never when it was sent.** `started_at` and `tz_offset_min` are written
  on the device at play time. The server stores them as given and does not look at arrival time for any stat.
- **Outbox.** A row is written when a song starts and updated about every 15 s and at the end, so a killed app
  still leaves a play with the last known `ms_played` (`end_reason: app_closed` on next launch). Rows are sent as
  a batch (`POST /v1/plays`, up to 200) when the service is reachable: after each song, on launch, on regaining a
  connection. A row is deleted only on a 2xx. Android: Room table + WorkManager with a network constraint. Linux:
  a table in the app's existing SQLite file, flushed from the same place the queue sync runs.
- **One outbox for both deliveries.** The scrobble retry queue being built now (Subsonic `scrobble` with
  `time=`) and the stats event are two deliveries of the same play; they share the outbox row, each with its own
  "sent" flag. The scrobble's `time` must be the same play time, which also makes the dedupe in 2.6 exact.
- The snapshot is stored on the play, so a later retag, a deleted album or a Navidrome id migration does not
  orphan history.
- Radio songs are events like any other (`context.type: radio`). DJ breaks are not sent.
- Clock sanity: the server rejects `started_at` more than 24 h in the future, and accepts any past time.

### 2.5 Store (SQLite, `/data/stats.db`, WAL)

```sql
CREATE TABLE artist (
  id INTEGER PRIMARY KEY, name TEXT NOT NULL, norm TEXT NOT NULL UNIQUE,   -- norm: see 4.2
  nd_id TEXT                      -- Navidrome artist id when in the library
);
CREATE TABLE album (
  id INTEGER PRIMARY KEY, artist_id INTEGER NOT NULL REFERENCES artist(id),
  name TEXT NOT NULL, norm TEXT NOT NULL, nd_id TEXT, year INTEGER,
  UNIQUE (artist_id, norm)
);
CREATE TABLE track (
  id INTEGER PRIMARY KEY, artist_id INTEGER NOT NULL REFERENCES artist(id),
  album_id INTEGER REFERENCES album(id),
  title TEXT NOT NULL, norm TEXT NOT NULL, variant TEXT NOT NULL DEFAULT '',  -- live, acoustic, demo, remix…
  duration_ms INTEGER, year INTEGER, genres TEXT NOT NULL DEFAULT '[]',       -- JSON array
  nd_id TEXT,                     -- Navidrome song id; NULL = not in the library
  UNIQUE (artist_id, norm, variant, album_id)
);
CREATE TABLE track_alias (        -- every outside id that means this track
  source TEXT NOT NULL,           -- 'nd' | 'spotify'
  ext_id TEXT NOT NULL,           -- Navidrome song id | spotify:track:…
  track_id INTEGER NOT NULL REFERENCES track(id),
  confidence REAL NOT NULL DEFAULT 1, manual INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (source, ext_id)
);
CREATE TABLE play (
  id INTEGER PRIMARY KEY,
  user TEXT NOT NULL,             -- Navidrome username
  track_id INTEGER NOT NULL REFERENCES track(id),
  started_at INTEGER NOT NULL,    -- unix seconds UTC
  ms_played INTEGER NOT NULL, ms_estimated INTEGER NOT NULL DEFAULT 0,
  counted INTEGER NOT NULL,       -- rule in 2.3, fixed at insert
  skipped INTEGER NOT NULL DEFAULT 0,
  end_reason TEXT, context_type TEXT, context_name TEXT,
  shuffle INTEGER, offline INTEGER, client TEXT,
  source TEXT NOT NULL,           -- 'app' | 'navidrome' | 'spotify'
  source_key TEXT NOT NULL UNIQUE,-- app:<uuid> | nd:<scrobble id> | sp:<ts>:<uri>:<ms>
  local_day TEXT NOT NULL,        -- 'YYYY-MM-DD' in the listener's zone at play time
  local_hour INTEGER NOT NULL, local_dow INTEGER NOT NULL,     -- 0 = Monday
  hidden_batch TEXT               -- set: the play counts nowhere (stats/README.md, "Plays that do not count")
);
CREATE INDEX play_user_time ON play(user, started_at);
CREATE INDEX play_user_day  ON play(user, local_day);
CREATE INDEX play_track     ON play(track_id);
CREATE TABLE import_run (
  id INTEGER PRIMARY KEY, user TEXT, source TEXT, started_at INTEGER, finished_at INTEGER,
  files TEXT, rows_read INTEGER, rows_added INTEGER, rows_duplicate INTEGER, rows_dropped INTEGER,
  matched_tracks INTEGER, unmatched_tracks INTEGER
);
CREATE TABLE library_song (       -- catalogue mirror used for matching and for genre/year
  nd_id TEXT PRIMARY KEY, title TEXT, artist TEXT, artists TEXT, album TEXT, album_artist TEXT,
  album_id TEXT, artist_id TEXT, duration_ms INTEGER, year INTEGER, genres TEXT, synced_at INTEGER
);
```

- Ten years of listening is on the order of 150,000 rows. Every stat is a direct `GROUP BY` over `play` with
  those indexes; there are no rollup tables to keep in step. Responses are cached in memory per
  `(user, spotify on or off, range, kind)` and dropped when a play for that user is inserted. The bundle keeps its
  finished months and years in a file of its own (`stats/README.md`, "The bundle").
- Local time: app events use their own `tz_offset_min`. Imported rows use `STATS_TZ` (the house zone) through
  `zoneinfo`, so daylight saving is right for old years.
- Library mirror: refreshed at most once a day, kicked by any authenticated app call, using that caller's
  `u/t/s` (the trick stereo-radio's knowledge index uses): `search3` with an empty query, 500 songs a page
  (9,056 songs = 19 calls). After a refresh, unmatched Spotify tracks are re-matched (4.2).

### 2.6 Backfill and overlap

| Period | Source | How |
|---|---|---|
| Before 2026-12-05 | Spotify export | `stereo-stats import spotify` (section 4), when the export arrives |
| 2026-12-05 until the apps send events | Navidrome `scrobbles` | `stereo-stats import navidrome`, one run at Phase 1 launch |
| After that | App play events | outbox, 2.4 |

- **Navidrome backfill.** Input is a CSV of `scrobble id, username, media_file_id, submission_time`, taken
  read-only (`sqlite3 -readonly` in the pod, or `/api/scrobble` with a one-off login) and posted to
  `POST /v1/import/navidrome`. Each row becomes a play with `source_key = nd:<id>`, `ms_played` = the song's
  duration, `ms_estimated = 1`, `started_at = submission_time − duration/2` (the apps scrobble at half way),
  `counted = 1`. Re-running is harmless. It can stay as a weekly safety net for plays made in another client.
- **Dedupe, one rule for every pair of sources:** two rows for the same user and the same track are the same
  listen when their play intervals `[started_at, started_at + ms_played]` overlap or touch within 60 s. The row
  with real `ms_played` wins: `app` over `spotify` over `navidrome`. The check runs at insert, in both
  directions, so import order does not matter.
- Spotify and Stereo overlap only around the switch-over days; the same rule covers it. Two different sources
  playing *different* songs at the same time are both kept.
- Plays estimated from scrobbles carry no skip information, so skip stats begin with the first app event.

### 2.7 Endpoints

All under `/stereo-stats`. `range` is one of `7d`, `30d`, `6m`, `ytd`, `all`, a year `2026`, a month `2026-11`,
an ISO week `2026-W49`, or `custom` with `from=YYYY-MM-DD&to=YYYY-MM-DD` (inclusive, local days). Every stat
works for every range.

Every stats and Wrapped GET takes `spotify=0`: only what Stereo counted itself, as if the Spotify history had never been
imported. The choice lives in each app and travels with the request, so an app from before the switch keeps getting
everything, and radio and Discover (the same stats user) keep the whole taste profile. The answer carries
`X-Stereo-Spotify: off`; an app that asked for it and does not see that header is talking to an older server, and must not
show or store the numbers.

| Call | Returns |
|---|---|
| `POST /v1/plays` | Batch of play events. Reply lists accepted and duplicate ids. Idempotent on `id`. |
| `GET /v1/stats/coverage` | First and last play day, plays per source, import state (`spotify: none | imported`, last run), `spotify_switch: true` when `spotify=0` is understood, pending re-match count. Drives the empty and early states. |
| `GET /v1/stats/summary?range=` | Everything the Stats page shows for a range in one response: totals (ms, plays, songs, artists, albums, active days), deltas against the previous period of equal length, activity series, top 5 of each kind, genre and decade shares, clock, streaks, records, discoveries, on repeat, skips. Carries `from`, `to`, `generated_at`, `etag`. |
| `GET /v1/stats/top/{songs\|artists\|albums\|genres}?range=&sort=plays\|time&limit=&offset=` | Full ranked list with plays, ms, previous rank (`null` = new), Navidrome ids for cover art, `in_library`. |
| `GET /v1/stats/item/{artist\|album\|song}/{id}?range=` | One item: plays and time per month, first and last play, top songs (for an artist), rank history. For a later detail page; cheap to add. |
| `GET /v1/stats/bundle?have=<etag>` | Offline pack: the summary for `7d`, `30d`, `6m`, `ytd`, `all`, **every calendar month and every year with data**, plus the top 50 of each kind for each. `304` when unchanged. |
| `GET /v1/wrapped` | Years (and months) that have a Wrapped, with minutes, and whether the current year is "ready". |
| `GET /v1/wrapped/{year}` and `/{year}-{month}` | The card deck as data (section 6). |
| `POST /v1/import/spotify` (Bearer) | Multipart: the export zip or the JSON files. Returns an `import_run`. |
| `POST /v1/import/navidrome` (Bearer) | The scrobble CSV. |
| `GET /v1/import/unmatched?limit=` (Bearer or own user) | Spotify tracks with no library match, by play count. |
| `POST /v1/import/match` (Bearer) | Pin `spotify:track:…` to a Navidrome song id by hand, or mark "not in library". |
| `POST /v1/import/rematch` (Bearer) | Re-run matching for unmatched tracks. |
| `GET /healthz` | Liveness. |

Items carry Navidrome ids (`nd_song_id`, `nd_album_id`, `nd_artist_id`) so the apps load covers through their
normal `getCoverArt` cache. Items not in the library have none and get the initials placeholder.

### 2.8 Offline and phone use

- **Plays**: section 2.4. Nothing is lost offline; plays are stamped when they happen and sent later.
- **Reading stats offline**: the app keeps the last `bundle` on disk and refreshes it when the page is opened
  online, and at most daily in the background on Wi-Fi. Offline, every standard range, every month and every
  year opens from the bundle, with "Updated 2 h ago" under the range. Only a hand-picked from/to range needs a
  connection ("Custom dates need a connection").
- With the Spotify history switched off the apps keep a second cache file, so the numbers of one setting never show under
  the other.
- **A refresh that fails** (no answer, a time-out, a 5xx) is tried again after 20 s, 1 min and 5 min while the app runs, and
  the page says "offline" beside the update time until one works. The bundle call may take 2 minutes to answer.
- Plays still waiting in the outbox are added on the device to the totals and counts shown for `7d`, `30d`, the
  current month and year, with "3 plays not synced yet" beside the update line. Ranked lists are not re-sorted
  locally.
- Page load: show the cached summary at once, then replace it when the fresh one arrives.

## 3. The stats

"Since" says what data a stat needs. **S** = works from Navidrome scrobbles onward (Dec 5); **A** = needs app
play events (Phase 1 onward) or Spotify rows, because it needs real durations or end reasons; **H** = only
becomes meaningful with history (Spotify import or months of use).

| Stat | Definition | Since |
|---|---|---|
| Listening time | Sum of `ms_played` in the range. Shown as "38 h 12 min"; delta against the previous period of equal length | S (estimated until A) |
| Plays, songs, artists, albums | Counted plays; distinct counts | S |
| Activity | Minutes per day (week, month), per week (6 months, year), per month (all time) | S |
| Top songs / artists / albums | By counted plays or by time (toggle), with rank change against the previous period and "New" | S; rank change H |
| Top genres | Share of counted plays per genre; a song with several genres splits its play evenly. Library songs only | S |
| Decades and years | Share of plays by release decade (original year when tagged), plus the single most-played release year | S |
| Listening clock | 7 × 24 grid of minutes by weekday and hour, local time; busiest hour and busiest weekday | S; readable after about 2 weeks |
| Streaks | Current and longest run of consecutive local days with at least one counted play. Always all-time, whatever the range | S; H for "longest" |
| Records | Biggest day (most minutes), most plays in a day, latest night (latest play before 5 am) | S |
| Most replayed in a day | The song with the most counted plays in one local day, and the day | S |
| On repeat | Songs with 4 or more counted plays in the last 7 days, by count. Always "now", not the chosen range | S |
| New to you | Artists (and albums) whose first-ever counted play falls in the range | H (before the import, everything is "new", so it is hidden until history exists) |
| First plays | First song ever, first play of the range's top artist, "listening since" date per artist and song (on item pages and Wrapped) | H |
| Comeback | Artist with 5+ plays in the range and none in the 12 months before | H |
| Skips | Share of started songs that were finished (counted) vs skipped; most skipped songs ("6 of 8") | A |
| Obsession | Largest share of one week taken by one song or artist | S |
| Variety | Distinct artists per 100 plays; share of plays going to the top 10 artists | S |
| How you listen | Share by context (album, playlist, radio, shuffle), by device (Android, Desktop), offline share | A |
| Not in your library | Most-played Spotify-era songs with no library match: a wishlist | Spotify import |
| Year over year | Minutes and top artist per year, side by side | H |

The Stats page shows these in this order: time and counts, activity, top artists, top songs, top albums, top
genres, listening clock, decades, records and streaks, new to you, on repeat, skips, how you listen, Wrapped
years, source line. "Variety", "Obsession", "Comeback", "Year over year" and "Not in your library" appear on
Wrapped and item pages first; they can join the page later without new data.

## 4. Spotify import

### 4.1 Input

Spotify's **Extended Streaming History** export: a zip with `Streaming_History_Audio_<years>_<n>.json` (and
`Streaming_History_Video_*.json`, ignored). Each file is a JSON array; one object per stream:

| Field | Use |
|---|---|
| `ts` | UTC time the stream **ended** (`2023-04-01T14:03:22Z`). `started_at = ts − ms_played` |
| `ms_played` | Kept as is |
| `master_metadata_track_name`, `master_metadata_album_artist_name`, `master_metadata_album_album_name` | Title, artist (the album artist), album |
| `spotify_track_uri` | Identity of the track for matching and for the idempotency key |
| `reason_start`, `reason_end` | `trackdone` → `finished`; `fwdbtn`, `backbtn` → `skipped`; `clickrow`, `playbtn`, `remote` → `replaced`; `endplay`, `logout`, `unexpected-exit*` → `stopped`; anything else → `stopped` |
| `skipped` | Used when present; often `null` in old years, so the rule in 2.3 decides |
| `shuffle`, `offline` | Kept |
| `offline_timestamp` | When `offline` is true and this is a plausible time (seconds or milliseconds; told apart by size) earlier than `ts`, it is the play time and `ts` is only the sync time |
| `platform` | Reduced to `client = "Spotify"` |
| `episode_name`, `episode_show_name`, `spotify_episode_uri`, audiobook fields | Row is a podcast or audiobook: dropped |
| `ip_addr`, `user_agent_decrypted`, `conn_country`, `username`, `incognito_mode` | Never stored |

Rows with no track name, or under 2 s, are dropped and counted in the run report.

### 4.2 Matching to the library

Matching is done once per distinct `spotify_track_uri` (a few thousand), not per play, and stored in
`track_alias`.

Normalisation (`norm`), applied to artist, title and album on both sides: Unicode NFKD with accents removed,
lower case, `&` → `and`, punctuation and curly quotes removed, spaces collapsed, leading "the " dropped. For
titles and albums, bracketed or dashed suffixes that do not change the recording are removed first: `feat.`/`ft.`/
`with …`, `remaster(ed)` with or without a year, `deluxe`, `expanded`, `bonus track`, `single version`,
`album version`, `mono`, `stereo`, `explicit`, `clean`. Suffixes that *do* change the recording are kept apart as
`variant`: `live`, `acoustic`, `demo`, `remix` (with its name), `instrumental`, `companion version`,
`taylor's version`-style re-recordings.

Tiers, first hit wins. "Artist matches" means the Spotify artist equals the song's album artist or any of its
credited artists.

| Tier | Rule | Confidence |
|---|---|---|
| 1 | artist, title, variant and album all equal | 1.0 |
| 2 | artist, title and variant equal; album differs. Pick the library copy by album similarity, then studio over live, then earliest original year | 0.95 |
| 3 | artist equal; title token-set similarity ≥ 0.92 (rapidfuzz), variant equal | 0.85 |
| 4 | artist similarity ≥ 0.90 and title ≥ 0.92 | 0.80, listed for review |
| none | | unmatched |

- **Unmatched tracks are kept as full citizens**: they get their own `track`, `album` and `artist` rows from the
  Spotify text (`nd_id` NULL) and count in every stat except genres and decades. In lists they show the initials
  placeholder and a small "Not in library" caption, and cannot be played. Their plays are what "Not in your
  library" ranks.
- **Re-match** runs after every library refresh, so adding an album later lights up its history: the alias is
  repointed to the library track and the Spotify-only track row is merged into it.
- The run report gives matched and unmatched counts per tier. Acceptance for the import: the 200 most-played
  Spotify tracks are checked by eye against the review list before the numbers are trusted; tier 4 and wrong
  matches are fixed with `POST /v1/import/match`.

### 4.3 Running it

`stereo-stats import spotify <zip or folder> --user <navidrome username>` inside the pod, or the HTTP endpoint;
both call the same function. It streams the files (no whole-file loads), is idempotent
(`source_key = sp:<ts>:<uri>:<ms>`), and can be re-run with a newer export. The export file itself is not kept by
the service. An in-app "Import Spotify history" picker is possible later (the endpoint already accepts the
caller's own sign-in for their own user), but is not needed for one person's one-off import.

## 5. UI

### 5.1 Where Stats lives

**Inside Home, on both apps. No sixth tab, no new sidebar entry.** The five destinations and their order are a
shared rule; Stats is a page pushed on Home's stack.

- **Home gets a "Your week" card** at the top (listening time this week, most-played artist, seven small day
  bars). Tapping it opens Stats. It is hidden until there is one counted play.
- **Home's top bar gets a bar-chart icon** beside the settings gear (Android, and the desktop Mobile view beside
  the main menu). On the desktop at 720 px and up, the same action is a "Stats" item in the main menu, with
  **Ctrl+I**.
- **Wrapped opens from Stats** (the "2026 Wrapped" pill in the header while one is ready, and the "Wrapped" row of
  years at the bottom). From Dec 1 to Jan 15 the Home card's caption becomes "Your 2026 Wrapped is ready".
- Stats and its sub-pages are ordinary pages: Android back and the desktop back arrow return to Home; tab
  reselect pops to Home's root; the mini player and bars stay.

### 5.2 Boards

| Board | Link |
|---|---|
| Home with the entry card and icon | StatsHomeEntry |
| Stats page, phone, first screen | StatsPhone |
| Stats page, phone, the whole scroll | StatsPhoneFull |
| Range picker | StatsRange |
| Top-list detail (Top artists) | StatsTopArtists |
| Early data (the real Dec 7 numbers) | StatsEarly |
| Empty range (November, before the import) | StatsEmptyRange |
| Wrapped: minutes | WrappedMinutes |
| Wrapped: top artist | WrappedTopArtist |
| Wrapped: top songs | WrappedTopSongs |
| Wrapped: summary and share image | WrappedSummary |
| Desktop Stats, 1440 × 900 | StatsDesk |
| Desktop Wrapped card over the page | WrappedDesk |
| Desktop Mobile view, 400 px | StatsDeskMobile |

Numbers on the boards are samples of a post-import state, except "early data" and "empty range", which use the
real figures. The boards were not rendered in a browser here; check them on the canvas before building from them.

### 5.3 Page rules (shared by both apps)

- **Tokens only.** One accent. Data marks use the accent at full strength for the value that matters (the peak
  bar, the top decade) and `#6E5822` for the rest; bar tracks are `track`. The clock uses five steps:
  `#141414`, `#3A2F14` (accent-dim), `#6E5822`, `#A98634`, `#E9B949`. **`#6E5822` and `#A98634` are two new
  data-only tones**; they never carry text and need adding to the token table.
- **Range row**: four chips, **Week** (last 7 days), **Month** (last 30 days), **Year** (this calendar year),
  **All time**, then a calendar chip that opens the picker. The exact dates are always printed under the row
  ("Nov 8 to Dec 7, 2026"). When a picked range is active the calendar chip turns accent and shows its name
  ("Nov 2026"). The chosen range is remembered per device and applies to the page and its detail lists.
- **Range picker** (bottom sheet on phone and Mobile view, popover from the chip on desktop): quick ranges, a
  year row, the twelve months of the chosen year (two taps to "November 2026"), and From/To dates. Years and
  months with no data are disabled, with "History starts <date>" at the top.
- **Hero**: listening time in the largest type on the page (40 px, 800), with the comparison line only when the
  previous period has data. Under it three numbers: plays, artists, current streak.
- **Lists**: the shared song-row pattern (48 px thumbnail, radius 6; round avatar for artists), a rank number on
  the left, plays over time on the right, tabular figures. Five rows per section, "See all" opens the detail.
- **Top-list detail**: one page per kind. Sort chips **Plays** / **Time**; each row has a proportion bar and its
  rank change in words or a number with an arrow ("New", "Same", up 2): never colour alone. Tapping a row opens
  the artist, album or song in the library when it is in the library. Paged 50 at a time.
- **Desktop** (720 px and up): the range chips sit in the header like the Library tabs. Content is a three-column
  grid at page widths of 1000 and up, two columns from 740, one below that; sections keep the phone's internals.
  Under 720 px the page is the Android layout (Mobile view rule).
- **Wording**: "plays", "h" and "min" ("4 h 22 min"), "Listening time", "Top artists", "See all", "New to you",
  "On repeat", "Listening clock", "Not in library". Errors use "Try again".

### 5.4 Empty and early states

These matter now: the history is three days old until the Spotify import lands.

| State | When | What shows |
|---|---|---|
| No plays at all | New account | Title, then "Play something and your stats start here." No chips, no zero-filled charts. Home card hidden. |
| Early data | Fewer than 7 days of history | A note card under the range row: "Your history starts on Dec 5", one line on why, and the import state ("Spotify history: waiting for the export" / "imported to Dec 4, 2026"). Totals and top lists show as normal. No comparison line. Clock, streaks, records, new to you and Wrapped are replaced by one line: "Streaks, trends and Wrapped appear once there is a week of listening." |
| Range before the history | e.g. November 2026 before the import | The dates, a flat activity strip, "Nothing from November yet", one sentence saying Stereo started counting on Dec 5 and older listening comes from the Spotify history, the import state, and two actions: **Show all time** and "Jump to Dec 5". |
| Range with history but no plays | A quiet week | "No listening in this range." and **Show all time**. |
| Service unreachable, bundle on disk | Offline | The cached page with "Updated 2 h ago · offline". |
| Service unreachable, nothing cached | First open while offline | "Stats need a connection the first time." **Try again**. |
| Section without enough data | e.g. skips before app events | The section is left out, not shown empty. |

## 6. Wrapped

A full-screen, swipeable card sequence for a calendar year, built from `GET /v1/wrapped/{year}`. The server
returns ordered cards as data (`type` plus values); the apps own the drawing. A card whose data is missing is
left out of the deck by the server, so short years still play.

- **Yearly**: available from Dec 1 for the current year (figures keep updating until Jan 1, then freeze), and for
  every past year with at least 500 counted plays. 2026 will be almost entirely Spotify data plus December.
- **Monthly recap**: the same player with four cards (minutes, top artists, top songs, summary), for any finished
  month, opened from the month's Stats page. No notifications and no scheduled prompts.
- **Player**: segmented progress bar on top, tap right/left or swipe to move, hold to pause, close button,
  auto-advance after 8 s (off when the system "reduce motion" setting is on; then also no count-up animation).
  Desktop: the card sits centred over a scrim (420 × 780), arrow keys and side buttons move, Esc closes.
- **Style**: black ground, accent for the one number or word that matters per card, type up to 88 px / 800. No
  gradients except the cover placeholders.

Cards, in order:

| # | Card | Content |
|---|---|---|
| 1 | Opening | "2026", the wordmark, "Your year in Stereo" |
| 2 | Minutes | Total minutes, the same in days and hours, plays, month-by-month bars with the biggest month marked |
| 3 | Top artist | Photo, plays, hours, "Number one in N of 12 months", then ranks 2 to 5 |
| 4 | Top songs | Top 5 with covers and plays; a line about the number one ("31 of those in March") |
| 5 | Top albums | Top 5 covers as a grid, plays each |
| 6 | Genres and decades | Top 5 genres as bars, "Your year sounded like 2014" (most-played release year) |
| 7 | Listening clock | The heatmap, a one-line read ("Mornings are yours"), busiest hour, busiest weekday, latest night |
| 8 | Streaks and records | Longest streak with dates, biggest day, most replayed song in a day |
| 9 | Discoveries | Number of new artists, the one that stuck (most plays among them), first play date; "Comeback" artist when there is one |
| 10 | How you listen | Finished vs skipped, shuffle share, phone vs desktop, offline share (only from app-event data) |
| 11 | Summary | Top album cover, top 5 artists, top 5 songs, minutes, top genre, wordmark and year. This is the share image |

**Share images** are cheap and in scope for the Wrapped phase: each card can be shared, the summary is the main
one. The app draws the same card off-screen at 1080 × 1920 and hands a PNG to the system (Android: Compose
`GraphicsLayer` to bitmap, share sheet via a FileProvider; Linux: render the widget to a texture, "Save image…"
and "Copy image"). Nothing is uploaded.

## 7. What goes into design.md when this ships

Under "One app, two builds": Stats lives in Home (card, icon, Ctrl+I); the range chips and their meanings; the
30-second play rule; primary-artist credit; play events and the outbox (time of play, client names); the two
data tones; the wording list in 5.3; Wrapped player behaviour. Under "Layout": no change to the five
destinations.

## 8. Build plan

Each phase ships on both apps together.

**Phase 1: the log and the page (all ranges from Dec 5).**
1. `stats/` service: schema, auth, `POST /v1/plays`, library mirror, `coverage`, `summary` (totals, activity,
   top 5 lists, genres, decades), `top/*`. Tests in the `python:3.12-slim` container like radio's.
2. Deploy on the cluster (Flux app, PVC, ingress path, SOPS token). Confirm the PVC is picked up by the nightly
   local-path backup.
3. Navidrome backfill import, run once at launch; check totals against `annotation` (83 plays on Dec 7, more by
   then).
4. Apps: play events through the shared outbox (with the scrobble retry queue), offline included. Acceptance:
   play three songs in airplane mode, reconnect an hour later, and see them on the right hour of the right day.
5. Apps: Home card and icon, Stats page with the sections above, range chips and picker, top-list detail, the
   empty and early states, cached summary.

**Phase 2: the rest of the stats and offline reading.** Listening clock, streaks, records, most replayed, on
repeat, skips, how you listen, new to you (hidden until history exists), rank changes, `bundle` and the offline
cache with unsynced-play overlay, `item/*`.

**Phase 3: Spotify import.** Independent of Phase 2; start when the export arrives. Importer, matcher, review
list, re-match on library refresh, "Not in library" rows, import state in `coverage`. Acceptance: top-200 review
done, a known month (November 2026) checked against the Spotify app's own recap or his memory of it.

**Phase 4: Wrapped.** `wrapped` endpoints, the card player on both apps, monthly recap, share images.

Risks to watch: device clocks that are wrong while offline (accepted as given; no fix proposed); Navidrome song
ids changing in a future migration (the snapshot and `track_alias` absorb it); a retag splitting one artist into
two `norm` values (fix by merging rows; an admin merge call is a small later addition).

## 9. Open questions for the owner

1. **Where the service runs.** Recommended: the cluster, next to Navidrome, because it is always on and backed up.
   The alternative is adding it to stereo-radio on its host: less to deploy, but history then lives on an
   un-backed-up desktop.
2. **Songs from Spotify that are not in the library.** Recommended: keep them in the stats, marked "Not in
   library", and use them as a wishlist. The alternative is to drop them, which makes old years look thinner
   than they were.
3. **Featured artists.** Recommended: a play counts only for the main artist, in line with how he wants featured
   artists grouped. The alternative credits every listed artist, which Spotify's history cannot do.
