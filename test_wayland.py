"""The shell's windows and popups without Hyprland: a fake IPC socket answers and GDK runs on X11, where
gtk-layer-shell is inert. Catches constructor/property clashes with WaylandWindow and the popup stacking.

    FABRIC_MOCK=1 .venv/bin/python test_wayland.py
"""
import json, os, socket, sys, tempfile, threading
os.environ.update(HYPRLAND_INSTANCE_SIGNATURE="TEST", XDG_RUNTIME_DIR=tempfile.mkdtemp(), GDK_BACKEND="x11")
os.makedirs(os.environ["XDG_RUNTIME_DIR"] + "/hypr/TEST")
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
rt = os.environ["XDG_RUNTIME_DIR"] + "/hypr/TEST"
def answer(cmd):
    if cmd == "j/monitors": return [{"name": "DP-1", "width": 1920, "height": 1080, "scale": 1.0, "x": 0, "y": 0, "focused": True, "activeWorkspace": {"id": 1}}]
    return []
srv = socket.socket(socket.AF_UNIX); srv.bind(f"{rt}/.socket.sock"); srv.listen()
def serve():
    while True:
        c, _ = srv.accept(); cmd = c.recv(4096).decode(); c.sendall(json.dumps(answer(cmd)).encode()); c.close()
threading.Thread(target=serve, daemon=True).start()
ev = socket.socket(socket.AF_UNIX); ev.bind(f"{rt}/.socket2.sock"); ev.listen()

from services import mock
assert mock.ENABLED, "Run with FABRIC_MOCK=1"
import config
from services.monitors import Monitor
from shared.window import Backdrop, BarPanel, PopupWindow
from fabric.widgets.wayland import WaylandWindow
shell = config.Shell()
wins = shell.windows
assert wins and all(isinstance(w, WaylandWindow) for w in wins), [type(w) for w in wins if not isinstance(w, WaylandWindow)]
for w in wins:
    assert isinstance(w.monitor, Monitor), (w.get_title(), w.monitor)
byname = {w.get_title(): w for w in wins}
bar = byname["fabric-bar-DP-1"]
assert (bar._anchor, bar._layer) == ("left top right", 2)  # TOP
clock = byname["fabric-desktop-clock-DP-1"]
assert (clock._anchor, clock._layer) == ("", 1)  # BOTTOM, centred
# open every popup like the hotkeys do, then close it
popups = [w for w in wins if isinstance(w, PopupWindow)]
for p in popups:
    p.show_all(); p._grab()
    assert PopupWindow.grabbed[-1] is p, p.get_title()
    p.hide(); p._release()
assert not PopupWindow.grabbed and all(not w.get_visible() for w in Backdrop.windows) and Backdrop.windows
# stacking: B over A, click outside closes B, A takes the keyboard back
a, b = popups[0], popups[1]
a.show_all(); a._grab(); b.show_all(); b._grab()
Backdrop._on_click(); b._release()
assert not b.get_visible() and PopupWindow.grabbed == [a], [p.get_title() for p in PopupWindow.grabbed]
a.hide(); a._release()
for panel in BarPanel.instances[:2]:
    panel.toggle_at(bar.get_child()); panel.hide()
# claude_slot gauge is visible inside its no_show_all wrapper
from gi.repository import Gtk
def find_widgets(root, kind):
    out = [root] if isinstance(root, kind) else []
    if isinstance(root, Gtk.Container):
        for child in root.get_children():
            out += find_widgets(child, kind)
    return out
