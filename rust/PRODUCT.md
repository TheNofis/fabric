# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users
One developer at a Wayland workstation, with one or several monitors, in a dark room and in daylight. Photographic or animated wallpaper behind everything.

## Product Purpose
The desktop's bar, control center and keyboard-first overlays. Glanced at dozens of times an hour: which workspace, what time, is the machine all right, are sound, network and iPhone connected. It answers in under a second, then gets out of the way.

## Capabilities and Constraints
- A native Rust shell (iced, tiny-skia, layer-shell), not a web page: `web` above only means "no iOS or Android rules". Mockups in HTML must use what tiny-skia can draw: fills, borders, radii, gradients, soft shadows, SVG, text. No backdrop blur of its own.
- Bar: temperature, CPU, memory, Claude session, date and time; workspaces; tray, layout, battery, iPhone, network, sound, notifications.
- Panels: control center (sound, display, network, Bluetooth, iPhone, mirroring), monitor, calendar, Claude limits, player, notifications, messages, Dayline, launcher, OSD, password dialog, desktop clock.
- Changing numbers never move what stands beside them.

## Product Principles
1. Values first, details on demand.
2. Colour means state. Nothing is coloured for decoration, no rainbow of icons.
3. Full keyboard parity: visible focus, Esc steps back, what cannot be undone asks first.
4. Speed over effect: panels appear at once or with a short fade, nothing zooms.

## Evidence on Hand
Rejected by the user so far: a translucent monochrome plate, liquid glass, black panels with blocks of solid colour.
