"""Music popup (Super+M) over MPRIS.

    logic.py   the local cover file
    window.py  the popup; the player itself is services/player.py (the control center reads it too)
"""

from __future__ import annotations

from modules.base import Module
from modules.music import logic
from modules.music.window import MusicWindow
from services.player import Player


class Music(Module):
    name = "music"
    action = "toggle-music"

    def build(self) -> list[MusicWindow]:
        self.player = Player(self.shell.bluez)  # the control center's Now Playing reads it too
        return [MusicWindow(self.shell.monitors[0], self.player)]

    @staticmethod
    def check() -> None:
        logic.check()
