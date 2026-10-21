"""Lock screen: a cover on every monitor, the password (PAM) on the first one."""

from __future__ import annotations

from typing import Any

from modules.base import Module
from services import hyprland
from shared.widgets import run
from modules.lock.window import Lock as LockScreen


class Lock(Module):
    name = "lock"
    action = "lock"

    def build(self) -> list[Any]:
        # Hyprland: hyprlock (ext-session-lock). A layer surface can't hold the input the way an X grab does:
        # compositor keybinds still fire, so the shell's own cover would not be a real lock there.
        self.screen = None
        if hyprland.ACTIVE:
            return []
        self.screen = LockScreen(self.shell)
        return self.screen.windows

    @property
    def locked(self) -> bool:
        return self.screen.locked if self.screen else False  # hyprlock covers notification popups itself

    def activate(self) -> None:
        if self.screen:
            self.screen.lock()
        else:
            run("sh", "-c", "pidof hyprlock || exec hyprlock")
