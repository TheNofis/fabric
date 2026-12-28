#!/bin/sh
# Starts or restarts the shell where dinit does not: Hyprland's autostart and Super+Shift+R.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
shell="$root/rust/target/release/fabric-shell"

[ -x "$shell" ] || { echo "Not built: $shell (cargo build --release in $root/rust)" >&2; exit 1; }

# Stop the previous instance and wait for it: it owns the shell's D-Bus name.
pattern=$(printf '%s run\n' "$shell" | sed 's/[][\\.^$*+?{}()|]/\\&/g')
uid=$(id -u)
if pkill -u "$uid" -fx -- "$pattern"; then
  i=0
  while pgrep -u "$uid" -fx -- "$pattern" >/dev/null && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
  pkill -KILL -u "$uid" -fx -- "$pattern" 2>/dev/null || true
fi

# bridges Bluetooth sources (iPhone over AVRCP) onto MPRIS for the music popup
pgrep -u "$(id -u)" -x mpris-proxy >/dev/null || setsid -f mpris-proxy >/dev/null 2>&1

# st's background and alpha come from styles/tokens.css, which themes/graphite switches (st runs on XWayland: new windows read them from the X resource database)
tokens="$root/styles/tokens.css"
glass=$(sed -n 's/^@define-color glass \(#[0-9A-Fa-f]\{6\}\);.*/\1/p' "$tokens")
surface=$(sed -n 's/^@define-color surface alpha(@glass, \([0-9.]*\));.*/\1/p' "$tokens")
if [ -n "$glass" ] && [ -n "$surface" ] && command -v xprop >/dev/null; then
  # no xrdb here: rebuild the X resource database from ~/.Xresources plus the material, as xrdb -load would
  db=$({ grep -v '^[[:space:]]*!' "$HOME/.Xresources" 2>/dev/null | grep .
         printf 'st.background:\t%s\nst.bgUnfocused:\t%s\nst.alpha:\t%s\nst.alphaUnfocused:\t%s\n' "$glass" "$glass" "$surface" "$surface"; })
  xprop -root -f RESOURCE_MANAGER 8s -set RESOURCE_MANAGER "$db" 2>/dev/null || true
fi
exec "$shell" run
