"""Stable demo data for screenshots and UI review (FABRIC_MOCK=1)."""

from __future__ import annotations

import os
from datetime import datetime, timedelta

ENABLED = os.environ.get("FABRIC_MOCK", "").lower() in {"1", "true", "yes"}
NOW = datetime(2026, 10, 1, 10, 30)


def now() -> datetime:
    """The clock the UI shows: frozen at NOW in mock mode."""
    return NOW if ENABLED else datetime.now()


def json_for(script: str) -> object:
    name = script.rsplit("/", 1)[-1]
    if name == "audio.sh":
        return {"vol": 68, "muted": False}
    if name == "workspaces":
        return [
            {"id": int(name), "name": name, "focused": name == "4", "visible": name in {"1", "4"}, "urgent": False, "output": "eDP-1"}
            for name in ("1", "2", "3", "4", "5", "6", "7")
        ]
    if name == "music":
        return {"status": "Playing", "title": "Midnight City", "artist": "M83", "position": 112_000_000, "length": 268_000_000, "elapsed": "1:52", "duration": "4:28", "art": "", "source": "iPhone Spotify", "phone": True, "players": 2}
    if name == "gpu.sh":
        return {"name": "NVIDIA GeForce GTX 1660", "load": 42, "temp": 58, "power": 74, "mem_used": 3072, "mem_total": 6144}
    if name == "sound.sh":
        return {
            "sink": "headset", "source": "mic", "sinks": [
                {"name": "headset", "description": "Studio Headset Digital Stereo", "mute": False, "volume": {"front": {"value_percent": "68%"}}, "properties": {"device.form_factor": "headset"}},
                {"name": "speakers", "description": "Desk Speakers Analog Stereo", "mute": False, "volume": {"front": {"value_percent": "42%"}}, "properties": {"device.form_factor": "speaker"}},
            ], "sources": [
                {"name": "mic", "description": "USB Microphone Mono", "mute": False, "volume": {"front": {"value_percent": "74%"}}, "properties": {"device.form_factor": "microphone"}},
            ],
        }
    if name == "mirror.sh":
        return {"state": "connected", "name": "studio", "device": "Mat's iPhone"}
    if name == "network.sh":
        return {"radio": "enabled", "wifi": "*:87:WPA2:Studio\n :64:WPA2:Home\n :42:WPA2:Guest", "known": "studio:Studio\nhome:Home", "devices": "wlan0:wifi:connected:Studio\nenp3s0:ethernet:unavailable:\n", "ap": ""}
    if name == "bluetooth":
        a = "/org/bluez/hci0"
        device = lambda alias, icon, paired, connected=False, rssi=-60: {"org.bluez.Device1": {"Alias": alias, "Name": alias, "Icon": icon, "Paired": paired, "Connected": connected, "RSSI": rssi}}
        return {"path": a, "powered": True, "discovering": True, "objects": {
            a: {"org.bluez.Adapter1": {"Powered": True, "Discovering": True}},
            f"{a}/dev_1": {**device("AirPods Pro", "audio-headset", True, True), "org.bluez.Battery1": {"Percentage": 84}},
            f"{a}/dev_2": device("MX Master 3S", "input-mouse", True),
            f"{a}/dev_3": device("Keychron K2", "input-keyboard", True),
            f"{a}/dev_4": device("JBL Flip 6", "audio-card", False, rssi=-48),
            f"{a}/dev_5": device("DualSense", "input-gaming", False, rssi=-71),
        }}
    if name == "claude":
        return {"plan": "pro", "at": int(NOW.timestamp()), "error": "", "session": {"pct": 63, "resets": int((NOW + timedelta(hours=2, minutes=18)).timestamp()), "severity": "normal"}, "week": {"pct": 38, "resets": int((NOW + timedelta(days=4, hours=5)).timestamp()), "severity": "normal"}, "sources": [["Coding", 54], ["Review", 28], ["Planning", 18]]}
    if name == "voice.py":
        return {"state": "speaking", "partial": "Демонстрационный голосовой ввод", "last": "Демонстрационный голосовой ввод", "device": "mock"}
    return {}


def system() -> dict[str, object]:
    return {"cpu": 37.0, "cores": [31.0, 44.0, 28.0, 46.0, 35.0, 39.0, 33.0, 41.0], "used": 10.2 * 1073741824, "total": 16 * 1073741824, "swap_used": 0.4 * 1073741824, "swap_total": 4 * 1073741824, "temp": 57.0, "freq": 3.8, "load": 1.42, "disk_used": 228 * 1073741824, "disk_total": 512 * 1073741824, "disk_temp": 42.0}


def battery() -> dict[str, object]:
    return {"pct": 82, "status": "Discharging", "eta": 194, "plugged": False}


def network() -> dict[str, object]:
    return {"iface": "wlan0", "kind": "Wi-Fi", "hotspot": False, "ip": "192.168.1.42", "down": "1.2M", "up": "240K"}
