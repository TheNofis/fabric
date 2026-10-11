"""Bluetooth without GTK: BlueZ's object tree to the adapter, paired and nearby devices."""

from __future__ import annotations

from typing import Any

MAX_NEARBY = 8  # ponytail: strongest N only; a scrolled list if a crowded room needs more
ADAPTER, DEVICE, BATTERY = "org.bluez.Adapter1", "org.bluez.Device1", "org.bluez.Battery1"
# BlueZ's freedesktop icon names -> nerd glyphs; anything else is the plain Bluetooth rune
ICONS = {
    "audio-headset": "󰋋", "audio-headphones": "󰋋", "audio-card": "󰓃", "input-mouse": "󰍽", "input-keyboard": "󰌌",
    "input-gaming": "󰊴", "input-tablet": "󰓶", "phone": "󰏲", "computer": "󰟀", "video-display": "󰍹",
}


def adapter(objects: dict[str, dict[str, dict[str, Any]]]) -> tuple[str, dict[str, Any]]:
    """The first controller: (path, Adapter1 properties); ("", {}) without one."""
    return next(((path, ifaces[ADAPTER]) for path, ifaces in sorted(objects.items()) if ADAPTER in ifaces), ("", {}))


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
