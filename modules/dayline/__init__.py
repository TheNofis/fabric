"""Dayline (Super+C): calendar notes; a timed note becomes a notification when it is due.

    api.py     the `dayline` D-Bus action behind dayline-mcp.py
    times.py   typed times, stepping, recurrence: plain Python, no GTK
    store.py   Note and Notes, the notes.json store
    icloud.py  two-way iCloud Reminders sync and the `login` command
    window.py  the panel
"""

from __future__ import annotations

import json
import sys
from datetime import date, datetime, timedelta

from fabric import Application

from modules.base import Module
from modules.dayline import api, store, times
from modules.dayline.store import Note, Notes, up_next
from modules.dayline.window import DaylineWindow
from services import mock
from services.launcher import TERMINAL
from services.paths import ROOT
from services.proc import notify as send_notification, open_terminal
from shared.widgets import relative


def notify(title: str, body: str) -> None:
    send_notification("Dayline", title, body, icon="x-office-calendar")


def remind(notes: Notes, now: datetime) -> None:
    for note in notes.due(now):
        # a reminder missed while the shell was off still shows, unless it is stale
        if now - note.when < timedelta(hours=12):
            notify(note.text, f"{note.time} · {relative(date.fromisoformat(note.day), now.date())}")


class Dayline(Module):
    name = "dayline"
    action = "toggle-dayline"

    def build(self) -> list[DaylineWindow]:
        self.notes = Notes()
        self.window = DaylineWindow(self.shell.monitors[0], self.shell.clock, self.notes)
        self.shell.clock.subscribe(lambda now: remind(self.notes, now))
        Application.action("dayline")(self.call)
        if not mock.ENABLED:
            # imported here: `python -m modules.dayline.icloud login` then loads icloud.py once
            from modules.dayline.icloud import Sync

            self.sync = Sync(self.notes, self.login_needed)
            self.window.icloud_login.connect("clicked", lambda *_: self.open_login())
            self.window.connect("show", lambda *_: self.sync.run())  # fresh from iCloud whenever the panel opens
        return [self.window]

    def login_needed(self, needed: bool) -> None:
        self.window.icloud_login.set_visible(needed)
        if needed:
            send_notification(
                "Dayline",
                "iCloud sign-in required",
                "Sign in to resume syncing Reminders.",
                icon="x-office-calendar",
                actions={"sign-in": "Sign in to iCloud"},
                on_action=lambda action: action == "sign-in" and self.open_login(),
            )

    def open_login(self) -> None:
        button = self.window.icloud_login
        if not button.get_visible() or not button.get_sensitive():
            return
        button.set_sensitive(False)
        self.window.hide()  # release the keyboard before the terminal opens

        def closed(_ok: bool) -> None:
            button.set_sensitive(True)
            self.sync.run()

        open_terminal(
            TERMINAL,
            "Dayline iCloud Login",
            'cd "$1" && "$2" -m modules.dayline.icloud login --saved || { printf "\nPress Enter to close. "; read -r _; }',
            ["dayline-login", str(ROOT), sys.executable],
            closed,
        )

    def up_next(self, now: datetime) -> list[Note]:
        """What is coming and what was missed, for the calendar's Up next."""
        return up_next(self.notes.value, now)

    def call(self, command: str, args: str = "{}") -> str:
        """dayline-mcp.py: JSON in, {"result"} or {"error"} out (fabric reports a raised exception as success)."""
        try:
            return json.dumps({"result": api.call(self.notes, command, json.loads(args))}, ensure_ascii=False)
        except (ValueError, TypeError, RecursionError, OSError, OverflowError) as error:
            return json.dumps({"error": str(error)}, ensure_ascii=False)

    @staticmethod
    def check() -> None:
        from modules.dayline import icloud

        times.check()
        store.check()
        icloud.check()
        api.check()
