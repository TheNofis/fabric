"""Control center: network, Bluetooth, Focus, iPhone, Screen Mirroring, brightness, volume and notifications in one
dropdown, like macOS Control Center. A module drills into its full page inside the same panel: the page
slides in from the right, its title (or Esc) slides back home, Esc at home closes."""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from gi.repository import Gdk, Gtk, Pango

from modules.bluetooth.bluez import Bluez
from modules.bluetooth.logic import devices as bt_devices, summary
from modules.sound.logic import devices
from services.monitors import Monitor
from services.state import JsonState, State
from services.system import BacklightState
from services.tether import Tether, link
from shared.ui import Slider, lift_inner, slider
from shared.widgets import brightness_icon, flag, run, text, toggle_mute, volume_icon, volume_text
from shared.window import BarPanel

CHEVRON, BACK = "󰅂", "󰅁"
SLIDE = 180  # ms, the in-panel slide the calendar's month change uses


def tile(on_clicked: Callable[..., Any], on_glyph: Callable[..., Any] | None = None) -> tuple[Button, Gtk.Label, Gtk.Label, Gtk.Label]:
    """Half-width toggle: a glyph disc lit with the accent while on, title and a detail line.
    on_glyph makes the disc its own button (macOS Bluetooth: the disc switches, the rest opens the page).
    -> (tile, glyph, title, detail)"""
    glyph, title, detail = text("", "cc-glyph"), text("", "cc-title", xalign=0), text("", "cc-detail", xalign=0)
    for label in (title, detail):
        label.set_ellipsize(Pango.EllipsizeMode.END)
        label.set_max_width_chars(1)  # the tile, not the SSID or speeds, sets the width
    disc: Gtk.Widget = glyph
    if on_glyph is not None:
        disc = Button(child=glyph, style_classes=("cc-disc",), v_align="center", on_clicked=on_glyph)
        disc.set_can_focus(False)
    button = Button(
        child=Box(spacing=10, children=[disc, Box(orientation="v", v_align="center", h_expand=True, children=[title, detail])]),
        style_classes=("cc-tile",),
        h_expand=True,
        on_clicked=on_clicked,
    )
    button.set_can_focus(False)
    if on_glyph is not None:
        lift_inner(button)
    return button, glyph, title, detail


def head(child: Gtk.Widget, on_clicked: Callable[..., Any], *classes: str) -> Button:
    button = Button(child=child, style_classes=("cc-head", *classes), on_clicked=on_clicked)
    button.set_can_focus(False)
    return button


class SliderModule(Box):
    """Full-width module: a header (title, detail, chevron) that opens the module's page, over an
    icon, a slider and its value."""

    def __init__(self, title: str, scale: Slider, open_page: Callable[[], Any], on_icon: Callable[..., Any] | None = None):
        self.detail = text("", "cc-detail", xalign=1)
        self.detail.set_ellipsize(Pango.EllipsizeMode.END)
        self.detail.set_max_width_chars(1)
        self.detail.set_hexpand(True)
        self.icon = Button(style_classes=("cc-icon",), v_align="center")
        self.icon.set_can_focus(False)
        if on_icon is None:
            self.icon.set_sensitive(False)
        else:
            self.icon.connect("clicked", on_icon)
        self.value = text("", "cc-value", xalign=1)
        self.scale = scale
        super().__init__(
            orientation="v",
            spacing=6,
            style_classes=("cc-module",),
            children=[
                head(Box(spacing=10, children=[text(title, "cc-title"), self.detail, text(CHEVRON, "cc-chevron")]), lambda *_: open_page()),
                Box(spacing=8, children=[self.icon, scale, self.value]),
            ],
        )


