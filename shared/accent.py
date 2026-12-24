"""The shell's light: one accent hue taken from the wallpaper, and album art calmed into a backdrop for text.

Every tone is placed by relative luminance, not by eye, so the contrast holds for any hue: white on
accent_fill is at least 4.5:1, and text on a backdrop too."""

from __future__ import annotations

import colorsys
import os
from pathlib import Path

from gi.repository import Gdk, GdkPixbuf, Gio, GLib, Gtk

from services import mock

WALLPAPERS = Path.home() / ".cache/wallpaper"  # hypr/scripts/wallpaper.sh leaves each output's picture here
BINS = 36
# red to amber mean trouble (@critical, @warning): a warm picture gives the nearest hue that can't be taken for them
ROSE, OLIVE = 326 / 360, 82 / 360
# token: (saturation, relative luminance). Half saturated: next to graphite glass a full one turns acid in pinks and greens
TONES = {
    "accent": (0.50, 0.25), "accent_text": (0.60, 0.60), "focus": (0.52, 0.46),
    "accent_fill": (0.40, 0.165), "accent_fill_hover": (0.40, 0.14), "accent_fill_active": (0.40, 0.105),
}
BACKDROP = 0.085  # the brightest a backdrop pixel gets: @muted text on it keeps 4.5:1

Color = tuple[float, float, float]


def luminance(rgb: Color) -> float:
    r, g, b = (c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in rgb)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def tone(hue: float, saturation: float, target: float) -> Color:
    """The colour of this hue (0-1) with the given relative luminance."""
    low, high = 0.0, 1.0
    for _ in range(12):
        middle = (low + high) / 2
        low, high = (middle, high) if luminance(colorsys.hls_to_rgb(hue, middle, saturation)) < target else (low, middle)
    return colorsys.hls_to_rgb(hue, low, saturation)


def pixels(pixbuf: GdkPixbuf.Pixbuf) -> list[Color]:
    data, stride, channels = pixbuf.get_pixels(), pixbuf.get_rowstride(), pixbuf.get_n_channels()
    return [tuple(c / 255 for c in data[y * stride + x * channels:][:3])
            for y in range(pixbuf.get_height()) for x in range(pixbuf.get_width())]


def main_hue(colors: list[Color]) -> float | None:
    """The most present hue, kept clear of the warning colours; None in a grey picture."""
    weights = [0.0] * BINS
    for rgb in colors:
        hue, _, _ = colorsys.rgb_to_hsv(*rgb)
        weights[int(hue * BINS) % BINS] += max(rgb) - min(rgb)
    best = max(range(BINS), key=lambda i: weights[i])
    if weights[best] <= 0.01 * len(colors):
        return None
    hue = (best + 0.5) / BINS
    return ROSE if hue > ROSE or hue < 22 / 360 else max(hue, OLIVE)


def stylesheet(hue: float) -> str:
    return "".join(f"@define-color {name} #{''.join(f'{round(c * 255):02X}' for c in tone(hue, *spec))};\n" for name, spec in TONES.items())


def backdrop(pixbuf: GdkPixbuf.Pixbuf) -> GdkPixbuf.Pixbuf:
    """A cover melted into soft light, dark enough for text at every point."""
    side, out = 8, bytearray()
    for rgb in pixels(pixbuf.scale_simple(side, side, GdkPixbuf.InterpType.BILINEAR)):
        hue, lightness, saturation = colorsys.rgb_to_hls(*rgb)
        if luminance(rgb) > BACKDROP:
            rgb = tone(hue, saturation, BACKDROP)
        out += bytes(int(c * 255) for c in rgb)
    small = GdkPixbuf.Pixbuf.new_from_bytes(GLib.Bytes.new(bytes(out)), GdkPixbuf.Colorspace.RGB, False, 8, side, side, side * 3)
    return small.scale_simple(96, 96, GdkPixbuf.InterpType.BILINEAR)


class Accent:
    """Redefines the accent colours of styles/tokens.css from the wallpaper of `output`, again whenever it changes.
    One hue for every monitor: a popup must not change colour on its way between them."""

    def __init__(self, output: str):
        self.path = WALLPAPERS / f"{output}.png"
        self.provider = Gtk.CssProvider()
        Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), self.provider, Gtk.STYLE_PROVIDER_PRIORITY_USER + 1)  # Fabric loads style.css at USER
        self.read()
        self.monitor = Gio.File.new_for_path(str(self.path)).monitor_file(Gio.FileMonitorFlags.NONE, None)
        self.monitor.connect("changed", lambda _m, _file, _other, event: event == Gio.FileMonitorEvent.CHANGES_DONE_HINT and self.read())

    def read(self) -> None:
        if mock.ENABLED and "FABRIC_ACCENT" not in os.environ:
            return  # demo data stays the same on every machine
        try:
            hue = main_hue(pixels(GdkPixbuf.Pixbuf.new_from_file_at_scale(str(self.path), 64, 36, False)))
        except GLib.Error:  # no such wallpaper, or not a picture: the blue of tokens.css
            hue = None
        self.provider.load_from_data(stylesheet(hue).encode() if hue is not None else b"")


def check() -> None:
    white = (1.0, 1.0, 1.0)
    contrast = lambda a, b: (max(luminance(a), luminance(b)) + 0.05) / (min(luminance(a), luminance(b)) + 0.05)
    for step in range(BINS):
        for name in ("accent_fill", "accent_fill_hover", "accent_fill_active"):
            assert contrast(white, tone(step / BINS, *TONES[name])) >= 4.5, (step, name)
    assert main_hue([(0.5, 0.5, 0.5)] * 10) is None
    for degrees in range(360):  # no picture turns the accent into a warning
        assert OLIVE <= main_hue([colorsys.hsv_to_rgb(degrees / 360, 0.8, 0.8)]) <= ROSE, degrees
    assert 0.55 < main_hue([(0.1, 0.3, 0.6)]) < 0.65
    bright = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, False, 8, 20, 20)
    bright.fill(0xFFF2C0FF)
    muted = tuple(0.9 * c + 0.1 * b for c, b in zip((0.882, 0.886, 0.918), pixels(backdrop(bright))[0]))
    assert contrast(muted, max(pixels(backdrop(bright)), key=luminance)) >= 4.5
