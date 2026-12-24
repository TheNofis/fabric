#!/usr/bin/env python
"""Entrypoint: builds the Shell context, registers modules and runs Fabric."""
from __future__ import annotations

import signal
import sys
from typing import Any

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import GLib

from fabric import Application

from modules.auth import Auth
from modules.bar import Bar
from modules.base import Module
from modules.bluetooth import Bluetooth
from modules.calendar import Calendar
from modules.claude import Claude
from modules.control import Control
from modules.dayline import Dayline
from modules.desktop_clock import DesktopClock
from modules.display import Display
from modules.launcher import Launcher
from modules.messages import Messages
from modules.music import Music
from modules.network import Network
from modules.notifications import Notifications
from modules.phone import Phone
from modules.sound import Sound
from modules.sysmon import Sysmon
from modules.voice import Voice
from modules.volume_osd import VolumeOsd
from services.bluez import Bluez
from services.hotspot import HotspotState
from services.monitors import read_monitors
from services.paths import ROOT, SCRIPTS
from services.state import JsonState
from services.system import BacklightState, BatteryState, ClockState, KeyboardState, NetworkState, SystemState
from services.tether import Tether
from shared.accent import Accent


# The desktop, built in this order: Notifications before Control and Bar (they observe its DND),
# the bar after the panels it opens, Messages after Notifications (it takes over their Reply).
# A new module is a folder and a line here.
MODULES: list[type[Module]] = [
    DesktopClock, Calendar, Sysmon, Sound, Network, Bluetooth, Phone, Claude, Display, Music, Notifications, Control, Bar, VolumeOsd,
    Launcher, Dayline, Messages, Voice, Auth,
]


class Shell:
    def __init__(self):
        self.monitors = read_monitors()
        if not self.monitors:
            raise RuntimeError("No monitors from Hyprland IPC: the shell runs under Hyprland (HYPRLAND_INSTANCE_SIGNATURE)")
        self.accent = Accent(self.monitors[0].name)
        self.clock = ClockState()
        self.system = SystemState()
        self.audio = JsonState(SCRIPTS / "audio.sh", {"vol": 0, "muted": False})
        self.network = NetworkState()
        self.hotspot = HotspotState()
        self.backlight = BacklightState()
        self.battery = BatteryState()
        self.bluez = Bluez()  # BlueZ's object tree: the Bluetooth page, the control center, the iPhone link
        self.tether = Tether(self.bluez)  # the iPhone: Messages, its link (control center, bar), and the OSD on connect/disconnect
        self.voice_state = JsonState(SCRIPTS / "voice.py", {"state": "loading"}, autostart=False)
        self.mirror = JsonState(SCRIPTS / "mirror.sh", {"state": "off"}, autostart=False)  # AirPlay receiver
        self.keyboard = KeyboardState()
        self.modules: dict[str, Module] = {}
        self.windows: list[Any] = []
        for cls in MODULES:
            module = self.modules[cls.name] = cls(self)
            module.windows = module.build()
            self.windows += module.windows

    def stop(self) -> None:
        JsonState.stop_all()
        # A restart during the 500ms save delay would lose the most recent changes.
        for store in (self.modules["display"].state, self.modules["notifications"].hub):
            if store.save_timer:
                try:
                    store.flush()
                except OSError as error:
                    print(f"Saving {type(store).__name__}: {error}", file=sys.stderr)


def self_check() -> None:
    """Every plain-logic check, no display needed: each file's own check(), then each module's."""
    from services import audio, bluez, display, hotspot, launcher, monitors, network, polkit, state, system, tether
    from shared import accent, widgets
    from shared.ui import month

    for checked in (state, system, monitors, audio, bluez, display, hotspot, launcher, network, polkit, tether, accent, widgets, month):
        checked.check()
    assert {cls.action for cls in MODULES} - {None} == {  # action.sh and the Hyprland binds call these by name
        "toggle-music", "toggle-notifications", "toggle-launcher", "toggle-dayline", "toggle-messages", "toggle-voice", "toggle-control", "show-volume-osd"}
    for cls in MODULES:
        cls.check()
    print("config self-check: ok")


def main() -> None:
    shell = Shell()
    for module in shell.modules.values():
        if module.action:
            Application.action(module.action)(module.activate)
    app = Application("fabric-shell", *shell.windows)
    app.set_stylesheet_from_file(str(ROOT / "style.css"), compile=False)
    for signum in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, signum, app.quit)
    try:
        app.run()
    finally:
        shell.stop()


if __name__ == "__main__":
    self_check() if "--check" in sys.argv else main()
