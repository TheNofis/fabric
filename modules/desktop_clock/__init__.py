"""Clock on the wallpaper, one per monitor, centred and below every window (replaces conky)."""

from __future__ import annotations

from datetime import datetime

from fabric.widgets.box import Box
from gi.repository import GLib

from modules.base import Module
from services.monitors import Monitor
from shared.widgets import flag, text
from shared.window import Centered, MonitorWindow


class DesktopClock(Module):
    name = "desktop_clock"

    def build(self) -> list[ClockWindow]:
        windows = [ClockWindow(monitor) for monitor in self.shell.monitors]
        def tick() -> bool:
            for window in windows:
                window.update()
            # seconds shown, so not the shell's per-minute clock; re-armed on the next second's edge,
            # since a 1000ms timer drifts and now and then skips or repeats a second
            GLib.timeout_add(1000 - datetime.now().microsecond // 1000, tick)
            return False

        tick()
        # a centred popup lands right over the digits: under its glass they'd show through the text
        Centered.watchers.append(lambda shown: [window.step_aside(shown) for window in windows])
        return windows


class ClockWindow(MonitorWindow):
    def __init__(self, monitor: Monitor):
        self.time = text("", "desktop-clock-time")
        self.date = text("", "desktop-clock-date")
        # override-redirect so i3 doesn't tile it; lowered on map so windows stay above; clicks reach the root.
        # Hyprland: a full-output layer surface on the bottom layer (shared/window.py layer_kwargs)
        super().__init__(monitor, title=f"fabric-desktop-clock-{monitor.name}", type="popup", type_hint="desktop",
                         layer="bottom", focusable=False, pass_through=True, geometry="top-left",
                         size=(monitor.width, monitor.height),  # Fabric's X11 geometry has no "center": fill and centre the box
                         child=Box(orientation="v", h_align="center", v_align="center", style_classes=("desktop-clock",), children=[self.time, self.date]))
        self.connect("map-event", lambda *_: self.get_window().lower())

    def step_aside(self, away: bool) -> None:
        flag(self.get_child(), "away", away)

    def update(self) -> None:
        now = datetime.now()
        self.time.set_label(now.strftime("%H:%M:%S"))
        self.date.set_label(now.strftime("%A %-d %B"))
