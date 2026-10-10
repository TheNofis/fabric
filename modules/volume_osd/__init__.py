"""On-screen display for volume, brightness, keyboard layout, charger and iPhone link changes.
The `brightness` action (i3's brightness keys) steps the backlight by 5% and shows it."""

from __future__ import annotations

from fabric import Application

from modules.base import Module
from modules.volume_osd.window import VolumeOSD


class VolumeOsd(Module):
    name = "volume_osd"
    action = "show-volume-osd"

    def build(self) -> list[VolumeOSD]:
        Application.action("brightness")(self.brightness)
        return [VolumeOSD(self.shell.monitors[0], self.shell.audio, self.shell.keyboard, self.shell.backlight, self.shell.battery, self.shell.tether)]

    def activate(self) -> None:
        self.windows[0].open_temporarily()

    def brightness(self, direction: str) -> None:
        backlight = self.shell.backlight
        if backlight.value is None:  # no backlight: desktop monitor
            return
        backlight.set(step(backlight.value, direction))
        self.windows[0].open_temporarily(self.windows[0].brightness_row)

    @staticmethod
    def check() -> None:
        assert [step(v, "+") for v in (1, 5, 7, 100)] == [5, 10, 10, 100]
        assert [step(v, "-") for v in (1, 5, 7, 100)] == [1, 1, 5, 95]


def step(value: int, direction: str) -> int:
    """Next 5% mark up or down, so presses land on 5, 10, 15, ... and never below 1."""
    return max(1, min(100, (value // 5 + 1) * 5 if direction == "+" else (value - 1) // 5 * 5))
