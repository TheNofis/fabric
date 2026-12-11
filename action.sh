#!/bin/sh
# action.sh <name>: runs a shell action over D-Bus (Hyprland binds: toggle-launcher, toggle-dayline, toggle-messages,
# toggle-voice, toggle-notifications, toggle-music, toggle-control). gdbus, not `python -m fabric invoke-action`:
# no Python/GTK startup (~10ms vs ~400ms)
exec gdbus call --session --dest org.Fabric.fabric.fabric-shell --object-path /org/Fabric/fabric \
  --method org.Fabric.fabric.InvokeAction "$1" '[]' >/dev/null
