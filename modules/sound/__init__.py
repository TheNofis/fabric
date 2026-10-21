"""Sound page of the control center: output and input, volume, device.

    logic.py   pactl JSON to devices
    window.py  the page
"""

from __future__ import annotations

from modules.base import Module
from modules.sound import logic
from modules.sound.window import SoundPage
from services.state import JsonState
from shared.constants import SCRIPTS


class Sound(Module):
    name = "sound"

    def build(self) -> list:
        # runs while the control center is open: it shows the output device, its Sound page the rest
        self.state = JsonState(SCRIPTS / "sound.sh", {}, autostart=False)
        self.pages = [SoundPage(self.state) for _ in self.shell.monitors]  # hosted by the control center
        return []

    @staticmethod
    def check() -> None:
        logic.check()
