"""Bluetooth page of the control center: power, paired accessories, pairing nearby ones.

    window.py  the page; the tree and what it lists: services/bluez.py (shell.bluez)
"""

from __future__ import annotations

from modules.base import Module
from modules.bluetooth.window import BluetoothPage
from services import bluez


class Bluetooth(Module):
    name = "bluetooth"

    def build(self) -> list:
        self.pages = [BluetoothPage(self.shell.bluez) for _ in self.shell.monitors]  # hosted by the control center
        return []

    @staticmethod
    def check() -> None:
        bluez.check()
