"""Control center: network, Bluetooth, iPhone, Screen Mirroring, Now Playing, brightness, volume, notifications and
Focus in one dropdown, like macOS Control Center. A module drills into its full page inside the same panel: the page
slides in from the right, its title (or Esc) slides back home, Esc at home closes."""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from gi.repository import Gdk, Gio, GLib, Gtk, Pango

from modules.bluetooth.bluez import Bluez
from modules.bluetooth.logic import devices as bt_devices, summary
from modules.music.player import Player
from modules.network.logic import table
from modules.network.window import nmcli
from modules.sound.logic import devices
from services import mock
from services.display import DisplayState
from services.monitors import Monitor
from services.state import JsonState, State
from services.system import BacklightState
from services.tether import Tether, link
from shared.ui import VOLUME_MAX, Slider, lift_inner, slider, volume_slider
from shared.widgets import brightness_icon, flag, run, text, toggle_mute, volume_icon, volume_text
from shared.window import BarPanel

CHEVRON, BACK = "󰅂", "󰅁"
SLIDE = 180  # ms, the in-panel slide the calendar's month change uses


def capture(args: list[str], done: Callable[[str], Any]) -> None:
    """Run a command without blocking the UI; done(stdout), "" if it fails to start."""
    if mock.ENABLED:
        return
    try:
        process = Gio.Subprocess.new(args, Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_SILENCE)
    except GLib.Error:
        done("")
        return
    process.communicate_utf8_async(None, None, lambda proc, result: done(proc.communicate_utf8_finish(result)[1] or ""))


def tile(on_clicked: Callable[..., Any], on_glyph: Callable[..., Any] | None = None) -> tuple[Button, Gtk.Label, Gtk.Label, Gtk.Label]:
    """Toggle tile: a glyph disc lit with the accent while on, title and a detail line.
    on_glyph makes the disc its own button (macOS Bluetooth: the disc switches, the rest opens the page).
    Tiles take keyboard focus: Tab walks them, Enter or Space presses. -> (tile, glyph, title, detail)"""
    glyph, title, detail = text("", "cc-glyph"), text("", "cc-title", xalign=0), text("", "cc-detail", xalign=0)
    for label in (title, detail):
        label.set_ellipsize(Pango.EllipsizeMode.END)
        label.set_max_width_chars(1)  # the tile, not the SSID or speeds, sets the width
    disc: Gtk.Widget = glyph
    if on_glyph is not None:
        disc = Button(child=glyph, style_classes=("cc-disc",), v_align="center", on_clicked=on_glyph)
    button = Button(
        child=Box(spacing=10, children=[disc, Box(orientation="v", v_align="center", h_expand=True, children=[title, detail])]),
        style_classes=("cc-tile",),
        h_expand=True,
        on_clicked=on_clicked,
    )
    if on_glyph is not None:
        lift_inner(button)
    return button, glyph, title, detail


def head(child: Gtk.Widget, on_clicked: Callable[..., Any], *classes: str) -> Button:
    return Button(child=child, style_classes=("cc-head", *classes), on_clicked=on_clicked)


class SliderModule(Box):
    """Full-width module: a header (title, detail, chevron) that opens the module's page, over an
    icon, a slider and its value."""

    def __init__(self, title: str, scale: Slider, open_page: Callable[[], Any], on_icon: Callable[..., Any] | None = None):
        self.detail = text("", "cc-detail", xalign=1)
        self.detail.set_ellipsize(Pango.EllipsizeMode.END)
        self.detail.set_max_width_chars(1)
        self.detail.set_hexpand(True)
        self.icon = Button(style_classes=("cc-icon",), v_align="center")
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


