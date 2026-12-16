"""Exercise the restart logic against disposable processes only."""
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

with tempfile.TemporaryDirectory(prefix="fabric [test].") as directory:
    root = Path(directory)
    launch = root / "launch.sh"
    shutil.copy(Path(__file__).with_name("launch.sh"), launch)
    config = root / "config.py"
    config.write_text('import os, time\nif os.getenv("OLD_SHELL"): time.sleep(20)\n')
    (root / "styles").mkdir()
    (root / "styles/tokens.css").touch()
    proxy = root / "mpris-proxy"
    proxy.write_text("#!/bin/sh\nexit 0\n")
    proxy.chmod(0o700)
    env = dict(os.environ, FABRIC_PYTHON=sys.executable, PATH=f"{root}:{os.environ['PATH']}")
    previous = subprocess.Popen([sys.executable, config], env=dict(env, OLD_SHELL="1"))
    unrelated = subprocess.Popen([sys.executable, config, "--check"], env=dict(env, OLD_SHELL="1"))
    orphan = subprocess.Popen(["sleep", "20"], env=dict(env, FABRIC_SCRIPT=directory))
    other = subprocess.Popen(["sleep", "20"], env=dict(env, FABRIC_SCRIPT=directory + "-other"))
    try:
        subprocess.run(["sh", launch], env=env, check=True, timeout=8)
        assert previous.wait(1) == orphan.wait(1) == -15
        assert unrelated.poll() is None and other.poll() is None
    finally:
        for proc in (previous, unrelated, orphan, other):
            proc.kill()
            proc.wait()
print("launch isolation: ok")
