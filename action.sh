#!/bin/sh
# action.sh <name>: runs an action of the shell (driftwm binds: toggle-launcher, toggle-notifications, toggle-music, toggle-control…)
exec "$HOME/.config/fabric/rust/target/release/fabric-shell" msg "$1"