class NowPlaying(Box):
    """What plays, here or on the iPhone (mpris-proxy), with its three controls. Shown only while a
    player has a track; the full popup (Super+M) keeps the cover, the progress and the source switch."""

    def __init__(self, player: Player):
        self.disc = text("󰝚", "cc-glyph", "cc-music-disc")
        self.title, self.artist = text("", "cc-title", xalign=0), text("", "cc-detail", xalign=0)
        for label in (self.title, self.artist):
            label.set_ellipsize(Pango.EllipsizeMode.END)
            label.set_max_width_chars(1)
        self.play = Button(style_classes=("cc-icon", "cc-music-button"), v_align="center", on_clicked=lambda *_: player.play_pause())
        controls = [
            Button(label="󰒮", style_classes=("cc-icon", "cc-music-button"), v_align="center", tooltip_text="Previous", on_clicked=lambda *_: player.previous()),
            self.play,
            Button(label="󰒭", style_classes=("cc-icon", "cc-music-button"), v_align="center", tooltip_text="Next", on_clicked=lambda *_: player.next()),
        ]
        super().__init__(spacing=10, style_classes=("cc-module", "cc-music"), children=[
            self.disc, Box(orientation="v", v_align="center", h_expand=True, children=[self.title, self.artist]), *controls])
        self.set_no_show_all(True)
        player.subscribe(self.update)

    def update(self, value: dict[str, Any]) -> None:
        status = str(value.get("status", "Stopped"))
        self.set_visible(bool(value.get("players")) and status in ("Playing", "Paused"))
        if not self.get_visible():
            return
        self.show_all()
        playing = status == "Playing"
        flag(self, "on", playing)
        self.disc.set_text("󰄜" if value.get("phone") else "󰝚")
        self.title.set_text(str(value.get("title", "")))
        self.title.set_tooltip_text(self.title.get_text())
        source = str(value.get("source", ""))
        self.artist.set_text(" · ".join(part for part in (str(value.get("artist", "")), source) if part))
        self.play.set_label("󰏤" if playing else "󰐊")
        self.play.set_tooltip_text("Pause" if playing else "Play")


