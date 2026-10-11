"""Display page of the control center: brightness, contrast, gamma, warmth, presets."""

from __future__ import annotations

from modules.base import Module
from modules.display import logic
from modules.display.window import DisplayPage
from services.display import DisplayState


class Display(Module):
    name = "display"

    def build(self) -> list:
        self.state = state = DisplayState(self.shell.backlight)  # the control center's home shows the preset
        self.pages = [DisplayPage(state, self.shell.backlight) for _ in self.shell.monitors]  # hosted by the control center
        return []

    @staticmethod
    def check() -> None:
        logic.check()
