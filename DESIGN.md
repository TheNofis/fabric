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
  neutral-glass: "#636366"
  surface: "rgba(99, 99, 102, 0.16)"
  card: "rgba(255, 255, 255, 0.06)"
  selected: "rgba(245, 245, 247, 0.12)"
  pressed: "rgba(0, 0, 0, 0.25)"
  track: "rgba(255, 255, 255, 0.20)"
  focus: "#82C4FF"
  neutral-view: "#161618"
  neutral-sidebar: "#202023"
  neutral-header: "#232326"
  neutral-popover: "#2C2C2E"
  neutral-fg: "#F5F5F7"
  neutral-muted: "rgba(245, 245, 247, 0.78)"
  neutral-hint: "rgba(245, 245, 247, 0.66)"
  neutral-border: "rgba(255, 255, 255, 0.10)"
  accent-text: "#78BBFF"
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

- Use `@surface` from [the shell palette](styles/tokens.css). Its gray tint is `#636366` at 16% opacity. Keep outer edges free of strokes, inset highlights and gradients.
- Put the background on the fixed container around a scrolling page. Keep the viewport transparent so the panel retains its corners during navigation.
- Control Center uses `@card` (6% white) on top of the glass, 10% white on hover and `@pressed` on press. A white disc with a graphite icon marks an active control. A muted disc marks an inactive one. Pair each icon with a text status.
- Use `@selected` for selected rows and `@track` for meter tracks. A thin internal separator can distinguish the search field from results or separate adjacent input fields.
- Use `@fg` (#F5F5F7) for primary text, 78% for secondary labels and 66% for placeholders. A soft black text shadow helps text on glass. Check legibility against both dark and bright wallpaper. [Contrast measurements](UI-REVIEW.md) depend on the actual backdrop.
- Blue marks actions, keyboard focus, checked switches and unread items. Use orange for warnings, red for critical states, green for success and cyan for Caps Lock. Messages uses subdued tints to distinguish contacts.
- The opaque neutral backgrounds in the palette are for companion app themes. GTK tray menus use `@menu` because those windows have no compositor blur.

## Typography

Use Inter Variable with tabular figures (`tnum`) for changing values and JetBrainsMono Nerd Font for code and terminal details. The clock uses a smaller seconds field on the same baseline as the time. It dims to 12% opacity behind centered overlays and when a side panel reaches the clock on that monitor.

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

- Use `#0071E3` for primary buttons with white labels, `#0065CD` on hover and `#005BB5` on press. Secondary buttons use 10% white and rise to 16% on hover.
- Keep fields quiet at rest. Use the 2 px `@focus` ring for keyboard navigation and focused entries. Show invalid input with `@critical` and an explanation beside the field.
- Let Tab and Shift+Tab reach nested actions in rows. Esc returns one level at a time. Use the shared `Confirm` control for deletions, replacing a named preset and disruptive power actions.
- Keep changes of state brief. Use the curve `cubic-bezier(0.32, 0.72, 0, 1)` and respect the GTK animation setting. With animations off, meters and selection indicators jump to the new value. The clock, playback position and notification countdown still show elapsed time.
