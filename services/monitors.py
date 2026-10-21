"""Monitor discovery: Hyprland IPC under Hyprland, xrandr on X11."""

from __future__ import annotations

import re
import subprocess
from dataclasses import dataclass

from services import hyprland


@dataclass(frozen=True)
class Monitor:
    name: str
    width: int
    height: int
    x: int
    y: int


def parse_monitors(value: str) -> list[Monitor]:
    monitors = []
    for line in value.splitlines()[1:]:
        fields = line.split()
        if len(fields) < 3:
            continue
        match = re.fullmatch(r"(\d+)/\d+x(\d+)/\d+\+(-?\d+)\+(-?\d+)", fields[2])
        if match:
            monitors.append(
                Monitor(fields[1].lstrip("+*"), *(int(part) for part in match.groups()))
            )
    return monitors


def hyprland_monitors(value: list[dict]) -> list[Monitor]:
    """Logical size (what layer-shell lays out in), so scaled outputs line up with their positions."""
    return [
        Monitor(m["name"], round(m["width"] / m["scale"]), round(m["height"] / m["scale"]), m["x"], m["y"])
        for m in value if not m.get("disabled")
    ]


def read_monitors() -> list[Monitor]:
    if hyprland.ACTIVE:
        return hyprland_monitors(hyprland.query("monitors") or [])
    output = subprocess.check_output(
        ["xrandr", "--listactivemonitors"], text=True, stderr=subprocess.DEVNULL
    )
    return parse_monitors(output)
