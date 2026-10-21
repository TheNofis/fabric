#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
python=${FABRIC_PYTHON:-"$HOME/.config/fabric/.venv/bin/python"}

[ -x "$python" ] || { echo "Fabric Python not found: $python" >&2; exit 1; }

pkill -u "$(id -u)" -x polybar 2>/dev/null || true

# Stop the previous instance by command line (a pidfile can point at a reused PID)
# and wait for it: it owns the fabric-shell D-Bus name and kills its script groups on exit.
pattern="$root/config.py"
if pkill -u "$(id -u)" -f "$pattern"; then
  i=0
  while pgrep -u "$(id -u)" -f "$pattern" >/dev/null && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
  pkill -KILL -u "$(id -u)" -f "$pattern" 2>/dev/null || true
fi
# a killed or crashed instance never ran stop_all(): its script trees (pactl subscribe, ...) are still up
grep -lsxz 'FABRIC_SCRIPT=1' /proc/[0-9]*/environ | cut -d/ -f3 | xargs -r kill 2>/dev/null || true

# bridges Bluetooth sources (iPhone over AVRCP) onto MPRIS for the music popup
pgrep -u "$(id -u)" -x mpris-proxy >/dev/null || setsid -f mpris-proxy >/dev/null 2>&1

# Hyprland: native layer-shell windows (shared/window.py); i3: X11
if [ -n "${HYPRLAND_INSTANCE_SIGNATURE-}" ]; then
  export GDK_BACKEND=wayland
else
  export GDK_BACKEND=x11
fi
# the terminal wears the shell's material: st's background and alpha come from styles/tokens.css,
# the one place colours are defined (new st windows read them from the X resource database)
tokens="$root/styles/tokens.css"
glass=$(sed -n 's/^@define-color glass \(#[0-9A-Fa-f]\{6\}\);.*/\1/p' "$tokens")
surface=$(sed -n 's/^@define-color surface alpha(@glass, \([0-9.]*\));.*/\1/p' "$tokens")
if [ -n "$glass" ] && [ -n "$surface" ] && command -v xprop >/dev/null; then
  # no xrdb here: rebuild the X resource database from ~/.Xresources plus the material, as xrdb -load would
  db=$({ grep -v '^[[:space:]]*!' "$HOME/.Xresources" 2>/dev/null | grep .
         printf 'st.background:\t%s\nst.bgUnfocused:\t%s\nst.alpha:\t%s\nst.alphaUnfocused:\t%s\n' "$glass" "$glass" "$surface" "$surface"; })
  xprop -root -f RESOURCE_MANAGER 8s -set RESOURCE_MANAGER "$db" 2>/dev/null || true
fi
# glibc gives every thread its own malloc arena; a few idle threads don't need them
export MALLOC_ARENA_MAX=2
exec "$python" "$root/config.py"
