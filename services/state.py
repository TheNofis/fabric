"""State base classes: State, PollingState and the script-backed JsonState."""

from __future__ import annotations

import json
import os
import signal
import sys
from pathlib import Path
from typing import Any, Callable

from gi.repository import Gio, GLib

from services import mock
from services.paths import ROOT


def backup_broken(path: Path) -> None:
    backup = path.with_suffix(".broken.json")
    index = 1
    while backup.exists():
        backup = path.with_suffix(f".broken.{index}.json")
        index += 1
    path.replace(backup)


def parse_json(value: str, fallback: Any) -> Any:
    try:
        data = json.loads(value)
        return data if isinstance(data, dict) else fallback
    except (TypeError, ValueError, RecursionError):
        return fallback


class State:
    """Observable value: a subscriber gets the current value, then every change.

    Every data source extends this and only decides *when* to call emit().
    """

    def __init__(self, default: Any = None):
        self.value = default
        self.callbacks: list[Callable[[Any], None]] = []

    def subscribe(self, callback: Callable[[Any], None]) -> None:
        self.callbacks.append(callback)
        callback(self.value)

    def emit(self, value: Any) -> None:
        if value == self.value:
            return
        self.value = value
        for callback in self.callbacks:
            callback(value)


class PollingState(State):
    """State refreshed by a GLib timer: subclasses set `interval` in SECONDS and implement read().

    timeout_add_seconds: GLib fires all second-granular timers together, one wakeup for every poller.
    """

    interval = 1

    def __init__(self, default: Any = None, poll: bool = True):
        super().__init__(default)
        self.tick()
        if poll and not mock.ENABLED:
            GLib.timeout_add_seconds(self.interval, self.tick)

    def read(self) -> Any:
        raise NotImplementedError

    def tick(self) -> bool:
        self.emit(self.read())
        return True


class JsonState(State):
    """Line-delimited JSON from a long-running script.

    The script runs in its own process group (setsid) so the whole pipeline,
    including `pactl subscribe`, is killed on stop. FABRIC_SCRIPT marks the
    whole tree so launch.sh can kill what a crashed instance left behind. stderr
    is discarded: an unread stderr pipe fills up and freezes the script. The
    script is respawned when it exits (pipewire restart, ...).
    """

    instances: list[JsonState] = []

    def __init__(self, script: Path, default: Any, autostart: bool = True):
        super().__init__(default)
        self.script = str(script)
        self.process: Gio.Subprocess | None = None
        self.running = False
        self.respawn = 0
        JsonState.instances.append(self)
        if autostart:
            self.start()

    def start(self) -> None:
        if self.running:
            return
        self.running = True
        if mock.ENABLED:
            self.emit(mock.json_for(self.script))
            return
        self._spawn()

    def stop(self) -> None:
        self.running = False
        if self.respawn:
            GLib.source_remove(self.respawn)
            self.respawn = 0
        if self.process and (pid := self.process.get_identifier()):
            try:
                os.killpg(int(pid), signal.SIGTERM)
            except (ProcessLookupError, PermissionError):
                pass
        self.process = None

    @classmethod
    def stop_all(cls) -> None:
        for state in cls.instances:
            state.stop()

    def _spawn(self) -> bool:
        self.respawn = 0
        if not self.running:
            return False
        try:
            process = Gio.Subprocess.new(
                ["env", f"FABRIC_SCRIPT={ROOT}", "setsid", self.script],
                Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_SILENCE,
            )
        except GLib.Error as error:  # env/setsid missing: nothing a respawn would fix
            print(f"{self.script}: {error.message}", file=sys.stderr)
            self.running = False
            return False
        self.process = process
        stream = Gio.DataInputStream(base_stream=process.get_stdout_pipe(), close_base_stream=True)
        stream.read_line_async(GLib.PRIORITY_DEFAULT, None, self._line, process)
        return False

    def _line(self, stream: Gio.DataInputStream, result: Gio.AsyncResult, process: Gio.Subprocess) -> None:
        try:
            line, _ = stream.read_line_finish(result)
        except GLib.Error:
            line = None
        if process is not self.process:
            stream.close()  # stale reader of a stopped process (GSubprocess reaps it)
            return
        if line is None:
            stream.close()
            self.process = None
            if self.running:
                self.respawn = GLib.timeout_add_seconds(2, self._spawn)
            return
        self._changed(line.decode(errors="replace"))
        stream.read_line_async(GLib.PRIORITY_DEFAULT, None, self._line, process)

    def _changed(self, raw: str) -> None:
        self.emit(parse_json(raw, self.value))


def check() -> None:
    assert parse_json('{"ok": true}', {}) == {"ok": True}
    assert parse_json("broken", {"ok": False}) == {"ok": False}
    assert parse_json("null", {"ok": False}) == {"ok": False}
    seen: list[Any] = []
    state = State(1)
    state.subscribe(seen.append)
    state.emit(1)
    state.emit(2)
    assert seen == [1, 2]
