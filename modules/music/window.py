"""Music popup over MPRIS (services/player.py)."""

from __future__ import annotations

import os
import time
from typing import Any, Callable

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from fabric.widgets.eventbox import EventBox
from gi.repository import Gdk, GdkPixbuf, GLib, Gtk

from modules.music.logic import local_art_path
from services.monitors import Monitor
from services.player import IDLE, Player, clock
from shared.constants import POPUP_TOP
from shared.ui import ArtBox, icon_button, meter
from shared.widgets import cursor, flag, line, rounded, square, text
from shared.window import Centered, PopupWindow


DRIFT_US = 1_500_000  # a report this far off the extrapolated position is a seek, not latency


class AlbumCover(Box):
    """Local album art or the same note in both players."""

    def __init__(self, side: int):
        self.side = side
        self.note = text("󰝚", "music-note")
        self.note.set_hexpand(True)
        self.art_key: tuple[str, float] | None = None
        self.pixbuf: GdkPixbuf.Pixbuf | None = None
        super().__init__(size=(side, side), v_align="center", children=[self.note])

    def update(self, value: dict[str, Any]) -> None:
        # update() runs on every player change; decode the cover only when it changes.
        try:
            art = local_art_path(str(value.get("art", "")))
            key = (art, os.stat(art).st_mtime) if art else None
        except (OSError, ValueError):
            key = None
        if key == self.art_key:
            return
        self.art_key = key
        pixbuf = None
        if key:
            try:
                pixbuf = GdkPixbuf.Pixbuf.new_from_file_at_scale(key[0], self.side * 2, self.side * 2, True)
            except GLib.Error:
                pass
        self.pixbuf = pixbuf
        self.children = [rounded(square(pixbuf, self.side)) if pixbuf else self.note]
        self.show_all()


