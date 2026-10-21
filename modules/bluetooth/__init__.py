"""Bluetooth page of the control center: power, paired accessories, pairing nearby ones.

    logic.py   BlueZ's object tree to paired and nearby devices (the tree: services/bluez.py, shell.bluez)
    window.py  the page
"""

from __future__ import annotations

from modules.base import Module
from modules.bluetooth import logic
from modules.bluetooth.window import BluetoothPage


class Bluetooth(Module):
    name = "bluetooth"

    def build(self) -> list:
        self.pages = [BluetoothPage(self.shell.bluez) for _ in self.shell.monitors]  # hosted by the control center
        return []

    @staticmethod
    def check() -> None:
        logic.check()
