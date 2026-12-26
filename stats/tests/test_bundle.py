"""The bundle has its own way to the numbers (bundle.py). `stats.summary` and `stats.top`, one range at a time, are the
reference: after every kind of change each range must say the same, whether it was kept or computed."""

import asyncio
import gzip
import json
import random
import sqlite3
from datetime import date

import httpx
import pytest

from stereo_stats import bundle, db, hidden, spotify, stats, store
from stereo_stats.app import create_app

from .conftest import AUTH, NOW, add_library, event, song

P = "/stereo-stats/v1"
TODAY = date(2026, 12, 7)
DAY = 86400


def invent(conn, n=2500, years=3, user="justin"):
    """Made-up listening: a few favourites, many songs heard once, Spotify first and Stereo at the end."""
    r = random.Random(3)
    add_library(conn, [song(f"s{i}", f"Song {i}", f"Artist {i % 23}", f"Album {i % 41}", year=1960 + i % 60 if i % 7 else None,
                            genres=[g for g in ("Rock", "Pop", "Jazz") if r.random() < 0.5]) for i in range(150)])
    tracks = [store.library_track(conn, f"s{i}") for i in range(150)]
    tracks += [store.find_or_create_track(conn, artist=f"Artist {i % 70}", artist_nd_id=None, title=f"Only {i}", album=f"Other {i % 90}" if i % 9 else None) for i in range(250)]
    conn.execute("BEGIN")
    for i in range(n):
        at = NOW - DAY - int((1 - i / n) * years * 365 * DAY)
        src = "spotify" if i < n * 0.9 else r.choice(["app", "app", "navidrome"])
        ms = r.choice([5000, 20000, 180000, 200000, 240000])
        tid = tracks[min(int(r.paretovariate(0.6)), 399)] if r.random() < 0.7 else r.choice(tracks)
        for k in range(3 if i % 400 == 0 else 1):
            store.insert_play(conn, user=user, track_id=tid, started_at=at + k * 600 + r.randrange(300), ms_played=ms, source=src, source_key=f"{src}:{i}:{k}", tz_offset_min=-300,
                              duration_ms=250000, end_reason=r.choice(["finished", "skipped"]), client=r.choice(["Stereo Android", "Stereo Linux"]),
                              context_type=r.choice(["album", "playlist", None]), shuffle=r.random() < 0.3, offline=r.random() < 0.1)
    conn.execute("COMMIT")


def without_clock(d):
    return {k: v for k, v in d.items() if k != "generated_at"}


def expect_same(settings, spotify_on=True, today=TODAY, user="justin"):
    c = db.reader(settings.db_path, spotify_on)
    try:
        etag, gz = bundle.build(c, user, today, spotify_on, settings.bundle_cache_path)
        got = json.loads(gzip.decompress(gz))
        assert got["etag"] == etag
        x = stats.Ctx(c, user, today)
        assert list(got["ranges"]) == bundle.ranges_for(x.first_day, today)
        for rng, said in got["ranges"].items():
            want = stats.summary(x, rng)
            want["top50"] = {k: stats.top(x, k, rng, "plays", 50)["items"] for k in ("songs", "artists", "albums", "genres")}
            assert without_clock(said) == without_clock(want), rng
        return got
    finally:
        c.close()


@pytest.fixture()
def made(monkeypatch):
    """The ranges that were computed, not taken from the kept ones."""
    seen = []
    real = bundle.finished_part
    monkeypatch.setattr(bundle, "finished_part", lambda x, lib, rng, *a: seen.append(rng) or real(x, lib, rng, *a))
    return seen


RUNNING = {"7d", "30d", "6m", "ytd", "all", "2026", "2026-12"}


@pytest.mark.parametrize("spotify_on", [True, False])
def test_same_numbers_after_every_kind_of_change(conn, settings, made, spotify_on):
    invent(conn)
    before = expect_same(settings, spotify_on)
    assert len(made) == len(before["ranges"]) and before["ranges"]["all"]["totals"]["plays"] > 100

    def again():
        made.clear()
        expect_same(settings, spotify_on)
        assert len(made) == len(set(made))
        return set(made)

    def play(key, at, tid=1, source="app"):
        assert store.insert_play(conn, user="justin", track_id=tid, started_at=at, ms_played=200000, source=source, source_key=key, tz_offset_min=-300) == "added"

    assert again() == RUNNING  # nothing changed: only what is still running
    play("today", NOW - 3600)
    assert again() == RUNNING
    new = store.find_or_create_track(conn, artist="Never Heard", artist_nd_id=None, title="Brand New", album=None)
    play("today-new", NOW - 1800, new)
    assert again() == RUNNING
    play("late", NOW - 40 * DAY)  # an offline play that arrives late: its month and what comes after
    assert again() == RUNNING | {"2026-10", "2026-11"}
    ids = [r["id"] for r in conn.execute("SELECT id FROM play WHERE local_day LIKE '2026-10%' AND source='app' LIMIT 5")]
    hidden.hide(conn, "justin", "b", ids)
    assert ids and again() == RUNNING | {"2026-10", "2026-11"}
    hidden.unhide(conn, "b")
    assert again() == RUNNING | {"2026-10", "2026-11"}
    conn.execute("UPDATE track SET nd_id='adopted', genres='[\"Folk\"]', year=1971 WHERE id=(SELECT track_id FROM play WHERE source='app' AND local_day LIKE '2026-10%' LIMIT 1)")
    assert "2026-10" in again()
    one = conn.execute("SELECT id, track_id FROM play WHERE local_day<'2026-11' AND source='app' LIMIT 1").fetchone()
    store.merge_track(conn, one["track_id"], 2 if one["track_id"] != 2 else 3)
    again()
    conn.execute("DELETE FROM play WHERE id=(SELECT MIN(id) FROM play)")  # what de-dup does
    again()


