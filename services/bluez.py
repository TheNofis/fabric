"""BlueZ over the system bus: its object tree as one State value, and the calls that change it.

Gio's object manager keeps the tree and signals every change, so nothing polls; a burst of
signals (a scan's RSSI updates, a connect) is coalesced into one emit 100ms later. The one copy of
the tree: the Bluetooth page, the control center and the iPhone link (tether) read it."""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

from gi.repository import Gio, GLib

from services import mock
from services.state import State

BUS = "org.bluez"
ADAPTER, DEVICE = "org.bluez.Adapter1", "org.bluez.Device1"
Done = Callable[[bool, str], None]


def adapter(objects: dict[str, dict[str, dict[str, Any]]]) -> tuple[str, dict[str, Any]]:
    """The first controller: (path, Adapter1 properties); ("", {}) without one."""
    return next(((path, ifaces[ADAPTER]) for path, ifaces in sorted(objects.items()) if ADAPTER in ifaces), ("", {}))


class Bluez(State):
    """value: {"path": adapter path or "", "powered", "discovering", "objects": {path: {iface: props}}}"""

    def __init__(self):
        super().__init__({"path": "", "powered": False, "discovering": False, "objects": {}})
        self.queued = False
        if mock.ENABLED:
            self.manager = None
            self.emit(mock.json_for("bluetooth"))
            return
        try:  # constructs even while bluetoothd is down; its objects appear when it starts
            self.manager = Gio.DBusObjectManagerClient.new_for_bus_sync(
                Gio.BusType.SYSTEM, Gio.DBusObjectManagerClientFlags.NONE, BUS, "/", None, None, None)
        except GLib.Error:
            self.manager = None  # no system bus: the page says Unavailable
            return
        for signal in ("object-added", "object-removed", "interface-added", "interface-removed", "interface-proxy-properties-changed", "notify::name-owner"):
            self.manager.connect(signal, lambda *_: self.queue())
        self.read()

    def queue(self) -> None:
        if not self.queued:
            self.queued = True
            GLib.timeout_add(100, self.read)  # not idle: during a scan that would be every loop iteration

    def read(self) -> bool:
        self.queued = False
        objects = {
            obj.get_object_path(): {
                proxy.get_interface_name(): {name: proxy.get_cached_property(name).unpack() for name in proxy.get_cached_property_names()}
                for proxy in obj.get_interfaces()
            }
            for obj in self.manager.get_objects()
        }
        path, props = adapter(objects)
        self.emit({"path": path, "powered": bool(props.get("Powered")), "discovering": bool(props.get("Discovering")), "objects": objects})
        return False

    def call(self, path: str, iface: str, method: str, args: GLib.Variant | None = None, done: Done | None = None, timeout: int = 30_000) -> None:
        """Async method call; done(ok, error message) on the GTK loop."""
        if self.manager is None:
            done and done(mock.ENABLED, "" if mock.ENABLED else "Bluetooth isn't available")
            return

        def finish(bus: Gio.DBusConnection, result: Gio.AsyncResult) -> None:
            try:
                bus.call_finish(result)
            except GLib.Error as error:
                done and done(False, Gio.DBusError.strip_remote_error(error) or error.message)
                return
            done and done(True, "")

        self.manager.get_connection().call(BUS, path, iface, method, args, None, Gio.DBusCallFlags.NONE, timeout, None, finish)

    def set(self, path: str, iface: str, name: str, value: bool, done: Done | None = None) -> None:
        self.call(path, "org.freedesktop.DBus.Properties", "Set", GLib.Variant("(ssv)", (iface, name, GLib.Variant("b", value))), done)

    def power(self, on: bool, done: Done | None = None) -> None:
        if self.value["path"]:
            self.set(self.value["path"], ADAPTER, "Powered", on, done)

    def scan(self, on: bool) -> None:
        """Discovery is this client's own: BlueZ ends it if the shell goes away. Powered off, BlueZ refuses it."""
        if self.value["path"] and on != self.value["discovering"]:
            self.call(self.value["path"], ADAPTER, "StartDiscovery" if on else "StopDiscovery")

    def connect_device(self, path: str, done: Done) -> None:
        self.call(path, DEVICE, "Connect", done=done)

    def disconnect(self, path: str, done: Done) -> None:
        self.call(path, DEVICE, "Disconnect", done=done)

    def pair(self, path: str, done: Done) -> None:
        """Pair, trust (so it reconnects on its own), connect. Without an agent BlueZ pairs
        just-works devices only; one that wants a PIN fails with an error."""
        def paired(ok: bool, error: str) -> None:
            if not ok:
                done(ok, error)
                return
            self.set(path, DEVICE, "Trusted", True)
            self.connect_device(path, done)

        self.call(path, DEVICE, "Pair", done=paired, timeout=60_000)

    def forget(self, path: str, done: Done) -> None:
        self.call(self.value["path"], ADAPTER, "RemoveDevice", GLib.Variant("(o)", (path,)), done)
