"""Control center: network, Bluetooth, iPhone, Screen Mirroring, Now Playing, brightness, volume, notifications and
Focus in one dropdown, like macOS Control Center. A module drills into its full page inside the same panel: the page
slides in from the right, its title (or Esc) slides back home, Esc at home closes."""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from gi.repository import Gdk, Gtk

from modules.music.window import AlbumCover
from services import mock
from services.audio import devices, set_volume, toggle_mute
from services.bluez import Bluez, devices as bt_devices, summary
from services.display import DisplayState
from services.hotspot import HotspotState
from services.monitors import Monitor
from services.network import WifiRadio, read_devices
from services.player import Player
from services.state import JsonState, State
from services.system import BacklightState
from services.tether import Tether, link
from shared.ui import VOLUME_MAX, ArtBox, TallSlider, icon_button, lift_inner
from shared.widgets import battery_level, brightness_icon, cursor, flag, line, mirror_icon, network_icon, say, text, volume_icon, volume_text, wrapped
from shared.window import BarPanel

CHEVRON, BACK = "󰅂", "󰅁"
SLIDE = 180  # ms, the in-panel slide the calendar's month change uses


def tile(on_clicked: Callable[..., Any], on_glyph: Callable[..., Any] | None = None, drill: bool = False) -> tuple[Button, Gtk.Label, Gtk.Label, Gtk.Label]:
    """Toggle tile: a glyph disc lit while on, title and a detail line.
    on_glyph makes the disc its own button (macOS Bluetooth: the disc switches, the rest opens the page).
    drill adds a subtle chevron on drill-in tiles so they differ visually from direct toggles. -> (tile, glyph, title, detail)"""
    # line(): the tile, not the SSID or speeds, sets the width
    glyph, title, detail = text("", "cc-glyph"), line("", "cc-title"), line("", "cc-detail")
    disc: Gtk.Widget = glyph
    if on_glyph is not None:
        disc = cursor(Button(child=glyph, style_classes=("cc-disc",), v_align="center", on_clicked=on_glyph), "pointer")
    children: list[Gtk.Widget] = [disc, Box(orientation="v", spacing=2, v_align="center", h_expand=True, children=[title, detail])]
    if drill:
        children.append(text(CHEVRON, "cc-chevron"))
    button = cursor(Button(
        child=Box(spacing=10, children=children),
        style_classes=("cc-tile",),
        h_expand=True,
        on_clicked=on_clicked,
    ), "pointer")
    if on_glyph is not None:
        lift_inner(button)
    title.connect("notify::label", lambda *_: button.get_accessible().set_name(title.get_text()))
    detail.connect("notify::label", lambda *_: button.get_accessible().set_description(detail.get_text()))
    if on_glyph is not None:
        disc.connect("notify::tooltip-text", lambda *_: disc.get_accessible().set_name(disc.get_tooltip_text()))
    return button, glyph, title, detail


def head(child: Gtk.Widget, on_clicked: Callable[..., Any], *classes: str) -> Button:
    return cursor(Button(child=child, style_classes=("cc-head", *classes), on_clicked=on_clicked), "pointer")


class SliderModule(Box):
    """A tall slider under its name: the header opens the module's page, the value and the icon sit on the fill."""

    def __init__(self, title: str, scale: TallSlider, open_page: Callable[[], Any], on_icon: Callable[..., Any] | None = None):
        self.detail = line("", "cc-detail")
        self.value = text("", "cc-value")
        self.value.set_valign(Gtk.Align.START)
        self.icon = cursor(Button(style_classes=("cc-icon",), h_align="center", v_align="end"), "pointer")
        if on_icon is None:
            self.icon.set_sensitive(False)
            self.icon.get_accessible().set_name(title)
        else:
            self.icon.connect("clicked", on_icon)
        scale.get_accessible().set_name("Brightness" if title == "Display" else "Output volume")
        self.scale = scale
        cell = Gtk.Overlay(child=scale, visible=True)
        for child in (self.value, self.icon):
            cell.add_overlay(child)
        cell.set_overlay_pass_through(self.value, True)
        if on_icon is None:
            cell.set_overlay_pass_through(self.icon, True)
        header = head(Box(orientation="v", children=[Box(spacing=6, children=[text(title, "cc-title"), text(CHEVRON, "cc-chevron")]), self.detail]), lambda *_: open_page())
        header.get_accessible().set_name(title)
        super().__init__(orientation="v", spacing=6, h_expand=True, style_classes=("cc-tall",), children=[header, cell])

        def lit(*_: Any) -> None:
            # dark on the fill, light on the track: whichever the label stands on
            level = scale.level(scale.get_value())
            flag(self.value, "over", level > 0.90)
            flag(self.icon, "over", level > 0.12)

        scale.connect("value-changed", lit)
        lit()


