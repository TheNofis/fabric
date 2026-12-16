"""Network page of the control center: Wi-Fi and wired links.

    logic.py   nmcli output to networks, profiles, links
    window.py  the page
"""

from __future__ import annotations

from modules.base import Module
from modules.network import logic
from modules.network.window import NetworkPage
from services.network import WifiRadio
from services.state import JsonState
from services.paths import SCRIPTS


class Network(Module):
    name = "network"

    def build(self) -> list:
        state = JsonState(SCRIPTS / "network.sh", {}, autostart=False)
        self.radio = WifiRadio()
        self.pages = [NetworkPage(state, self.shell.network, self.shell.hotspot, self.radio) for _ in self.shell.monitors]  # hosted by the control center
        return []

    @staticmethod
    def check() -> None:
        logic.check()
