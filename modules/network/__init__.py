"""Network page of the control center: Wi-Fi and wired links.

    logic.py   nmcli output to networks, profiles, links
    window.py  the page and its nmcli calls
"""

from __future__ import annotations

from modules.base import Module
from modules.network import logic
from modules.network.window import NetworkPage
from services.state import JsonState
from shared.constants import SCRIPTS


class Network(Module):
    name = "network"

    def build(self) -> list:
        state = JsonState(SCRIPTS / "network.sh", {}, autostart=False)
        self.pages = [NetworkPage(state, self.shell.network) for _ in self.shell.monitors]  # hosted by the control center
        return []

    @staticmethod
    def check() -> None:
        logic.check()