class NowPlaying(ArtBox):
    """What plays, here or on the iPhone (mpris-proxy), with its three controls. Shown only while a
    player has a track; the full popup (Super+M) adds the timeline and the source switch."""

    def __init__(self, player: Player):
        self.cover = AlbumCover(52)
        self.title, self.artist = line("", "cc-title"), line("", "cc-detail")
        self.play = cursor(Button(style_classes=("cc-icon", "cc-music-button"), v_align="center", on_clicked=lambda *_: player.play_pause()), "pointer")
        controls = [
            icon_button("󰒮", lambda *_: player.previous(), "cc-icon", "cc-music-button", tooltip="Previous"),
            self.play,
            icon_button("󰒭", lambda *_: player.next(), "cc-icon", "cc-music-button", tooltip="Next"),
        ]
        super().__init__(14, spacing=12, style_classes=("cc-music",), children=[
            self.cover, Box(orientation="v", spacing=2, v_align="center", h_expand=True, children=[self.title, self.artist]), *controls])
        for control in controls:
            control.set_valign(Gtk.Align.CENTER)
        self.set_no_show_all(True)
        player.subscribe(self.update)

    def update(self, value: dict[str, Any]) -> None:
        status = str(value.get("status", "Stopped"))
        self.set_visible(bool(value.get("players")) and status in ("Playing", "Paused"))
        if not self.get_visible():
            return
        playing = status == "Playing"
        self.cover.update(value)
        self.set_art(self.cover.pixbuf)
        self.title.set_text(str(value.get("title", "")))
        self.title.set_tooltip_text(self.title.get_text())
        source = str(value.get("source", ""))
        self.artist.set_text(" · ".join(part for part in (str(value.get("artist", "")), source) if part))
        self.artist.set_tooltip_text(self.artist.get_text())
        self.play.set_label("󰏤" if playing else "󰐊")
        self.play.get_accessible().set_name("Pause" if playing else "Play")
        self.play.set_tooltip_text("Pause" if playing else "Play")


