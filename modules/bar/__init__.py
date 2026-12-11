"""Status bar on every monitor; its slots open the calendar, sysmon, Claude and control center panels."""

from __future__ import annotations

from modules.base import Module
from modules.bar.window import Bar as BarWindow
from modules.bar import workspaces as ipc
from modules.bar.workspaces import Workspaces


class Bar(Module):
    name = "bar"

    def build(self) -> list[BarWindow]:
        shell, panels = self.shell, self.shell.modules
        workspaces = Workspaces()
        return [
            BarWindow(
                monitor,
                shell.clock,
                shell.system,
                workspaces,
                shell.audio,
                shell.network,
                shell.keyboard,
                shell.battery,
                shell.mirror,
                shell.tether,
                panels["calendar"].windows[index],
                panels["sysmon"].windows[index],
                panels["claude"].slot(index),
                panels["control"].windows[index],
                getattr(panels.get("notifications"), "hub", None),
            )
            for index, monitor in enumerate(shell.monitors)
        ]

    @staticmethod
    def check() -> None:
        ipc.check()
