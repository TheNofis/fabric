# sourced by network.sh and hotspot.sh: saved_wifi [--active] prints uuid:ssid of the Wi-Fi profiles
# (a profile's name may differ from its SSID), every profile in one nmcli call
saved_wifi() {
  set -- $(nmcli -t -f UUID,TYPE connection show "$@" | awk -F: '$2 == "802-11-wireless" { print $1 }')
  [ $# -eq 0 ] || nmcli -g connection.uuid,802-11-wireless.ssid connection show "$@" | awk 'BEGIN { RS = ""; FS = "\n" } { print $1 ":" $2 }'
}
