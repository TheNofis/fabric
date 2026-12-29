# Design of the Rust shell

Clear dark glass in the spirit of macOS: the edge of a pane bends what is behind it, white means "on". The user brought two pictures
(Yadokari, a dock for Windows 11) and picked this variant of three on 2026-12-29 (`.impeccable/mocks/glass/2-clear-dense.png`); the control
center keeps a ground of its own under the capsules, at their request. Before it: graphite cards with a blue accent.
Mode: Operate. A panel is opened for a second or two, dozens of times a day: the answer first, the control under the pointer.

## The look

- **Ground:** `glass` #121215 at 0.42 in the bar and in panels: clear. Windows of programs are denser, 0.70, so that long text reads.
- **The glass itself** is the compositor's (`~/soft/driftwm`, `src/shaders/glass.glsl`, `install-glass.sh`): blur, the bent edge, the light on it from
  the top left, more saturation, and bright backdrops held back, so white text reads over a white page. `island` and `panel` tell their shape with
  `softbuffer::blur_behind` in every frame. Another compositor gives a flat blur: use about 0.75 there, and 1 where it cannot blur.
- **Shadow:** `shadowed`, put under every page in `App::placed`. Popups and the OSD have none, their surfaces end where they do.
  No iced shadows: they are computed pixel by pixel in every frame.
- **Text on glass** has to read over a white window too: secondary text is lighter than it would be on an opaque ground.
- **Card:** `block(content, t)` or a pressable with `Look::card` and `BLOCK` corners. All cards are neutral: a card is never filled to say "on".
- **White is the accent:** `accent` for amounts and the disc of a tile that is on, `accent_fill` for buttons, the picked segment, workspace and day,
  own messages; `ink` on them is dark. A picked row of a list is `selected`, a lighter glass, not white. A colour in the config, or `accent = "wallpaper"`,
  tints all of it and turns `ink` white; white text keeps 4.5:1 on it.
- **Icons are white.** `warning` and `critical` are the only other colours, and only for trouble. Lists of iCloud and avatars keep their own.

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
   that padding themselves, so a hovered row reaches past its text). Corners are concentric: panel 28, card 18, control 8; tiles, the bar and its slots are capsules.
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

- **Control center, home.** Four tiles, two in a row: Wi-Fi, Bluetooth, iPhone, Mirroring. Then what plays (only when something does). Then a card
  for Display (none without a backlight) and one for Sound: name, what is in use, slider, value. Below, one wide tile: Focus with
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

## Other programs

The same numbers, each in its own file: corners 18, a 1 px white edge, tint #161619 at 0.70.

- driftwm: `[decorations]` and `[effects]` of `~/.config/driftwm/config.toml`; blur rules for Discord and AyuGram, which do not ask for it.
- foot: `~/.config/foot/contrast.ini`. GTK: `~/.config/gtk-4.0/gtk.css` (glass) and `gtk-3.0/gtk.css` (colours only, GTK 3 has no translucent windows).
- Discord: `../themes/discord/phoenix/fabric.theme.css`; its filled buttons stay blue, their labels are white. AyuGram: `~/.config/ayugram/theme.ini`.
- Chromium and other programs that paint an opaque window get the corners, the edge and the shadow only.
