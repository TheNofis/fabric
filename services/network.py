"""NetworkManager controls over nmcli without blocking the GTK loop."""

from __future__ import annotations

import csv
from collections.abc import Callable

from services import mock
from services.proc import capture
from services.state import State


def table(raw: str) -> list[list[str]]:
    """`nmcli -t` output -> rows of fields; terse mode escapes ':' and '\\' inside values."""
    return list(csv.reader((line for line in raw.splitlines() if line), delimiter=":", escapechar="\\", quoting=csv.QUOTE_NONE))


def nmcli(args: list[str], done: Callable[[bool, str], None]) -> None:
    """Run nmcli without blocking the UI; done(ok, stderr)."""
    if mock.ENABLED:
        done(True, "")
        return
    capture(["nmcli", "--wait", "20", *args], lambda ok, _out, error: done(ok, error))


def read_devices(done: Callable[[list[list[str]]], None]) -> None:
    if mock.ENABLED:
        done([])
        return
    capture(
        ["nmcli", "-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device"],
        lambda _ok, out, _error: done([row for row in table(out) if len(row) == 4]),
    )


class WifiRadio(State):
    """One pending radio change across the tile, the network page and all monitors."""

    def __init__(self):
        super().__init__((False, None, ""))  # busy, confirmed state, user feedback

    def set_enabled(self, enabled: bool) -> None:
        if self.value[0]:
            return
        target = "on" if enabled else "off"
        self.emit((True, None, f"Turning Wi-Fi {target}…"))

        def done(ok: bool, error: str) -> None:
            reason = error.strip() or "Wi-Fi unavailable"
            self.emit((False, enabled, "") if ok else (False, None, f"Couldn’t turn Wi-Fi {target}. {reason}"))

        nmcli(["radio", "wifi", target], done)


def connect_wifi(ssid: str, password: str, done: Callable[[bool, str], None]) -> None:
    args = ["device", "wifi", "connect", ssid]
    if password:
        args += ["password", password]
    nmcli(args, done)


def disconnect_device(device: str, done: Callable[[bool, str], None]) -> None:
    nmcli(["device", "disconnect", device], done)


def toggle_device(device: str, connect: bool, done: Callable[[bool, str], None]) -> None:
    nmcli(["device", "connect" if connect else "disconnect", device], done)


def forget_profiles(uuids: list[str], done: Callable[[bool, str], None]) -> None:
    if not uuids:
        done(False, "No saved profile")
        return
    nmcli(["connection", "delete", *(arg for uuid in uuids for arg in ("uuid", uuid))], done)


def check() -> None:
    assert table(r'path\\:wifi:"A\:B"') == [["path\\", "wifi", '"A:B"']]
    assert table("wlan0:wifi:connected:Home\n9C\\:92:bt:disconnected:\n") == [
        ["wlan0", "wifi", "connected", "Home"],
        ["9C:92", "bt", "disconnected", ""],
    ]
