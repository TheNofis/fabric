"""Generate self-contained Graphite profiles from the user's snapshot."""

import json
import re
from pathlib import Path

L = Path(__file__).resolve().parents[3].parent / ".local/share/graphite-lab"
BASE = L / "original"
FOOT = ".config/foot/foot.ini"
NVIM = ".config/nvim/colors/graphite.lua"
BTOP = ".config/btop/themes/graphite.theme"
AYU = ".config/ayugram/theme.ini"
CSS = ".config/fabric/styles/tokens.css"
DIS = ".config/fabric/themes/discord/phoenix/fabric.theme.css"
SUN = ".local/share/discord-phoenix/sunbird/themes/fabric.theme.css"
LOOK = ".config/hypr/conf/look.lua"
RULES = ".config/hypr/conf/rules.lua"
# id, text, tint, terminal alpha, panel alpha, empty chat alpha, vibrancy, Phoenix opacity
specs = [
    ("O", "F5F5F7", "636366", 0.16, 0.16, 0.16, 0.35, 0.84),
    ("A", "DCDCE2", "636366", 0.16, 0.16, 0.16, 0.35, 0.84),
    ("B", "F5F5F7", "34343C", 0.32, 0.32, 0.32, 0.35, 0.84),
    ("C", "DCDCE2", "34343C", 0.32, 0.32, 0.32, 0.35, 0.84),
    ("D", "D2D3DA", "282832", 0.65, 0.65, 0.65, 0.15, 0.90),
    ("E", "DCDCE2", "24242C", 0.58, 0.65, 0.27, 0.35, 0.91),
    ("C2", "DCDCE2", "282830", 0.65, 0.65, 0.65, 0.35, 0.90),
    ("C3", "DCDCE2", "282830", 0.75, 0.75, 0.75, 0.35, 0.90),
    ("D2", "D2D3DA", "2C2C34", 0.76, 0.78, 0.50, 0.15, 0.90),
    ("E2", "D6D7DE", "1E1E26", 0.67, 0.73, 0.26, 0.35, 0.91),
    ("M", "D2D3DA", "292931", 0.72, 0.69, 0.24, 0.35, 0.87),
]
finals = ("C3", "D2", "E2", "M")


def replace(source, pairs):
    return re.sub(r"(?i)\b[\da-f]{6}\b", lambda m: pairs.get(m[0].upper(), m[0]), source)


def fields(text, mapping):
    for k, v in mapping.items():
        text, n = re.subn("^" + re.escape(k) + "=.*", k + "=" + str(v), text, flags=re.M)
        if not n:
            text = text.rstrip() + "\n" + k + "=" + str(v) + "\n"
    return text


