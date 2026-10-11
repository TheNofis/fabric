"""Control center from the bar's status cluster: network, Focus, iPhone, Screen Mirroring, brightness, volume, notifications.
It hosts the network, iPhone, display and sound pages, each a drill-in from its module.

    window.py  the panel and its page stack
"""

from __future__ import annotations

from modules.base import Module
from modules.control.window import ControlWindow


class Control(Module):
    name = "control"
    action = "toggle-control"  # Super+S

    def build(self) -> list[ControlWindow]:
        shell, panels = self.shell, self.shell.modules
        return [
            ControlWindow(
                monitor,
                shell.network,
                shell.audio,
                panels["sound"].state,
                shell.backlight,
                shell.mirror,
                shell.tether,
                {name: panels[name].pages[index] for name in ("network", "phone", "display", "sound")},
                lambda: getattr(panels.get("notifications"), "hub", None),  # built after the bar
            )
            for index, monitor in enumerate(shell.monitors)
        ]

    def activate(self) -> None:
        window = self.windows[0]
        if window.slot is not None:
            window.toggle_at(window.slot)
