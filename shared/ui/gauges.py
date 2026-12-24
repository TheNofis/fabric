"""Drawn amounts: the ring, the tall slider, the day ribbon and the backdrop of album art. Colours come from CSS `color`,
so state classes (warn, alert, dim) restyle them like any label."""

from __future__ import annotations

from collections.abc import Callable
from math import pi
from typing import Any

import cairo
from fabric.widgets.box import Box
from gi.repository import Gdk, GdkPixbuf, Gtk

from shared.accent import backdrop
from shared.ui.controls import Slider, Tween
from shared.widgets import css, flag, text


def capsule(cr: cairo.Context, x: float, y: float, width: float, height: float, radius: float) -> None:
    cr.new_sub_path()
    for cx, cy, turn in ((x + width - radius, y + radius, -0.5), (x + width - radius, y + height - radius, 0), (x + radius, y + height - radius, 0.5), (x + radius, y + radius, 1)):
        cr.arc(cx, cy, radius, turn * pi, (turn + 0.5) * pi)
    cr.close_path()


def css_color(widget: Gtk.Widget) -> tuple[float, float, float, float]:
    color = widget.get_style_context().get_color(widget.get_state_flags())
    return color.red, color.green, color.blue, color.alpha


class Ring(Gtk.Overlay):
    """An amount as an arc that glides to its value, with a label inside; `pace` puts a tick on the track."""

    WIDTH = 7

    def __init__(self, side: int, label: Gtk.Widget):
        super().__init__(halign=Gtk.Align.CENTER)
        self.fraction = self.pace = 0.0
        self.area = css(Gtk.DrawingArea(), "ui-ring")
        self.area.set_size_request(side, side)
        self.area.connect("draw", self.on_draw)
        self.tween = Tween(self.area, lambda: self.fraction, self._set)
        self.add(self.area)
        label.set_halign(Gtk.Align.CENTER)
        label.set_valign(Gtk.Align.CENTER)
        self.add_overlay(label)
        self.show_all()

    def _set(self, value: float) -> None:
        self.fraction = value
        self.area.queue_draw()

    def set_fraction(self, fraction: float, pace: float = 0.0) -> None:
        self.pace = min(max(pace, 0.0), 1.0)
        (self.tween.to if self.area.get_mapped() else self.tween.jump)(min(max(fraction, 0.0), 1.0))
        self.area.queue_draw()

    def on_draw(self, area: Gtk.DrawingArea, cr: cairo.Context) -> bool:
        side = min(area.get_allocated_width(), area.get_allocated_height())
        cr.translate(area.get_allocated_width() / 2, area.get_allocated_height() / 2)
        cr.rotate(-pi / 2)
        radius = (side - self.WIDTH) / 2
        cr.set_line_width(self.WIDTH)
        cr.set_source_rgba(1, 1, 1, 0.12)
        cr.arc(0, 0, radius, 0, 2 * pi)
        cr.stroke()
        if self.fraction > 0:
            cr.set_line_cap(cairo.LINE_CAP_ROUND)
            cr.set_source_rgba(*css_color(area))
            cr.arc(0, 0, radius, 0, 2 * pi * self.fraction)
            cr.stroke()
        if self.pace:
            cr.rotate(2 * pi * self.pace)
            cr.set_source_rgba(1, 1, 1, 0.95)
            capsule(cr, radius - self.WIDTH / 2 - 2, -1, self.WIDTH + 4, 2, 1)
            cr.fill()
        return False


class TallSlider(Slider):
    """A slider you grab anywhere: the whole cell is the track and fills from the bottom. `mark` draws a line at that value."""

    def __init__(self, on_change: Callable[[int], Any], min_value: int, max_value: int, mark: int | None = None):
        self.mark = mark
        super().__init__(on_change, min_value=min_value, max_value=max_value, orientation="v", inverted=True, v_expand=True, h_expand=True, style_classes=("ui-tall",))
        self.connect("draw", self.on_draw)

    def level(self, value: float) -> float:
        low, high = self.get_adjustment().get_lower(), self.get_adjustment().get_upper()
        return (value - low) / (high - low)

    def on_draw(self, _widget: Gtk.Widget, cr: cairo.Context) -> bool:
        width, height = self.get_allocated_width(), self.get_allocated_height()
        ctx = self.get_style_context()
        Gtk.render_background(ctx, cr, 0, 0, width, height)
        radius = ctx.get_property("border-radius", self.get_state_flags())
        cr.save()
        capsule(cr, 0, 0, width, height, radius)
        cr.clip()
        r, g, b, a = css_color(self)
        top = round(height * (1 - self.level(self.get_value())))
        fill = cairo.LinearGradient(0, 0, 0, height)  # deeper at the foot: a flat column of this size glares
        fill.add_color_stop_rgba(0, r, g, b, a)
        fill.add_color_stop_rgba(1, r * 0.74, g * 0.74, b * 0.74, a)
        cr.set_source(fill)
        cr.rectangle(0, top, width, height - top)
        cr.fill()
        if self.mark is not None:
            y = round(height * (1 - self.level(self.mark)))
            cr.set_source_rgba(*((0, 0, 0, 0.35) if top < y else (1, 1, 1, 0.45)))
            cr.rectangle(width / 2 - 8, y, 16, 1)
            cr.fill()
        cr.restore()
        if self.has_visible_focus():
            Gtk.render_focus(ctx, cr, 0, 0, width, height)
        return True


