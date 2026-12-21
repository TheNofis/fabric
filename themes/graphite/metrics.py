"""Audit foreground inks against sampled compositor backgrounds. Never measures anti-aliasing edges as ink."""

import json
import re
import subprocess

import numpy as np
from PIL import Image

from profiles import AYU, BTOP, CSS, DIS, FOOT, L, specs


def rgb(value):
    if isinstance(value, str):
        return np.array(list(bytes.fromhex(value.lstrip("#"))), float)
    return np.asarray(value, dtype=float)


def y(a):
    s = rgb(a) / 255
    return np.where(s <= 0.04045, s / 12.92, ((s + 0.055) / 1.055) ** 2.4) @ np.array(
        [0.2126, 0.7152, 0.0722]
    )


def mix(f, b, o):
    return (rgb(f) * o + rgb(b) * (1 - o)).round()


def contrast(f, b):
    x, z = y(f) + 0.05, y(b) + 0.05
    return np.maximum(x / z, z / x)


def samples(key, folder="measure"):
    root = L / "profiles" / key
    meta = json.loads((root / "palette.json").read_text())

    def txt(path):
        return (root / path).read_text()

    ft = dict(re.findall("^([a-z0-9-]+)=(\\w+)", txt(FOOT), re.M))
    ay = dict(re.findall("^(\\S+)=([.\\w]+)", txt(AYU), re.M))
    dc = dict(re.findall("--([a-z-]+): #([0-9A-Fa-f]+)", txt(DIS)))
    bt = dict(re.findall(r'theme\[(\w+)\]="#(\w+)"', txt(BTOP)))
    css = dict(re.findall("@define-color (\\w+) (.*?);", txt(CSS)))

    def alpha(name):
        return float(css[name].split(", ")[1][:-1])

    terms = []
    rows = []
    ratios = []
    ret = []
    demo = []
    apca = []
    for path in sorted((L / folder / key).glob("*.npz")):
        z = np.load(path)
        term, panel, raw = [z[n].reshape(-1, 3).astype(float) for n in ("term", "panel", "raw")]

        def score(role, f, b, limit=4.5):
            r = contrast(f, b)
            rows.append([path.stem, role, round(float(r.min()), 4), round(float(np.median(r)), 3), limit])
            if role in ["Foot", "Fabric", "Discord", "Incoming", "Outgoing"]:
                ratios.append(np.percentile(r, [5, 25, 50, 75, 95]))
                f0, b0 = np.broadcast_arrays(rgb(f), rgb(b))
                ix = np.argsort(np.atleast_1d(r))[np.size(r) // 2]
                apca.append([f0.reshape(-1, 3)[ix].tolist(), b0.reshape(-1, 3)[ix].tolist()])
            return r

        fg = ft["foreground"]
        r = score("Foot", fg, term)
        terms.append([path.stem, *np.percentile(r, [0, 5, 50, 95, 100]).round(2).tolist()])
        for i in range(1, 8):
            score("ANSI" + str(i), ft["regular" + str(i)], term)
        score("Comment", ft["bright0"], term)
        score("Selection", ft["selection-foreground"], ft["selection-background"])
        score("btop text", bt["graph_text"], term)
        for k in ["free_start", "cached_start", "available_start", "upload_start", "proc_misc"]:
            score("btop " + k, bt[k], term)
        for k in ["div_line", "cpu_box", "meter_bg"]:
            score("btop " + k, bt[k], term, 3)
        shell = css["fg"]
        score("Fabric", shell, panel)
        if key == "M":
            score("Code", "D9D9E1", term)
            score("Code comment", "BEC1CF", term)
            score("Code functions", "A7CCFA", term)
            score("Code keywords", "DCB4ED", term)
            score("Code strings", "A8CEAA", term)
            score("btop idle", bt["inactive_fg"], term, 3)
            score("btop numeric", bt["main_fg"], term)
            score("btop temperature", bt["cpu_start"], term, 3)
            score("btop selected", bt["selected_fg"], bt["selected_bg"])
            for pos in ("In", "Out"):
                score("Chat time " + pos, ay["msg" + pos + "DateFg"], ay["msg" + pos + "Bg"])
            score("Top bar", ay["windowFg"], mix(ay["topBarBg"], raw, float(ay["header-opacity"])))

        card = mix("ffffff", panel, alpha("card_hover"))
        for k in ("hint", "muted", "icon"):
            score(k, mix(shell, card, alpha(k)), card, 3 if k == "icon" else 4.5)
        score("Fabric link", css["accent_text"], card)
        score("Fabric warning", css["warning"], card)
        score("Fabric error", css["critical"], card)
        for k, name in [("In", "Incoming"), ("Out", "Outgoing")]:
            bg = ay["msg" + k + "Bg"]
            score(name, ay["historyText" + k + "Fg"], bg)
            score(name + " link", ay["historyLink" + k + "Fg"], bg)
            score(name + " time", ay["msg" + k + "DateFg"], bg)
        dialogs = mix(ay["dialogsBg"], raw, float(ay["dialogs-opacity"]))
        score("Dialogs", ay["dialogsTextFg"], dialogs)
        score("Folders", ay["sideBarTextFg"], mix(ay["sideBarBg"], raw, float(ay["folders-opacity"])))
        score("Dialog name", ay["dialogsNameFg"], dialogs)
        score("Active dialog", ay.get("dialogsTextFgActive", "f5f5f7"), mix("ffffff", dialogs, 32 / 255))
        score("Search", ay["placeholderFg"], ay["filterInputActiveBg"])

        def blend(k):
            return mix(dc[k], raw, meta["opacity"])

        score("Discord", blend("text-normal"), blend("bg-primary"))
        score("Discord link", blend("fb-link"), blend("bg-primary"))
        score("Discord input", blend("text-subtle"), blend("channeltextarea-background"))
        score(
            "Discord channel",
            blend("text-muted"),
            mix(
                mix("A7CCFA" if key == "M" else "DCE5F3", dc["fb-sidebar"], 0.13 if key == "M" else 0.14),
                raw,
                meta["opacity"],
            ),
        )
        score("Discord badge", mix("ffffff", raw, meta["opacity"]), blend("accent-color"))
        ret.append(float(term.std(axis=0).mean() / raw.std(axis=0).mean()))
    for p in (L / "gallery" / key).glob("*.png"):
        a = np.array(Image.open(p).convert("RGB"))[72:1045:2, 40:1880:2]
        demo.append([p.stem, float((y(a) > 0.55).mean() * 100), float(y(a).mean())])
    lc = json.loads(
        subprocess.check_output(
            [
                "node",
                "--input-type=module",
                "-e",
                """import {APCAcontrast,sRGBtoY} from 'apca-w3';
        console.log(JSON.stringify(JSON.parse(process.argv[1]).map(([a,b])=>APCAcontrast(sRGBtoY(a),sRGBtoY(b)))))""",
                json.dumps(apca),
            ],
            cwd=L,
        )
    )
    fail = {name: min(x[2] for x in rows if x[1] == name) for _, name, m, _, lim in rows if m < lim}
    rr = np.array(ratios)
    return dict(
        id=key,
        wallpapers=terms,
        rows=rows,
        fail=fail,
        retention=round(np.mean(ret) * 100, 1),
        lc=round(np.median(lc), 1),
        inRange=round(np.mean((rr >= 7) & (rr <= 10)) * 100, 1),
        spread=round(np.mean(rr[:, -1] - rr[:, 0]), 2),
        screens=demo,
        lum=round(float(y(fg)), 3),
    )


if __name__ == "__main__":
    data = []
    for key, *_ in specs:
        m = samples(key)
        data.append(m)
        print(
            key,
            m["inRange"],
            m["spread"],
            m["lc"],
            m["retention"],
            min(x[1] for x in m["wallpapers"]),
            m["fail"],
        )
    (L / "audit.json").write_text(json.dumps(data, indent=2))
