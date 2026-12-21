"""Measure delivery of full-window repaints on the private 60 Hz output."""

import json
import sys
import time

import cairo
import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk

w = Gtk.Window()
w.set_visual(w.get_screen().get_rgba_visual())
w.set_app_paintable(True)
w.set_decorated(False)
meta = json.load(open(sys.argv[1]))
color = [v / 255 for v in bytes.fromhex(meta["glass"])]
ink = [v / 255 for v in bytes.fromhex(meta["fg"])]
frames = []


def draw(win, ctx):
    ctx.set_operator(cairo.OPERATOR_SOURCE)
    ctx.set_source_rgba(*color, meta["alpha"])
    ctx.paint()
    ctx.set_operator(cairo.OPERATOR_OVER)
    ctx.set_source_rgb(*ink)
    ctx.select_font_face("JetBrainsMono Nerd Font")
    ctx.set_font_size(16)
    for n in range(38):
        ctx.move_to(16, 24 + n * 25)
        ctx.show_text(f"{n + len(frames):04d}   GET /photos   200    response   320 ms     " * 3)
    frames.append(time.monotonic())
    if len(frames) == 102:
        print(json.dumps(frames[11:]))
        Gtk.main_quit()
    return True


def tick(win, clock):
    win.queue_draw()
    return True


w.connect("draw", draw)
w.add_tick_callback(tick)
w.show_all()
Gtk.main()
