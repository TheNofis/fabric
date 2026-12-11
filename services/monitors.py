"""Monitor discovery over Hyprland IPC."""

from __future__ import annotations

from dataclasses import dataclass

from services import hyprland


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


def read_monitors() -> list[Monitor]:
    return hyprland_monitors(hyprland.query("monitors") or [])


def check() -> None:
    assert hyprland_monitors([{"name": "DP-1", "width": 2560, "height": 1440, "scale": 1.25, "x": 1920, "y": 0},
                              {"name": "HDMI-A-1", "width": 1920, "height": 1080, "scale": 1, "x": 0, "y": 0, "disabled": True}]) == [Monitor("DP-1", 2048, 1152, 1920, 0)]