class ControlWindow(BarPanel):
    def __init__(
        self,
        monitor: Monitor,
        route: State,
        audio: JsonState,
        sound: JsonState,
        backlight: BacklightState,
        mirror: JsonState,
        tether: Tether,
        bluez: Bluez,
        pages: dict[str, Gtk.Widget],
        notifications: Callable[[], Any],
    ):
        self.notifications = notifications

        self.network, self.net_glyph, self.net_title, self.net_detail = tile(lambda *_: self.go("network"))
        self.focus, self.focus_glyph, focus_title, self.focus_detail = tile(lambda *_: self.toggle_focus())
        self.focus_glyph.set_text("󰽥")
        focus_title.set_text("Focus")
        # the AirPlay receiver (uxplay); the phone's screen opens in uxplay's own window
        self.mirror = mirror
        self.mirroring, self.mirror_glyph, mirror_title, self.mirror_detail = tile(lambda *_: self.toggle_mirror())
        mirror_title.set_text("Mirroring")  # half a tile: "Screen Mirroring" would cut off
        # the iPhone link: the disc switches it, the tile opens its page
        self.tether = tether
        self.phone, self.phone_glyph, phone_title, self.phone_detail = tile(lambda *_: self.go("phone"), lambda *_: self.toggle_phone())
        phone_title.set_text("iPhone")
        # Bluetooth the macOS way: the disc switches the radio, the tile opens its page
        self.bluez = bluez
        self.bt, self.bt_glyph, bt_title, self.bt_detail = tile(lambda *_: self.go("bluetooth"), lambda *_: bluez.power(not bluez.value["powered"]))
        bt_title.set_text("Bluetooth")

        self.display = SliderModule(
            "Display",
            slider(max_value=100, min_value=1, on_change=backlight.set),
            lambda: self.go("display"),
        )
        self.display.set_no_show_all(True)  # desktops have no backlight
        self.sound = SliderModule(
            "Sound",
            # the slider stops at 100%; scroll and the i3 keys boost to 200%, shown as .warn
            slider(on_change=lambda value: run("wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", f"{value}%")),
            lambda: self.go("sound"),
            toggle_mute,
        )

        self.count = text("", "cc-count")
        self.inbox = Button(
            child=Box(spacing=10, children=[text("󰂚", "cc-row-icon"), text("Notifications", "cc-title"), Box(h_expand=True), self.count, text(CHEVRON, "cc-chevron")]),
            style_classes=("cc-row",),
            on_clicked=lambda *_: self.open_center(),
        )
        self.inbox.set_can_focus(False)

        home = Box(
            orientation="v",
            spacing=8,
            style_classes=("cc-home",),
            children=[
                # the radios pair up; Focus is a mode, not a link, so it takes the full width (macOS)
                Box(spacing=8, homogeneous=True, children=[self.network, self.bt]),
                Box(spacing=8, homogeneous=True, children=[self.phone, self.mirroring]),
                self.focus,
                self.display,
                self.sound,
                self.inbox,
            ],
        )
        # one width for every page, so the panel only grows or shrinks downwards; the height eases
        self.stack = Gtk.Stack(hhomogeneous=True, vhomogeneous=False, interpolate_size=True, transition_duration=SLIDE)
        self.stack.add_named(home, "home")
        self.stack.show()  # plain Gtk widget: hidden, it measures 0 when toggle_at places the panel
        for name, title in (("network", "Network"), ("bluetooth", "Bluetooth"), ("phone", "iPhone"), ("display", "Display"), ("sound", "Sound")):
            back = head(Box(spacing=6, children=[text(BACK, "cc-back-icon"), text(title, "cc-page-title")]), lambda *_: self.go("home"), "cc-back")
            back.set_tooltip_text("Back to Control Center (Esc)")
            self.stack.add_named(Box(orientation="v", style_classes=("cc-page",), children=[back, pages[name]]), name)
        body = Box(style_classes=("popup", "cc"), children=[self.stack])
        super().__init__(monitor, "control", body, radius=20, hotkey="s")
        self.slot: Gtk.Widget | None = None  # the bar's status cluster, set by the bar: Super+S drops the panel from it
        self.connect("show", lambda *_: self.sync_notifications())
        self.connect("hide", lambda *_: self.stack.set_visible_child_full("home", Gtk.StackTransitionType.NONE))  # reopen at home
        route.subscribe(self.update_route)
        audio.subscribe(self.update_audio)
        sound.subscribe(self.update_device)
        backlight.subscribe(self.update_brightness)
        mirror.subscribe(self.update_mirror)
        tether.subscribe(self.update_phone)
        bluez.subscribe(self.update_bluetooth)

    def go(self, name: str) -> None:
        if name == self.stack.get_visible_child_name():
            return
        # drilling in moves forward (from the right), home moves back
        direction = Gtk.StackTransitionType.SLIDE_RIGHT if name == "home" else Gtk.StackTransitionType.SLIDE_LEFT
        self.stack.set_visible_child_full(name, direction)
        self.set_focus(None)  # else GTK rings the new page's first button once Esc made focus visible

    def _on_key_press(self, widget: Any, event: Gdk.EventKey) -> bool:
        # Esc steps back a level; the popup's own handler closes from home
        if event.keyval == Gdk.KEY_Escape and self.stack.get_visible_child_name() != "home":
            self.go("home")
            return True
        return super()._on_key_press(widget, event)

    def open_center(self) -> None:
        self.hide()
        hub = self.notifications()
        if hub is not None:
            hub.center_window.show_all()

    def toggle_focus(self) -> None:
        hub = self.notifications()
        if hub is not None:
            hub.toggle_dnd()
        self.sync_notifications()

    def toggle_mirror(self) -> None:
        if self.mirror.running:
            self.mirror.stop()
            self.mirror.emit({"state": "off"})
        else:
            self.mirror.start()

    def toggle_phone(self) -> None:
        state = link(self.tether.value)
        if state != "away":
            self.tether.set_enabled(state == "off")

    def sync_notifications(self) -> None:
        hub = self.notifications()
        dnd = bool(getattr(hub, "dnd", False))
        flag(self.focus, "on", dnd)
        self.focus_detail.set_text("On" if dnd else "Off")
        self.focus.set_tooltip_text("Turn off Do Not Disturb" if dnd else "Silence notification popups")
        count = len(getattr(hub, "records", []))
        self.count.set_text(str(count) if count else "")

    def update_route(self, value: dict[str, Any]) -> None:
        interface = str(value.get("iface", ""))
        wifi = interface.startswith("w")
        self.net_glyph.set_text("󰖪" if not interface else "󰖩" if wifi else "󰈀")
        self.net_title.set_text("Offline" if not interface else "Wi-Fi" if wifi else "Ethernet")
        self.net_detail.set_text(f"↓ {value.get('down', '')}  ↑ {value.get('up', '')}" if interface else "Not connected")
        self.network.set_tooltip_text(f"{value.get('ip', '')} on {interface}" if interface else None)
        flag(self.network, "on", bool(interface))

    def update_mirror(self, value: dict[str, Any]) -> None:
        state, device, error = value.get("state"), value.get("device", ""), value.get("error", "")
        self.mirror_glyph.set_text("󰄙" if state == "connected" else "󰞊" if state == "error" else "󰄘")
        self.mirror_detail.set_text(
            f"Mirroring {device}" if state == "connected"
            else f"Visible as {value.get('name', '')}" if state == "waiting"
            else error if state == "error" else "Off"
        )
        flag(self.mirror_detail, "warn", state == "error")
        flag(self.mirroring, "on", state in ("waiting", "connected"))
        self.mirroring.set_tooltip_text(
            "Receive AirPlay from an iPhone, iPad or Mac" if state == "off"
            else "Turn off" if state != "error" else f"{error}. Click to dismiss"
        )

    def update_phone(self, value: dict[str, Any]) -> None:
        state = link(value)
        self.phone_glyph.set_text("󰥐" if state in ("off", "away") else "󰄜")
        streaming = state == "connected" and value.get("audio") == "streaming"
        self.phone_detail.set_text("Playing audio" if streaming else {"connected": "Connected", "connecting": "Connecting…", "off": "Off", "away": "Unavailable"}[state])
        flag(self.phone, "on", state in ("connected", "connecting"))
        flag(self.phone, "pending", state == "connecting")
        self.phone_glyph.get_parent().set_tooltip_text(  # the disc
            "Tether isn't running" if state == "away" else "Turn on" if state == "off" else "Disconnect")

    def update_bluetooth(self, value: dict[str, Any]) -> None:
        present, powered = bool(value.get("path")), bool(value.get("powered"))
        connected = [d for d in bt_devices(value.get("objects", {}), value.get("path", ""))[0] if d["connected"]] if powered else []
        self.bt_glyph.set_text("󰂱" if connected else "󰂯" if powered else "󰂲")
        self.bt_detail.set_text(summary(powered, connected) if present else "Unavailable")
        flag(self.bt, "on", powered)
        self.bt_glyph.get_parent().set_sensitive(present)  # the disc
        self.bt_glyph.get_parent().set_tooltip_text("Turn off" if powered else "Turn on")

    def update_audio(self, value: dict[str, Any]) -> None:
        muted, volume = bool(value.get("muted")), int(value.get("vol", 0))
        module = self.sound
        module.icon.set_label(volume_icon(volume, muted))
        module.icon.set_tooltip_text("Unmute" if muted else "Mute")
        flag(module.icon, "active", muted)
        module.value.set_text(volume_text(volume, muted))
        flag(module.value, "warn", volume > 100 and not muted)
        flag(module.scale, "dim", muted)
        module.scale.sync(min(volume, 100))

    def update_device(self, value: dict[str, Any]) -> None:
        current = next((item for item in devices(value.get("sinks", []), value.get("sink", "")) if item["default"]), None)
        self.sound.detail.set_text(current["label"] if current else "")
        self.sound.detail.set_tooltip_text(current["label"] if current else None)

    def update_brightness(self, value: int | None) -> None:
        self.display.set_visible(value is not None)
        if value is None:
            return
        self.display.icon.set_label(brightness_icon(value))
        self.display.value.set_text(f"{value}%")
        self.display.scale.sync(value)
