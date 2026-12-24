"""Run with FABRIC_MOCK=1 python test_mock.py in the shell's virtualenv."""

from datetime import timedelta
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from services import mock
from modules.dayline.store import Note, Notes
from services.launcher import Sources
from services.state import JsonState
from modules.bar.workspaces import Workspaces
from modules.claude.usage import Usage
from services.player import Player
from services.bluez import Bluez
from services.network import nmcli
from services.proc import copy_text, notify, open_terminal, run
from services.system import BacklightState, ClockState, KeyboardState, NetworkState, SystemState
from services.tether import Tether
from services.audio import open_mixer, set_default_device, set_source_volume, toggle_source_mute

assert mock.ENABLED, "Run with FABRIC_MOCK=1"
with patch("gi.repository.GLib.spawn_async", side_effect=AssertionError("system command")), patch(
    "gi.repository.Gio.Subprocess.new", side_effect=AssertionError("script, nmcli, wl-copy or hyprctl")
):
    for script in ("audio.sh", "gpu.sh", "sound.sh", "network.sh", "voice.py", "mirror.sh"):
        stream = JsonState(Path(script), {})
        assert stream.value and stream.process is None
        stream.stop()
        stream.start()
        assert stream.value == mock.json_for(script)
    assert Workspaces().value == mock.json_for("workspaces")
    assert Usage().value == mock.json_for("claude")
    player = Player(Bluez())
    player.start()
    player.play_pause()
    assert player.value == mock.json_for("music")
    assert ClockState().value == mock.NOW
    assert SystemState().value == mock.system()
    assert NetworkState().value == mock.network()
    assert KeyboardState().value == {"layout": "us", "caps": False}
    light = BacklightState()
    light.set(500)
    assert light.value == 100
    from services.display import DisplayState
    display = DisplayState(light, Path("/nonexistent/display.json"))
    display.store("Demo")
    display.apply("Night")
    assert light.value == 25 and display.value["active"] == "Night"
    from services.hotspot import HotspotState
    ap = HotspotState(Path("/nonexistent/hotspot.json"))
    ap.save_settings("MockAP", "secret123", "a")
    ap.set_enabled(True)
    assert ap.value["active"] and ap.value["active_ssid"] == "MockAP" and ap.value["active_band"] == "a"
    run("systemctl", "poweroff")
    copy_text("demo")
    notify("Dayline", "Demo", "Body", actions={"a": "A"}, on_action=lambda _: None)
    open_terminal("foot", "Demo", "echo ok")
    set_source_volume("50%")
    toggle_source_mute()
    set_default_device("sink", "headset")
    open_mixer()
    Tether(Bluez()).set_hotspot(True, lambda _ok: None)
    nmcli(["radio", "wifi", "off"], lambda ok, error: None)
    sources = Sources()
    sources.reset([])
    assert sources.search("ssh", lambda app: app.icon, "web")[0].detail == "dev@build.example"
    with patch("services.launcher.copy_text") as copy:
        item = sources.search("pw", lambda app: app.icon, "web")[0]
        copy.assert_not_called()
        item.action()
        assert len(copy.call_args.args[0]) == 32 and copy.call_args.kwargs["sensitive"]
    assert sources.search("c:", lambda app: app.icon, "web")[0].label == "git status --short"
    with TemporaryDirectory() as directory:
        path = Path(directory) / "notes.json"
        notes = Notes(path)
        notes.add(mock.NOW.date(), "14:00", "Demo edit", now=mock.NOW)
        assert not path.exists() and any(note.text == "Demo edit" for note in notes.value)
now = mock.NOW.replace(hour=12, minute=0)
today = now.date().isoformat()
yesterday = (now.date() - timedelta(days=1)).isoformat()
assert Note(1, yesterday, "", "a").overdue(now) and Note(1, today, "11:00", "a").overdue(now)
assert not any(n.overdue(now) for n in (Note(1, today, "", "a"), Note(1, today, "13:00", "a"), Note(1, yesterday, "", "a", done=today), Note(1, "", "", "a")))
JsonState.stop_all()
print("mock isolation: ok")
