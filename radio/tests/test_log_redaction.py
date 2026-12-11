"""Access-log lines must not contain the Subsonic token/salt from the query string."""

import logging

from stereo_radio.main import _StripQueryFilter


def test_query_string_stripped():
    rec = logging.LogRecord("uvicorn.access", logging.INFO, __file__, 1, '%s - "%s %s HTTP/%s" %d',
                            ("1.2.3.4:5", "POST", "/v1/stations?u=a&s=salt&t=tok", "1.1", 200), None)
    assert _StripQueryFilter().filter(rec)
    msg = rec.getMessage()
    assert "/v1/stations" in msg and "tok" not in msg and "salt" not in msg


def test_filter_installed_on_access_logger():
    assert any(isinstance(f, _StripQueryFilter) for f in logging.getLogger("uvicorn.access").filters)
