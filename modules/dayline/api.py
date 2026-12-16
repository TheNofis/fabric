"""Dayline for programs: the `dayline` D-Bus action (dayline-mcp.py) runs call(). Plain Python, no GTK.

Takes and returns JSON-able values; bad input raises ValueError with a message for the caller.
"""

from __future__ import annotations

from datetime import date
from typing import Any

from modules.dayline.store import Note, Notes
from modules.dayline.times import parse_time

PRIORITY = {"none": 0, "high": 1, "medium": 5, "low": 9}  # Apple's numbers


TASK_FIELDS = {"text", "day", "time", "desc", "priority", "flagged", "list"}
ARGUMENTS = {
    "lists": set(), "tasks": {"list", "from", "to", "include_done"},
    "add": TASK_FIELDS, "update": TASK_FIELDS | {"id"}, "done": {"id", "done"}, "delete": {"id"},
}


def list_title(notes: Notes, list_id: str) -> str:
    return next((title for id_, title, _ in notes.lists if id_ == list_id), "")


def list_id(notes: Notes, title: str) -> str:
    match = next((id_ for id_, name, _ in notes.lists if title.strip().lower() in (name.lower(), id_.lower())), None)
    if match is None:
        raise ValueError(f"no list {title!r}; lists: {', '.join(name for _, name, _ in notes.lists) or 'none (iCloud not synced yet)'}")
    return match


def shown(notes: Notes, note: Note) -> dict[str, Any]:
    out = {"id": note.id, "text": note.text, "day": note.day, "time": note.time, "list": list_title(notes, note.list_id),
           "desc": note.desc, "priority": next(k for k, v in PRIORITY.items() if v == note.priority) if note.priority in PRIORITY.values() else "none",
           "flagged": note.flagged, "done": note.done}
    return {k: v for k, v in out.items() if v not in ("", False, "none") or k in ("id", "text")}


def fields(notes: Notes, args: dict[str, Any], note: Note | None) -> tuple[date | None, str, str, dict[str, Any]]:
    """(day, time, text, other Note fields) from args over the note's current values."""
    text = args.get("text", note.text if note else "").strip()
    if not text:
        raise ValueError("empty text")
    day = args.get("day", note.day if note else "").strip()
    try:
        parsed_day = date.fromisoformat(day) if day else None
    except ValueError:
        raise ValueError(f"bad day {day!r}, want YYYY-MM-DD") from None
    time = parse_time(args.get("time", note.time if note else ""))
    if time is None:
        raise ValueError(f"bad time {args.get('time')!r}, want HH:MM")
    if time and not parsed_day:
        raise ValueError("a time needs a day")
    extra: dict[str, Any] = {}
    if "desc" in args:
        extra["desc"] = args["desc"]
    if "priority" in args:
        if args["priority"] not in PRIORITY:
            raise ValueError(f"bad priority {args['priority']!r}, want one of {', '.join(PRIORITY)}")
        extra["priority"] = PRIORITY[args["priority"]]
    if "flagged" in args:
        extra["flagged"] = args["flagged"]
    if args.get("list"):
        extra["list_id"] = list_id(notes, args["list"])
    return parsed_day, time, text, extra


def found(notes: Notes, args: dict[str, Any]) -> Note:
    note = notes.find(args.get("id", 0))
    if not note or note.deleted:
        raise ValueError(f"no task {args.get('id')!r}")
    return note


def call(notes: Notes, command: str, args: dict[str, Any]) -> Any:
    if not isinstance(args, dict):
        raise ValueError("arguments must be an object")
    for key, value in args.items():
        if key not in ARGUMENTS.get(command, ()):
            raise ValueError(f"unexpected argument {key!r} for {command}")
        if key in ("from", "to") and value is None:
            continue
        expected = int if key == "id" else bool if key in ("flagged", "done", "include_done") else str
        if type(value) is not expected:
            raise ValueError(f"{key} must be {expected.__name__}")
        if expected is str:
            value.encode("utf-8")
            if "\x00" in value:
                raise ValueError(f"invalid {key}")
    if command == "lists":
        return [title for _, title, _ in notes.lists]
    if command == "tasks":
        start, end = args.get("from") or "", args.get("to") or ""
        for bound in (start, end):
            if bound and date.fromisoformat(bound).isoformat() != bound:
                raise ValueError("want YYYY-MM-DD")
        only = list_id(notes, args["list"]) if args.get("list") else None
        return [shown(notes, note) for note in notes.value
                if (args.get("include_done") or not note.done) and (not only or note.list_id == only)
                and (not (start or end) or (note.day and note.day >= start and (not end or note.day <= end)))]
    if command == "add":
        day, time, text, extra = fields(notes, args, None)
        notes.add(day, time, text, **extra)
        return shown(notes, max(notes.all, key=lambda note: note.id))  # add() takes the next id
    if command == "update":
        note = found(notes, args)
        day, time, text, extra = fields(notes, args, note)
        notes.update(note.id, day, time, text, **extra)
        return shown(notes, notes.find(note.id))
    if command == "done":
        note = found(notes, args)
        if bool(note.done) != args.get("done", True):
            notes.toggle_done(note.id)
        return shown(notes, notes.find(note.id))
    if command == "delete":
        notes.delete(found(notes, args).id)
        return "deleted"
    raise ValueError(f"unknown command {command!r}")


def check() -> None:
    import tempfile
    from pathlib import Path

    notes = Notes(Path(tempfile.mkdtemp()) / "notes.json")
    notes.lists, notes.list = [["L1", "Personal", ""], ["L2", "Work", ""]], "L1"
    added = call(notes, "add", {"text": " Call mom ", "day": "2026-10-10", "time": "9", "priority": "high"})
    assert added == {"id": 1, "text": "Call mom", "day": "2026-10-10", "time": "09:00", "list": "Personal", "priority": "high"}
    assert call(notes, "add", {"text": "Deploy", "list": "work"})["list"] == "Work"
    assert call(notes, "update", {"id": 1, "time": "10:30", "flagged": True})["time"] == "10:30"
    assert [t["id"] for t in call(notes, "tasks", {"list": "Work"})] == [2]
    assert [t["id"] for t in call(notes, "tasks", {"from": "2026-10-10", "to": "2026-10-10"})] == [1]
    assert [t["id"] for t in call(notes, "tasks", {"from": None, "to": "2026-10-10"})] == [1]
    assert call(notes, "done", {"id": 1})["done"] and len(call(notes, "tasks", {})) == 1
    assert len(call(notes, "tasks", {"include_done": True})) == 2
    assert call(notes, "delete", {"id": 2}) == "deleted" and call(notes, "lists", {}) == ["Personal", "Work"]
    before = notes.path.read_bytes()
    for command, bad in (("delete", {"id": True}), ("done", {"id": 1, "don": "false"}), ("done", {"id": 1.0}), ("done", {"id": 1, "done": "false"}),
                         ("update", {"id": 1, "flagged": 1}), ("tasks", []), ("tasks", {"from": "yesterday"}),
                         ("add", {"text": None}), ("add", {"text": ""}), ("add", {"text": "x", "day": "2026-13-01"}), ("add", {"text": "x", "time": "10:00"}),
                         ("add", {"text": "x", "list": "Nope"}), ("add", {"text": "x", "priority": "urgent"}), ("update", {"id": 99}), ("x", {})):
        try:
            call(notes, command, bad)
            raise AssertionError(bad)
        except ValueError:
            pass
    assert notes.path.read_bytes() == before