class ControlWindow(BarPanel):
    def __init__(
        self,
        monitor: Monitor,
        route: State,
        wifi_radio: WifiRadio,
        hotspot: HotspotState,
        audio: JsonState,
        sound: JsonState,
        backlight: BacklightState,
        display: DisplayState,
        player: Player,
        mirror: JsonState,
        tether: Tether,
        bluez: Bluez,
        pages: dict[str, Gtk.Widget],
        notifications: Any,
    ):
        self.notifications = notifications
        self.hotspot = hotspot

        # Wi-Fi like Bluetooth: the disc switches the radio, the tile opens the page. The route (every
        # second) gives the interface and traffic; the network's name and the radio come from nmcli,
        # read only when the panel opens or the route changes
        self.route: dict[str, Any] = {}
        self.ssid, self.radio, self.has_wifi = "", True, True
        self.wifi_read = 0
        self.wifi_radio = wifi_radio
        self.wifi_hint = wrapped("", "ui-hint", chars=38)
        self.wifi_hint.set_no_show_all(True)
        self.network, self.net_glyph, self.net_title, self.net_detail = tile(lambda *_: self.go("network"), lambda *_: wifi_radio.set_enabled(not self.radio), drill=True)
        # the AirPlay receiver (uxplay); the phone's screen opens in uxplay's own window
        self.mirror = mirror
        self.mirroring, self.mirror_glyph, mirror_title, self.mirror_detail = tile(lambda *_: self.toggle_mirror())
        mirror_title.set_text("Mirroring")  # half a tile: "Screen Mirroring" would cut off
        # the iPhone link: the disc switches it, the tile opens its page
        self.tether = tether
        self.phone, self.phone_glyph, phone_title, self.phone_detail = tile(lambda *_: self.go("phone"), lambda *_: self.toggle_phone(), drill=True)
        phone_title.set_text("iPhone")
        # Bluetooth the macOS way: the disc switches the radio, the tile opens its page
        self.bluez = bluez
        self.bt, self.bt_glyph, bt_title, self.bt_detail = tile(lambda *_: self.go("bluetooth"), lambda *_: bluez.power(not bluez.value["powered"]), drill=True)
        bt_title.set_text("Bluetooth")

        self.music = NowPlaying(player)
        self.display_state = display
        self.display = SliderModule(
            "Display",
            TallSlider(backlight.set, 1, 100),
            lambda: self.go("display"),
        )
        self.display.set_no_show_all(True)  # desktops have no backlight
        self.sound = SliderModule(
            "Sound",
            # past the 100% mark is boost (.warn); scroll and the volume keys go on to 200%
            TallSlider(lambda value: set_volume(f"{value}%"), 0, VOLUME_MAX, mark=100),
            lambda: self.go("sound"),
            toggle_mute,
        )

        # notifications and Focus in one tile: the disc silences popups, the tile opens the center
        self.inbox, self.focus_glyph, inbox_title, self.inbox_detail = tile(lambda *_: self.open_center(), lambda *_: self.toggle_focus(), drill=True)
        self.focus_glyph.set_text("󰤄")
        inbox_title.set_text("Notifications")

        # switches on the left, amounts on the right: two columns of the same height
        switches = Box(orientation="v", spacing=10, children=[self.network, self.bt, self.phone, self.mirroring])
        switches.set_homogeneous(True)  # Fabric's Box ignores homogeneous=True in __init__
        body = Gtk.Grid(column_homogeneous=True, column_spacing=10, visible=True)
        body.attach(switches, 0, 0, 1, 1)
        body.attach(Box(spacing=10, children=[self.display, self.sound]), 1, 0, 1, 1)

        home = Box(
            orientation="v",
            spacing=10,
            style_classes=("cc-home",),
            children=[
                self.music,
                body,
                self.wifi_hint,
                self.inbox,
            ],
        )
        # one width for every page, so the panel only grows or shrinks downwards; the height eases
        self.stack = Gtk.Stack(hhomogeneous=True, vhomogeneous=False, interpolate_size=True, transition_duration=SLIDE)
        self.stack.add_named(home, "home")
        self.stack.show()  # plain Gtk widget: hidden, it measures 0 when toggle_at places the panel
        self.pages = pages
        self.back_buttons: dict[str, Button] = {}
        self.last_focus: Gtk.Widget | None = None
        for name, title in (("network", "Network"), ("bluetooth", "Bluetooth"), ("phone", "iPhone"), ("display", "Display"), ("sound", "Sound")):
            back = head(Box(spacing=6, children=[text(BACK, "cc-back-icon"), text(title, "cc-page-title")]), lambda *_: self.go("home"), "cc-back")
            back.set_tooltip_text("Back to Control Center (Esc)")
            back.get_accessible().set_name("Back to Control Center")
            self.back_buttons[name] = back
            self.stack.add_named(Box(orientation="v", style_classes=("cc-page",), children=[back, pages[name]]), name)
        super().__init__(monitor, "control", self.stack)
        self.slot: Gtk.Widget | None = None  # the bar's status cluster, set by the bar: Super+S drops the panel from it
        # the player and the sound devices are watched only while the panel is open; route and Bluetooth
        # render on show, then on change while open
        def on_show(*_: Any) -> None:
            route.viewers += 1
            self.sync_notifications()
            self.read_wifi()
            hotspot.refresh()
            self.update_bluetooth(bluez.value)
            player.start()
            sound.start()

        def on_hide(*_: Any) -> None:
            route.viewers = max(0, route.viewers - 1)
            self.stack.set_visible_child_full("home", Gtk.StackTransitionType.NONE)
            player.stop()
            sound.stop()

        self.connect("show", on_show)
        self.connect("hide", on_hide)
        wifi_radio.subscribe(self.radio_changed)
        route.subscribe(self.update_route)
        hotspot.subscribe(lambda _value: self.get_visible() and self.render_network())
        audio.subscribe(self.update_audio)
        sound.subscribe(self.update_device)
        backlight.subscribe(self.update_brightness)
        display.subscribe(lambda _value: self.update_preset())
        mirror.subscribe(self.update_mirror)
        tether.subscribe(self.update_phone)
        bluez.subscribe(self.update_bluetooth)
        if notifications is not None:
            notifications.dnd_state.subscribe(lambda *_: self.get_visible() and self.sync_notifications())

    def attach_slot(self, slot: Gtk.Widget) -> None:
        self.slot = slot
        self.connect("show", lambda *_: flag(slot, "open", True))
        self.connect("hide", lambda *_: flag(slot, "open", False))

    def go(self, name: str) -> None:
        if name == self.stack.get_visible_child_name():
            return
        keyboard_nav = self.get_focus_visible()
        if name != "home":
            self.last_focus = self.get_focus()
        # drilling in moves forward (from the right), home moves back
        direction = Gtk.StackTransitionType.SLIDE_RIGHT if name == "home" else Gtk.StackTransitionType.SLIDE_LEFT
        self.scroll.get_vadjustment().set_value(0)
        self.stack.set_visible_child_full(name, direction)
        if keyboard_nav:
            if name != "home" and name in self.back_buttons:
                self.back_buttons[name].grab_focus()
            elif name == "home" and self.last_focus is not None and self.last_focus.get_mapped():
                self.last_focus.grab_focus()
        else:
            self.set_focus(None)  # else GTK rings the new page's first button once Esc made focus visible

    def _on_key_press(self, widget: Any, event: Gdk.EventKey) -> bool:
        # Esc steps back a level; the popup's own handler closes from home
        name = self.stack.get_visible_child_name()
        if event.keyval == Gdk.KEY_Escape and name in self.pages:
            page = self.pages[name]
            if name == "network" and page.ap_editing:
                page.close_ap_edit()
            elif name == "network" and page.asking:
                page.ask("")
            elif name in ("network", "bluetooth") and page.open:
                page.toggle_options(page.open)
            else:
                self.go("home")
            return True
        return super()._on_key_press(widget, event)

    def open_center(self) -> None:
        self.hide()
        if self.notifications is not None:
            self.notifications.center_window.move_to_monitor(self.monitor)
            self.notifications.center_window.show_all()

    def read_wifi(self) -> None:
        self.wifi_read += 1
        request = self.wifi_read

        def done(rows: list[list[str]]) -> None:
            if request != self.wifi_read or self.wifi_radio.value[0]:
                return
            wifi = [row for row in rows if row[1] == "wifi"]
            self.has_wifi = bool(wifi)
            self.radio = any(state != "unavailable" for _device, _kind, state, _name in wifi)  # radio off: "unavailable"
            self.ssid = next((name for device, _kind, _state, name in rows if device == self.route.get("iface")), "")
            self.render_network()

        if mock.ENABLED:
            self.render_network()
            return
        read_devices(done)

    def radio_changed(self, value: tuple[bool, bool | None, str]) -> None:
        busy, confirmed, message = value
        if confirmed is not None:
            self.radio = confirmed
        say(self.wifi_hint, message, not busy and bool(message))
        self.render_network()
        if not busy and self.get_visible():
            self.read_wifi()
            self.hotspot.refresh()

    def toggle_focus(self) -> None:
        if self.notifications is not None:
            self.notifications.toggle_dnd()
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
        hub = self.notifications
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
            self.ssid = ""
        if not self.get_visible():
            return  # every second while traffic flows; show reads Wi-Fi and renders
        if changed:
            self.read_wifi()
        self.render_network()

    def render_network(self) -> None:
        ap = self.hotspot.value
        ap_active = bool(ap.get("active"))
        ap_ssid = str(ap.get("active_ssid") or "")
        value = self.route
        interface = str(value.get("iface", ""))
        kind = value.get("kind", "")
        wifi = kind == "Wi-Fi"
        if interface and not (ap_active and wifi):
            self.net_glyph.set_text(network_icon(value))
            self.net_title.set_text("iPhone" if value.get("hotspot") else kind)
            if ap_active and not wifi:
                detail = f"Hotspot · {ap_ssid}" if ap_ssid else "Hotspot active"
            else:
                detail = self.ssid if wifi and self.ssid else "Connected"
            self.net_detail.set_text(detail)
            flag(self.network, "on", True)
        elif ap_active:
            self.net_glyph.set_text("󰀃")
            self.net_title.set_text("Hotspot")
            self.net_detail.set_text(ap_ssid or "Active")
            flag(self.network, "on", True)
        else:
            self.net_glyph.set_text("󰖩" if self.radio else "󰖪")
            self.net_title.set_text("Wi-Fi")
            self.net_detail.set_text("Not connected" if self.radio and self.has_wifi else "Off" if self.has_wifi else "Unavailable")
            flag(self.network, "on", self.radio and self.has_wifi)
        profile = f"{self.ssid} · " if self.ssid and not ap_active else ""
        self.network.set_tooltip_text(
            f"{profile}{value.get('ip', '')} on {interface} · ↓ {value.get('down', '')}  ↑ {value.get('up', '')}"
            if interface else f"Hotspot: {ap_ssid}" if ap_active else None
        )
        disc = self.net_glyph.get_parent()
        pending = self.wifi_radio.value[0]
        flag(self.network, "pending", pending)
        disc.set_sensitive(self.has_wifi and not pending)
        disc.set_tooltip_text(
            "Turn Wi-Fi off (stops hotspot)" if (self.radio and ap_active)
            else "Turn Wi-Fi off" if self.radio
            else "Turn Wi-Fi on"
        )

    def update_mirror(self, value: dict[str, Any]) -> None:
        state, device, error = value.get("state"), value.get("device", ""), value.get("error", "")
        self.mirror_glyph.set_text(mirror_icon(state))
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
        flag(self.phone_detail, "warn", battery is not None and bool(battery_level(battery)))
        flag(self.phone, "on", state in ("connected", "connecting"))
        flag(self.phone, "pending", state == "connecting")
        disc = self.phone_glyph.get_parent()
        disc.set_sensitive(state != "away")
        disc.set_tooltip_text(  # the disc
            "Tether isn't running" if state == "away" else "Connect iPhone" if state == "off" else "Disconnect iPhone")

    def update_bluetooth(self, value: dict[str, Any]) -> None:
        if not self.get_visible():
            return  # a scan changes the tree several times a second; show renders
        present, powered = bool(value.get("path")), bool(value.get("powered"))
        connected = [d for d in bt_devices(value.get("objects", {}), value.get("path", ""))[0] if d["connected"]] if powered else []
        self.bt_glyph.set_text("󰂱" if connected else "󰂯" if powered else "󰂲")
        self.bt_detail.set_text(summary(powered, connected) if present else "Unavailable")
        flag(self.bt, "on", powered)
        self.bt_glyph.get_parent().set_sensitive(present)  # the disc
        self.bt_glyph.get_parent().set_tooltip_text("Turn Bluetooth off" if powered else "Turn Bluetooth on")

    def update_audio(self, value: dict[str, Any]) -> None:
        muted, volume = bool(value.get("muted")), int(value.get("vol", 0))
        module = self.sound
        module.icon.set_label(volume_icon(volume, muted))
        module.icon.get_accessible().set_name("Unmute" if muted else "Mute")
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
        self.display.detail.set_text(f"{active} · Edited" if active and state.modified() else active or "Custom")
        self.display.detail.set_tooltip_text(self.display.detail.get_text())
