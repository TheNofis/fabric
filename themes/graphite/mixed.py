"""Per-application roles for the mixed composition."""

from profiles import AYU, BTOP, CSS, DIS, NVIM, SUN, fields, replace


def compose(data):
    # The terminal remains neutral. Syntax colours are distinct from terminal ANSI escapes.
    data[NVIM] = (
        data[NVIM]
        .replace(
            "local surface, raised, line =",
            """-- Code, comments and punctuation have their own reading levels.
fg, muted, silver = "#D9D9E1", "#BEC1CF", "#C2C5D0"
blue, lilac, sage = "#A7CCFA", "#DCB4ED", "#A8CEAA"
local surface, raised, line =""",
        )
        .replace("#393940", "#353743")
        .replace("#363D50", "#36435B")
    )
    data[BTOP] = fields(
        data[BTOP],
        {
            "theme[" + k + "]": '"' + v + '"'
            for k, v in dict(
                main_fg="#D6D8E0",
                title="#CADBEE",
                inactive_fg="#ADAEBB",
                meter_bg="#A6A7B3",
                cpu_box="#9EA5B7",
                mem_box="#9EA5B7",
                proc_box="#9EA5B7",
                net_box="#9EA5B7",
                div_line="#9EA1B2",
                cpu_start="#98D0CC",
                cpu_mid="#EDC598",
                cpu_end="#F6B1A8",
                process_start="#AEC7EB",
                process_mid="#D7BBDA",
                process_end="#F6B1A8",
                graph_text="#C8C9D2",
                selected_bg="#B7D3F2",
            ).items()
        },
    )
    shell = data[CSS].replace("glass #292931", "glass #191A24")
    shell = shell.replace("#D2D3DA", "#E1E2EA").replace("0.94)", "0.90)").replace("0.93)", "0.88)")
    shell = shell.replace("0.045);", "0.06);").replace("bar, widgets and tooltips", "panels and tooltips")
    data[CSS] = (
        shell
        + """
/* The bar sits above wallpaper. Panels also cover apps and need a steadier tint. */
#bar .island { background-color: alpha(@glass, 0.48); }
#bar .ws-thumb { background-color: alpha(#A7CCFA, 0.22); }
#bar .ws.focused { color: #F1F4FA; }
window .cc-tile.on .cc-glyph { background-color: #C5DCF4; }
window .cc-tile.on.pending .cc-glyph { background-color: alpha(#C5DCF4, 0.45); }
"""
    )
    data[AYU] = fields(
        data[AYU],
        {
            "chat": "292630",
            "dialogs-opacity": 0.83,
            "header-opacity": 0.76,
            "folders-opacity": 0.72,
            "dialogsBg": "302E38",
            "sideBarBg": "272530",
            "topBarBg": "34303B",
            "msgInBg": "3C3941",
            "msgOutBg": "354360",
            "historyTextInFg": "DDDCE1",
            "historyTextOutFg": "DEE1EB",
            "windowFg": "DADAE2",
            "dialogsNameFg": "E1DFE7",
            "dialogsTextFg": "C3C2CE",
            "historyComposeAreaFg": "DFDFE7",
            "historyLinkInFg": "A7CCFA",
            "historyLinkOutFg": "BCD6FA",
            "msgInDateFg": "BABAC6",
            "msgOutDateFg": "BFC7D9",
        },
    )
    for name in (DIS, SUN):
        data[name] = replace(
            data[name],
            {
                "34343D": "31323D",
                "2D2C35": "252732",
                "35353F": "353745",
                "3B3B45": "383B49",
                "EAEAF1": "ECECF4",
                "D0D1DB": "D1D1DF",
                "C8C9D4": "CBCDDC",
                "B7D6FA": "B4D3FF",
                "C2E2FF": "CBDAFF",
            },
        )
        data[name] = data[name].replace("rgb(220 229 243 / 14%)", "rgb(167 204 250 / 13%)")
