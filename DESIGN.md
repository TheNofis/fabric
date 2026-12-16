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
  inner-osd: "15px"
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
  lg: "12px"
  panel: "16px"
components:
  button-primary:
    backgroundColor: "{colors.primary-fill}"
    textColor: "#FFFFFF"
    rounded: "{rounded.pill}"
    padding: "5px 16px"
  button-primary-hover:
    backgroundColor: "{colors.primary}"
  button-secondary:
    backgroundColor: "rgba(255, 255, 255, 0.10)"
    textColor: "{colors.neutral-fg}"
    rounded: "{rounded.pill}"
    padding: "5px 16px"
  card:
    backgroundColor: "rgba(255, 255, 255, 0.06)"
    rounded: "{rounded.lg}"
---

# Design System: Fabric Graphite

## Overview

**Creative North Star: "The Quiet Instrument"**

Fabric Graphite is a modern, dark-mode desktop design system built on Apple Graphite tones, precise state signaling, and clean translucent surfaces. Designed for long developer sessions across daylight and dark rooms, it balances calm minimalism with immediate legibility. The interface never clamors for attention; the wallpaper stays visible through the material, and color is reserved strictly for state.

**Key Characteristics:**
- **State-Driven Color**: Every hue carries operational meaning (green = online/focus, red = overheat/critical, orange = idle/warning, cyan = caps/info, blue = active action). Color is never used for mere decoration (except six subdued person tints in `Messages` avatars).
- **Glass surfaces** use the same 16% gray tint (`@surface`) on the bar, panels, OSDs, dialogs and terminal. Keep the wallpaper visible through Hyprland blur. The wallpaper clock uses a soft black text shadow and dims to 12% opacity behind centered overlays.
- **Keyboard focus** uses a 2px `@focus` ring on controls and a matching border on text fields. Destructive controls show a confirmation label and disarm on focus loss or dismissal.
- **Motion** follows the GTK animation setting. With animations disabled, meters and selection indicators jump to the final value.
- **Compact screens** use tighter bar spacing below 1280 logical pixels. Below 1100, the clock tooltip carries the date. Long menus scroll within the available monitor height.
- **Consistent Inset Lighting & Concentric Radii**: Inset top highlights (`box-shadow: inset 0 1px rgba(255, 255, 255, 0.07)`) emulate overhead light, and inner elements compute `outer_radius - padding` (`12 - 5 = 7px`, `20 - 10 = 10px`, `22 - 7 = 15px`, `24 - 12 = 12px`).

## Colors

The palette is anchored in deep graphite grays with calibrated Apple system hues for status and interaction.

### Primary
- **System Blue Accent** (`#0A84FF` / `#0071E3`): Used for primary action fills, focused states, interactive badges, selection rings, and text links. Rarity ensures high visual salience.

### Neutral
- **Window Base** (`#1C1C1E`): The foundational dark background for main canvas areas, chat views, and dialog windows.
- **Deep View** (`#161618`): High-density container backgrounds, server navigation gutter, and codeblock interiors.
- **Sidebar Neutral** (`#202023`): Channel tree lists, secondary side panels, and member directories.
- **Header Surface** (`#232326`): Window titlebars, top navigation bars, and column headers.
- **Popover Overlay** (`#2C2C2E`): Floating menus, contextual popouts, and elevated tooltips.
- **Primary Text** (`#F5F5F7`): High-contrast foreground for body text, headers, and active labels (st color15).
- **Muted Text** (`rgba(245, 245, 247, 0.78)`): Subdued metadata, secondary labels, and inactive channels.
- **Hint Text** (`rgba(245, 245, 247, 0.66)`): Entry placeholders and low-emphasis secondary hints.
- **Card Fill** (`rgba(255, 255, 255, 0.06)`): Translucent card surfaces and text entry fields.
- **Hairline Border** (`rgba(255, 255, 255, 0.10)`): Crisp 1px structural outlines and component separators.

### Semantic
- **Online / Success Green** (`#30D158` / `#7DDB8B`): Active presence, Spotify playback, and healthy system status.
- **Idle / Warning Yellow** (`#FF9F0A` / `#FFD66B`): Idle status, warning thresholds, and flagged items.
- **Critical / Danger Red** (`#FFA097` / `#D93A30`): Do Not Disturb, errors, destructive actions, and alerts.

