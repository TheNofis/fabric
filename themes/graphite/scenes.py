"""Private nested compositor only. No live sessions or chat history."""

import json
import os
import shutil
import sys
import time
from contextlib import contextmanager
from pathlib import Path
from subprocess import Popen, check_output, run

import numpy as np
from PIL import Image

L = Path(os.environ["L"])
F = Path(os.environ["F"])
Q = Path(os.environ["Q"]) / "qa/glass"
if (
    Path.cwd() != L
    or Path(os.environ["XDG_RUNTIME_DIR"]) != Path(Path("runtime").read_text().strip())
    or Path.home() != L / "home"
    or os.environ["WAYLAND_DISPLAY"] != "wayland-2"
    or os.environ["FABRIC_MOCK"] != "1"
):
    sys.exit("Run bench.sh in the isolated lab")


def hypr(*args):
    return check_output(["hyprctl", *args], text=True).strip()


assert json.loads(hypr("monitors", "-j"))[0]["name"] == "WAYLAND-1"
hypr("dismissnotify")
time.sleep(0.35)


@contextmanager
def process(*args):
    with open("lab.log", "ab") as log:
        proc = Popen(args, stdout=log, stderr=log)
        try:
            yield proc
        finally:
            if proc.poll() is None:
                proc.terminate()
            proc.wait(timeout=5)


def wait_for(check):
    for _ in range(120):
        if check():
            return
        time.sleep(0.045)
    raise RuntimeError(check)


def clients():
    return json.loads(hypr("clients", "-j"))


def snap(out, delay=0.19):
    time.sleep(delay)
    run(["grim", "-l", "1", str(out)], check=True, timeout=5)


def setup(look, opacity):
    Path("lab.lua").write_text(
        Path("base.lua")
        .read_text()
        .replace(str(L / "original/.config/hypr/conf/look.lua"), str(look.resolve()))
        + 'hl.window_rule({match={class="discord-lab"},opacity="'
        + str(opacity)
        + " "
        + str(opacity)
        + ' 1.0"})\n'
    )
    hypr("reload")
    assert not hypr("configerrors"), hypr("configerrors")


@contextmanager
def shell(css):
    shutil.copyfile(css, "home/styles/tokens.css")
    with process(F / ".venv/bin/python", "home/config.py"):
        wait_for(lambda: "fabric-bar-" in hypr("layers"))
        time.sleep(0.12)
        yield


@contextmanager
def foot(file, *args):
    with process("foot", "-c", file, *args):
        wait_for(lambda: any(c["class"] == "foot" for c in clients()))
        yield
    wait_for(lambda: not any(c["class"] == "foot" for c in clients()))


walls = ["current", "bright", "dark", "color"]


def calibrate():
    cfg = Path("original/.config")
    with shell(cfg / "fabric/styles/tokens.css"):
        for b in [1, 0.75, 0.55, 0.42, 0.3]:
            Path("test.lua").write_text(
                (cfg / "hypr/conf/look.lua").read_text().replace("brightness = 1.0", "brightness = " + str(b))
            )
            setup(Path("test.lua"), 0.84)
            for w in walls[:2]:
                with process("swaybg", "-i", "walls/" + w + ".png"):
                    time.sleep(0.15)
                    for a in [0.16, 0.32, 0.5]:
                        file = (cfg / "foot/foot.ini").read_text()
                        if a != 0.16:
                            file = file.replace("636366", "34343C").replace("alpha=0.16", "alpha=" + str(a))
                        Path("test.ini").write_text(file)
                        with foot("test.ini", "sleep", "20"):
                            snap("sample.png")
                            p = np.array(Image.open("sample.png").convert("RGB"))[
                                130:1020:4, 55:1840:4, :
                            ] @ np.array([0.2126, 0.7152, 0.0722])
                            print(w, b, a, *np.percentile(p, [0, 50, 95, 100]).round(1), flush=True)


if __name__ == "__main__" and sys.argv[1] == "calibrate":
    calibrate()
from profiles import AYU, BTOP, CSS, DIS, FOOT, LOOK, NVIM


def measure(key):
    src = L / "profiles" / key
    meta = json.loads((src / "palette.json").read_text())
    out = L / ("holdout" if sys.argv[1] == "holdout" else "measure") / key
    out.mkdir(parents=True, exist_ok=True)
    setup(src / LOOK, meta["opacity"])
    with shell(src / CSS):
        for w in walls:
            grids = {}
            with process("swaybg", "-i", "walls/" + w + ".png"):
                time.sleep(0.19)
                for name, t, a in [
                    ("term", meta["glass"], meta["alpha"]),
                    ("panel", meta.get("panel_tint", meta["glass"]), meta["panel"]),
                    ("raw", "000000", 0.01),
                ]:
                    if name == "panel" and a == meta["alpha"]:
                        grids[name] = grids["term"]
                        continue
                    file = (
                        (src / FOOT)
                        .read_text()
                        .replace("background=" + meta["glass"], "background=" + t)
                        .replace("alpha=" + str(meta["alpha"]), "alpha=" + str(a))
                    )
                    Path("test.ini").write_text(file)
                    with foot("test.ini", "sleep", "30"):
                        assert len(clients()) == 1, clients()
                        snap("sample.png", 0.16)
                        pic = np.array(Image.open("sample.png").convert("RGB"))
                        grids[name] = pic[90:1036:8, 54:1878:8].copy()
                        if name == "term":
                            grids["bar"] = pic[23:31, 48:87].copy()
            np.savez_compressed(out / (w + ".npz"), **grids)
            print(key, w, grids["term"].mean(), flush=True)


