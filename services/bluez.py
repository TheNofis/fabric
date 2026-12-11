"""BlueZ over the system bus: its object tree as one State value, and the calls that change it.

Gio's object manager keeps the tree and signals every change, so nothing polls; a burst of
signals (a scan's RSSI updates, a connect) is coalesced into one emit 100ms later. The one copy of
the tree: the Bluetooth page, the control center and the iPhone link (tether) read it; devices()
turns it into what they list."""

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


MAX_NEARBY = 8  # ponytail: strongest N only; a scrolled list if a crowded room needs more
BATTERY = "org.bluez.Battery1"
# BlueZ's freedesktop icon names -> nerd glyphs; anything else is the plain Bluetooth rune
ICONS = {
    "audio-headset": "󰋋", "audio-headphones": "󰋋", "audio-card": "󰓃", "input-mouse": "󰍽", "input-keyboard": "󰌌",
    "input-gaming": "󰊴", "input-tablet": "󰓶", "phone": "󰏲", "computer": "󰟀", "video-display": "󰍹",
}


def devices(objects: dict[str, dict[str, dict[str, Any]]], under: str) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    """(paired, nearby) of the adapter at `under`. Paired: connected first, then by name.
    Nearby: unpaired devices that announce a name, strongest first."""
    paired, nearby = [], []
    for path, ifaces in objects.items():
        props = ifaces.get(DEVICE)
        if props is None or not path.startswith(f"{under}/"):
            continue
        device = {
            "path": path,
            "name": props.get("Alias") or props.get("Address", ""),
            "icon": ICONS.get(props.get("Icon", ""), "󰂯"),
            "connected": bool(props.get("Connected")),
            "battery": ifaces.get(BATTERY, {}).get("Percentage"),
            "rssi": props.get("RSSI", -999),
        }
        if props.get("Paired"):
            paired.append(device)
        elif props.get("Name"):  # a bare MAC is nothing anyone can pick
            nearby.append(device)
    paired.sort(key=lambda d: (not d["connected"], d["name"].casefold()))
    nearby.sort(key=lambda d: -d["rssi"])
    return paired, nearby[:MAX_NEARBY]


def summary(powered: bool, connected: list[dict[str, Any]]) -> str:
    """The tile's detail line: the device in use, how many, or the power state."""
    if not powered:
        return "Off"
    if len(connected) > 1:
        return f"{len(connected)} devices"
    return connected[0]["name"] if connected else "On"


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
        if not self.value["path"]:
            done and done(False, "No Bluetooth adapter")
            return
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
        if not self.value["path"]:
            done(False, "No Bluetooth adapter")
            return
        self.call(self.value["path"], ADAPTER, "RemoveDevice", GLib.Variant("(o)", (path,)), done)


def check() -> None:
    a = "/org/bluez/hci0"
    objects = {
        a: {ADAPTER: {"Powered": True}},
        f"{a}/dev_1": {DEVICE: {"Alias": "WH-1000XM5", "Icon": "audio-headset", "Paired": True, "Connected": False}},
        f"{a}/dev_2": {DEVICE: {"Alias": "MX Master", "Icon": "input-mouse", "Paired": True, "Connected": True}, BATTERY: {"Percentage": 80}},
        f"{a}/dev_3": {DEVICE: {"Address": "AA:BB", "Paired": False, "RSSI": -40}},
        f"{a}/dev_4": {DEVICE: {"Alias": "JBL Flip", "Name": "JBL Flip", "Paired": False, "RSSI": -70}},
        f"{a}/dev_5": {DEVICE: {"Alias": "Pixel", "Name": "Pixel", "Icon": "phone", "Paired": False, "RSSI": -50}},
        "/org/bluez/hci1/dev_6": {DEVICE: {"Alias": "Other adapter", "Paired": True}},
    }
    assert adapter(objects) == (a, {"Powered": True}) and adapter({}) == ("", {})
    paired, nearby = devices(objects, a)
    assert [(d["name"], d["icon"], d["connected"], d["battery"]) for d in paired] == [("MX Master", "󰍽", True, 80), ("WH-1000XM5", "󰋋", False, None)]
    assert [(d["name"], d["icon"]) for d in nearby] == [("Pixel", "󰏲"), ("JBL Flip", "󰂯")]
    assert summary(False, paired) == "Off" and summary(True, []) == "On"
    assert summary(True, paired[:1]) == "MX Master" and summary(True, paired) == "2 devices"
