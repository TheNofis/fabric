"""The shell's windows and popups without Hyprland: a fake IPC socket answers and GDK runs on X11, where
gtk-layer-shell is inert. Catches constructor/property clashes with WaylandWindow and the popup stacking.

    FABRIC_MOCK=1 .venv/bin/python test_wayland.py
"""
import json, os, re, socket, sys, tempfile, threading
from datetime import timedelta
import cairo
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
from gi.repository import GtkLayerShell
from unittest.mock import Mock, patch

# X11 has no layer surfaces. Stub only the native calls, retaining Fabric setters and real GTK widgets.
for name in ("init_for_window", "set_namespace", "set_layer", "set_keyboard_mode", "set_anchor", "set_margin",
             "set_exclusive_zone", "auto_exclusive_zone_enable", "set_monitor", "set_keyboard_interactivity"):
    patch.object(GtkLayerShell, name, return_value=None).start()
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
from modules.bar.window import Tray, WorkspacesView
tray = Tray()
item = Mock()
item.tooltip.title = "Music"
item.get_preferred_icon_pixbuf.return_value = None
client = item.menu.get_client.return_value
client.get_accel_group.return_value = None
tray.watcher = Mock(items={"music": item})
tray.add_item("music")
item.get_preferred_icon_pixbuf.assert_called_once_with(20, "hyper")
assert isinstance(client.set_accel_group.call_args.args[0], Gtk.AccelGroup)
tray.destroy()
view, = find_widgets(bar, WorkspacesView)
view.update([{"id": 1, "name": "1", "output": "DP-1"}, {"id": 10, "name": "Dev", "output": "DP-1"}])
with patch("services.hyprland.request") as request:
    for button in view.buttons.get_children():
        button.clicked()
    for direction in (Gdk.ScrollDirection.UP, Gdk.ScrollDirection.DOWN):
        event = Gdk.Event.new(Gdk.EventType.SCROLL)
        event.direction = direction
        view.emit("scroll-event", event)
    assert [args[0][0] for args in request.call_args_list] == [
        f"dispatch hl.dsp.focus({{ workspace = {target} }})" for target in ("1", "10", '"m-1"', '"m+1"')
    ], request.call_args_list
# The wallpaper's hue has to win over style.css, which Fabric loads at USER priority
from shared.accent import stylesheet
probe = Gtk.Label()
app_css, wall_css = Gtk.CssProvider(), shell.accent.provider
app_css.load_from_path(str(ROOT / "style.css"))
Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), app_css, Gtk.STYLE_PROVIDER_PRIORITY_USER)
before = probe.get_style_context().lookup_color("focus")[1].to_string()
wall_css.load_from_data(stylesheet(0.35).encode())
assert probe.get_style_context().lookup_color("focus")[1].to_string() != before
wall_css.load_from_data(b"")
Gtk.StyleContext.remove_provider_for_screen(Gdk.Screen.get_default(), app_css)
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
        assert c.get_accessible().get_name(), type(c)
        assert getattr(c, "_cursor_name", None) == "pointer", f"Control missing pointer cursor in {w.get_title()}: {type(c)}"
# Realized window check: sensitive buttons receive a Gdk.Cursor, disabled ones clear it
bar.show_all()
bar.realize()
# A larger tray can narrow the workspace strip without changing the workspace list.
view.update([{"id": i, "name": str(i), "output": "DP-1", "focused": i == 6} for i in range(1, 8)])
for width in (360, 120):
    area = view.scroll.get_allocation()
    area.width, area.height = width, 40
    view.scroll.size_allocate(area)
    target = view.buttons.get_children()[5].get_allocation()
    offset = view.scroll.get_hadjustment().get_value()
    assert offset <= target.x and target.x + target.width <= offset + width
assert any(m.get_preferred_width()[0] == 28 for m in find_widgets(bar, Meter)), "Compact gauge must fit the bar"
for b in find_widgets(bar, Gtk.Button):
    ew = b.get_event_window()
    assert ew is not None and ((ew.get_cursor() is not None) == b.is_sensitive()), b.get_style_context().list_classes()