if __name__ == "__main__" and sys.argv[1] in ("measure", "holdout"):
    if sys.argv[1] == "holdout":
        walls = sorted(p.stem for p in (L / "walls").glob("check*.png"))
    for k in sys.argv[2:]:
        measure(k)
D = Path(__file__).parent


def discord(src):
    from playwright.sync_api import sync_playwright

    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path="/usr/bin/chromium", headless=True)
        page = browser.new_page(viewport={"width": 923, "height": 982})
        page.set_content((D / "discord.html").read_text())
        page.add_style_tag(path=str(src / DIS))
        page.evaluate("document.fonts.ready")
        assert page.evaluate("document.body.scrollHeight") <= 982
        page.screenshot(path="discord.png")
        browser.close()


def render(key):
    src = L / "profiles" / key
    meta = json.loads((src / "palette.json").read_text())
    out = L / "gallery" / key
    out.mkdir(parents=True, exist_ok=True)
    setup(src / LOOK, meta["opacity"])
    discord(src)
    shutil.copyfile(src / AYU, "qa/test.ini")
    with shell(src / CSS), process("swaybg", "-i", "walls/current.png"):
        with foot(src / FOOT, "/usr/bin/python", D / "demo.py"):
            with process(
                "foot",
                "-c",
                src / FOOT,
                "nvim",
                "-n",
                "-i",
                "NONE",
                "-u",
                "NONE",
                "-c",
                "set termguicolors number cursorline laststatus=2 noswapfile",
                "-c",
                "syntax on",
                "-c",
                "luafile " + str(src / NVIM),
                "-c",
                "set statusline=\u00a0NORMAL\u00a0\u00a0\u00a0monitor.py%=%l:%c\u00a0",
                "-c",
                "normal! 16G",
                D / "demo.py",
            ):
                wait_for(lambda: len(clients()) == 2)
                snap(out / "code.png", 0.34)
            wait_for(lambda: len(clients()) == 1)
            run(["home/action.sh", "toggle-control"], check=True)
            snap(out / "panel.png", 0.42)
            run(["home/action.sh", "toggle-control"], check=True)
        conf = L / "home/.config/btop"
        (conf / "themes").mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src / BTOP, conf / "themes/graphite.theme")
        (conf / "btop.conf").write_text(
            Path("btop.conf")
            .read_text()
            .replace("/home/thenofis/.config/btop/themes/graphite.theme", "/tmp/btop/themes/graphite.theme")
        )
        with foot(
            src / FOOT,
            "bwrap",
            "--unshare-all",
            "--die-with-parent",
            "--ro-bind",
            "/usr",
            "/usr",
            "--ro-bind",
            "/etc",
            "/etc",
            "--ro-bind",
            "/sys",
            "/sys",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib",
            "/lib64",
            "--symlink",
            "usr/bin",
            "/bin",
            "--bind",
            conf,
            "/tmp/btop",
            "--setenv",
            "XDG_CONFIG_HOME",
            "/tmp",
            "--setenv",
            "HOME",
            "/tmp",
            "--chdir",
            "/tmp",
            "/usr/bin/btop",
        ):
            snap(out / "btop.png", 0.62)
            assert clients()
        with process("/usr/bin/python", D / "display.py"):
            wait_for(lambda: len(clients()) == 1)
            assert clients()[0]["class"] == "discord-lab", clients()[0]["class"]
            Path("qa/report").unlink(missing_ok=True)
            with process("bash", "qa/preview") as qt:
                wait_for(lambda: Path("qa/report").exists())
                snap(out / "chats.png", 0.17)
                print(
                    key,
                    Path("qa/report").read_text(),
                    [(c["class"], c["at"], c["size"]) for c in clients()],
                    flush=True,
                )
                assert qt.wait(timeout=5) == 0
                shutil.copyfile("qa/report", out / "qt.log")
        wait_for(lambda: not clients())


if __name__ == "__main__" and sys.argv[1] == "render":
    for k in sys.argv[2:]:
        render(k)


def perf(keys):
    import random

    rng = random.Random(44)
    with process("swaybg", "-i", "walls/current.png"), open("fps.jsonl", "a") as stream:
        for i in range(3):
            rng.shuffle(keys)
            for k in keys:
                src = L / "profiles" / k
                setup(src / LOOK, 0.9)
                frames = json.loads(
                    check_output([F / ".venv/bin/python", D / "frames.py", src / "palette.json"], timeout=10)
                )
                print(json.dumps([k, frames]), file=stream, flush=True)
                print(k, round(90 / (frames[-1] - frames[0]), 2), flush=True)


if __name__ == "__main__" and sys.argv[1] == "perf":
    perf(sys.argv[2:])


def bars():
    src = L / "profiles/M"
    setup(src / LOOK, 0.87)
    with shell(src / CSS):
        for wall in sorted((L / "walls").glob("*.png")):
            with process("swaybg", "-i", wall):
                time.sleep(0.19)
                snap("sample.png")
                im = Image.open("sample.png").convert("RGB")
                im.crop((0, 0, 1920, 48)).save(L / "bars" / wall.name)


if __name__ == "__main__" and sys.argv[1] == "bars":
    bars()
