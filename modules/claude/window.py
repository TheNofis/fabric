"""Claude plan limits: the bar's session gauge and its dropdown with both windows and reset times."""

from __future__ import annotations

from datetime import datetime
from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from fabric.widgets.eventbox import EventBox
from gi.repository import Gtk

from modules.claude.logic import current, duration, level, pace, reset_at
from services.monitors import Monitor
from services.state import State
from services.system import ClockState
from shared.ui import amount, big_value, detail_row, header, meter, panel, section, stat_value
from shared.widgets import css, cursor, flag, hover_reveal, slide, stat, text, wrapped
from shared.window import BarPanel

SESSION = 5 * 3600
WEEK = 7 * 86400
ICON = "\U000F0AE2"  # nf-md-star_four_points
PLANS = {"pro": "Pro", "max": "Max", "team": "Team", "enterprise": "Enterprise"}


def paint(widget: Gtk.Widget, state: str) -> None:
    flag(widget, "warn", state == "warn")
    flag(widget, "alert", state == "alert")


class PaceMeter(Gtk.Overlay):
    """meter() with an even-pace tick: where usage would be if spent evenly over the window,
    so a fill past the tick runs out before the reset."""

    def __init__(self):
        super().__init__()
        self.pace = 0.0
        self.bar = meter()
        self.tick = css(Gtk.Box(), "claude-pace")
        self.tick.set_no_show_all(True)  # set() owns its visibility
        self.add(self.bar)
        self.add_overlay(self.tick)
        self.set_size_request(-1, 12)  # the tick overhangs the 4px bar
        self.connect("get-child-position", self.place)
        self.show_all()

    def set(self, fraction: float, pace: float) -> None:
        self.bar.set_fraction(min(max(fraction, 0.0), 1.0))
        self.pace = min(max(pace, 0.0), 1.0)
        self.tick.set_visible(bool(self.pace))
        self.queue_resize()

    def place(self, _overlay: Gtk.Overlay, _tick: Gtk.Widget, rect: Any) -> bool:
        width = self.get_allocated_width()
        rect.x, rect.y = round(min(max(width * self.pace, 1), width - 1)) - 1, 0
        rect.width, rect.height = 2, self.get_allocated_height()
        return True


def claude_slot(usage: State, clock: ClockState, claude_panel: ClaudeWindow) -> EventBox:
    """Bar slot: session gauge and percent; hover slides out the time to the reset."""
    gauge = meter()
    gauge.set_hexpand(False)
    gauge.set_size_request(28, -1)
    pct = text("", "value", "w-pct", xalign=0)
    left = text("", "muted")
    revealer = slide(left, "right")
    slot_stat = stat(ICON, gauge, pct, revealer)
    button = cursor(Button(
        child=slot_stat,
        style_classes=("bar-slot",),
        tooltip_text="Claude Usage",
        on_clicked=lambda *_: claude_panel.toggle_at(slot_stat),
    ), "pointer")
    claude_panel.connect("show", lambda *_: flag(button, "open", True))
    claude_panel.connect("hide", lambda *_: flag(button, "open", False))
    widget = hover_reveal(button, revealer)
    widget.set_no_show_all(True)  # hidden until the first numbers arrive

    def update(*_: Any) -> None:
        session = usage.value.get("session")
        widget.set_visible(bool(session))
        if not session:
            return
        percent, remaining = current(session, clock.value.timestamp())
        gauge.set_fraction(min(percent / 100, 1))
        pct.set_text(f"{percent}%")
        left.set_text(f"{duration(remaining)} left" if remaining else "reset")
        button.set_tooltip_text(f"Claude Usage · {left.get_text()}")
        button.get_accessible().set_name(f"Claude Usage · {pct.get_text()} · {left.get_text()}")
        paint(slot_stat, level(session, percent))
        paint(gauge, level(session, percent))

    usage.subscribe(update)
    clock.subscribe(update)
    return widget


class ClaudeWindow(BarPanel):
    def __init__(self, monitor: Monitor, usage: State, clock: ClockState):
        self.usage, self.clock = usage, clock
        self.windows: list[tuple[Any, ...]] = []
        sections = []
        for key, title, span, length in (("session", "Session", "5-hour window", SESSION), ("week", "Week", "7-day window", WEEK)):
            big, resets, left, gauge = big_value(), stat_value(), stat_value(), PaceMeter()
            box = section(title, text(span, "ui-detail"), big, [left], gauge, detail_row("Resets", resets))
            box.set_no_show_all(True)
            self.windows.append((key, length, box, big, resets, left, gauge))
            sections.append(box)
        self.sources = Box(orientation="v", spacing=6)
        self.sources.set_no_show_all(True)
        self.status = wrapped("", "ui-detail", chars=36)
        super().__init__(monitor, "claude", panel(*sections, self.sources, self.status))
        self.connect("show", lambda *_: self.update())
        usage.subscribe(lambda _value: self.update())
        clock.subscribe(lambda _now: self.update())

    def update(self) -> None:
        if not self.get_visible():
            return
        value, now = self.usage.value, self.clock.value
        for key, length, box, big, resets, left, gauge in self.windows:
            limit = value.get(key)
            box.set_visible(bool(limit))
            if not limit:
                continue
            pct, remaining = current(limit, now.timestamp())
            state = level(limit, pct)
            big.set_markup(amount(pct, "%"))
            paint(big, state)
            paint(gauge.bar, state)
            gauge.set(pct / 100, 1 - remaining / length if remaining else 0)
            gauge.set_tooltip_text(f"Even pace: {round(100 - 100 * remaining / length)}%" if remaining else None)
            resets.set_text(f"{reset_at(limit['resets'], now)} · in {duration(remaining)}" if remaining else "now")
            said, over = pace(pct, remaining, length) if remaining else ("", False)
            left.set_text(said)
            flag(left, "warn", over)  # orange: at this rate the limit runs out before the window resets

        sources = value.get("sources") or []
        rows = []
        for name, share in sources:
            bar = meter("thin")
            bar.set_fraction(share / 100)
            rows.append(detail_row(name, stat_value(f"{share}%"), bar))
        self.sources.children = [header("Week by source"), *rows] if rows else []
        self.sources.set_visible(bool(rows))

        plan = PLANS.get(value.get("plan", ""), "Claude")
        at = datetime.fromtimestamp(value["at"]).strftime("%H:%M") if value.get("at") else ""
        error = value.get("error")
        self.status.set_text(
            "Sign-in expired. Run claude to refresh it." if error == "login"
            else f"Can't reach Anthropic. Numbers from {at}." if error == "offline" and at
            else "Can't reach Anthropic." if error == "offline"
            else f"{plan} plan · updated {at}" if at
            else "Loading…"
        )