class MusicWindow(PopupWindow):
    def __init__(self, monitor: Monitor, music: Player):
        self.status = text("STOPPED", "ui-kicker", xalign=0)
        # line(): long titles ellipsize inside the fixed popup instead of widening the window
        self.track = line("No media player", "music-popup-title")
        self.artist = line("Start a player to see track details", "music-popup-artist")
        # which player the popup drives; click hands off to the next one (PC <-> iPhone)
        self.source_name = line("", chars=16)
        self.source_name.set_hexpand(False)
        self.source_icon, self.source_swap = text("", "music-source-icon"), text("󰓡", "music-source-icon")
        self.source_swap.set_no_show_all(True)
        self.source = cursor(Button(child=Box(spacing=5, children=[self.source_icon, self.source_name, self.source_swap]), style_classes=("music-source",), visible=False), "pointer")
        self.source.set_no_show_all(True)  # update() owns its visibility
        self.play = cursor(Button(label="󰐊", style_classes=("music-button", "music-main", "music-control-icon")), "pointer")
        self.progress = meter("music-progress", glide=False)
        self.progress.get_accessible().set_name("Playback position")
        self.elapsed = text("0:00", "music-time")
        self.duration = text("0:00", "music-time")
        self.cover = AlbumCover(116)
        # the player reports the position on changes and every few seconds; between reports it is extrapolated per frame
        # (MPRIS: position advances at Rate while Playing), so the bar glides instead of stepping
        self.playhead: tuple[float, float] = (0.0, time.monotonic())  # (position µs, monotonic time)
        self.length, self.playing, self.track_key = 1, False, ""
        self.ticker = 0

        def control(action: Callable[[], None]) -> Callable[..., None]:
            return lambda *_: action()

        self.play.connect("clicked", control(music.play_pause))
        self.play.connect("map", lambda *_: self.play.grab_focus())  # Space should play, not close the popup
        # a click or drag on the progress bar seeks there
        seek_area = cursor(
            EventBox(events=("button-press", "button-release", "pointer-motion", "enter-notify", "leave-notify"), child=self.progress),
            "pointer",
            active="grabbing",
        )
        seek_area.connect("enter-notify-event", lambda *_: flag(self.progress, "hover", True) or False)
        seek_area.connect("leave-notify-event", lambda _w, event: (event.detail != Gdk.NotifyType.INFERIOR and flag(self.progress, "hover", False)) or False)
        seek_area.connect("button-press-event", lambda widget, event: event.button == 1 and (self.seek(music, event.x / max(widget.get_allocated_width(), 1)) or True))
        seek_area.connect("motion-notify-event", lambda widget, event: bool(event.state & Gdk.ModifierType.BUTTON1_MASK) and (self.seek(music, event.x / max(widget.get_allocated_width(), 1)) or True))
        seek_area.set_tooltip_text("Click, drag or press ← / → to seek")
        self.source.connect("clicked", control(music.switch))
        close = icon_button("󰅖", lambda *_: self.hide(), "music-close", tooltip="Close")
        close.set_valign(Gtk.Align.START)
        self.controls = Box(spacing=6, h_align="start", style_classes=("music-controls",), children=[
            icon_button("󰒮", lambda *_: music.previous(), "music-button", "music-control-icon", tooltip="Previous"),
            self.play,
            icon_button("󰒭", lambda *_: music.next(), "music-button", "music-control-icon", tooltip="Next"),
        ])
        for child in self.controls.get_children():
            child.set_valign(Gtk.Align.CENTER)
        self.timeline = Box(orientation="v", children=[
            seek_area, Box(children=[self.elapsed, Box(h_expand=True), self.duration]),
        ])
        self.timeline.set_no_show_all(True)
        self.controls.set_no_show_all(True)
        self.popup = ArtBox(
            20,
            orientation="v",
            spacing=8,
            style_classes=("music-popup",),
            children=[
                Box(spacing=16, style_classes=("music-popup-head",), children=[
                    self.cover,
                    Box(orientation="v", spacing=3, h_expand=True, v_align="center", children=[
                        Box(spacing=8, children=[self.status, self.source]), self.track, self.artist, self.controls,
                    ]),
                    close,
                ]),
                self.timeline,
            ],
        )
        super().__init__(
            monitor,
            title="fabric-music",
            dismissible=True,
            anchor="top",
            margin=(POPUP_TOP, 0, 0, 0),
            size=(460, -1),
            child=self.popup,
        )
        # D-Bus signals are watched only while the popup is shown.
        self.music = music
        self.connect("show", lambda *_: (music.start(), self.update(music.value), self.start_ticker()))
        self.connect("hide", lambda *_: (music.stop(), self.stop_ticker()))
        music.subscribe(self.update)
        Centered.add(self)

    def _on_key_press(self, widget: Any, event: Gdk.EventKey) -> bool:
        if event.keyval in (Gdk.KEY_Left, Gdk.KEY_Right) and self.timeline.get_visible():
            delta = -5_000_000 if event.keyval == Gdk.KEY_Left else 5_000_000
            self.seek(self.music, (self.position() + delta) / self.length)
            return True
        return super()._on_key_press(widget, event)

    def update(self, value: dict[str, Any]) -> None:
        if not self.get_visible():
            return
        players = int(value.get("players", 0))
        if not players:
            value = IDLE
        self.controls.set_visible(players > 0)
        status = str(value.get("status", "Stopped"))
        self.status.set_text("NOW PLAYING" if status == "Playing" else status.upper())
        source = str(value.get("source", ""))
        self.source_icon.set_text("󰄜" if value.get("phone") else "󰍹")
        self.source_name.set_text(source)
        self.source_swap.set_visible(players > 1)
        self.source.set_tooltip_text(f"Switch player · {source}" if players > 1 else source)
        self.source.get_accessible().set_name(self.source.get_tooltip_text() or "Player")
        self.source.set_sensitive(players > 1)
        self.source.set_visible(bool(source))
        self.track.set_text(str(value.get("title", "Unknown track")))
        self.track.set_tooltip_text(self.track.get_text())
        self.artist.set_text(str(value.get("artist", "Unknown artist")))
        self.artist.set_tooltip_text(self.artist.get_text())
        self.cover.update(value)
        self.popup.set_art(self.cover.pixbuf)
        self.play.get_accessible().set_name("Pause" if status == "Playing" else "Play")
        self.play.set_tooltip_text(self.play.get_accessible().get_name())
        self.play.set_label("󰏤" if status == "Playing" else "󰐊")
        self.length = max(int(value.get("length", 1)), 1)
        self.timeline.set_visible(self.length > 1)
        self.duration.set_text(str(value.get("duration", "0:00")))
        position, track_key, playing = int(value.get("position", 0)), f"{source}\0{self.track.get_text()}", status == "Playing"
        # re-anchor on a track/state change or a real seek; small differences are latency,
        # and snapping to them would kick the bar back and forth
        if track_key != self.track_key or playing != self.playing or abs(position - self.position()) > DRIFT_US:
            self.playhead = (position, time.monotonic())
        self.track_key, self.playing = track_key, playing
        self.draw_position()

    def seek(self, music: Player, fraction: float) -> None:
        target = min(max(fraction, 0), 1) * self.length
        music.seek(int(target - self.position()))
        self.playhead = (target, time.monotonic())  # at once; the player's Seeked confirms
        self.draw_position()

    def position(self) -> float:
        start, at = self.playhead
        return min(start + (time.monotonic() - at) * 1_000_000 if self.playing else start, self.length)

    def draw_position(self) -> None:
        position = self.position()
        self.progress.set_fraction(min(max(position / self.length, 0), 1))
        if (elapsed := clock(position)) != self.elapsed.get_text():
            self.elapsed.set_text(elapsed)

    def start_ticker(self) -> None:
        if not self.ticker:
            self.ticker = self.add_tick_callback(self.tick)

    def tick(self, *_: Any) -> bool:
        if self.playing:
            self.draw_position()
        return True

    def stop_ticker(self) -> None:
        if self.ticker:
            self.remove_tick_callback(self.ticker)
            self.ticker = 0
