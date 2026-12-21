import gi

gi.require_version("Gtk", "3.0")
from gi.repository import GLib, Gtk

GLib.set_prgname("discord-lab")
win = Gtk.Window()
win.set_decorated(False)
win.add(Gtk.Image.new_from_file("discord.png"))
win.show_all()
Gtk.main()