def generate(spec):
    key, fg, tint, alpha, panel, chat, vib, opacity = spec
    dest = L / "profiles" / key
    data = {str(f.relative_to(BASE)): f.read_text() for f in BASE.rglob("*") if f.is_file()}
    soft = key not in ("O", "B")
    refined = key in ("C2", "D", "E", *finals)
    c = {"F5F5F7": fg}
    if soft:
        c.update(
            FFADA6="F0A59E",
            BFDDBF="A7CCA8",
            F2D5AD="DFC297",
            CAD9F0="B5C9E6",
            E2C7E4="D2B1D7",
            B5DFDB="9ECEC9",
            D1D1D6="C6C6CF",
            FFC8C2="F4B1AD",
            D4EED2="BBDABB",
            FFE6C5="EAD1AE",
            DCE5F3="C7D6E9",
            F0DBEF="DFC7E2",
            CEF0EB="B6DED9",
            BDBDC4="B9BAC4",
        )
    if refined:
        c.update(
            {
                "85858F": "9E9EAA",
                "9999A3": "A2A2AF",
                "48546A": "363D50",
                "5B4938": "493B30",
                "51383D": "433036",
                "707079": "9797A4",
            }
        )
    if key in finals:
        c.update(
            {
                "FFADA6": "F6B1A8",
                "E2C7E4": "DABADE",
                "BDBDC4": "C2C3CE",
                "9DBDA4": "A9C9AF",
                "97BDBB": "A5C9C6",
                "A3B6D1": "AEC5E2",
                "C0A2C4": "D7BBDA",
                "707079": "A8A8B3",
                "85858F": "A5A5B0",
                "9999A3": "A8A8B3",
            }
        )
    for file in [FOOT, NVIM, BTOP]:
        data[file] = replace(data[file], c)
    data[FOOT] = fields(data[FOOT], {"background": tint, "alpha": alpha})
    css = replace(data[CSS], dict(c, **{"636366": tint})).replace(
        "alpha(@glass, 0.16)", f"alpha(@glass, {panel})"
    )
    if key != "O":
        css = css.replace("Apple systemGray2 (dark)", "Graphite").replace(
            "Foot has its own denser background", "Foot sets its background"
        )
    if refined:
        css = (
            css.replace(f"alpha(#{fg}, 0.78)", f"alpha(#{fg}, 0.85)")
            .replace("0.66)", "0.84)")
            .replace("#78BBFF", "#AED0FF")
        )
        css = css.replace("alpha(white, 0.06)", "alpha(white, 0.04)")
        css = css.replace("alpha(white, 0.10);\n", "alpha(white, 0.07);\n")
        css = css.replace("alpha(@fg, 0.12)", "alpha(@fg, 0.09)")
    if key in finals:
        css = css.replace("#FF9F0A", "#F7C084").replace("#FFA097", "#FFB8B0")
        css = css.replace("0.84)", "0.93)").replace("0.85)", "0.94)").replace("0.07);", "0.045);")
    assert f"alpha(@glass, {panel})" in css
    data[CSS] = css
    ayu = {"chat": tint, "chat-opacity": chat}
    if soft:
        ayu.update(
            dict.fromkeys(
                ["windowFg", "dialogsNameFg", "historyTextInFg", "historyTextOutFg", "historyComposeAreaFg"],
                fg,
            )
        )
        ayu.update(
            windowSubTextFg="C7C8D1",
            sideBarTextFg="D0D0DB",
            dialogsTextFg="C4C5D0",
            placeholderFg="C7C8D1",
            msgInDateFg="BDBDC8",
            msgOutDateFg="C6C9D6",
            historyLinkInFg="A9CCF6",
            historyLinkOutFg="BCD6FA",
        )
    if refined:
        ayu.update(
            windowBg="34343D",
            dialogsBg="2B2B34",
            sideBarBg="292931",
            topBarBg="303039",
            msgInBg="383740",
            msgOutBg="3B4355",
            filterInputInactiveBg="3B3B45",
            filterInputActiveBg="3E3E48",
            dialogsTextFgService="CECFD9",
            dialogsNameFgOver="E1E1E8",
            dialogsTextFgOver="D5D5DF",
            dialogsNameFgActive="E5E5EC",
            dialogsTextFgActive="DDDEE7",
            dialogsTextFgServiceActive="DDDEE7",
            dialogsTextFgServiceOver="D5D5DF",
            dialogsDateFgActive="DADAE2",
            dialogsDateFgOver="D5D5DF",
        )
        ayu.update({"dialogs-opacity": 0.88, "folders-opacity": 0.85, "header-opacity": 0.87})
    data[AYU] = fields(data[AYU], ayu).replace(" Как в Foot.", "" if chat != alpha else " Как в Foot.")
    dc = {}
    if soft:
        dc.update(
            FAFAFC="EAEAF1" if key not in ("D", "D2") else "E2E3EA",
            EAEAF0="D0D1DB",
            E0E0E6="C8C9D4",
            C0DCFF="B7D6FA",
            FFC8C2="F4B1AD",
        )
    if key == "E2":
        dc.update(FAFAFC="E4E5EC")
    if refined:
        dc.update(
            {
                "403F45": "34343D",
                "4B4A52": "3B3B45",
                "3A393F": "2D2C35",
                "44434A": "35353F",
                "504F57": "3B3B45",
                "0058B0": "004C99",
                "AB0912": "990911",
            }
        )
    for file in [DIS, SUN]:
        data[file] = replace(data[file], dc).replace("84%", f"{round(opacity * 100)}%")
    data[RULES] = data[RULES].replace("0.84 0.84 1.0", f"{opacity:.2f} {opacity:.2f} 1.0")
    if refined:
        data[RULES] = data[RULES].replace("one 16% tint", "a shared tint")
    data[LOOK] = data[LOOK].replace("vibrancy   = 0.35", "vibrancy   = " + str(vib))
    if key == "M":
        from mixed import compose

        compose(data)
    if key == "O":
        data = {name: (BASE / name).read_text() for name in data}
    for name, value in data.items():
        path = dest / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(value)
    (dest / "palette.json").write_text(
        json.dumps(
            dict(
                id=key,
                fg=fg,
                glass=tint,
                alpha=alpha,
                panel=panel,
                chat=chat,
                vibrancy=vib,
                opacity=opacity,
                ansi=c,
                panel_tint="191A24" if key == "M" else tint,
            ),
            indent=2,
        )
    )
    return dest


if __name__ == "__main__":
    for s in specs:
        generate(s)