notif_center = hub.center_window
notif_center.show_all()
notif_center.realize()
assert clock.get_opacity() == 1  # enough room beside the clock on this output
assert hub.clear_button.is_sensitive() and hub.clear_button.get_event_window().get_cursor() is not None
hub.clear()
assert hub.empty.get_visible()
assert not hub.clear_button.is_sensitive() and hub.clear_button.get_event_window().get_cursor() is None
assert hub.dnd_button.is_sensitive() and hub.dnd_button.get_event_window().get_cursor() is not None
# Input containers carry text cursor on padding/icons and keep CSS padding/sizing
auth_win = shell.modules["auth"].windows[0]
auth_win.show_all()
auth_win.realize()
assert clock.get_opacity() < 0.2
assert getattr(auth_win.input, "_cursor_name", None) == "text" and auth_win.input.get_window().get_cursor() is not None
assert auth_win.input.get_preferred_height()[0] >= 36
auth_win.prompt("Password", repeat=True)
with patch.object(auth_win, "agent") as agent:
    auth_win.entry.set_text("first")
    auth_win.repeat.set_text("second")
    auth_win._submit()
    agent.respond.assert_not_called()
    assert auth_win.get_focus() == auth_win.repeat and auth_win.failure
    auth_win.repeat.set_text("first")
    assert not auth_win.failure
    auth_win._submit()
    agent.respond.assert_called_once_with("first", False)
    assert not auth_win.entry.get_text() and not auth_win.repeat.get_text()
auth_win.prompt("Password", repeat=True)
auth_win._toggle_reveal()
for entry in (auth_win.entry, auth_win.repeat):
    entry.set_text("discard on cancel")
auth_win.hide()
assert clock.get_opacity() == 1
assert all(not entry.get_visibility() and not entry.get_text() for entry in (auth_win.entry, auth_win.repeat))
launcher_win = shell.modules["launcher"].windows[0]
launcher_win.show_all()
assert launcher_win.get_preferred_height()[0] >= 75
launcher_win.shortcuts.get_children()[0].clicked()
assert launcher_win.entry.get_text() == ">" and launcher_win.get_focus() == launcher_win.entry
with patch("services.launcher.run") as run:
    launcher_win.entry.set_text("reboot")
    launcher_win.entry.emit("activate")
    run.assert_not_called()
    assert launcher_win.confirms[0].armed
    launcher_win.entry.set_text("shutdown")
    assert not launcher_win.confirms[0].armed
    launcher_win.launch(0)
    run.assert_not_called()
    launcher_win.launch(0)
    run.assert_called_once()
    assert not launcher_win.get_visible()
# Messages send_button is insensitive until text is entered; MonthView.back is insensitive when not away
msg_win = shell.modules["messages"].windows[0]
msg_win.open_thread("tel:+1", "Test", True)
assert not msg_win.send_button.is_sensitive()
cal_win = shell.modules["calendar"].windows[0]
cal_win.show_month(cal_win.today)
assert not cal_win.grid.back.is_sensitive()
cal_win.shift(1)
assert cal_win.grid.back.is_sensitive()
cal_win.show_all()
grid = cal_win.grid
previous = grid.days[0] - timedelta(days=1)
assert grid.move_day(grid.pages.pages[grid.pages.current][0][0], Gdk.KEY_Left)
assert cal_win.get_focus() == grid.pages.pages[grid.pages.current][grid.days.index(previous)][0]
cal_win.hide()
day = shell.modules["dayline"].windows[0]
day.show_all()
day.time.set_text("29:90")
day.submit()
day.render_caption()
assert day.get_focus() == day.time and "Invalid time" in day.caption.get_text()
day.time.set_text("16:15")
assert "Invalid time" not in day.caption.get_text()
day.hide()
assert clock.get_opacity() == 1
# Hotspot UI: no ScrolledWindow collapse, all network sections visible, edit form focuses cleanly
cc = shell.modules["control"].windows[0]
net_page = shell.modules["network"].pages[0]
with patch.object(cc, "route", {"iface": "wlan0"}), patch.object(cc, "ssid", "Studio"):
    cc.update_route({"iface": "enp3s0", "kind": "Ethernet"})
    assert not cc.ssid
