"""Bluetooth page of the control center: power, paired accessories, pairing nearby ones.

    logic.py   BlueZ's object tree to the adapter, paired and nearby devices
    bluez.py   that tree as a State over the system bus, and its calls
    window.py  the page
"""

from __future__ import annotations

from modules.base import Module
from modules.bluetooth import logic
from modules.bluetooth.bluez import Bluez
from modules.bluetooth.window import BluetoothPage


class Bluetooth(Module):
    name = "bluetooth"

    def build(self) -> list:
        self.bluez = Bluez()  # also the control center's tile
        self.pages = [BluetoothPage(self.bluez) for _ in self.shell.monitors]  # hosted by the control center
        return []

    @staticmethod
    def check() -> None:
        logic.check()
