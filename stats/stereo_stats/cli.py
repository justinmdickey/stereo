"""Backfill tools: `python -m stereo_stats <command>` (run inside the pod, or anywhere with the db path).

  import navidrome --nd-db COPY --user NAME   scrobbles + track metadata from a COPY of navidrome.db (read-only)
  import spotify PATH --user NAME [--nd-db COPY]   Extended Streaming History zip, folder or JSON file
  rematch                                     re-run matching for Spotify-only tracks
"""

from __future__ import annotations

import argparse
import json
import sys

from . import db, navidrome, spotify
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
    a = p.parse_args(argv)

    cfg = load_settings(require_token=False)
    path = a.db or cfg.db_path
    db.init(path)
    c = db.connect(path)
    if a.cmd == "rematch":
        c.execute("BEGIN")
        out = spotify.rematch(c)
        c.execute("COMMIT")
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
