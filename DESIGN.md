---
name: Fabric Graphite
description: Restrained Apple Graphite & state-driven desktop design system for Fabric shell, st, GTK, and Discord
colors:
  primary: "#0A84FF"
  primary-fill: "#0071E3"
  primary-active: "#005BB5"
  primary-bright: "#6CB4FF"
  primary-soft: "#409CFF"
  neutral-bg: "#1C1C1E"
  neutral-glass: "#191A24"
  surface: "rgba(25, 26, 36, 0.69)"
  card: "rgba(255, 255, 255, 0.04)"
  selected: "rgba(225, 226, 234, 0.09)"
  pressed: "rgba(0, 0, 0, 0.25)"
  track: "rgba(255, 255, 255, 0.20)"
  focus: "#82C4FF"
  neutral-view: "#161618"
  neutral-sidebar: "#202023"
  neutral-header: "#232326"
  neutral-popover: "#2C2C2E"
  neutral-fg: "#E1E2EA"
  neutral-muted: "rgba(225, 226, 234, 0.90)"
  neutral-hint: "rgba(225, 226, 234, 0.88)"
  neutral-faint: "rgba(225, 226, 234, 0.60)"
  neutral-border: "rgba(255, 255, 255, 0.10)"
  accent-text: "#AED0FF"
  accent-fill-hover: "#0065CD"
  shadow-low: "rgba(0, 0, 0, 0.35)"
  shadow-mid: "rgba(0, 0, 0, 0.40)"
  shadow-high: "rgba(0, 0, 0, 0.45)"
  shadow-modal: "rgba(0, 0, 0, 0.50)"
  success: "#30D158"
  warning: "#FF9F0A"
  critical: "#FFA097"
  critical-fill: "#D93A30"
  info: "#64D2FF"
typography:
  display:
    fontFamily: "Inter Variable, -apple-system, BlinkMacSystemFont, sans-serif"
    fontSize: "26px"
    fontWeight: 300
    lineHeight: 1.2
    letterSpacing: "-0.02em"
  headline:
    fontFamily: "Inter Variable, -apple-system, BlinkMacSystemFont, sans-serif"
    fontSize: "15px"
    fontWeight: 600
    lineHeight: 1.3
  title:
    fontFamily: "Inter Variable, -apple-system, BlinkMacSystemFont, sans-serif"
    fontSize: "14px"
    fontWeight: 500
    lineHeight: 1.3
  body:
    fontFamily: "Inter Variable, -apple-system, BlinkMacSystemFont, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.4
  body-compact:
    fontFamily: "Inter Variable, -apple-system, BlinkMacSystemFont, sans-serif"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.4
  label:
    fontFamily: "Inter Variable, -apple-system, BlinkMacSystemFont, sans-serif"
    fontSize: "11px"
    fontWeight: 600
    letterSpacing: "0.08em"
  caption:
    fontFamily: "Inter Variable, -apple-system, BlinkMacSystemFont, sans-serif"
    fontSize: "10px"
    fontWeight: 600
  code:
    fontFamily: "JetBrainsMono Nerd Font, JetBrains Mono, monospace"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.4
rounded:
  micro: "3px"
  xs: "4px"
  sm: "6px"
  md: "8px"
  menu: "10px"
  lg: "12px"
  inner-row: "14px"
  inner-osd: "16px"
  xl: "16px"
  popup: "18px"
  dialog: "20px"
  osd: "22px"
  center: "24px"
  pill: "999px"
spacing:
  xs: "4px"
  sm: "6px"
  md: "8px"
  inset: "10px"
  lg: "12px"
  panel: "16px"
components:
  button-primary:
    backgroundColor: "{colors.primary-fill}"
    textColor: "#FFFFFF"
    rounded: "{rounded.pill}"
    padding: "5px 16px"
  button-primary-hover:
    backgroundColor: "{colors.accent-fill-hover}"
  button-secondary:
    backgroundColor: "rgba(255, 255, 255, 0.10)"
    textColor: "{colors.neutral-fg}"
    rounded: "{rounded.pill}"
    padding: "5px 16px"
  card:
    backgroundColor: "{colors.card}"
    rounded: "{rounded.lg}"
  control-tile:
    backgroundColor: "{colors.card}"
    rounded: "{rounded.inner-row}"
---

# Design System: Fabric Graphite

## Overview

Fabric Graphite uses the same translucent gray for the bar, popups, dialogs and on-screen indicators. The wallpaper supplies the color behind them. Hyprland blurs the layer and GTK paints the glass once, including the space between controls. See the [desktop](screenshots/desktop-mock.png) and the [panel over a terminal](screenshots/control-glass.png).

## Color and depth

