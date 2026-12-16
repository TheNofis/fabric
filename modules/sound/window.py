"""Sound page of the control center: output and input volume and device."""

from __future__ import annotations

from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.button import Button

from services.audio import devices, open_mixer, set_default_device, set_source_volume, set_volume, toggle_mute, toggle_source_mute
from services.state import JsonState, State
from shared.ui import VOLUME_MAX, amount, big_value, check, header, list_row, page_kwargs, row_list, slider, volume_slider
from shared.widgets import cursor, flag, volume_icon


def device_icon(kind: str, output: bool) -> str:
    if kind in ("headset", "headphone"):
        return "󰋋"
    return "󰓃" if output else "󰍬"


class Channel(Box):
    """One direction: big volume, mute, slider and the device list. `target` is pactl's
    sink or source; set-default moves the playing streams along (pipewire-pulse). The output's
    volume and mute come from shell.audio (wpctl), the number the bar and the OSD show."""

    def __init__(self, title: str, target: str):
        self.target = target
        self.output = target == "sink"
        self.shown: list[tuple[str, str, str, bool]] | None = None

        self.big = big_value()
        if self.output:
            mute, self.scale = toggle_mute, volume_slider(lambda value: set_volume(f"{value}%"))
        else:
            mute = toggle_source_mute
            self.scale = slider(on_change=lambda value: set_source_volume(f"{value}%"))
        self.scale.get_accessible().set_name(f"{title} volume")
        self.mute = cursor(Button(style_classes=("sound-mute",), on_clicked=mute), "pointer")
        self.list = row_list()
        super().__init__(
            orientation="v",
            spacing=6,
            children=[
                header(title),
                Box(children=[self.big, Box(h_expand=True), self.mute]),
                self.scale,
                self.list,
            ],
        )

    def update(self, items: list[dict[str, Any]], level: dict[str, Any] | None = None) -> None:
        """level: shell.audio's {"vol", "muted"} for the output, over pactl's own reading."""
        current = next((item for item in items if item["default"]), None)
        self.set_visible(current is not None)
        if current is None:
            return
        volume, muted = (int(level.get("vol", 0)), bool(level.get("muted"))) if level else (current["volume"], current["muted"])
        self.big.set_markup("Muted" if muted else amount(volume, "%"))
        flag(self.big, "dim", muted)
        flag(self.big, "warn", volume > 100 and not muted)  # boost: the output slider goes on to VOLUME_MAX
        icon = volume_icon(volume, muted) if self.output else "󰍭" if muted else "󰍬"
        self.mute.set_label(icon)
        self.mute.set_tooltip_text("Unmute" if muted else "Mute")
        self.mute.get_accessible().set_name(f"{self.mute.get_tooltip_text()} {'output' if self.output else 'microphone'}")
        flag(self.mute, "active", muted)
        flag(self.scale, "dim", muted)
        flag(self.scale, "warn", volume > 100 and not muted)
        self.scale.sync(min(volume, VOLUME_MAX if self.output else 100))

        # rebuild the rows only when the list itself changes, not on every volume step
        shown = [(item["name"], item["label"], item["kind"], item["default"]) for item in items]
        if shown == self.shown:
            return
        self.shown = shown
        self.list.children = [self.row(*entry) for entry in shown]
        self.list.show_all()

    def row(self, name: str, label: str, kind: str, default: bool) -> Button:
        return list_row(
            device_icon(kind, self.output),
            label,
            check(default),
            classes=("default",) if default else (),
            on_clicked=lambda *_: set_default_device(self.target, name),
            tooltip=label,
            max_chars=28,
        )


class SoundPage(Box):
    def __init__(self, state: JsonState, audio: State):
        self.stream, self.audio = state, audio
        self.output = Channel("Output", "sink")
        self.input = Channel("Input", "source")
        self.output.set_no_show_all(True)
        self.input.set_no_show_all(True)
        settings = cursor(Button(
            label="Sound Settings…",
            style_classes=("sound-settings",),
            on_clicked=lambda *_: (self.get_toplevel().hide(), open_mixer()),
        ), "pointer")
        super().__init__(**page_kwargs(), children=[self.output, self.input, settings])
        state.subscribe(lambda _value: self.update())
        audio.subscribe(lambda _value: self.update())
        self.connect("map", lambda *_: self.update())

    def update(self) -> None:
        if not self.get_mapped():
            return  # every volume step; map renders
        value = self.stream.value
        self.output.update(devices(value.get("sinks", []), value.get("sink", "")), self.audio.value)
        self.input.update(devices(value.get("sources", []), value.get("source", "")))
