#!/bin/bash
# The iPhone's internet: hotspot.sh on|off <bluetooth address> <hotspot SSID>
# on: Bluetooth first (joins in ~2s even with the phone locked, and wakes its Wi-Fi hotspot), then the
#     hotspot's Wi-Fi (fast); once Wi-Fi is up Bluetooth lets go. Wi-Fi out of reach (no saved password,
#     a 5 GHz channel the regulatory domain blocks) leaves Bluetooth carrying it, slow but online.
#     Exits 1 when Bluetooth fails: the iPhone's "Allow Others to Join" is off or it has no data.
# off: drops both.
mode=$1 bt=$2 ssid=$3
nm() { nmcli --wait 20 "$@" >/dev/null 2>&1; }

case $mode in
on)
  nm device connect "$bt" || exit 1
  for _ in 1 2; do  # the hotspot starts beaconing a moment after Bluetooth joins
    nm device wifi connect "$ssid" && { nm device disconnect "$bt"; exit 0; }
    sleep 3
  done
  ;;
off)
  nm device disconnect "$bt"
  nmcli -t -f UUID,TYPE connection show --active | while IFS=: read -r uuid type; do
    [ "$type" = 802-11-wireless ] && [ "$(nmcli -g 802-11-wireless.ssid connection show "$uuid")" = "$ssid" ] && nm connection down uuid "$uuid"
  done
  ;;
esac
exit 0
