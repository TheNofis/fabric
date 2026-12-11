"""Sound page of the control center: output and input, volume, device.

    window.py  the page; pactl's devices and the volume commands: services/audio.py
"""

from __future__ import annotations

from modules.base import Module
from modules.sound.window import SoundPage
from services import audio
from services.paths import SCRIPTS
from services.state import JsonState


class Sound(Module):
    name = "sound"

    def build(self) -> list:
        # runs while the control center is open: it shows the output device, its Sound page the rest
        self.state = JsonState(SCRIPTS / "sound.sh", {}, autostart=False)
        self.pages = [SoundPage(self.state, self.shell.audio) for _ in self.shell.monitors]  # hosted by the control center
        return []

    @staticmethod
    def check() -> None:
        audio.check()
