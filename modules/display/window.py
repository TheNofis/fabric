"""Display page of the control center: brightness and warmth, with named presets."""

from __future__ import annotations

from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.button import Button

from modules.display.logic import shown
from services.display import LIMITS, NEUTRAL, DisplayState
from services.system import BacklightState
from shared.ui import Confirm, HintEntry, Slider, button, check, header, icon_button, input_box, list_row, page_kwargs, row_list, slider
from shared.widgets import brightness_icon, cursor, flag, line, text, wrapped

LABELS = {"brightness": "Brightness", "warmth": "Warmth"}


class DisplayPage(Box):
    def __init__(self, state: DisplayState, backlight: BacklightState):
        self.state = state
        self.backlight = backlight
        self.shown_presets: tuple[Any, ...] | None = None

        self.heading = line("", "ui-big")
        self.edited = text("Edited", "ui-detail", "display-edited", xalign=0)
        self.reset_button = cursor(Button(label="Reset", style_classes=("display-link",), tooltip_text="Neutral warmth",
                                          on_clicked=lambda *_: state.reset()), "pointer")
        self.scales: dict[str, Slider] = {}
        self.values: dict[str, Any] = {}
        self.rows: dict[str, Box] = {}
        for key in LIMITS:
            low, high = LIMITS[key]
            scale = slider(f"display-{key}", min_value=low, max_value=high, on_change=lambda value, k=key: self.on_slide(k, value),
                           increments=(100 if key == "warmth" else 1, 10), digits=0, has_origin=key == "brightness")
            scale.get_accessible().set_name(LABELS[key])
            self.scales[key] = scale
            self.values[key] = text("", "display-value")
            self.rows[key] = Box(orientation="v", children=[
                Box(children=[text(LABELS[key], "display-label"), Box(h_expand=True), self.values[key]]), scale])

        self.list = row_list()
        self.update_button = cursor(Button(label="Update", style_classes=("display-link",), on_clicked=lambda *_: self.store(state.value["active"])), "pointer")
        self.empty = wrapped("Save the current look to switch back to it in one click.", "ui-detail", chars=36)
        name = HintEntry("New preset", "ui-field-entry")
        self.name_entry = name.entry
        self.name_entry.set_max_length(24)
        self.save_button = button("Save", lambda *_: self.store(self.name_entry.get_text()), primary=True)
        self.replace_button = button("Replace", None, primary=True)
        self.replace = Confirm(self.replace_button, lambda: self.store(self.name_entry.get_text()), prompt="Replace?")
        self.name_entry.connect("activate", self.submit)
        self.name_entry.connect("changed", lambda *_: (self.replace.arm(False), self.sync_save()))
        for widget in (self.edited, self.reset_button, self.update_button, self.empty, self.rows["brightness"], self.save_button, self.replace_button):
            widget.set_no_show_all(True)

        form = input_box(Box(spacing=8, children=[name, self.save_button, self.replace_button]), self.name_entry, classes=("ui-field", "display-form"))
        super().__init__(**page_kwargs(), children=[
            Box(orientation="v", spacing=10, children=[
                Box(orientation="v", children=[
                    header("Current", self.reset_button),  # the page title above already says Display
                    Box(spacing=10, children=[self.heading, self.edited]),
                ]),
                *self.rows.values(),
            ]),
            Box(orientation="v", spacing=6, children=[
                header("Presets", self.update_button),
                self.list,
                self.empty,
                form,
            ]),
        ])
        self.sync_save()
        self.connect("map", lambda *_: self.render())
        state.subscribe(lambda _value: self.render())
        backlight.subscribe(lambda _value: self.render())

    def on_slide(self, key: str, value: int) -> None:
        if key == "brightness":
            if self.backlight.value is not None:
                self.backlight.set(value)
        else:
            self.state.adjust(**{key: value})

    def store(self, name: str) -> None:
        self.state.store(name)
        self.name_entry.set_text("")

    def submit(self, *_: Any) -> None:
        action = self.replace_button if self.replace_button.get_visible() else self.save_button
        if action.is_sensitive():
            action.clicked()

    def sync_save(self) -> None:
        name = self.name_entry.get_text().strip()
        self.save_button.set_sensitive(bool(name))
        existing = bool(name and self.state.preset(name))
        self.save_button.set_visible(not existing)
        self.replace_button.set_visible(existing)

    def render(self) -> None:
        if not self.get_mapped():
            return
        value, brightness = self.state.value, self.backlight.value
        settings = {**value["settings"], "brightness": brightness or 0}
        for key in self.scales:
            self.values[key].set_text(shown(key, settings[key]))
        self.rows["brightness"].set_visible(brightness is not None)
        for key, scale in self.scales.items():
            scale.sync(settings[key])

        active, edited = value["active"] if self.state.preset(value["active"]) else "", self.state.modified()
        self.heading.set_text(active or "Custom")
        self.heading.set_tooltip_text(active or None)
        flag(self.heading, "dim", not active)
        self.edited.set_visible(edited)
        self.update_button.set_visible(edited)
        self.update_button.set_tooltip_text(f"Save the current look into {active}" if edited else None)
        self.reset_button.set_visible(value["settings"] != NEUTRAL)
        self.empty.set_visible(not value["presets"])
        self.sync_save()

        # rebuild the rows only when the presets or the selection change, not on every slider step
        presets = tuple((p["name"], p["brightness"], p["name"] == active) for p in value["presets"])
        if presets == self.shown_presets:
            return
        self.shown_presets = presets
        self.list.children = [self.row(*entry) for entry in presets]
        self.list.show_all()

    def row(self, name: str, brightness: int, selected: bool) -> Button:
        delete = icon_button("󰆴", None, "display-delete", tooltip=f"Delete {name}")  # Confirm owns the click
        row = list_row(
            brightness_icon(brightness),
            name,
            Box(spacing=6, children=[delete, check(selected)]),
            classes=("default",) if selected else (),
            on_clicked=lambda *_: self.state.apply(name),
            tooltip=f"Apply {name}" if not selected else f"Restore {name}",
        )
        Confirm(delete, lambda: self.state.delete(name), area=row)
        return row
