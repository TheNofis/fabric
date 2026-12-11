"""PipeWire's default output and input: the commands that change them and pactl's device lists.

The output's volume and mute are read once, by scripts/audio.sh (shell.audio): the bar, the OSD, the
control center and the Sound page all show that one number. scripts/sound.sh adds the device lists
and the input while the control center is open.
"""

from __future__ import annotations

import re
from typing import Any

from services.proc import run

# "G435 Wireless Gaming Headset Digital Stereo (IEC958)" -> "G435 Wireless Gaming Headset"
PROFILE = re.compile(r"\s+(Analog |Digital )?(Stereo|Mono|Surround [\d.]+)( \(.*\))?$")


def set_volume(value: str) -> None:
    """The default output's volume: "40%" or a step "5%+"; capped at 200% like the volume keys (i3/scripts/volume.sh)."""
    run("wpctl", "set-volume", "-l", "2", "@DEFAULT_AUDIO_SINK@", value)


def toggle_mute(*_: Any) -> None:
    run("wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "toggle")


def set_source_volume(value: str) -> None:
    run("pactl", "set-source-volume", "@DEFAULT_SOURCE@", value)


def toggle_source_mute(*_: Any) -> None:
    run("pactl", "set-source-mute", "@DEFAULT_SOURCE@", "toggle")


def set_default_device(target: str, name: str) -> None:
    run("pactl", f"set-default-{target}", name)


def open_mixer() -> None:
    run("pavucontrol")


def devices(items: list[dict[str, Any]], default: str) -> list[dict[str, Any]]:
    """pactl JSON sinks/sources -> what the panels show; monitor sources are not inputs."""
    return [
        {
            "name": item["name"],
            "label": PROFILE.sub("", item["description"]),
            "kind": item.get("properties", {}).get("device.form_factor", ""),
            "volume": max((int(channel["value_percent"].rstrip("%")) for channel in item["volume"].values()), default=0),
            "muted": item["mute"],
            "default": item["name"] == default,
        }
        for item in items
        if item.get("properties", {}).get("device.class") != "monitor"
    ]


def check() -> None:
    sinks = [
        {"name": "hs", "description": "G435 Wireless Gaming Headset Digital Stereo (IEC958)", "mute": False,
         "volume": {"front-left": {"value_percent": "83%"}, "front-right": {"value_percent": "80%"}}, "properties": {"device.form_factor": "headset"}},
        {"name": "hs.monitor", "description": "Monitor of G435", "mute": False, "volume": {}, "properties": {"device.class": "monitor"}},
        {"name": "pci", "description": "Built-in Audio Analog Stereo", "mute": True, "volume": {"mono": {"value_percent": "5%"}}},
    ]
    assert devices(sinks, "pci") == [
        {"name": "hs", "label": "G435 Wireless Gaming Headset", "kind": "headset", "volume": 83, "muted": False, "default": False},
        {"name": "pci", "label": "Built-in Audio", "kind": "", "volume": 5, "muted": True, "default": True},
    ]
