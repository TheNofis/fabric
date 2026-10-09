"""Dayline (Super+C): calendar notes; a timed note becomes a notification when it is due.

    times.py   typed times, stepping, recurrence, day names: plain Python, no GTK
    store.py   Note and Notes, the notes.json store
    icloud.py  two-way iCloud Reminders sync and the `login` command
    window.py  the panel
"""

from __future__ import annotations

from datetime import date, datetime, timedelta

from fabric import Application

from modules.base import Module
from modules.dayline import store, times
from modules.dayline.store import Notes
from modules.dayline.times import parse_time
from modules.dayline.window import DaylineWindow
from services import mock
from shared.widgets import run


def notify(title: str, body: str) -> None:
    run("notify-send", "-a", "Dayline", "-i", "x-office-calendar", title, body)


def remind(notes: Notes, now: datetime) -> None:
    for note in notes.due(now):
        # a reminder missed while the shell was off still shows, unless it is stale
        if now - note.when < timedelta(hours=12):
            notify(note.text, f"{note.time} · {times.relative(date.fromisoformat(note.day), now.date())}")


def add(notes: Notes, text: str, day: str = "", time: str = "") -> str:
    """A note from outside (dayline-mcp.py over D-Bus); bad input raises, the caller sees the message."""
    text = text.strip()
    if not text:
        raise ValueError("empty text")
    parsed = parse_time(time)
    if parsed is None:
        raise ValueError(f"bad time {time!r}, want HH:MM")
    if parsed and not day:
        raise ValueError("a time needs a day")
    notes.add(date.fromisoformat(day) if day else None, parsed, text)
    return f"added: {text}" + (f" on {day}" if day else "") + (f" at {parsed}" if parsed else "")


class Dayline(Module):
    name = "dayline"
    action = "toggle-dayline"

    def build(self) -> list[DaylineWindow]:
        self.notes = Notes()
        self.window = DaylineWindow(self.shell.monitors[0], self.shell.clock, self.notes)
        self.shell.clock.subscribe(lambda now: remind(self.notes, now))
        Application.action("dayline-add")(lambda text, day="", time="": add(self.notes, text, day, time))
        if not mock.ENABLED:
            # imported here: `python -m modules.dayline.icloud login` then loads icloud.py once
            from modules.dayline.icloud import Sync

            sync = Sync(self.notes, notify)
            self.window.connect("show", lambda *_: sync.run())  # fresh from iCloud whenever the panel opens
        return [self.window]

    @staticmethod
    def check() -> None:
        from modules.dayline import icloud

        times.check()
        store.check()
        icloud.check()
        import tempfile
        from pathlib import Path

        notes = Notes(Path(tempfile.mkdtemp()) / "notes.json")
        assert add(notes, " Call mom ", "2026-10-10", "9") == "added: Call mom on 2026-10-10 at 09:00"
        assert add(notes, "Someday") == "added: Someday"
        for bad in (("", "", ""), ("x", "2026-13-01", ""), ("x", "", "10:00"), ("x", "2026-10-10", "25:00")):
            try:
                add(notes, *bad)
                raise AssertionError(bad)
            except ValueError:
                pass
        assert [(n.day, n.time, n.text) for n in notes.all] == [("", "", "Someday"), ("2026-10-10", "09:00", "Call mom")]
