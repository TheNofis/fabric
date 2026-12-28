# Design of the Rust shell

Dark graphite in the spirit of macOS: grouped cards, one blue accent, ordinary sliders. The user picked it from four pictures on 2026-12-28
(`.impeccable/mocks/decision/usual.png`). Rejected before: a dark plate with some transparency, liquid glass, blocks of solid colour on black.
Mode: Operate. A panel is opened for a second or two, dozens of times a day: the answer first, the control under the pointer.

## The look

- **Ground:** graphite `glass` #1D1E21 as tinted glass, 0.72 in the bar and 0.78 in panels, over what the compositor blurs. The user asked
  for this depth on top of the picked look (2026-12-28). It is lit from above: a little lighter at the top, a shine on the upper edge, a 1 px `rim`.
- **Blur** is the compositor's (ext-background-effect-v1): `island` and `panel` tell their shape with `softbuffer::blur_behind` in every frame.
  Where it cannot blur, the desktop shows through sharp: set both opacities to 1 there.
- **Shadow:** `shadowed`, put under every page in `App::placed`. Popups and the OSD have none, their surfaces end where they do.
  No iced shadows: they are computed pixel by pixel in every frame.
- **Text on glass** has to read over a white window too: secondary text is lighter than it would be on an opaque ground.
- **Card:** `block(content, t)` or a pressable with `Look::card` and `BLOCK` corners. All cards are neutral: a card is never filled to say "on".
- **One accent**, #3F86F7; `accent = "wallpaper"` in the config takes the hue of the wallpaper. `accent` is for amounts and the disc of a tile
  that is on; `accent_fill` is a deeper tone, on which white text keeps 4.5:1: buttons, the picked segment, workspace and day, own messages.
- **Icons are grey.** `warning` and `critical` are the only other colours, and only for trouble. Lists of iCloud and avatars keep their own.

## Rules

1. **State before decoration.** The accent means "on", "picked", "how much" or "press here". Things have no colours of their own.
   Trouble always comes with a word or a shape, never by colour alone.
2. **No kickers, no capitals, no letter spacing.** A group is named by `heading` in sentence case ("Output", not "OUTPUT"), and only when
   there is more than one group. A panel does not repeat what its bar slot already says.
3. **No rings, no hero numbers in a row.** A share is a `meter`, a history is a `graph`, cores are `columns`. `size::AMOUNT` is for
   the amount its block is about.
4. **One level of cards.** A panel, cards on it, no deeper. What is of one kind shares a card, with a `separator` between its parts
   (Memory, Graphics, Disk). The icon of a `list_row` stands on a round chip.
5. **Sizes:** `size::AMOUNT` 32, `TITLE` 15, `BODY` 13, `SMALL` 12, nothing smaller. Weight and colour make the hierarchy: Semibold `fg`, Normal `fg`,
   Normal `muted`; `faint` for what is over or repeats in every row. Numbers that change are `digits`, so they do not jump.
6. **Space:** 4, 8, 12, 16, 24. Within a group 2 to 4 between rows, 8 between blocks. Panel padding 12, text starts 10 further (rows have
   that padding themselves, so a hovered row reaches past its text). Corners are concentric: panel 18, card 12, control 8.
7. **Targets** are at least 32 px high, rows 38 or more. The whole row is the target. A second action in a row is its own 28 to 32 px button.
8. **Every control has all its states:** rest, hover, pressed, focus ring, disabled, busy, failed. Busy keeps its place and says what is going
   on ("Connecting…"); an error stands next to what failed, says what to do, and stays until the next try. `None` in the world is "…", never 0.
9. **Empty states say what will be here or what to do** ("No devices nearby. Put yours in pairing mode").
10. **What cannot be undone asks in place:** the button itself becomes "Forget Studio?" in red for 3 seconds (as the launcher's power rows do).
    No dialogs. What can be repeated or reverted does not ask.
11. **Keyboard:** Tab reaches every control, rings show, Esc goes back one level. An icon alone has a `hint`.
12. **Motion** explains a change: thumbs glide, meters ease, 220 ms. Panels appear at once. Nothing moves by itself.
13. **Words:** short, sentence case, English like the rest of the shell. A button is a verb. No "successfully", no exclamation marks.
14. **Never wider for longer text:** `line` cuts with an ellipsis; numbers and buttons keep their place.

Width: control center 400, notifications 400, calendar 320, monitor 400, Claude 320, player 440, password dialog 400.

## Panels

- **Control center, home.** Four tiles, two in a row: Wi-Fi, Bluetooth, iPhone, Mirroring. Then what plays (only when something does). Then one card
  with Sound and Display (none without a backlight): name, what is in use, slider, value. Below, one wide tile: Focus with
  the state of notifications. In a tile the disc switches, the rest opens the section. A tile that is on has a disc of the accent.
- **Sections** have one header (back, title). First what is in use, then the rest of the list, settings last.
- **Sound:** output slider (to 150 %, mark at 100) with a mute button before it and the value after it, its devices under it; the same for input.
- **Network:** the network in use with its address and traffic is the first row, not a hero title. Joining a protected network unfolds a
  password field under its row. The hotspot is one row with a switch; its name, password and band unfold.
- **Notifications.** Header with Focus and Clear. Days as headings, cards stacked by sender, "2 more" unfolds. The time is `faint` at the
  top right, delete appears on hover or focus in its place. Actions are buttons under the text.
  Popup: the same card as a panel of its own. The remaining time is not drawn. It stops under the pointer. Critical ones stay, with a red icon.
- **Calendar.** Month with week days; today is an accent cell; the picked day has a ring. Arrows, wheel, Home for today.
  Under it what is up next, "when, what", with how many notes today has; the hint of a row has its day and time in full.
- **Monitor.** A card for the processor: value, name, `graph` of the last minute, `columns` of cores. Then one card with Memory, Graphics, Disk of the same build:
  name, temperature, used of total, meter. The three heaviest programs last: it answers "why is it loud".
- **Claude.** Two limits, a card each; amount and meter turn orange or red when they run out: name, percent, `meter` with a `tick` at the even pace, "resets in 2 h 18 m, 9% over pace" under it.
- **Player.** Cover on the left, title, artist, source; timeline that can be dragged; three buttons with play in the middle.
- **OSD.** Icon, meter, value; or the layouts side by side with the active one lit. Gone after 1.5 s.
- **Password dialog.** What asks and why, the field, two buttons. Wrong password: the field turns red, says so, is cleared and focused.
- **Desktop clock.** One line: large thin time in Inter Display, a hairline, the day over the date; no box, no shadow.

## The kit

Build from `shell_ui`: `page_header`, `heading`, `list_row`, `button`, `icon_button`, `switch`, `slider`, `segmented`, `text_field`, `meter`,
`graph`, `columns`, `note`, `separator`, `scroll`, `hint`, `picture`, `panel`, `shadowed`, `block`, `label`, `line`, `line_end`, `digits`, `glyph`, `pressable`, `glide`.
A missing piece used by two panels goes into the kit; used by one, it stays in the feature. No colour literals outside `theme`.
