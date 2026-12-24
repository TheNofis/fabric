# Fabric Shell

## Register
product

## Purpose
Top status bar, Control Center, and keyboard-first desktop overlays for a Hyprland/Wayland workstation across one or multiple monitors. Glanced at dozens of times an hour; answers "which workspace, what time, is the machine OK, is audio/network/iPhone connected" in under a second, then gets out of the way.

## Users
One developer, dark room and daylight, Apple Graphite glass desktop (`Fabric Graphite`) with Hyprland vibrancy blur over photographic wallpaper.

## Personality
Three compact islands sit above the desktop. The same borderless graphite glass shows the wallpaper through the bar (48% opacity) and overlays (`@surface`, 69%). Control Center has one continuous background behind its controls. The desktop clock dims behind centered overlays and stays bright when a side panel fits beside it.

## Principles
1. Color means state. Icons and labels stay neutral; one accent, its hue taken from the wallpaper (`shared/accent.py`), marks what is on, how much, and primary commitment/unread/focus. The player alone takes its light from the album cover; `@warning` warns (`>100%` audio boost, battery ≤20%, pace), `@critical` alerts (`≥80°C`, muted, errors, destructive armed), `@info` signals Caps Lock. Red to amber never becomes the accent. Nothing is colored for decoration.
2. Values first, details on demand. The bar shows temperature, CPU, RAM used, Claude session gauge, date/time, workspaces, layout/caps, tray, battery, and status glyphs; full telemetry, sliders, device lists, and notifications live one click (or `Super+S` / `Super+N`) away.
3. Use space to group the controls on each island. Keep the edges free of decorative strokes and highlights.
4. An amount has a shape: tall sliders for what you set, rings for shares of a whole, a graph for the CPU, a ribbon for the day.
5. Numbers never jitter: tabular figures (`tnum`) on changing values and fixed-width value slots.
6. Full keyboard parity: every interactive control is Tab-focusable with visible focus outlines, `Esc` steps back and closes popups, and `Confirm` guards destructive actions.

## Anti-references
Rainbow per-module icon colors, powerline caps, divider pipes between every item, heavy opaque borders + muddy drop shadows, unfocusable pointer-only traps.
