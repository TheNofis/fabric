"""Where the shell's files live: the repo, XDG data/state and the runtime dir. The one place they are worked out."""

import os
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = ROOT / "scripts"
HOME = Path.home()
DATA = Path(os.environ.get("XDG_DATA_HOME") or HOME / ".local" / "share")  # what the user made: notes, presets
STATE = Path(os.environ.get("XDG_STATE_HOME") or HOME / ".local" / "state") / "fabric-shell"  # history, usage, DnD
RUNTIME_DIR = Path(os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}")  # sockets: Hyprland, tetherd

STATE.mkdir(parents=True, exist_ok=True)
# history and usage used to live in ~/.cache, which a cleaner may wipe
for _old in (HOME / ".cache" / "fabric-shell").glob("*"):
    if not (STATE / _old.name).exists():
        _old.replace(STATE / _old.name)
