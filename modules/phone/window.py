"""iPhone page: is the phone linked, the switch that links it, its battery, what it plays here, what it shares.

tetherd holds the Bluetooth link while it is switched on and reconnects on its own; off, it lets go
and stays away until switched back on here (or in the control center's tile), and the phone is dropped
from BlueZ too so its audio stops. Audio is the section that matters most: it says when the phone is
playing through this computer, and what."""

from __future__ import annotations

from typing import Any

from fabric.widgets.box import Box
from gi.repository import Gtk, Pango

from services.tether import Tether, link
from shared.ui import big_value, detail_row, header, meter, page_kwargs, stat_value, switch
from shared.widgets import flag, text, wrapped

STATE = {"connected": "Connected", "connecting": "Connecting…", "off": "Off", "away": "Unavailable"}
DETAIL = {
    "connecting": "Looking for your iPhone",
    "off": "Turn on to link your iPhone",
    "away": "Tether isn't running",
}
# what the phone shares through tetherd, by the bt_connection_changed field that says it is open
PROFILES = (("󰍡", "Messages", "map_open"), ("󰛋", "Contacts", "pbap_open"), ("󰂚", "Notifications", "ancs_ready"))


def line(*classes: str) -> Gtk.Label:
    label = text("", *classes, xalign=0)
    label.set_ellipsize(Pango.EllipsizeMode.END)
    label.set_max_width_chars(1)  # the page, not the track name, sets the width
    label.set_hexpand(True)
    return label


class PhonePage(Box):
    def __init__(self, tether: Tether):
        self.tether = tether
        self.syncing = False

        self.state = big_value()
        self.detail = text("", "ui-detail", xalign=0)
        self.switch = switch(self.on_switch)
        self.charge = stat_value()
        self.charge_meter = meter("thin")
        self.battery = detail_row("Battery", self.charge, self.charge_meter)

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
        self.reason = wrapped("", "ui-detail", "phone-reason", chars=36)
        for widget in (self.battery, self.audio, self.shares, self.reason):
            widget.set_no_show_all(True)

        super().__init__(**page_kwargs(), children=[
            Box(orientation="v", spacing=8, children=[
                Box(spacing=12, children=[Box(orientation="v", spacing=2, h_expand=True, children=[self.state, self.detail]), self.switch]),
                self.battery,
            ]),
            self.audio,
            self.shares,
            self.reason,
        ])
        tether.subscribe(self.update)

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
        self.show_only(self.battery, connected and battery is not None)

        self.update_audio(value)
        self.show_only(self.audio, connected)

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
        self.show_only(self.shares, connected)
        # tetherd's own words for a link that is up but not whole (notifications not shared yet, say)
        partial = connected and bool(profiles) and not all(profiles.get(f) for *_, f in PROFILES)
        self.reason.set_text(str(profiles.get("link_reason", "")).removeprefix("Connected. ") if partial else "")
        self.show_only(self.reason, bool(self.reason.get_text()))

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

    @staticmethod
    def show_only(widget: Gtk.Widget, visible: bool) -> None:
        widget.set_visible(visible)
        if visible:
            widget.show_all()

    def on_switch(self, _switch: Gtk.Switch, active: bool) -> bool:
        if not self.syncing:
            self.tether.set_enabled(active)
        return False
