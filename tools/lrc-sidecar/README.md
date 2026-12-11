# lrc-sidecar

Nightly job that saves synced lyrics from LRCLIB as `<track>.lrc` beside each audio file, so Navidrome
(and so both Stereo apps) and Jellyfin can serve lyrics offline. It is the only part of the lyrics feature
that writes to the music library, so it is deliberately conservative. Runs on VM 113 (Python 3.13 + mutagen).

## Behaviour

- Tracks come from Lidarr's SQLite DB, opened read-only (`TrackFiles` + `Tracks` + `Albums` + `ArtistMetadata`:
  path, title, artist, album, duration). The disk is never walked. Paths map `/library/music` to `/mnt/media/music`.
  Files that Lidarr maps to more than one track are skipped (ambiguous title).
- Skipped: a `.lrc` already exists beside the file; the file has embedded lyrics (ID3 USLT/SYLT, Vorbis
  LYRICS/UNSYNCEDLYRICS, MP4 lyr; read with mutagen, tags only); LRCLIB says instrumental.
- Lookup follows docs/design.md "Lyrics (shared)": `/api/get` (title, artist, album, whole-second duration),
  then `/api/search` keeping hits with the same normalised title and a duration within 5 s, preferring synced,
  then the closest duration. Stricter than the apps because this writes to disk: a `/api/get` hit more than 5 s
  off in length is rejected, and search hits must also have a matching artist (substring either way). Duration is
  the file's real length (mutagen), falling back to Lidarr's.
- Only synced lyrics are written. Plain lyrics are skipped (recorded `plain_only`, retried in 30 days) unless
  `--include-plain`, which writes them as a timestamp-free `.lrc`.
- Writes: UTF-8, temp file in the same directory then `link()` into place (never overwrites an existing file,
  leaves no temp file), mode = the directory's mode with exec/special bits dropped (e.g. 644), owner/group of the
  directory when permitted. Audio files are never opened for writing.
- Politeness: User-Agent `Stereo lrc-sidecar (https://github.com/justinmdickey/stereo)`, 15 s timeout, one request
  per second (`--delay`), at most 400 requests per run (`--max-requests`; `/get` and `/search` each count).
  `--limit N` caps tracks looked up.
- State: `~/.lrc-sidecar/state.db` (SQLite). `written`/`instrumental`/`embedded`: never looked up again unless the
  audio file's mtime or size changes. `notfound`/`plain_only`: retry after 30 days. `error` (timeout, 5xx,
  write failure): retried next run. A track deferred by the request cap is not recorded, so the next night
  continues. Steady state is a stat per track plus a SQLite lookup.
- `flock` on `~/.lrc-sidecar/lrc-sidecar.lock`: a second run exits quietly.
- `--dry-run` (default) still queries LRCLIB but writes nothing: no `.lrc`, no state, no state directory.
  Because it records nothing, repeated dry-runs look at the same first tracks.
- Last line of every run: `SUMMARY mode=... tracks=... written=... notfound=... errors=... requests_left=...`.

## Navidrome behaviour (checked against Navidrome master source, `model/lyrics_parse.go`, `lyrics_lrc.go`)

- Sidecars with the track's base name are read from the same folder; the default priority is
  `.ttml,.yaml,.yml,.elrc,.lrc,.srt,.txt,embedded`. `.lrc` sidecars exist since ~0.56.
- An `.lrc` with no timestamps is accepted: the LRC parser sets `synced = (a line starts with [mm:ss])`, otherwise
  it returns the lines as unsynced lyrics. So `--include-plain` works, but a plain `.lrc` blocks a later synced
  upgrade (we never overwrite), which is why it is off by default.
- The Navidrome web UI does not show sidecar lyrics (issue #4148); OpenSubsonic clients (Stereo, Feishin) do via
  `getLyricsBySongId`. The deployed Navidrome version was not checked; sidecar scanning needs a rescan
  (or the next scan) to pick up new files.

## Setup (VM 113)

mutagen is installed system-wide on VM 113 (1.48.1). Otherwise `python3 -m venv ~/lrc-sidecar/venv && ~/lrc-sidecar/venv/bin/pip install mutagen`
and use that interpreter in the crontab.

```
# review first:  python3 lrc_sidecar.py --dry-run --limit 20
# proposed crontab for justin (NOT installed), nightly after the AudioMuse 04:00 analysis:
40 4 * * * /usr/bin/python3 /home/justin/bin/lrc_sidecar.py --apply >> /home/justin/.lrc-sidecar/run.log 2>&1
```

`--apply --limit 50` is a good first real run. Trigger a Navidrome rescan afterwards.

## Tests

`python3 -m pytest tools/lrc-sidecar/tests` (needs pytest and mutagen; a venv is fine). Uses a fake Lidarr
DB and a local fake LRCLIB server; covers skip rules, atomic non-overwriting write, state/retry logic, request cap,
read-only DB and the lock.
