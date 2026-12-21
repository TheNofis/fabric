"""Re-run the contrast gates and validate actual captured fixtures."""

import json

import numpy as np
from PIL import Image

from metrics import L, samples
from profiles import finals, specs

holdout = {}
for key, *_ in specs:
    for name in ["code", "chats", "panel", "btop"]:
        im = Image.open(L / "gallery" / key / (name + ".png"))
        assert im.size == (1920, 1080)
    if key not in finals:
        continue
    for folder, count in [("measure", 4), ("holdout", 8)]:
        m = samples(key, folder)
        assert not m["fail"], (key, m["fail"])
        assert len(m["wallpapers"]) == count
        if folder == "holdout":
            holdout[key] = m
    cfg = L / "profiles" / key
    meta = json.loads((cfg / "palette.json").read_text())
    qt = (L / "gallery" / key / "qt.log").read_text().split()
    assert qt[0] == ("#292630" if key == "M" else "#" + meta["glass"].lower())
    assert int(qt[1]) == int(meta["chat"] * 255 + 0.5)
    assert qt[-3:] == (["#3c3941", "#354360", "#3b3b45"] if key == "M" else ["#383740", "#3b4355", "#3b3b45"])
    fg = np.array(list(bytes.fromhex(meta["fg"])))
    for name in ["code", "btop", "chats"]:
        im = np.asarray(Image.open(L / "gallery" / key / (name + ".png")).convert("RGB"))[72:1045]
        if key == "M":
            fg = np.array(list(bytes.fromhex(dict(code="D2D3DA", btop="D6D8E0", chats="DEE1EB")[name])))
        count = np.all(im == fg, axis=-1).sum()
        print(key, name, count)
        assert count > 20
(L / "holdout.json").write_text(json.dumps(holdout, indent=2))
from metrics import contrast, mix

bars = []
for path in sorted((L / "bars").glob("*.png")):
    im = np.asarray(Image.open(path))
    # Clear rows 6px from each edge, excluding text, icons and corner radii.
    bg = np.concatenate([im[[14, 41], start:end].reshape(-1, 3) for start, end in ((50, 505), (1504, 1865))])
    bars.append(float(contrast(mix("E1E2EA", bg, 0.9), bg).min()))
assert len(bars) == 12 and min(bars) >= 4.5, bars
print("Bar", min(bars))
