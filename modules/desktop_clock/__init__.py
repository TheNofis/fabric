"""Clock on the wallpaper, one per monitor, centred and below every window (replaces conky)."""

from __future__ import annotations

from datetime import datetime

from fabric.widgets.box import Box
from gi.repository import GLib

from modules.base import Module
from services import mock
from services.monitors import Monitor
from shared.widgets import flag, text
from shared.window import Centered, MonitorWindow, PopupWindow


class DesktopClock(Module):
    name = "desktop_clock"

    def build(self) -> list[ClockWindow]:
        windows = [ClockWindow(monitor) for monitor in self.shell.monitors]

        def dim(active: list[PopupWindow]) -> None:
            for window in windows:
                half = window.get_preferred_width()[1] / 2
                covered = any(p.monitor == window.monitor and p.center_clearance < half for p in active)
                window.set_opacity(0.12 if covered else 1.0)

        Centered.watchers.append(dim)

        def tick() -> bool:
            for window in windows:
                window.update()
            # seconds shown, so not the shell's per-minute clock; re-armed on the next second's edge,
            # since a 1000ms timer drifts and now and then skips or repeats a second
            if not mock.ENABLED:
                GLib.timeout_add(1000 - datetime.now().microsecond // 1000, tick)
            return False

        tick()
        return windows


class ClockWindow(MonitorWindow):
    def __init__(self, monitor: Monitor):
        self.time = text("", "desktop-clock-time")
        self.date = text("", "desktop-clock-date")
        clock = Box(orientation="v", style_classes=("desktop-clock",), children=[self.date, self.time])
        flag(clock, "compact", monitor.width < 1100)
        # an unanchored layer surface is centred on its output; the bottom layer keeps it under every window, and
        # pass_through lets clicks reach the desktop. Only as big as the clock: the redraw each second stays small
        super().__init__(monitor, title=f"fabric-desktop-clock-{monitor.name}", layer="bottom", anchor="", pass_through=True,
                         child=clock)

    def update(self) -> None:
        now = mock.now()
        self.time.set_markup(f'{now:%H:%M}<span size="36%" fgalpha="88%" letter_spacing="0"> {now:%S}</span>')
        self.time.get_accessible().set_name(now.strftime("%H:%M:%S"))
        self.date.set_text(now.strftime("%A, %-d %B"))
