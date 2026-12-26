"""Backfill tools: `python -m stereo_stats <command>` (run inside the pod, or anywhere with the db path).

  import navidrome --nd-db COPY --user NAME   scrobbles + track metadata from a COPY of navidrome.db (read-only)
  import spotify PATH --user NAME [--nd-db COPY]   Extended Streaming History zip, folder or JSON file
  rematch                                     re-run matching for Spotify-only tracks
  hide --user NAME --batch NAME --ids FILE [--dry-run]   leave these plays (a JSON list of play ids, - for stdin) out of all stats
  unhide --batch NAME [--dry-run]             count them again
  hidden                                      the batches and how many plays each hides
"""

from __future__ import annotations

import argparse
import json
import sys

from . import db, hidden, navidrome, spotify
from .config import load_settings


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="stereo-stats")
    p.add_argument("--db", help="stats.db path (default: $DATA_DIR/stats.db)")
    sub = p.add_subparsers(dest="cmd", required=True)
    imp = sub.add_parser("import")
    isub = imp.add_subparsers(dest="source", required=True)
    n = isub.add_parser("navidrome")
    n.add_argument("--nd-db", required=True, help="path to a COPY of navidrome.db (opened read-only)")
    n.add_argument("--user", required=True)
    s = isub.add_parser("spotify")
    s.add_argument("path")
    s.add_argument("--user", required=True)
    s.add_argument("--nd-db", help="copy of navidrome.db: refresh the library mirror from its media_file first")
    sub.add_parser("rematch")
    h = sub.add_parser("hide")
    h.add_argument("--user", required=True)
    h.add_argument("--batch", required=True)
    h.add_argument("--ids", required=True, help="file with a JSON list of play ids, - for stdin")
    h.add_argument("--dry-run", action="store_true", help="check and count, change nothing")
    u = sub.add_parser("unhide")
    u.add_argument("--batch", required=True)
    u.add_argument("--dry-run", action="store_true")
    sub.add_parser("hidden")
    a = p.parse_args(argv)

    cfg = load_settings(require_token=False)
    path = a.db or cfg.db_path
    db.init(path)
    c = db.connect(path)
    if a.cmd == "rematch":
        c.execute("BEGIN")
        out = spotify.rematch(c)
        c.execute("COMMIT")
    elif a.cmd == "hide":
        try:
            if a.ids == "-":
                ids = json.load(sys.stdin)
            else:
                with open(a.ids, encoding="utf-8") as f:
                    ids = json.load(f)
            out = hidden.hide(c, a.user, a.batch, ids, a.dry_run)
        except (OSError, ValueError) as e:
            print(f"error: {e}", file=sys.stderr)
            return 1
    elif a.cmd == "unhide":
        out = hidden.unhide(c, a.batch, a.dry_run)
    elif a.cmd == "hidden":
        out = hidden.batches(c)
    elif a.source == "navidrome":
        nd = navidrome.open_copy(a.nd_db)
        try:
            lib = navidrome.load_library(nd, c)
            rows = navidrome.read_scrobbles(nd, a.user)
        finally:
            nd.close()
        out = navidrome.import_scrobbles(c, rows, a.user, cfg.tz)
        out["library_songs"] = lib
    else:
        lib = None
        if a.nd_db:
            nd = navidrome.open_copy(a.nd_db)
            try:
                lib = navidrome.load_library(nd, c)
            finally:
                nd.close()
        out = spotify.import_spotify(c, a.path, a.user, cfg.tz)
        if lib is not None:
            out["library_songs"] = lib
    print(json.dumps(out, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
