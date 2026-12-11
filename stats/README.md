# stereo-stats

The play log and stats service for Stereo. Spec: `docs/stats-design.md` (authority). Python 3.12, FastAPI, SQLite.

    cd stats && python -m venv .venv && .venv/bin/pip install -r requirements-dev.txt && .venv/bin/python -m pytest -q tests
    STATS_TOKEN=dev DATA_DIR=/tmp/ss uvicorn --factory stereo_stats.app:create_app

Environment: `STATS_TOKEN` (required, Bearer for admin/import calls), `NAVIDROME_URL`, `DATA_DIR`, `STATS_TZ`, `BASE_PATH` (default `/stereo-stats`).

Backfill CLI (`python -m stereo_stats`, inside the pod or anywhere with the db path): `import navidrome --nd-db COPY --user NAME`,
`import spotify ZIP_OR_DIR --user NAME [--nd-db COPY]`, `rematch`. The Navidrome file is always a COPY, opened read-only.

## Differences from the design (all additive unless noted)

- `play.tz_offset_min`, `track_alias.meta` (the Spotify text, for re-matching), a `meta` table, `library_song.album_artist_id`, `import_run.report`.
- Fuzzy tiers 3 and 4 have a length guard (shorter/longer title >= 0.75) because `token_set_ratio` scores a subset title as 100.
- `offline_timestamp` is the START of the play (not `ts - ms_played`).
- De-dup applies across different sources only; two plays of the same source are never merged (a quick replay is two plays). Idempotency is `source_key`.
- A pin by hand moves the whole Spotify-only track (plays do not remember their Spotify uri); `undo` clears the pin flag only.
- Admin calls and the CSV import take the user as `?user=`; the app calls take `u/t/s`.
- Not built: the "Obsession" stat, the admin artist-merge call, `Streaming_History_Video` (ignored by design).
- Everything is served under `/stereo-stats` by the app itself, so the ingress needs no path rewrite.