def test_a_new_name_reaches_only_the_months_that_show_it(conn, settings, made):
    invent(conn)
    expect_same(settings)
    tid = store.find_or_create_track(conn, artist="Once", artist_nd_id=None, title="Heard Once", album="Single")
    store.insert_play(conn, user="justin", track_id=tid, started_at=NOW - 400 * DAY, ms_played=200000, source="spotify", source_key="once", tz_offset_min=-300)
    expect_same(settings)
    made.clear()
    conn.execute("UPDATE artist SET nd_id='ar-once' WHERE name='Once'")
    expect_same(settings)
    assert set(made) == RUNNING | {"2025", "2025-11"}


def test_next_day_next_month_and_no_plays(conn, settings):
    expect_same(settings)
    invent(conn, 600, 2)
    for today in (TODAY, date(2026, 12, 8), date(2027, 1, 1), date(2027, 2, 3)):
        expect_same(settings, True, today)
        expect_same(settings, False, today)
    expect_same(settings, user="anna")


def test_damaged_or_unwritable_cache_is_only_slower(conn, settings, tmp_path):
    invent(conn, 300, 1)
    with open(settings.bundle_cache_path, "wb") as f:
        f.write(b"not a database" * 500)
    expect_same(settings)
    c = sqlite3.connect(settings.bundle_cache_path)
    assert c.execute("SELECT COUNT(*) FROM kept").fetchone()[0] > 5
    c.execute("UPDATE kept SET body=x'00'")
    c.commit()
    c.close()
    expect_same(settings)
    c = db.reader(settings.db_path)
    assert bundle.build(c, "justin", TODAY, True, str(tmp_path / "no" / "such" / "dir" / "x.db"))[1]
    c.close()


def test_most_skipped_song_is_listed(conn, settings):
    """`HAVING skipped>0` looked at one row of the song, not at the sum."""
    tid = store.find_or_create_track(conn, artist="A", artist_nd_id=None, title="T", album=None)
    for i, (ms, why) in enumerate([(5000, "skipped"), (5000, "skipped"), (200000, "finished")]):
        store.insert_play(conn, user="justin", track_id=tid, started_at=NOW - 9000 + i * 1000, ms_played=ms, source="app", source_key=f"k{i}", tz_offset_min=-300, end_reason=why)
        c = db.reader(settings.db_path)
        assert stats.summary(stats.Ctx(c, "justin", TODAY), "7d")["skips"]["most_skipped"][0]["skipped"] == min(i + 1, 2)
        c.close()


# ---------- the endpoint ----------


def test_plain_and_gzipped(client, conn):
    client.post(f"{P}/plays", params=AUTH, json=[event("a")]) if not add_library(conn, [song("s1", "A", "B", "C")]) else None
    z = client.get(f"{P}/stats/bundle", params=AUTH)
    plain = client.get(f"{P}/stats/bundle", params=AUTH, headers={"Accept-Encoding": "identity"})
    assert z.headers["content-encoding"] == "gzip" and "content-encoding" not in plain.headers
    assert z.json() == plain.json() and z.headers["etag"] == f'"{z.json()["etag"]}"'


def test_built_once_for_many_and_kept_for_a_client_that_gave_up(conn, settings, services, monkeypatch):
    invent(conn, 100, 1)
    calls = []
    real = bundle.build

    def slow(*a):
        import time
        calls.append(a[3])
        time.sleep(0.4)
        return real(*a)

    monkeypatch.setattr(bundle, "build", slow)
    app = create_app(settings, services, now=lambda: NOW)

    async def run():
        async with httpx.AsyncClient(transport=httpx.ASGITransport(app=app), base_url="http://t") as c:
            def ask(**kw):
                return asyncio.create_task(c.get(f"{P}/stats/bundle", params={**AUTH, **kw}))
            quitter, *others = [ask() for _ in range(5)]
            await asyncio.sleep(0.2)
            assert (await asyncio.wait_for(c.get("/stereo-stats/healthz"), 0.15)).status_code == 200  # alive while it computes
            quitter.cancel()
            got = await asyncio.gather(*others)
            assert {r.status_code for r in got} == {200} and len({r.text for r in got}) == 1
            alone = ask(spotify=0)
            await asyncio.sleep(0.2)
            alone.cancel()
            await asyncio.sleep(0.5)
            assert (await ask(spotify=0)).status_code == 200
    asyncio.run(run())
    assert calls == [True, False]
