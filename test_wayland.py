"""The shell on its Hyprland path (layer-shell windows, IPC), without Hyprland: a fake IPC socket answers
and GDK runs on X11, where gtk-layer-shell is inert. Catches constructor/property clashes with WaylandWindow.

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
from shared.window import Backdrop, BarPanel, MonitorWindow, PopupWindow, WAYLAND
from fabric.widgets.wayland import WaylandWindow
assert WAYLAND
shell = config.Shell()
wins = shell.windows
assert wins and all(isinstance(w, WaylandWindow) for w in wins), [type(w) for w in wins if not isinstance(w, WaylandWindow)]
for w in wins:
    assert isinstance(w.monitor, config.Monitor), (w.get_title(), w.monitor)
byname = {w.get_title(): w for w in wins}
bar = byname["fabric-bar-DP-1"]
assert (bar._anchor, bar._layer) == ("left right top", 2)  # TOP
clock = byname["fabric-desktop-clock-DP-1"]
assert (clock._anchor, clock._layer) == ("bottom left right top", 1)  # BOTTOM
# open every popup like the hotkeys do, then close it
popups = [w for w in wins if isinstance(w, PopupWindow)]
for p in popups:
    p.show_all(); p._grab()
    assert PopupWindow.grabbed[-1] is p and p.keyboard_mode == p.keyboard_mode, p.get_title()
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
print("shell on layer-shell: ok")