class DayRibbon(Gtk.DrawingArea):
    """The day as a line from midnight to midnight: what has passed is lit, notes with a time sit on it."""

    def __init__(self):
        super().__init__(visible=True)
        css(self, "ui-ribbon")
        self.now: float | None = None
        self.notes: list[tuple[float, bool]] = []
        self.set_size_request(-1, 30)
        self.connect("draw", self.on_draw)

    def set_day(self, now: float | None, notes: list[tuple[str, bool]]) -> None:
        """now: hours since midnight, None on another day; notes: ("HH:MM", missed)."""
        self.now = now
        self.notes = [(int(time[:2]) + int(time[3:]) / 60, missed) for time, missed in notes]
        self.get_accessible().set_name("Notes today: " + (", ".join(time for time, _ in notes) or "none with a time"))
        self.queue_draw()

    def on_draw(self, _area: Gtk.DrawingArea, cr: cairo.Context) -> bool:
        width, (r, g, b, a) = self.get_allocated_width(), css_color(self)
        inset, y, thick = 6, 6, 4
        at = lambda hour: inset + (width - 2 * inset) * hour / 24
        capsule(cr, 0, y - thick / 2, width, thick, thick / 2)
        cr.set_source_rgba(1, 1, 1, 0.14)
        cr.fill()
        if self.now is not None:
            passed = cairo.LinearGradient(0, 0, at(self.now), 0)
            passed.add_color_stop_rgba(0, r, g, b, 0.15)
            passed.add_color_stop_rgba(1, r, g, b, a)
            capsule(cr, 0, y - thick / 2, at(self.now), thick, thick / 2)
            cr.set_source(passed)
            cr.fill()
        ctx = self.get_style_context()
        found, critical = ctx.lookup_color("critical")
        for hour, missed in self.notes:
            cr.arc(at(hour), y, 4, 0, 2 * pi)
            cr.set_source_rgba(*((critical.red, critical.green, critical.blue, 1) if missed and found else (1, 1, 1, 1)))
            cr.fill()
        if self.now is not None:
            capsule(cr, at(self.now) - 1.5, y - 6, 3, 12, 1.5)
            cr.set_source_rgba(r, g, b, 1)
            cr.fill()
        cr.select_font_face("Inter", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(11)
        found, muted = ctx.lookup_color("muted")
        cr.set_source_rgba(muted.red, muted.green, muted.blue, muted.alpha)
        for hour in (0, 6, 12, 18, 24):
            label = f"{hour:02d}"
            size = cr.text_extents(label).x_advance
            cr.move_to(min(max(at(hour) - size / 2, 0), width - size), 27)
            cr.show_text(label)
        return False


class ArtBox(Box):
    """A box lit by the album cover behind it; without a cover, by the accent."""

    def __init__(self, radius: int, **kwargs: Any):
        self.radius, self.art = radius, None
        super().__init__(**kwargs)
        css(self, "ui-art")
        self.connect("draw", self.on_draw)

    def set_art(self, pixbuf: GdkPixbuf.Pixbuf | None) -> None:
        self.art = backdrop(pixbuf) if pixbuf else None
        flag(self, "lit", pixbuf is not None)
        self.queue_draw()

    def on_draw(self, _box: Gtk.Widget, cr: cairo.Context) -> bool:
        if self.art is None:
            return False  # the CSS gradient, painted after this handler
        width, height = self.get_allocated_width(), self.get_allocated_height()
        cr.save()
        capsule(cr, 0, 0, width, height, self.radius)
        cr.clip()
        cr.scale(width / self.art.get_width(), height / self.art.get_height())
        Gdk.cairo_set_source_pixbuf(cr, self.art, 0, 0)
        cr.get_source().set_extend(cairo.EXTEND_PAD)
        cr.paint()
        cr.restore()
        return False


def ring_stat(title: str, ring: Ring, *details: Gtk.Widget) -> Box:
    """A ring over its name and one or two short facts."""
    return Box(orientation="v", spacing=2, h_expand=True, children=[ring, text(title, "ui-ring-title"), *details])
