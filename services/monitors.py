"""Monitor discovery over Hyprland IPC or GDK on driftwm."""

from __future__ import annotations

import os
from dataclasses import dataclass

from services import hyprland

PRIMARY = "N2708HZ"  # model of the main monitor (DP-1): GTK 3 does not expose connector names


@dataclass(frozen=True)
class Monitor:
    name: str
    width: int
    height: int
    x: int
    y: int


def hyprland_monitors(value: list[dict]) -> list[Monitor]:
    """Logical size (what layer-shell lays out in), so scaled outputs line up with their positions."""
    return [
        Monitor(m["name"], round(m["width"] / m["scale"]), round(m["height"] / m["scale"]), m["x"], m["y"])
        for m in value if not m.get("disabled")
    ]


def primary_first(monitors: list[Monitor]) -> list[Monitor]:
    """Single-output windows open on monitors[0]; without PRIMARY the order stays."""
    return sorted(monitors, key=lambda m: not m.name.startswith(PRIMARY))


def read_monitors() -> list[Monitor]:
    if "driftwm" in os.environ.get("XDG_CURRENT_DESKTOP", "").lower().split(":"):
        from gi.repository import Gdk

        display = Gdk.Display.get_default()
        monitors = []
        for index in range(display.get_n_monitors() if display is not None else 0):
            output = display.get_monitor(index)
            rect = output.get_geometry()
            name = f"{output.get_model() or 'output'}-{index}"
            monitors.append(Monitor(name, rect.width, rect.height, rect.x, rect.y))
        return primary_first(monitors)
    return hyprland_monitors(hyprland.query("monitors") or [])


def check() -> None:
    assert hyprland_monitors([{"name": "DP-1", "width": 2560, "height": 1440, "scale": 1.25, "x": 1920, "y": 0},
                              {"name": "HDMI-A-1", "width": 1920, "height": 1080, "scale": 1, "x": 0, "y": 0, "disabled": True}]) == [Monitor("DP-1", 2048, 1152, 1920, 0)]
    hdmi, main = Monitor("LG FHD-0", 1920, 1080, 0, 0), Monitor(f"{PRIMARY}-1", 1920, 1080, 1920, 0)
    assert primary_first([hdmi, main]) == [main, hdmi]
    assert primary_first([hdmi]) == [hdmi]
