"""Hyprland IPC, in-process: requests on .socket.sock, events on .socket2.sock. No hyprctl per call.

ACTIVE is the session switch the X11/i3 code paths check: the shell runs on layer-shell under Hyprland.
"""

from __future__ import annotations

import json
import os
import socket
from collections.abc import Callable
from pathlib import Path
from typing import Any

from gi.repository import GLib

SIGNATURE = os.environ.get("HYPRLAND_INSTANCE_SIGNATURE", "")
ACTIVE = bool(SIGNATURE)
RUNTIME = Path(os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}"), "hypr", SIGNATURE)


def request(command: str) -> str:
    """One request per connection: Hyprland serves the socket synchronously and stalls on open ones."""
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
        sock.settimeout(1)
        sock.connect(str(RUNTIME / ".socket.sock"))
        sock.sendall(command.encode())
        chunks = []
        while chunk := sock.recv(65536):
            chunks.append(chunk)
    return b"".join(chunks).decode(errors="replace")


def query(what: str) -> Any:
    """j/<what> (monitors, workspaces, devices, clients) as JSON; None when Hyprland is unreachable."""
    try:
        return json.loads(request(f"j/{what}"))
    except (OSError, ValueError):
        return None


def dispatch(expression: str) -> None:
    """A Lua dispatcher call, as in `hyprctl dispatch 'hl.dsp.focus({ workspace = 2 })'` (0.56+)."""
    try:
        request(f"dispatch {expression}")
    except OSError:
        pass


def lua_string(value: str) -> str:
    return json.dumps(value, ensure_ascii=False)  # a JSON string literal is a valid Lua one


class Events:
    """One shared socket2 stream; subscribers get (event, data) per line. Reconnects every 2 s
    while Hyprland is gone; subscribers are told ("reconnect", "") to resync their state."""

    _subscribers: list[Callable[[str, str], Any]] = []
    _sock: socket.socket | None = None
    _buffer = b""

    @classmethod
    def subscribe(cls, callback: Callable[[str, str], Any]) -> None:
        cls._subscribers.append(callback)
        if cls._sock is None and len(cls._subscribers) == 1:
            cls._connect()
        elif cls._sock is not None:
            callback("reconnect", "")  # already streaming: a later subscriber still needs its first read

    @classmethod
    def _connect(cls) -> bool:
        try:
            sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            sock.connect(str(RUNTIME / ".socket2.sock"))
        except OSError:
            GLib.timeout_add_seconds(2, cls._connect)
            return False
        cls._sock, cls._buffer = sock, b""
        sock.setblocking(False)
        GLib.io_add_watch(sock.fileno(), GLib.PRIORITY_DEFAULT, GLib.IOCondition.IN | GLib.IOCondition.HUP, cls._read)
        cls._emit("reconnect", "")
        return False

    @classmethod
    def _read(cls, *_: Any) -> bool:
        try:
            chunk = cls._sock.recv(65536) if cls._sock else b""
        except BlockingIOError:
            return True
        except OSError:
            chunk = b""
        if not chunk:
            if cls._sock:
                cls._sock.close()
            cls._sock = None
            GLib.timeout_add_seconds(2, cls._connect)
            return False
        cls._buffer += chunk
        *lines, cls._buffer = cls._buffer.split(b"\n")
        for line in lines:
            event, _, data = line.decode(errors="replace").partition(">>")
            cls._emit(event, data)
        return True

    @classmethod
    def _emit(cls, event: str, data: str) -> None:
        for callback in cls._subscribers:
            callback(event, data)
