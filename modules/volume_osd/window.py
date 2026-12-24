"""OSD shown briefly on volume and brightness keys, keyboard layout switches, charger plugs and the iPhone connecting."""

from __future__ import annotations

from typing import Any

from fabric.widgets.box import Box
from gi.repository import GLib

from services.monitors import Monitor
from services.system import BacklightState, BatteryState, KeyboardState
from services.state import JsonState, State
from shared.constants import CONTENT_GAP
from shared.ui import Segmented, meter
from shared.widgets import battery_icon, battery_level, brightness_icon, flag, text, volume_icon, volume_text
from shared.window import OverlayWindow, focused_monitor


class VolumeOSD(OverlayWindow):
    def __init__(self, monitor: Monitor, audio: JsonState, keyboard: KeyboardState, backlight: BacklightState, battery: BatteryState, tether: State):
        # an indicator only: the window never takes focus and closes after 1.5s
        self.icon = text("󰕾", "volume-osd-icon", "volume-osd-glyph")
        self.percent = text("0%", "volume-osd-percent", xalign=1)
        self.scale = meter("volume-osd-meter")
        self.timer = 0
        self.volume_row = Box(spacing=8, h_expand=True, children=[self.icon, self.scale, self.percent])
        self.light_icon = text("󰃠", "volume-osd-icon", "volume-osd-glyph")
        self.light_percent = text("0%", "volume-osd-percent", xalign=1)
        self.light_scale = meter("volume-osd-meter")
        self.brightness_row = Box(spacing=8, h_expand=True, children=[self.light_icon, self.light_scale, self.light_percent])
        self.power_icon = text("󰂄", "volume-osd-icon", "volume-osd-glyph")
        self.power_percent = text("0%", "volume-osd-percent", xalign=1)
        self.power_scale = meter("volume-osd-meter")
        self.power_row = Box(spacing=8, h_expand=True, children=[self.power_icon, self.power_scale, self.power_percent])
        self.plugged = None
        self.phone_icon = text("󰄜", "volume-osd-icon", "volume-osd-glyph")
        self.phone_label = text("", "volume-osd-label", xalign=0)
        self.phone_row = Box(spacing=8, h_expand=True, children=[self.phone_icon, self.phone_label])
        self.phone = None
        self.layouts = Segmented(tuple(name.upper() for name in KeyboardState.LAYOUTS), "layout-osd-segments")
        self.caps_badge = text("CAPS", "caps", "layout-osd-caps")
        self.caps_badge.set_no_show_all(True)
        self.layout_row = Box(spacing=8, h_expand=True, style_classes=("layout-osd-row",), children=[self.layouts, self.caps_badge])
        self.layout = None
        body = Box(style_classes=("volume-osd",), children=[self.volume_row, self.brightness_row, self.power_row, self.phone_row, self.layout_row])
        super().__init__(
            monitor,
            title="fabric-volume-osd",
            anchor="bottom",
            margin=(0, 0, CONTENT_GAP, 0),
            size=(230, 58),
            child=body,
        )
        audio.subscribe(self.update)
        keyboard.subscribe(self.update_layout)
        backlight.subscribe(self.update_brightness)
        battery.subscribe(self.update_power)
        tether.subscribe(self.update_phone)

    def update(self, value: dict[str, Any]) -> None:
        muted = bool(value.get("muted"))
        volume = int(value.get("vol", 0))
        self.icon.set_label(volume_icon(volume, muted))
        self.percent.set_text(volume_text(volume, muted))
        self.scale.set_fraction(min(volume, 100) / 100)
        flag(self.scale, "dim", muted)
        flag(self.scale, "warn", volume > 100 and not muted)  # boost past 100% (the volume keys cap at 200%)
        flag(self.percent, "warn", volume > 100 and not muted)

    def update_brightness(self, value: int | None) -> None:
        value = value or 0
        self.light_icon.set_label(brightness_icon(value))
        self.light_percent.set_text(f"{value}%")
        self.light_scale.set_fraction(value / 100)

    def update_power(self, value: dict[str, Any] | None) -> None:
        if value is None:  # no battery
            return
        plugged, pct = value["plugged"], value["pct"]
        self.power_icon.set_label(battery_icon(pct, plugged))
        self.power_icon.set_tooltip_text("Charger connected" if plugged else "On battery")
        self.power_percent.set_text(f"{pct}%")
        self.power_scale.set_fraction(pct / 100)
        level = battery_level(pct, draining=not plugged)
        flag(self.power_scale, "warn", level == "warn")
        flag(self.power_scale, "alert", level == "alert")
        # like the layout: the first value is the startup state, only a plug or an unplug opens the OSD
        if self.plugged is not None and plugged != self.plugged:
            self.open_temporarily(self.power_row)
        self.plugged = plugged

    def update_phone(self, value: dict[str, Any]) -> None:
        phone = value.get("phone")
        if phone is None:  # tetherd away or not answered yet: no news, and the next answer is a baseline
            self.phone = None
            return
        self.phone_icon.set_label("󰄜" if phone else "󰥐")
        self.phone_label.set_text("iPhone connected" if phone else "iPhone disconnected")
        flag(self.phone_label, "dim", not phone)
        if self.phone is not None and phone != self.phone:
            self.open_temporarily(self.phone_row)
        self.phone = phone

    def update_layout(self, value: dict[str, Any]) -> None:
        layout = value.get("layout")
        self.layouts.select((layout or "").upper(), animate=self.layout is not None)  # the startup state just lands
        caps = bool(value.get("caps"))
        flag(self.layouts, "caps-lock", caps)
        self.caps_badge.set_visible(caps)
        # the first value is the startup state, not a switch
        if self.layout is not None and layout != self.layout:
            self.open_temporarily(self.layout_row)
        self.layout = layout

    def open_temporarily(self, row: Box | None = None) -> None:
        row = row or self.volume_row
        if self.timer:
            GLib.source_remove(self.timer)
        if target := focused_monitor():
            self.move_to_monitor(target)
        # only the asked row: show_all() first would size the window to every row side by side
        for other in (self.volume_row, self.brightness_row, self.power_row, self.phone_row, self.layout_row):
            other.show_all() if other is row else other.hide()
        self.resize(1, 1)  # a GTK window never shrinks by itself: back down to this row (the size request keeps 230x58)
        self.show()
        self.timer = GLib.timeout_add(1500, self.close_timer)

    def close_timer(self) -> bool:
        self.timer = 0
        self.hide()
        return False
