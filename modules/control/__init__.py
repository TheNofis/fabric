"""Control center from the bar's status cluster: network, Bluetooth, iPhone, Screen Mirroring, Now Playing, brightness, volume, notifications and Focus.
It hosts the network, Bluetooth, iPhone, display and sound pages, each a drill-in from its module.

    window.py  the panel and its page stack
"""

from __future__ import annotations

from modules.base import Module
from modules.control.window import ControlWindow
from shared.window import focused_monitor


class Control(Module):
    name = "control"
    action = "toggle-control"  # Super+S

    def build(self) -> list[ControlWindow]:
        shell, panels = self.shell, self.shell.modules
        return [
            ControlWindow(
                monitor,
                shell.network,
                panels["network"].radio,
                shell.hotspot,
                shell.audio,
                panels["sound"].state,
                shell.backlight,
                panels["display"].state,
                panels["music"].player,
                shell.mirror,
                shell.tether,
                shell.bluez,
                {name: panels[name].pages[index] for name in ("network", "bluetooth", "phone", "display", "sound")},
                getattr(panels.get("notifications"), "hub", None),
            )
            for index, monitor in enumerate(shell.monitors)
        ]

    def activate(self) -> None:
        target = focused_monitor([w.monitor for w in self.windows])
        window = next((w for w in self.windows if w.monitor == target), self.windows[0])
        if window.slot is not None:
            window.toggle_at(window.slot)