from shared.ui.controls import Meter
assert any(m.get_visible() for m in find_widgets(bar, Meter)), "claude_slot meter must be visible"
# DND updates the bar bell immediately via dnd_state
hub = shell.modules["notifications"].hub
hub.toggle_dnd()
assert hub.dnd and hub.dnd_state.value is True
hub.toggle_dnd()
assert not hub.dnd and hub.dnd_state.value is False
# CSS loads without syntax/property errors
from services.paths import ROOT
css_errors = []
from gi.repository import Gdk
provider = Gtk.CssProvider()
provider.connect("parsing-error", lambda _p, _sec, err: err.code != Gtk.CssProviderError.DEPRECATED and css_errors.append(err.message))
provider.load_from_path(str(ROOT / "style.css"))
assert not css_errors, css_errors
Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
# Every interactive control has a cursor role, HintEntry lets clicks/I-beam pass through, and disabled buttons clear their cursor
from shared.ui.controls import Slider, Switch
from shared.ui.inputs import HintEntry
for w in wins:
    for h in find_widgets(w, HintEntry):
        assert h.get_overlay_pass_through(h.hint), "HintEntry overlay must be pass-through for text cursor & clicks"
    for b in find_widgets(w, Gtk.Button):
        assert getattr(b, "_cursor_name", None) == "pointer", f"Button missing pointer cursor in {w.get_title()}: {b.get_style_context().list_classes()}"
    for c in find_widgets(w, (Switch, Slider)):
        assert getattr(c, "_cursor_name", None) == "pointer", f"Control missing pointer cursor in {w.get_title()}: {type(c)}"
# Realized window check: sensitive buttons receive a Gdk.Cursor, disabled ones clear it
bar.show_all()
bar.realize()
for b in find_widgets(bar, Gtk.Button):
    ew = b.get_event_window()
    assert ew is not None and ((ew.get_cursor() is not None) == b.is_sensitive()), b.get_style_context().list_classes()
notif_center = hub.center_window
notif_center.show_all()
notif_center.realize()
assert hub.clear_button.is_sensitive() and hub.clear_button.get_event_window().get_cursor() is not None
hub.clear()
assert not hub.clear_button.is_sensitive() and hub.clear_button.get_event_window().get_cursor() is None
assert hub.dnd_button.is_sensitive() and hub.dnd_button.get_event_window().get_cursor() is not None
# Input containers carry text cursor on padding/icons and keep CSS padding/sizing
auth_win = shell.modules["auth"].windows[0]
auth_win.show_all()
auth_win.realize()
assert getattr(auth_win.input, "_cursor_name", None) == "text" and auth_win.input.get_window().get_cursor() is not None
assert auth_win.input.get_preferred_height()[0] >= 36
launcher_win = shell.modules["launcher"].windows[0]
launcher_win.show_all()
assert launcher_win.get_preferred_height()[0] >= 75
# Messages send_button is insensitive until text is entered; MonthView.back is insensitive when not away
msg_win = shell.modules["messages"].windows[0]
msg_win.open_thread("tel:+1", "Test", True)
assert not msg_win.send_button.is_sensitive()
cal_win = shell.modules["calendar"].windows[0]
cal_win.show_month(cal_win.today)
assert not cal_win.grid.back.is_sensitive()
cal_win.shift(1)
assert cal_win.grid.back.is_sensitive()
# Hotspot UI: no ScrolledWindow collapse, all network sections visible, edit form focuses cleanly
cc = shell.modules["control"].windows[0]
net_page = shell.modules["network"].pages[0]
cc.show_all()
cc.go("network")
net_page.update(mock.json_for("network.sh"))
assert net_page.hotspot_section.get_visible() and net_page.ap_list.get_visible() and net_page.wifi.get_visible() and net_page.wired.get_visible()
min_h, nat_h = net_page.get_preferred_height()
assert min_h == nat_h and min_h > 250, (min_h, nat_h)
assert not net_page.ap_form.get_visible()
net_page.toggle_ap_edit()
assert net_page.ap_form.get_visible() and not net_page.wifi.get_visible() and not net_page.wired.get_visible()
assert not net_page.ap_save.is_sensitive()
net_page.ap_pass.set_text("short")
assert not net_page.ap_save.is_sensitive()
net_page.ap_pass.set_text("validpass123")
net_page.pick_ap_band("5 GHz")
assert net_page.ap_band_value == "a" and net_page.ap_save.is_sensitive()
net_page.save_ap()
assert not net_page.ap_form.get_visible() and net_page.wifi.get_visible() and net_page.wired.get_visible()
shell.hotspot.set_enabled(True)
assert net_page.ap_switch.get_active() and cc.net_detail.get_text().startswith("Hotspot") or cc.net_title.get_text() == "Hotspot"
print("shell on layer-shell: ok")