cc.show_all()
assert clock.get_opacity() < 0.2
# Render the whole sheet, including the space between tiles, with the palette's glass (styles/tokens.css).
palette = (ROOT / "styles/tokens.css").read_text()
glass = bytes.fromhex(re.search(r"@define-color glass #(\w{6})", palette)[1])
panel_alpha, bar_alpha = (float(re.search(pattern, palette)[1]) for pattern in (r"color surface alpha\(@glass, ([\d.]+)\)", r"#bar \.island \{ background-color: alpha\(@glass, ([\d.]+)\)"))
def check_glass(widget, alpha=panel_alpha):
    ctx = widget.get_style_context()
    surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, 80, 48)
    Gtk.render_background(ctx, cairo.Context(surface), 0, 0, 80, 48)
    edge = ctx.get_border(Gtk.StateFlags.NORMAL)
    assert not any((edge.left, edge.right, edge.top, edge.bottom))
    pixels = surface.get_data().cast("I")
    pixel = pixels[24 * 80 + 40]
    assert pixels[40] == pixel == pixels[47 * 80 + 40]
    # Cairo premultiplies the tint, with platform-dependent rounding.
    assert abs((pixel >> 24) - alpha * 255) <= 1 and all(abs(((pixel >> n) & 255) - c * alpha) <= 1 for n, c in zip((16, 8, 0), glass)), hex(pixel)
check_glass(cc.get_child())
check_glass(view.row, bar_alpha)
check_glass(auth_win.get_child())
# The tall sliders: the fill's edge is where the pointer grabs, up is more, and a label on the fill turns dark
tall = cc.sound.scale
tall.on_change = None
for value in (0, 75, 150):
    tall.sync(value)
    tall.size_allocate(tall.get_allocation())  # GTK moves the knob on the next layout
    start, _end = tall.get_slider_range()
    assert abs(start - tall.get_allocated_height() * (1 - tall.level(value))) <= 2, (value, start, tall.get_allocated_height())
assert "over" in cc.sound.value.get_style_context().list_classes()
tall.sync(75)
assert "over" not in cc.sound.value.get_style_context().list_classes()
tall.emit("move-slider", Gtk.ScrollType.STEP_UP)
assert tall.get_value() > 75
cc.network.grab_focus()
assert cc.network.child_focus(Gtk.DirectionType.TAB_FORWARD) and cc.get_focus() == cc.net_glyph.get_parent()
with patch.object(cc, "ssid", "Ethernet connection 1"), patch.object(cc, "route", {"iface": "enp3s0", "kind": "Ethernet"}):
    cc.render_network()
    assert cc.net_detail.get_text() == "Connected" and cc.ssid in cc.network.get_tooltip_text()
cc.render_network()
phone = cc.pages["phone"]
phone.update({"phone": True, "enabled": True, "profiles": {"link_reason": "Connected. Unlock phone"}})
assert phone.share_hint.get_visible() and phone.share_hint.get_text() == "Unlock phone"
phone.update(phone.tether.value)
assert not phone.share_hint.get_visible()
cc.go("display")
display_page = cc.pages["display"]
with patch.object(display_page.state, "store") as store:
    display_page.name_entry.set_text("Day")
    display_page.name_entry.emit("activate")
    assert display_page.replace.armed
    display_page.name_entry.set_text("Evening")
    assert not display_page.replace.armed
    display_page.name_entry.emit("activate")
    store.assert_not_called()
    display_page.name_entry.emit("activate")
    store.assert_called_once_with("Evening")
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
with patch.object(shell.hotspot, "save_settings") as save:
    net_page.ap_pass.emit("activate")
    save.assert_not_called()
