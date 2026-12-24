"""Layout metrics shared by the windows. Paths: services/paths.py."""

from services import hyprland


def gaps_out(fallback: tuple[int, ...] = (20, 30, 30, 30)) -> tuple[int, ...]:
    """Hyprland's general:gaps_out (top, right, bottom, left): popups line up with the tiled windows."""
    css = str((hyprland.query("getoption general:gaps_out") or {}).get("css", ""))
    try:
        values = tuple(round(float(value)) for value in css.split())
    except ValueError:
        return fallback
    return values if len(values) == 4 else fallback


BAR_HEIGHT = 48  # 8px above the 40px islands, reserved above tiled windows
POPUP_INSET = 10  # popups sit this far inside the tiled-window area instead of on its edge
GAP_TOP, GAP_SIDE = gaps_out()[:2]
CONTENT_GAP = GAP_SIDE + POPUP_INSET  # from the output's side (and bottom) edge to a popup
POPUP_TOP = BAR_HEIGHT + GAP_TOP + POPUP_INSET  # from the output's top edge to a popup under the bar

GIB = 1073741824
HOT = 80  # °C: a temperature past this is shown as an alert (bar, system monitor)
