"""Processes from the GTK loop: fire and forget (run), or read the output without blocking (capture); the clipboard."""

from __future__ import annotations

import sys
from collections.abc import Callable
from typing import Any

from gi.repository import Gio, GLib

from services import mock


def run(*args: str) -> None:
    if mock.ENABLED:
        return
    # GLib double-forks without DO_NOT_REAP_CHILD, so no zombies are left behind.
    try:
        GLib.spawn_async(
            list(args),
            flags=GLib.SpawnFlags.SEARCH_PATH
            | GLib.SpawnFlags.STDOUT_TO_DEV_NULL
            | GLib.SpawnFlags.STDERR_TO_DEV_NULL,
            # PyGObject's override adds CHILD_INHERITS_* unless these are truthy,
            # which clashes with *_TO_DEV_NULL and fails an assertion.
            standard_output=True,
            standard_error=True,
        )
    except GLib.Error as error:
        print(f"run {args[0]}: {error.message}", file=sys.stderr)


def capture(args: list[str], done: Callable[[bool, str, str], Any]) -> None:
    """Run a command without blocking the loop; done(ok, stdout, stderr), (False, "", "") if it can't start."""
    try:
        process = Gio.Subprocess.new(args, Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_PIPE)
    except GLib.Error:
        done(False, "", "")
        return

    def finish(process: Gio.Subprocess, result: Gio.AsyncResult) -> None:
        try:
            _, out, err = process.communicate_utf8_finish(result)
        except GLib.Error:
            out = err = ""
        done(process.get_successful(), out or "", err or "")

    process.communicate_utf8_async(None, None, finish)


def copy_text(value: str, *, sensitive: bool = False) -> None:
    """A layer surface rarely holds the keyboard serial GTK needs to own the Wayland selection; wl-copy does."""
    if mock.ENABLED:
        return
    try:
        if sensitive:
            process = Gio.Subprocess.new(["wl-copy", "--sensitive"], Gio.SubprocessFlags.STDIN_PIPE)
            process.communicate_utf8_async(value, None, None)
            return
        Gio.Subprocess.new(["wl-copy", "--", value], Gio.SubprocessFlags.NONE)
    except GLib.Error as error:
        print(f"copy: {error.message}", file=sys.stderr)


def notify(app: str, title: str, body: str, *, icon: str = "", actions: dict[str, str] | None = None,
           on_action: Callable[[str], Any] | None = None) -> None:
    """Send a desktop notification via notify-send without blocking the GTK loop."""
    if mock.ENABLED:
        return
    args = ["notify-send", "-a", app]
    if icon:
        args += ["-i", icon]
    for action_id, label in (actions or {}).items():
        args += ["-A", f"{action_id}={label}"]
    args += [title, body]
    if actions and on_action:
        capture(args, lambda ok, out, _err: ok and on_action(out.strip()))
    else:
        run(*args)


def open_terminal(terminal: str, title: str, command: str, extra_args: list[str] | None = None,
                  done: Callable[[bool], Any] | None = None) -> None:
    """Launch `command` inside `terminal` without blocking the GTK loop."""
    if mock.ENABLED:
        if done:
            done(True)
        return
    args = [terminal, "-t", title, "-e", "sh", "-c", command, *(extra_args or ())]
    if done:
        capture(args, lambda ok, _out, _err: done(ok))
    else:
        run(*args)