net_page.ap_pass.set_text("validpass123")
net_page.pick_ap_band("5 GHz")
assert net_page.ap_band_value == "a" and net_page.ap_save.is_sensitive()
net_page.save_ap()
assert not net_page.ap_form.get_visible() and net_page.wifi.get_visible() and net_page.wired.get_visible()
assert not net_page.ap_pass.get_text() and not net_page.ap_pass.get_visibility()
esc = Gdk.Event.new(Gdk.EventType.KEY_PRESS)
esc.keyval = Gdk.KEY_Escape
net_page.ask("Guest", "Wrong password")
assert not net_page.join_button.is_sensitive()
net_page.entry.set_text("example")
assert net_page.join_button.is_sensitive() and "Wrong password" not in net_page.hint.get_text()
assert cc._on_key_press(cc, esc) and cc.stack.get_visible_child_name() == "network"
assert not net_page.entry.get_text() and cc.get_focus() == net_page.wifi_rows["Guest"]
guest = net_page.wifi_rows["Guest"]
scan = mock.json_for("network.sh")
scan["wifi"] = scan["wifi"].replace(":42:", ":44:")
net_page.update(scan)
assert cc.get_focus() == guest == net_page.wifi_rows["Guest"]
cc.go("bluetooth")
bt = cc.pages["bluetooth"]
devices = mock.json_for("bluetooth")
path = devices["path"] + "/dev_1"
bt.toggle_options(path)
row = bt.paired_buttons[path]
devices["objects"][path]["org.bluez.Device1"]["RSSI"] = -40
bt.update(devices)
assert cc.get_focus() == row == bt.paired_buttons[path]
assert cc._on_key_press(cc, esc) and not bt.open and cc.stack.get_visible_child_name() == "bluetooth"
cc.go("network")
shell.hotspot.set_enabled(True)
assert net_page.ap_switch.get_active() and (cc.net_detail.get_text().startswith("Hotspot") or cc.net_title.get_text() == "Hotspot")
# The hidden player still needs to receive the next playback transition.
player = shell.modules["music"].player
player.emit({"players": 0, "status": "Stopped"})
assert not cc.music.get_visible()
player.emit(mock.json_for("music"))
assert cc.music.get_visible() and cc.music.title.get_text() == "Midnight City"
player.emit({**player.value, "status": "Paused"})
assert cc.music.play.get_accessible().get_name() == "Play"
with tempfile.NamedTemporaryFile(suffix=".png") as art:
    cairo.ImageSurface(cairo.FORMAT_ARGB32, 120, 45).write_to_png(art.name)
    player.emit({**player.value, "art": art.name})
    image, = cc.music.cover.get_children()
    assert isinstance(image, Gtk.Image) and image.get_preferred_width()[0] == cc.music.cover.side
    player.emit({**player.value, "status": "Playing"})
    assert cc.music.cover.get_children() == [image]
player.emit({**player.value, "status": "Paused"})
assert cc.music.cover.note.get_visible() and cc.music.cover.note.get_parent() == cc.music.cover
music_win = byname["fabric-music"]
music_win.show_all()
assert music_win.get_focus() == music_win.play
music_win.hide()

# Only one nmcli command may run, even when changing pages.
with patch("services.network.nmcli") as command:
    disc = cc.net_glyph.get_parent()
    disc.clicked()
    assert not disc.is_sensitive() and not net_page.switch.is_sensitive()
    cc.wifi_radio.set_enabled(True)
    command.assert_called_once()
    reason = "NetworkManager rejected this operation because the radio is disabled"
    command.call_args.args[1](False, reason)
    assert disc.is_sensitive() and net_page.switch.is_sensitive()
    assert net_page.switch.get_active() == (net_page.value["radio"] == "enabled")
    assert reason in cc.wifi_hint.get_text() and reason in net_page.radio_hint.get_text()
    disc.clicked()
    command.call_args.args[1](True, "")
    assert not cc.wifi_hint.get_visible() and not net_page.radio_hint.get_visible()
    assert cc.radio == net_page.switch.get_active() == (command.call_args.args[0][-1] == "on")

from modules.notifications.card import NotificationCard
from modules.notifications.record import NotificationRecord
record = NotificationRecord(42, "Mail", "Inbox", "New message", 0, "default", 0, buttons=[("reply", "Reply")])
# Hovered, pressed or critical, a popup never gets thinner than the panels: text sits on this pane alone.
def density(card):
    surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, 80, 48)
    Gtk.render_background(card.get_child().get_style_context(), cairo.Context(surface), 0, 0, 80, 48)
    return surface.get_data().cast("I")[24 * 80 + 40] >> 24
settings = Gtk.Settings.get_default()
animations = settings.props.gtk_enable_animations
settings.props.gtk_enable_animations = False
for urgency, state in ((0, None), (0, "hover"), (0, "pressed"), (2, None), (2, "pressed")):
    popup = NotificationCard(NotificationRecord(41, "Mail", "Inbox", "New message", urgency, "default", 0), False, Mock(), Mock())
    if state == "hover":
        popup.set_state_flags(Gtk.StateFlags.PRELIGHT, False)
    elif state:
        popup.get_style_context().add_class(state)
    assert density(popup) >= panel_alpha * 255 - 1, (urgency, state, density(popup))
