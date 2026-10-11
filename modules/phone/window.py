"""iPhone page: is the phone linked, the switch that links it, its battery, its internet, what it plays here, what it shares.

tetherd holds the Bluetooth link while it is switched on and reconnects on its own; off, it lets go
and stays away until switched back on here (or in the control center's tile), and the phone is dropped
from BlueZ too so its audio stops. Audio is the section that matters most: it says when the phone is
playing through this computer, and what.

Internet is the phone's Personal Hotspot, joined from here (scripts/hotspot.sh): Bluetooth at once, then
the hotspot's Wi-Fi, which Bluetooth wakes; Bluetooth carries it, slowly, while Wi-Fi is out of reach.
The iPhone has to allow others to join: nothing outside Apple's own devices can switch its hotspot on."""

from __future__ import annotations

from typing import Any

from fabric.widgets.box import Box
from gi.repository import Gio, GLib, Gtk, Pango

from services import mock
from services.state import State
from services.tether import Tether, link
from shared.constants import SCRIPTS
from shared.ui import big_value, detail_row, header, meter, page_kwargs, stat_value, switch
from shared.widgets import flag, say, text

STATE = {"connected": "Connected", "connecting": "Connecting…", "off": "Off", "away": "Unavailable"}
DETAIL = {
    "connecting": "Looking for your iPhone",
    "off": "Turn on to link your iPhone",
    "away": "Tether isn't running",
}
# what the phone shares through tetherd, by the bt_connection_changed field that says it is open
PROFILES = (("󰍡", "Messages", "map_open"), ("󰛋", "Contacts", "pbap_open"), ("󰂚", "Notifications", "ancs_ready"))
CARRIED = {"Wi-Fi": "Through its Wi-Fi", "Bluetooth": "Through Bluetooth · slow", "Ethernet": "Through USB"}


def line(*classes: str) -> Gtk.Label:
    label = text("", *classes, xalign=0)
    label.set_ellipsize(Pango.EllipsizeMode.END)
    label.set_max_width_chars(1)  # the page, not the track name, sets the width
    label.set_hexpand(True)
    return label


