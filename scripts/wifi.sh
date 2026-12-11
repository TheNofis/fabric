# sourced by network.sh and hotspot.sh: saved_wifi [--active] prints uuid:ssid of client Wi-Fi profiles
# (a profile's name may differ from its SSID, and AP/hotspot profiles are excluded).
saved_wifi() {
  set -- $(nmcli -t -f UUID,TYPE connection show "$@" | awk -F: '$2 == "802-11-wireless" { print $1 }')
  [ $# -eq 0 ] || nmcli -t -f connection.uuid,802-11-wireless.mode,802-11-wireless.ssid connection show "$@" | awk '
    function unesc(s) { gsub(/\\:/, ":", s); gsub(/\\\\/, "\\", s); return s }
    function flush() { if (uuid != "" && mode != "ap" && ssid != "") print uuid ":" ssid }
    BEGIN { FS = ":" }
    $1 == "connection.uuid" { flush(); uuid = substr($0, index($0, ":") + 1); mode = ""; ssid = "" }
    $1 == "802-11-wireless.mode" { mode = substr($0, index($0, ":") + 1) }
    $1 == "802-11-wireless.ssid" { ssid = unesc(substr($0, index($0, ":") + 1)) }
    END { flush() }
  '
}

# active_ap prints uuid:band:ssid of the currently active hotspot profile, or nothing if off.
active_ap() {
  set -- $(nmcli -t -f UUID,TYPE connection show --active | awk -F: '$2 == "802-11-wireless" { print $1 }')
  [ $# -eq 0 ] || nmcli -t -f connection.uuid,802-11-wireless.mode,802-11-wireless.band,802-11-wireless.ssid connection show "$@" | awk '
    function unesc(s) { gsub(/\\:/, ":", s); gsub(/\\\\/, "\\", s); return s }
    function flush() { if (uuid != "" && mode == "ap") { print uuid ":" band ":" ssid; uuid = ""; exit } }
    BEGIN { FS = ":" }
    $1 == "connection.uuid" { flush(); uuid = substr($0, index($0, ":") + 1); mode = ""; band = ""; ssid = "" }
    $1 == "802-11-wireless.mode" { mode = substr($0, index($0, ":") + 1) }
    $1 == "802-11-wireless.band" { band = substr($0, index($0, ":") + 1) }
    $1 == "802-11-wireless.ssid" { ssid = unesc(substr($0, index($0, ":") + 1)) }
    END { flush() }
  '
}
