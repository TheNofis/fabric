#!/bin/bash
# NetworkManager as JSON lines: raw `nmcli -t` tables (the panel parses them), again on every
# nmcli monitor event (bursts coalesced) and every 5s for fresh scan results.
# Runs only while the network panel is open. Saved profiles change only with an event: read then.

. "$(dirname "$0")/wifi.sh"

state() {
  printf '{"radio":"%s","wifi":%s,"devices":%s,"known":%s,"ap":%s}\n' \
    "$(nmcli -t -f WIFI radio)" \
    "$(nmcli -t -f IN-USE,SIGNAL,SECURITY,SSID device wifi list --rescan no | jq -Rs .)" \
    "$(nmcli -t -f DEVICE,TYPE,STATE,CONNECTION device | jq -Rs .)" \
    "$known" \
    "$(active_ap | jq -Rs .)"
}

nmcli device wifi rescan >/dev/null 2>&1 &
known=$(saved_wifi | jq -Rs .)
state
tick=0
while :; do
  if read -r -t 5 _; then
    while read -r -t 0.3 _; do :; done  # one state per burst of events
    known=$(saved_wifi | jq -Rs .)
  else
    [ $? -le 128 ] && exit 0  # nmcli monitor exited: let JsonState respawn cleanly
    if [ $((tick += 1)) -ge 6 ]; then
      tick=0
      nmcli device wifi rescan >/dev/null 2>&1 &  # results show up on the next tick
    fi
  fi
  state || exit
done < <(nmcli monitor)