class PhonePage(Box):
    def __init__(self, tether: Tether, route: State):
        self.tether = tether
        self.syncing = False
        self.route: dict[str, Any] = {}
        self.joining = False  # hotspot.sh on still running: Bluetooth up, Wi-Fi being tried
        self.refused = False  # the last join failed at Bluetooth: the phone isn't sharing

        self.state = big_value()
        self.detail = text("", "ui-detail", xalign=0)
        self.switch = switch(self.on_switch)
        self.charge = stat_value()
        self.charge_meter = meter("thin")
        self.charge_meter.show()  # plain Gtk widget; show_all() stops at the no_show_all section above it
        self.battery = detail_row("Battery", self.charge, self.charge_meter)

        self.net_switch = switch(self.on_internet)
        self.net_detail = text("", "ui-detail", xalign=0)
        self.internet = Box(orientation="v", spacing=6, children=[header("Internet", self.net_switch), self.net_detail])

        # now playing: a disc lit while the phone's audio plays here, the track, where it stands
        self.disc = text("󰎈", "phone-disc")
        self.track = line("phone-track")
        self.source = line("phone-source")
        self.playing = text("", "phone-playing")
        self.codec = text("", "ui-detail")
        self.audio = Box(orientation="v", spacing=8, children=[
            header("Audio", self.codec),
            Box(spacing=10, children=[self.disc, Box(orientation="v", v_align="center", h_expand=True, children=[self.track, self.source]), self.playing]),
        ])

        self.marks: dict[str, Gtk.Label] = {}
        rows = []
        for icon, title, field in PROFILES:
            self.marks[field] = text("", "phone-mark")
            rows.append(Box(spacing=10, style_classes=("phone-row",), children=[
                text(icon, "phone-row-icon"), text(title, "phone-row-title", xalign=0), Box(h_expand=True), self.marks[field]]))
        self.shares = Box(orientation="v", spacing=6, children=[header("Shared"), Box(orientation="v", spacing=2, style_classes=("phone-rows",), children=rows)])
        for widget in (self.battery, self.internet, self.audio, self.shares):
            widget.set_no_show_all(True)

        super().__init__(**page_kwargs(), children=[
            Box(orientation="v", spacing=8, children=[
                Box(spacing=12, children=[Box(orientation="v", spacing=2, h_expand=True, children=[self.state, self.detail]), self.switch]),
                self.battery,
            ]),
            self.internet,
            self.audio,
            self.shares,
        ])
        tether.subscribe(self.update)
        route.subscribe(self.on_route)

    def update(self, value: dict[str, Any]) -> None:
        state = link(value)
        connected = state == "connected"
        self.state.set_text(STATE[state])
        flag(self.state, "dim", not connected)
        self.detail.set_text(f"{value.get('name') or 'iPhone'} · Bluetooth" if connected else DETAIL[state])
        self.syncing = True
        self.switch.set_active(state in ("connected", "connecting"))
        self.syncing = False
        self.switch.set_sensitive(state != "away")
        self.switch.set_tooltip_text("Disconnect, audio too" if self.switch.get_active() else "Connect to the iPhone")

        # the bar's battery rule: orange at 20%, red at 10%
        battery = value.get("battery")
        if battery is not None:
            self.charge.set_text(f"{battery}%")
            self.charge_meter.set_fraction(battery / 100)
            flag(self.charge_meter, "warn", 10 < battery <= 20)
            flag(self.charge_meter, "alert", battery <= 10)
            flag(self.charge, "alert", battery <= 10)
        self.battery.set_visible(connected and battery is not None)

        self.update_internet()
        self.update_audio(value)
        self.audio.set_visible(connected)

        # tetherd's profiles; switched off, only BlueZ's audio can still be up
        enabled = bool(value.get("enabled"))
        profiles = (value.get("profiles") or {}) if enabled else {}
        unread = sum(thread.unread for thread in value.get("threads", []))
        for _icon, _title, field in PROFILES:
            ready = bool(profiles.get(field))
            mark = self.marks[field]
            mark.set_text(f"{unread} unread" if ready and field == "map_open" and unread else "󰄬" if ready else "Waiting" if enabled else "Off")
            flag(mark, "ready", ready)
            flag(mark, "count", ready and field == "map_open" and bool(unread))
            # why it is still waiting, in tetherd's own words: a diagnosis, so on hover, not on the page
            reason = profiles.get("ancs_reason" if field == "ancs_ready" else "profile_reason") or profiles.get("link_reason")
            mark.get_parent().set_tooltip_text(str(reason).removeprefix("Connected. ") if enabled and not ready and reason else None)
        self.shares.set_visible(connected)

    def on_route(self, value: dict[str, Any]) -> None:
        self.route = value
        self.update_internet()

    def update_internet(self) -> None:
        on, kind = bool(self.route.get("hotspot")), str(self.route.get("kind", ""))
        if on:
            message = CARRIED.get(kind, "") + (" · looking for its Wi-Fi" if self.joining else "")
        elif self.joining:
            message = "Connecting…"
        else:
            message = "Turn on Allow Others to Join on the iPhone" if self.refused else "Use the iPhone's mobile data"
        say(self.net_detail, message, self.refused and not on and not self.joining)
        self.net_detail.set_tooltip_text(
            "Its hotspot's Wi-Fi is out of reach: no saved password, or a 5 GHz channel this computer's Wi-Fi region blocks"
            if on and kind == "Bluetooth" and not self.joining else None)
        self.syncing = True
        self.net_switch.set_active(on or self.joining)
        self.syncing = False
        linked = link(self.tether.value) == "connected"
        self.net_switch.set_sensitive(on or linked)  # joining needs the Bluetooth link; leaving doesn't
        self.internet.set_visible(on or linked)
        if self.internet.get_visible():
            self.internet.show_all()

    def on_internet(self, _switch: Gtk.Switch, active: bool) -> bool:
        if self.syncing:
            return False
        self.joining, self.refused = active, False
        self.update_internet()

        def done(proc: Gio.Subprocess | None, result: Gio.AsyncResult | None) -> None:
            if proc is not None:
                proc.wait_finish(result)
            self.joining = False
            self.refused = active and proc is not None and not proc.get_successful()
            self.update_internet()

        if mock.ENABLED:
            GLib.timeout_add(600, lambda: done(None, None))
            return False
        # ponytail: the hotspot's SSID is taken to be the phone's name, iOS's default; a renamed alias breaks Wi-Fi, Bluetooth still joins
        args = [str(SCRIPTS / "hotspot.sh"), "on" if active else "off", getattr(self.tether, "address", ""), str(self.tether.value.get("name") or "iPhone")]
        Gio.Subprocess.new(args, Gio.SubprocessFlags.STDOUT_SILENCE | Gio.SubprocessFlags.STDERR_SILENCE).wait_async(None, done)
        return False

    def update_audio(self, value: dict[str, Any]) -> None:
        audio, player = value.get("audio"), value.get("player")
        streaming = audio == "streaming"
        if player:
            self.track.set_text(player["title"])
            self.source.set_text(" · ".join(part for part in (player["artist"], player["app"]) if part))
        else:
            self.track.set_text("Nothing playing" if audio else "Audio not connected")
            self.source.set_text("Play on the iPhone to hear it here" if audio else "Connects when the iPhone plays to this computer")
        flag(self.track, "dim", not player)
        paused = bool(player) and player["status"] != "playing"
        self.playing.set_text("Playing here" if streaming else "Paused" if paused else "")
        flag(self.playing, "live", streaming)
        flag(self.disc, "live", streaming)
        self.codec.set_text(value.get("codec", "") if audio else "")
        self.audio.set_tooltip_text(f"{player['title']} — {player['artist']}" if player and player["artist"] else None)

    def on_switch(self, _switch: Gtk.Switch, active: bool) -> bool:
        if not self.syncing:
            self.tether.set_enabled(active)
        return False
