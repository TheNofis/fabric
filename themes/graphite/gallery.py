import json
from pathlib import Path
from secrets import SystemRandom

from profiles import L

order = L / "order.json"
if not order.exists():
    order.write_text(json.dumps(SystemRandom().sample(["C3", "E2", "D2"], 3)))
titles = {
    "M": "Микс",
    "O": "Исходный",
    "A": "A · Soft Ink",
    "B": "B · Smoked Glass",
    "C": "C · Balanced",
    "D": "D · Mist",
    "E": "E · Layered",
    "C2": "Balanced II",
    "C3": "Balanced III",
    "D2": "Mist II",
    "E2": "Layered II",
}
(L / "index.html").write_text(
    Path(__file__)
    .with_name("gallery.html")
    .read_text()
    .replace("ORDER", order.read_text())
    .replace("POINTS", (L / "objective.json").read_text())
    .replace("TITLES", json.dumps(titles))
)
