#!/bin/bash
# AirPlay receiver for the control center: uxplay's info log as JSON lines.
# {"state":"waiting","name":N} -> {"state":"connected","name":N,"device":D} -> back to waiting,
# or {"state":"error","error":E} when uxplay dies (the script then idles so it isn't respawned).
# Runs only while Screen Mirroring is on; stdbuf: uxplay printf()s, block-buffered into a pipe.

name=$(uname -n)
emit() { jq -nc --arg state "$1" --arg name "$name" --arg device "${2-}" --arg error "${3-}" \
  '{$state,$name} + if $device != "" then {$device} else {} end + if $error != "" then {$error} else {} end'; }

command -v uxplay >/dev/null || { emit error "" "uxplay is not installed"; exec sleep infinity; }
emit waiting

# a session is the phone's "connection request" until every socket it opened is closed;
# sockets opened without one are the phone just browsing for receivers
declare -A sockets
device="" last=""
while IFS= read -r line; do
  [ -n "$line" ] && last=$line
  case $line in
    *"connection request from "*)
      device=${line#*connection request from }; device=${device% (*}
      emit connected "$device" ;;
    "Accepted "*" on socket "*)
      socket=${line##*on socket }; sockets[${socket%%,*}]=1 ;;
    "Connection closed on socket "*)
      unset "sockets[${line##* }]"
      if [ -n "$device" ] && [ ${#sockets[@]} -eq 0 ]; then device=""; emit waiting; fi ;;
  esac
done < <(exec stdbuf -oL uxplay -n "$name" -nh 2>&1)

case $last in
  *dnssd*|*DNS-SD*) last="Avahi isn't running" ;;
  *"shared libraries"*) last="uxplay needs a rebuild" ;;
  *) last=${last#\*\*\* ERROR: } ;;
esac
emit error "" "${last:-uxplay exited}"
exec sleep infinity
