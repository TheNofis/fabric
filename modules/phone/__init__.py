"""iPhone page of the control center: the Bluetooth link to the phone, switched by hand.

    window.py  the page: link state, the switch, its internet (scripts/hotspot.sh), what the phone shares
"""

from __future__ import annotations

from modules.base import Module
from modules.phone.window import PhonePage
from services.system import link_kind
from shared.widgets import network_icon


class Phone(Module):
    name = "phone"

    def build(self) -> list:
        self.pages = [PhonePage(self.shell.tether, self.shell.network) for _ in self.shell.monitors]  # hosted by the control center
        return []

    @staticmethod
    def check() -> None:
        assert [link_kind(iface) for iface in ("", "wlan0", "bnep0", "enp0s20f0u1")] == ["", "Wi-Fi", "Bluetooth", "Ethernet"]
        assert [network_icon({"kind": kind, "hotspot": hotspot}) for kind, hotspot in (("", False), ("Wi-Fi", False), ("Bluetooth", True), ("Ethernet", False))] == [
            "󰖪", "󰖩", "\U000F0002", "󰈀"]
