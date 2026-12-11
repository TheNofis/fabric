"""On-screen display for volume, brightness, keyboard layout, charger and iPhone link changes.
The `brightness` action (the brightness keys, ~/.config/i3/scripts/brightness.sh) steps the backlight by 2% and shows it.

The keys come from the ACPI Video Bus, which never auto-repeats: a held key is a fresh press every
~385ms. A press inside that rhythm means "held", and the shell repeats on its own at X's rate
(30/s, like the volume keys) until the firmware goes quiet."""

from __future__ import annotations

import time

from fabric import Application
from gi.repository import GLib

from modules.base import Module
from modules.volume_osd.window import VolumeOSD

HELD = 0.5  # s: a press this soon after the last one is the firmware repeating a held key
QUIET = 0.42  # s: no press for this long = released (firmware repeats every ~0.385s)


class VolumeOsd(Module):
    name = "volume_osd"
    action = "show-volume-osd"

    def __init__(self, shell):
        super().__init__(shell)
        self.last = 0.0
        self.repeat = 0
        self.direction = "+"

    def build(self) -> list[VolumeOSD]:
        Application.action("brightness")(self.brightness)
        return [VolumeOSD(self.shell.monitors[0], self.shell.audio, self.shell.keyboard, self.shell.backlight, self.shell.battery, self.shell.tether)]

    def activate(self) -> None:
        self.windows[0].open_temporarily()

    def brightness(self, direction: str) -> None:
        backlight = self.shell.backlight
        if backlight.value is None:  # no backlight: desktop monitor
            return
        now = time.monotonic()
        held, self.last = now - self.last < HELD, now
        self.direction = direction
        if not held:
            self.nudge()
        elif not self.repeat:
            # release is only guessed from the firmware going quiet, so a hold overshoots by up to QUIET
            self.repeat = GLib.timeout_add(33, self.nudge)

    def nudge(self) -> bool:
        backlight = self.shell.backlight
        target = step(backlight.value, self.direction)
        if target != backlight.value:
            backlight.set(target)
        self.windows[0].open_temporarily(self.windows[0].brightness_row)
        if self.repeat and time.monotonic() - self.last < QUIET:
            return True
        self.repeat = 0
        return False

    @staticmethod
    def check() -> None:
        assert [step(v, "+") for v in (1, 5, 7, 100)] == [2, 6, 8, 100]
        assert [step(v, "-") for v in (1, 5, 7, 100)] == [1, 4, 6, 98]


def step(value: int, direction: str) -> int:
    """Next 2% mark up or down (the volume keys' step), never below 1."""
    return max(1, min(100, (value // 2 + 1) * 2 if direction == "+" else (value - 1) // 2 * 2))