class ControlWindow(BarPanel):
    def __init__(
        self,
        monitor: Monitor,
        route: State,
        audio: JsonState,
        sound: JsonState,
        backlight: BacklightState,
        display: DisplayState,
        player: Player,
        mirror: JsonState,
        tether: Tether,
        bluez: Bluez,
        pages: dict[str, Gtk.Widget],
        notifications: Callable[[], Any],
    ):
        self.notifications = notifications

        # Wi-Fi like Bluetooth: the disc switches the radio, the tile opens the page. The route (every
        # second) gives the interface and traffic; the network's name and the radio come from nmcli,
        # read only when the panel opens or the route changes
        self.route: dict[str, Any] = {}
        self.ssid, self.radio, self.has_wifi = "", True, True
        self.network, self.net_glyph, self.net_title, self.net_detail = tile(lambda *_: self.go("network"), lambda *_: self.toggle_wifi())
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

        self.music = NowPlaying(player)
        self.display_state = display
        self.display = SliderModule(
            "Display",
            slider(max_value=100, min_value=1, on_change=backlight.set),
            lambda: self.go("display"),
        )
        self.display.set_no_show_all(True)  # desktops have no backlight
        self.sound = SliderModule(
            "Sound",
            # past the 100% mark is boost (.warn); scroll and the i3 keys go on to 200%
            volume_slider(lambda value: run("wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", f"{value}%")),
            lambda: self.go("sound"),
            toggle_mute,
        )

        # notifications and Focus in one tile: the disc silences popups, the tile opens the center
        self.inbox, self.focus_glyph, inbox_title, self.inbox_detail = tile(lambda *_: self.open_center(), lambda *_: self.toggle_focus())
        self.focus_glyph.set_text("󰽥")
        inbox_title.set_text("Notifications")

        home = Box(
            orientation="v",
            spacing=8,
            style_classes=("cc-home",),
            children=[
                # the radios pair up, then the phone and what it shows here
                Box(spacing=8, homogeneous=True, children=[self.network, self.bt]),
                Box(spacing=8, homogeneous=True, children=[self.phone, self.mirroring]),
                self.music,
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
        self.connect("show", lambda *_: (self.sync_notifications(), self.read_wifi(), player.start()))
        # reopen at home; the player is watched only while the panel is open
        self.connect("hide", lambda *_: (self.stack.set_visible_child_full("home", Gtk.StackTransitionType.NONE), player.stop()))
        route.subscribe(self.update_route)
        audio.subscribe(self.update_audio)
        sound.subscribe(self.update_device)
        backlight.subscribe(self.update_brightness)
        display.subscribe(lambda _value: self.update_preset())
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

    def read_wifi(self) -> None:
        def done(raw: str) -> None:
            rows = [row for row in table(raw) if len(row) == 4]
            wifi = [row for row in rows if row[1] == "wifi"]
            self.has_wifi = bool(wifi)
            self.radio = any(state != "unavailable" for _device, _kind, state, _name in wifi)  # radio off: "unavailable"
            self.ssid = next((name for device, _kind, _state, name in rows if device == self.route.get("iface")), "")
            self.render_network()

        capture(["nmcli", "-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device"], done)

    def toggle_wifi(self) -> None:
        self.radio = not self.radio  # at once; nmcli confirms when it is done
        self.render_network()
        nmcli(["radio", "wifi", "on" if self.radio else "off"], lambda *_: self.read_wifi())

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
        records = getattr(hub, "records", [])
        flag(self.inbox, "on", dnd)
        # who wrote last says more than a bare count
        latest = records[0].app if records else ""
        count = latest if len(records) == 1 else f"{latest} and {len(records) - 1} more" if latest else f"{len(records)}" if records else "None"
        self.inbox_detail.set_text(f"Focus on · {count}" if dnd else count)
        self.focus_glyph.get_parent().set_tooltip_text("Turn off Focus" if dnd else "Focus: silence notification popups")

    def update_route(self, value: dict[str, Any]) -> None:
        changed = value.get("iface") != self.route.get("iface")
        self.route = value
        if changed:
            self.read_wifi()
        self.render_network()

    def render_network(self) -> None:
        value = self.route
        interface = str(value.get("iface", ""))
        wifi = interface.startswith("w")
        self.net_glyph.set_text("󰖩" if wifi or (not interface and self.radio) else "󰈀" if interface else "󰖪")
        self.net_title.set_text("Ethernet" if interface and not wifi else "Wi-Fi")
        self.net_detail.set_text(self.ssid or "Connected" if interface else "Not connected" if self.radio and self.has_wifi else "Off")
        self.network.set_tooltip_text(f"{value.get('ip', '')} on {interface} · ↓ {value.get('down', '')}  ↑ {value.get('up', '')}" if interface else None)
        flag(self.network, "on", bool(interface) or (self.radio and self.has_wifi))
        disc = self.net_glyph.get_parent()
        disc.set_sensitive(self.has_wifi)
        disc.set_tooltip_text("Turn Wi-Fi off" if self.radio else "Turn Wi-Fi on")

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
        status = "Playing" if streaming else {"connected": "Connected", "connecting": "Connecting…", "off": "Off", "away": "Unavailable"}[state]
        battery = value.get("battery") if state == "connected" else None
        self.phone_detail.set_text(f"{battery}% · {status}" if battery is not None else status)
        flag(self.phone_detail, "warn", battery is not None and battery <= 20)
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
        flag(module.scale, "warn", volume > 100 and not muted)
        flag(module.scale, "dim", muted)
        module.scale.sync(min(volume, VOLUME_MAX))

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
        self.update_preset()  # moving brightness can make the preset "Edited"

    def update_preset(self) -> None:
        state = self.display_state
        active = state.value["active"] if state.preset(state.value["active"]) else ""
        self.display.detail.set_text(f"{active or 'Custom'} · Edited" if active and state.modified() else active or "Custom")
