#!/usr/bin/env python3
"""A fake Lidarr (invented artists, no key checks) for the Requests feature.

    python3 mock_lidarr.py [port]      # default 4598

The API logic lives in radio/tests/mock_lidarr.py (shared with the radio tests). Extra dev routes:
    GET /dev/finish?album=salt_lines   the download finished: files appear, the queue entry goes
    GET /dev/state                     what the mock holds, for assertions
Normally started by run_radio_mock.py, which also runs the real stereo-radio against it.
"""

from __future__ import annotations

import json
import os
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "radio"))
from tests.mock_lidarr import MockLidarr, seed_demo  # noqa: E402


def make_handler(lid: MockLidarr):
    class H(BaseHTTPRequestHandler):
        def log_message(self, *a):  # quiet
            pass

        def _send(self, status: int, body) -> None:
            data = json.dumps(body).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def _go(self, method: str) -> None:
            u = urlparse(self.path)
            if u.path == "/dev/finish":
                key = parse_qs(u.query)["album"][0]
                lid.set_files(key)
                lid.queue[:] = [q for q in lid.queue if q["albumId"] != lid.album_by_key(key)["id"]]
                return self._send(200, {"ok": True})
            if u.path == "/dev/state":
                return self._send(200, {"albums": [{k: v for k, v in a.items() if k != "artist"} for a in lid.albums.values()], "queue": lid.queue, "calls": lid.calls[-40:]})
            n = int(self.headers.get("Content-Length") or 0)
            body = json.loads(self.rfile.read(n)) if n else None
            status, out = lid.handle(method, self.path, body)
            self._send(status, out)

        def do_GET(self): self._go("GET")
        def do_POST(self): self._go("POST")
        def do_PUT(self): self._go("PUT")
        def do_DELETE(self): self._go("DELETE")

    return H


def serve(lid: MockLidarr, port: int) -> ThreadingHTTPServer:
    return ThreadingHTTPServer(("127.0.0.1", port), make_handler(lid))


if __name__ == "__main__":
    lid = MockLidarr()
    seed_demo(lid)
    serve(lid, int(sys.argv[1]) if len(sys.argv) > 1 else 4598).serve_forever()
