"""Display colour: warmth through hyprsunset (Hyprland's colour matrix), plus named presets.

Backlight brightness stays in BacklightState; a preset stores it next to the warmth. hyprsunset forgets
its matrix when it restarts, so the saved warmth is applied again on startup.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path
from typing import Any

from gi.repository import GLib

from services import mock
from services.paths import DATA
from services.proc import capture
from services.state import State, backup_broken

FILE = DATA / "fabric-shell" / "display.json"
NEUTRAL = {"warmth": 6500}  # warmth K
LIMITS = {"brightness": (1, 100), "warmth": (2500, 6500)}
SEED = [
    {"name": "Day", "brightness": 72, "warmth": 6500},
    {"name": "Evening", "brightness": 55, "warmth": 4500},
    {"name": "Night", "brightness": 25, "warmth": 3400},
]


def clamp(key: str, value: Any) -> int:
    low, high = LIMITS[key]
    return max(low, min(int(value), high))


def sunset(warmth: int) -> list[str]:
    """hyprctl forwards `hyprsunset ...` to hyprsunset's own socket, not Hyprland's."""
    return ["hyprctl", "hyprsunset", *(["identity"] if warmth >= 6500 else ["temperature", str(warmth)])]


class DisplayState(State):
    """{"settings": {"warmth"}, "active": preset name or "", "presets": [...]}."""

    def __init__(self, backlight: State, path: Path = FILE):
        self.backlight = backlight
        self.path = path
        self.save_timer = 0
        self.busy, self.wanted = False, None  # one hyprctl at a time: a slider drag sends only the latest warmth
        try:
            data = {} if mock.ENABLED else json.loads(path.read_text())
            settings = {key: clamp(key, data.get("settings", {}).get(key, value)) for key, value in NEUTRAL.items()}
            presets = [self.clean(p) for p in data.get("presets", SEED) if isinstance(p, dict) and str(p.get("name", "")).strip()]
        except FileNotFoundError:
            data, settings, presets = {}, NEUTRAL, SEED
        except (ValueError, TypeError, AttributeError, OverflowError) as error:
            backup_broken(path)
            print(f"display: {path} unreadable ({error}), moved aside", file=sys.stderr)
            data, settings, presets = {}, NEUTRAL, SEED
        super().__init__({"settings": settings, "active": str(data.get("active", "Day" if mock.ENABLED else "")), "presets": presets})
        self.apply_warmth(settings["warmth"])

    @staticmethod
    def clean(preset: dict[str, Any]) -> dict[str, Any]:
        return {"name": str(preset["name"]).strip()[:24], **{key: clamp(key, preset.get(key, NEUTRAL.get(key, 100))) for key in LIMITS}}

    def apply_warmth(self, warmth: int) -> None:
        if mock.ENABLED:
            return
        self.wanted = warmth
        if self.busy:
            return
        self.busy, self.wanted = True, None

        def done(ok: bool, _out: str, error: str) -> None:
            self.busy = False
            if not ok:
                print(f"display: hyprsunset: {error.strip() or 'not running'}", file=sys.stderr)
            if self.wanted is not None:
                self.apply_warmth(self.wanted)

        capture(sunset(warmth), done)

    def preset(self, name: str) -> dict[str, Any] | None:
        return next((p for p in self.value["presets"] if p["name"] == name), None)

    def modified(self) -> bool:
        """True when the screen no longer matches the active preset."""
        active = self.preset(self.value["active"])
        if active is None:
            return False
        brightness = self.backlight.value
        return any(active[key] != value for key, value in self.value["settings"].items()) or (
            brightness is not None and abs(active["brightness"] - brightness) > 1)  # sysfs rounding

    def commit(self, **changes: Any) -> None:
        value = {**self.value, **changes}
        if value == self.value:
            return
        if value["settings"]["warmth"] != self.value["settings"]["warmth"]:
            self.apply_warmth(value["settings"]["warmth"])
        self.emit(value)
        self.save()

    def adjust(self, **settings: int) -> None:
        self.commit(settings={**self.value["settings"], **{key: clamp(key, v) for key, v in settings.items()}})

    def reset(self) -> None:
        self.commit(settings=dict(NEUTRAL))

    def apply(self, name: str) -> None:
        preset = self.preset(name)
        if preset is None:
            return
        self.backlight.set(preset["brightness"])
        self.commit(settings={key: preset[key] for key in NEUTRAL}, active=name)

    def store(self, name: str) -> None:
        """Save the current look as `name`; an existing preset with that name is replaced in place."""
        name = name.strip()[:24]
        if not name:
            return
        preset = self.clean({"name": name, "brightness": self.backlight.value or 100, **self.value["settings"]})
        presets = [preset if p["name"] == name else p for p in self.value["presets"]]
        if self.preset(name) is None:
            presets.append(preset)
        self.commit(presets=presets, active=name)

    def delete(self, name: str) -> None:
        self.commit(presets=[p for p in self.value["presets"] if p["name"] != name],
                    active="" if self.value["active"] == name else self.value["active"])

    def save(self) -> None:
        # a slider drag commits every 50ms: one write once it rests
        if not mock.ENABLED and not self.save_timer:
            self.save_timer = GLib.timeout_add(500, self.flush)

    def flush(self) -> bool:
        if self.save_timer:
            GLib.source_remove(self.save_timer)
            self.save_timer = 0
        self.path.parent.mkdir(parents=True, exist_ok=True)
        temp = self.path.with_suffix(".tmp")
        temp.write_text(json.dumps(self.value, ensure_ascii=False, indent=1))
        temp.replace(self.path)
        return False


def check() -> None:
    from tempfile import TemporaryDirectory
    from unittest.mock import patch

    assert sunset(6500) == ["hyprctl", "hyprsunset", "identity"] and sunset(3400)[-1] == "3400"
    with TemporaryDirectory() as directory, patch("services.display.capture") as run:  # never touch the real screen
        light = State(60)
        light.set = light.emit
        path = Path(directory) / "display.json"
        path.write_text('{"settings":{"warmth":null}}')
        store = DisplayState(light, path)
        assert store.value["settings"] == NEUTRAL and path.with_suffix(".broken.json").exists()
        store.adjust(warmth=4000)
        store.adjust(warmth=999)
        assert store.value["settings"] == {"warmth": 2500}
        assert run.call_count == 1  # the startup identity is still running: only the latest warmth waits
        run.call_args.args[1](True, "", "")
        assert run.call_count == 2 and run.call_args.args[0][-1] == "2500"
        store.store(" Mine ")
        assert store.value["active"] == "Mine" and store.preset("Mine")["brightness"] == 60 and not store.modified()
        light.emit(30)
        assert store.modified()
        store.apply("Mine")
        assert light.value == 60 and not store.modified()
        store.delete("Mine")
        assert store.value["active"] == "" and store.preset("Mine") is None
        store.flush()
        assert DisplayState(light, Path(directory) / "display.json").value == store.value  # reloaded from disk
