"""iPhone page of the control center: the Bluetooth link to the phone, switched by hand.

    window.py  the page: link state, the switch, its internet (scripts/hotspot.sh), what the phone shares
"""

from __future__ import annotations

from modules.base import Module
from modules.phone.window import PhonePage


class Phone(Module):
    name = "phone"

    def build(self) -> list:
        self.pages = [PhonePage(self.shell.tether, self.shell.network) for _ in self.shell.monitors]  # hosted by the control center
        return []