settings.props.gtk_enable_animations = animations
actions = []
card = NotificationCard(record, True, lambda _, key: actions.append(key), lambda _: actions.append("close"))
primary, dismiss, reply = find_widgets(card, Gtk.Button)
assert primary.get_can_focus() and primary.get_accessible().get_name() == "Mail · Inbox"
assert primary.get_accessible().get_description() == "New message"
assert dismiss.get_accessible().get_name() == "Dismiss notification"
offscreen = Gtk.OffscreenWindow()
offscreen.add(card)
offscreen.show_all()
for control, key in [(primary, Gdk.KEY_Return), (primary, Gdk.KEY_space), (reply, Gdk.KEY_Return), (dismiss, Gdk.KEY_space)]:
    control.grab_focus()
    for signal, kind in [("key-press-event", Gdk.EventType.KEY_PRESS), ("key-release-event", Gdk.EventType.KEY_RELEASE)]:
        event = Gdk.Event.new(kind)
        event.window = offscreen.get_window()
        event.set_device(offscreen.get_display().get_default_seat().get_keyboard())
        event.keyval = key
        event.hardware_keycode = Gdk.Keymap.get_for_display(offscreen.get_display()).get_entries_for_keyval(key)[1][0].keycode
        offscreen.emit(signal, event)
assert actions == ["default", "default", "reply", "close"], actions
offscreen.destroy()

from shared.ui import Confirm, icon_button
delete = icon_button("×", None, tooltip="Delete")
confirm = Confirm(delete, lambda: actions.append("delete"))
delete.clicked()
assert confirm.armed and delete.get_child().get_text() == "Delete?"
delete.emit("focus-out-event", Gdk.Event.new(Gdk.EventType.FOCUS_CHANGE))
assert not confirm.armed and delete.get_child().get_text() == "×"
delete.clicked()
delete.clicked()
assert not confirm.armed and actions.count("delete") == 1

settings = Gtk.Settings.get_default()
animations = settings.props.gtk_enable_animations
settings.props.gtk_enable_animations = False
gauge = Meter(True)
gauge.tween.to(0.75)
assert gauge.get_fraction() == 0.75 and not gauge.tween.tick
settings.props.gtk_enable_animations = animations

with patch("services.launcher.read_clipboard_history") as read:
    launcher_win._open()
    launcher_win.entry.set_text("c:")
    assert "Loading" in launcher_win.hint.get_text()
    read.call_args.args[0](None)
    assert "CopyQ" in launcher_win.hint.get_text() and not launcher_win.items
    launcher_win._open()
    launcher_win.entry.set_text("c:")
    read.call_args.args[0]([])
    assert "empty" in launcher_win.hint.get_text()
    launcher_win.entry.set_text(":xyzzy")
    assert "No matching emoji" == launcher_win.hint.get_text()

from shared.window import PopupScroll
tall = Gtk.Box(visible=True)
tall.set_size_request(200, 900)
scroll = PopupScroll(tall, 380)
assert scroll.get_preferred_height() == (380, 380)
assert scroll.get_preferred_height_for_width(200) == (380, 380)
wrapping = Gtk.Label(label="a line that wraps only when it is narrow", wrap=True, max_width_chars=12, visible=True)
fits = wrapping.get_preferred_height_for_width(600)[1]
assert PopupScroll(Gtk.Box(visible=True), -1).get_request_mode() == Gtk.SizeRequestMode.HEIGHT_FOR_WIDTH, "still empty, as the notification center is when GTK first asks"
assert PopupScroll(wrapping, -1).get_preferred_height_for_width(600) == (fits, fits), "a popup reserves no blank line for text that fits its width"

display = shell.modules["display"].state
with patch.object(hub, "flush") as save_history, patch.object(display, "flush") as save_display:
    hub.save_timer = display.save_timer = 1
    shell.stop()
    save_history.assert_called_once_with()
    save_display.assert_called_once_with()
    hub.save_timer = display.save_timer = 0
print("shell on X11 with mocked layer-shell: ok")
