"""Plays left out of every stat without deleting them: named batches of play ids (`play.hidden_batch`, applied in `db.reader`)."""

from __future__ import annotations

import sqlite3
from typing import Any


class BadIds(ValueError):
    pass


def hide(c: sqlite3.Connection, user: str, batch: str, ids: Any, dry_run: bool = False) -> dict[str, Any]:
    """All or nothing. A play that is hidden already keeps the batch it has, so running this twice changes nothing."""
    if not batch.strip():
        raise BadIds("the batch needs a name")
    if not isinstance(ids, list) or not all(type(i) is int and 0 < i < 1 << 63 for i in ids):
        raise BadIds("expected a JSON list of play ids (whole numbers)")
    # the list goes in before the transaction, so the write lock is held for the checks and one UPDATE only
    c.execute("CREATE TEMP TABLE hide_id (id INTEGER PRIMARY KEY)")
    try:
        c.execute("BEGIN")
        c.executemany("INSERT OR IGNORE INTO hide_id VALUES (?)", ((i,) for i in ids))
        c.execute("COMMIT")
        c.execute("BEGIN" if dry_run else "BEGIN IMMEDIATE")
        try:
            n = c.execute(
                "SELECT COUNT(*) ids, COUNT(p.id) found, TOTAL(p.user=?) own, TOTAL(p.hidden_batch=?) same, TOTAL(p.hidden_batch<>?) other"
                " FROM hide_id h LEFT JOIN play p ON p.id=h.id", (user, batch, batch),
            ).fetchone()
            missing, foreign = n["ids"] - n["found"], n["found"] - int(n["own"])
            if missing or foreign:
                raise BadIds(f"nothing changed: {missing} ids do not exist, {foreign} belong to another user")
            if not dry_run:
                c.execute("UPDATE play SET hidden_batch=? WHERE hidden_batch IS NULL AND id IN (SELECT id FROM hide_id)", (batch,))
            c.execute("COMMIT")
        except BaseException:
            c.execute("ROLLBACK")
            raise
    finally:
        c.execute("DROP TABLE hide_id")
    same, other = int(n["same"]), int(n["other"])
    return {"batch": batch, "dry_run": dry_run, "ids": n["ids"], "hidden": n["ids"] - same - other, "already_in_this_batch": same, "already_in_another_batch": other}


def unhide(c: sqlite3.Connection, batch: str, dry_run: bool = False) -> dict[str, Any]:
    if dry_run:
        n = c.execute("SELECT COUNT(*) FROM play WHERE hidden_batch=?", (batch,)).fetchone()[0]
    else:
        n = c.execute("UPDATE play SET hidden_batch=NULL WHERE hidden_batch=?", (batch,)).rowcount
    return {"batch": batch, "dry_run": dry_run, "shown": n}


def batches(c: sqlite3.Connection) -> list[dict[str, Any]]:
    return [dict(r) for r in c.execute(
        "SELECT hidden_batch batch, user, COUNT(*) plays, MIN(local_day) first_day, MAX(local_day) last_day FROM play"
        " WHERE hidden_batch IS NOT NULL GROUP BY 1, 2 ORDER BY 1, 2")]
