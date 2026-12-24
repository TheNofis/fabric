"""One notification card, used both as a popup and in the center's history."""

from __future__ import annotations

import re
from datetime import datetime
from functools import lru_cache
from typing import Callable

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from fabric.widgets.eventbox import EventBox
from gi.repository import Gdk, GdkPixbuf, Gio, GLib, Gtk, Pango

from modules.notifications.record import NotificationRecord
from services import mock
from shared.ui import icon_button, meter
from shared.widgets import css, cursor, flag, line, rounded, short_time, text, wrapped


HIDDEN_APPS = {"", "notify-send"}  # a sender that names nothing anyone would recognise


@lru_cache(maxsize=None)
def app_name(app: str) -> str:
    """The sender as people know it: its .desktop Name ("vesktop" -> "Vesktop"), "" for notify-send."""
    if app.lower() in HIDDEN_APPS:
        return ""
    for desktop_id in (f"{app}.desktop", f"{app.lower()}.desktop"):
        try:
            if info := Gio.DesktopAppInfo.new(desktop_id):
                return info.get_name()
        except TypeError:  # PyGObject raises on a NULL constructor result
            pass
    return app[:1].upper() + app[1:]


LINK = re.compile(r"</?a\b[^>]*>", re.I)
URL = re.compile(r"""https?://[^\s<>"]*[^\s<>".,;:!?)\]]""")


def body_markup(body: str) -> str:
    # body-markup + body-hyperlinks: GtkLabel renders <a href> but Pango's parser rejects it,
    # so validate without the links; broken markup falls back to escaped text
    body = re.sub(r"&(?!#?\w+;)", "&amp;", body)  # senders often leave a bare & (URLs, "Tom & Jerry")
    try:
        Pango.parse_markup(LINK.sub("", body), -1, "\0")
        markup = body
    except GLib.Error:
        markup = GLib.markup_escape_text(body)
    # bare URLs in plain text become links too, unless the sender already marked them up
    return markup if LINK.search(markup) else URL.sub(lambda m: f'<a href="{m[0]}">{m[0]}</a>', markup)


class NotificationCard(EventBox):
    def __init__(
        self,
        record: NotificationRecord,
        center: bool,
        activate: Callable[[NotificationRecord, str], None],
        close: Callable[[NotificationRecord], None],
    ):
        self.progress = progress = meter("thin", "notification-progress", glide=False)
        progress.set_fraction(1)
        if center or record.persistent:  # never expires: nothing to count down
            progress.hide()
            progress.set_no_show_all(True)
        summary = record.title or ("Open notification" if center and record.action else "")
        app = app_name(record.app)
        self.body = body = wrapped("", "notification-body", chars=34)
        body.set_markup(body_markup(record.body))
        buttons: list[Gtk.Widget] = []
        for start in range(0, len(record.buttons), 2):
            pair = record.buttons[start:start + 2]
            row = Box(
                spacing=2,  # hairline seams of card color: one control, separate targets
                style_classes=("notification-buttons",),
                children=[
                    cursor(Button(
                        # a long label shrinks its segment, never widens the card
                        child=Gtk.Image.new_from_icon_name(label, Gtk.IconSize.BUTTON) if record.icon_buttons else line(label, xalign=0.5),
                        h_expand=True,
                        style_classes=("notification-button",),
                        on_clicked=lambda *_, action=action: activate(record, action),
                    ), "pointer")
                    for action, label in pair
                ],
            )
            for child, (_, label) in zip(row.get_children(), pair, strict=True):
                child.get_accessible().set_name(label)
                child.set_tooltip_text(label)
            row.set_homogeneous(True)  # Fabric's Box ignores homogeneous=True in __init__
            buttons.append(row)
        dismiss = icon_button("󰅖", lambda *_: close(record), "notification-close", tooltip="Dismiss notification")
        dismiss.set_valign(Gtk.Align.START)
        if record.avatar:
            icon = rounded(record.avatar)
        elif record.icon:
            icon = css(Gtk.Image.new_from_pixbuf(record.icon), "notification-icon")
        else:
            icon = text(app[:1] or "󰂚", "notification-icon")
        icon.set_valign(Gtk.Align.START)
        # The sender, title and body share their left edge even with a larger avatar.
        stamp = f"{datetime.fromtimestamp(record.time):%H:%M}" if center else short_time(record.time, mock.now())
        meta = Box(spacing=6, children=[
            *((Gtk.Image.new_from_pixbuf(record.icon.scale_simple(14, 14, GdkPixbuf.InterpType.BILINEAR)),) if record.avatar and record.icon else ()),
            line(app, "notification-app"),
            *((text("Urgent", "notification-urgent"),) if record.urgency == 2 else ()),
            text(stamp, "notification-time"),
        ])
        title: Gtk.Widget = wrapped(summary, "notification-title", chars=25)
        if center and record.action:
            title = cursor(Button(child=title, style_classes=("notification-open",), on_clicked=lambda *_: activate(record, record.action)))
            title.get_accessible().set_name(f"{app} · {summary}" if app else summary)
            title.get_accessible().set_description(body.get_text())
        elif center:
            dismiss.get_accessible().set_description(" · ".join(filter(None, (app, summary, body.get_text()))))
        heading = Box(orientation="v", spacing=2, h_expand=True, children=[meta, *([title] if summary else [])])
        content = Box(orientation="v", spacing=3, h_expand=True, children=[
            Box(spacing=8, children=[heading, dismiss]),
            *([body] if record.body else []),
        ])
        card = Box(
            orientation="v",
            spacing=6,
            style_classes=("notification", *(("critical",) if record.urgency == 2 else ())),
            children=[
                Box(spacing=10, children=[icon, content]),
                *((css(Gtk.Image.new_from_pixbuf(record.image), "notification-image"),) if record.image else ()),
                *buttons,
                progress,
            ],
        )
        super().__init__(
            events=("button-press", "button-release", "enter-notify", "leave-notify"),
            child=card,
            style_classes=("notification-card",),
        )
        cursor(self, "pointer")
        self.connect("button-press-event", lambda _w, event: event.button == 1 and (flag(self, "pressed", True) or True))
        self.connect("button-release-event", self._on_release(record, activate))
        self.connect("leave-notify-event", lambda _w, event: (event.detail != Gdk.NotifyType.INFERIOR and flag(self, "pressed", False)) or False)

    def _on_release(self, record: NotificationRecord, activate: Callable[[NotificationRecord, str], None]) -> Callable[[Gtk.Widget, Gdk.EventButton], bool]:
        def handle(widget: Gtk.Widget, event: Gdk.EventButton) -> bool:
            if event.button != 1:
                return False
            was_pressed = widget.get_style_context().has_class("pressed")
            flag(widget, "pressed", False)
            alloc = widget.get_allocation()
            if was_pressed and 0 <= event.x <= alloc.width and 0 <= event.y <= alloc.height:
                activate(record, record.action)
            return True

        return handle