- Use `@surface` from [the shell palette](styles/tokens.css). Its tint is `#191A24` at 69% opacity; the bar uses the same tint at 48%, because only wallpaper lies under it. A notification popup is a pane of its own: hovered, pressed or urgent, it keeps at least the panels' density. Keep outer edges free of strokes, inset highlights and gradients.
- Put the background on the fixed container around a scrolling page. Keep the viewport transparent so the panel retains its corners during navigation.
- Control Center uses `@card` (4% white) on top of the glass, 6% white on hover and `@pressed` on press. A control that is on lights its whole tile (`@lit`) and carries a `@focus` disc with a graphite icon. A muted disc marks an inactive one. Switches stand on the left, brightness and volume are tall sliders on the right. Pair each icon with a text status.
- Use `@selected` for selected rows and `@track` for meter tracks. A thin internal separator can distinguish the search field from results or separate adjacent input fields.
- Use `@fg` (#E1E2EA) for primary text, 90% for secondary labels and 88% for placeholders. Use `@faint` (60%) for what repeats in every row or is over: delete marks, done notes, days of other months. A soft black text shadow helps text on glass. Check legibility against both dark and bright wallpaper. [Contrast measurements](UI-REVIEW.md) depend on the actual backdrop.
- One accent marks actions, amounts, keyboard focus, checked switches and unread items. `shared/accent.py` takes its hue from the wallpaper and places every tone by luminance, so white on `@accent_fill` keeps 4.5:1 on any hue. A red, orange or amber wallpaper gives the nearest rose or olive, because those hues mean trouble. The blues in `tokens.css` are the fallback; colours built on them live in `ui.css`, so that `graphite` can still merge palettes.
- The player is lit by the album cover, melted to a soft backdrop and darkened until `@muted` text keeps 4.5:1. Without a cover it uses the accent.
- `shared/ui/gauges.py` draws amounts: `TallSlider` for what the user sets, `Ring` for a share of a whole, `DayRibbon` for the day and its timed notes. A label on a slider's fill turns dark. Use orange for warnings, red for critical states, green for success and cyan for Caps Lock. Messages uses subdued tints to distinguish contacts.
- The opaque neutral backgrounds in the palette are for companion app themes. GTK tray menus use `@menu` because those windows have no compositor blur.

## Typography

Use Inter Variable with tabular figures (`tnum`) for changing values and columns only; running text and large dates keep proportional figures. Use JetBrainsMono Nerd Font for code and terminal details. The clock uses a smaller seconds field on the same baseline as the time. It dims to 12% opacity behind centered overlays and when a side panel reaches the clock on that monitor.

| Role | Size | Weight |
|---|---|---|
| Desktop time and date | 156 / 28 px, compact 110 / 23 px | 600 / 500 |
| Main statistic | 26 px | 300 |
| Panel title / dialog title | 20 / 18 px | 600 |
| Page title / result title | 15 / 14 px | 600 for headings and selections |
| Bar labels | 13 px | 500, time 600, active workspace 700 |
| Body / tile title | 13 px | 400 / 600 |
| Metadata / section label | 12 / 11 px | 400 / 600 |

## Layout

- Keep the bar in three 40 px islands with 8 px above them. Use 18 px symbols and 20 px tray icons. Let the workspace list scroll when space runs out. Compact spacing starts below 1280 logical pixels. Below 1100, the clock tooltip carries the date.
- Use concentric corners. Subtract the inset from the outer radius.

| Pair | Outer radius | Inset | Inner radius |
|---|---|---|---|
| Control Center and tiles | 24 px | 10 px | 14 px |
| Notification Center and cards | 24 px | 12 px | 12 px |
| Launcher and results | 20 px | 6 px | 14 px |
| Layout indicator and selected segment | 22 px | 6 px | 16 px |

Dayline, Messages, the player and password dialogs use 20 px corners. Text fields use 12 px and device rows use 10 px. Use fully rounded ends for islands, action buttons, switches and counters.

## Interaction

- Use `@accent_fill` for primary buttons with white labels, `@accent_fill_hover` on hover and `@accent_fill_active` on press. Secondary buttons use 10% white and rise to 16% on hover.
- Keep fields quiet at rest. Use the 2 px `@focus` ring for keyboard navigation and focused entries; it follows the shape it surrounds, round on round buttons. Show invalid input with `@critical` and an explanation beside the field.
- Let Tab and Shift+Tab reach nested actions in rows. Esc returns one level at a time. Use the shared `Confirm` control for deletions, replacing a named preset and disruptive power actions.
- Keep changes of state brief. Use the curve `cubic-bezier(0.32, 0.72, 0, 1)` and respect the GTK animation setting. With animations off, meters and selection indicators jump to the new value. The clock, playback position and notification countdown still show elapsed time.