### Named Rules
**The Color Means State Rule.** No color is used as arbitrary decoration or section tinting. If an element is colored, it communicates state (focus, error, alert, activity, or primary commitment).
**The Tinted Neutral Rule.** Secondary and muted surfaces are tinted from the graphite base rather than generic flat gray.

## Typography

**Primary Font:** `Inter Variable`, `-apple-system`, `BlinkMacSystemFont`, `Segoe UI`, sans-serif
**Code Font:** `JetBrainsMono Nerd Font`, `JetBrains Mono`, monospace

**Character:** Clean, highly legible neo-grotesque typography paired with monospace tabular numerals to prevent layout jitter during data updates.

### Hierarchy
- **Display** (Light 300, 26px, line-height 1.2, letter-spacing -0.02em): Prominent clock, stat figures, hero headings.
- **Headline** (Semi-bold 600, 15px, line-height 1.3): Channel titles, dialog headings, section leads.
- **Body** (Regular 400, 13px, line-height 1.4): Chat messages, long-form copy, descriptions.
- **Label** (Semi-bold 600, 11px, letter-spacing 0.08em): Kickers, metadata labels, status tags.
- **Code / Tabular** (Regular 400, 12-13px, monospace): Logs, code snippets, timestamps (`font-feature-settings: "tnum, cv11"`).

## Layout

A modular layout using a fixed-density grid and deliberate spatial grouping.
- Islands and panels are separated by whitespace rather than divider lines.
- Compact padding scale: `xs: 4px`, `sm: 6px`, `md: 8px`, `lg: 12px`, `panel: 16px`.
- Fixed rem scale for UI stability rather than fluid scaling.

## Elevation & Depth

Surfaces rely on tonal layering and subtle top hairlines rather than heavy drop shadows.

### Shadow Vocabulary
- **Inset Top Highlight** (`box-shadow: inset 0 1px rgba(255, 255, 255, 0.07)`): Applied to all elevated cards, buttons, and islands to simulate overhead light.
- **Ambient Menu Elevation** (`box-shadow: 0 16px 36px rgba(0, 0, 0, 0.45)`): Floating dialogs, context menus, and tooltips.

### Named Rules
**The Overhead Light Rule.** Raised surfaces receive an inset 1px top highlight, grounding depth without muddy outer shadows.

## Shapes

- **Pill Elements** (`999px`): Action buttons, toggle switches, unread counters, and workspace tags.
- **Surface Islands & Inputs** (`12px`): Chat inputs, card modules, popout dialogs.
- **Item Rows** (`8px`): Channels, member items, menu selections.
- **Micro Affordances** (`4-6px`): Status dots, badges, sliders.

## Components

### Buttons
- **Shape:** Full pill (`999px` radius).
- **Primary:** Background `#0071E3`, white text, hover `#0065CD`, active `#005BB5`.
- **Secondary:** Background `rgba(255, 255, 255, 0.10)`, text `#F5F5F7`, hover `rgba(255, 255, 255, 0.16)`.
- **Transition:** `160ms cubic-bezier(0.32, 0.72, 0, 1)`.

### Input Fields
- **Shape:** `12px` radius.
- **Style:** Background `rgba(255, 255, 255, 0.06)`, border `1px solid rgba(255, 255, 255, 0.10)`, inset highlight.
- **Focus:** Border shifts to `#0A84FF`, caret `#0A84FF`.

### Toggles / Switches
- **Shape:** `999px` capsule.
- **Off Track:** `rgba(255, 255, 255, 0.18)`.
- **On Track:** `#0071E3` (hover `#0065CD`).
- **Thumb:** Pure white circle with soft shadow.

## Do's and Don'ts

### Do:
- **Do** maintain a strict 1px boundary between adjacent dark surfaces using `rgba(255, 255, 255, 0.08)`.
- **Do** style browser surfaces (selection, caret, focus rings, scrollbars) from the palette.
- **Do** use tabular figures (`font-feature-settings: "tnum, cv11"`) for values that update in real time.
- **Do** use `cubic-bezier(0.32, 0.72, 0, 1)` for all interactive transitions.

### Don't:
- **Don't** add thick colored side-borders (side-tabs) to cards or callouts.
- **Don't** use gradient text or colored text shadows.
- **Don't** nest cards inside cards.
- **Don't** use colored backgrounds behind gray text.
