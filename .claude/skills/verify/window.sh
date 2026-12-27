#!/bin/bash
# Opens a built Molt on a private X display with a throwaway HOME and an empty project, runs the given
# steps, then closes the window and reports. It never touches the real ~/.molt.
#
#   window.sh <binary> <out-dir> [step ...]
#
# Steps: key:<xdotool key>   type:<text>   click:<x>,<y>   wait:<seconds>   shot:<name>
#        resize:<width>x<height>   restart
# The private screen leaves room for the frame around Molt's 1280x840 window. Screenshots include
# the whole screen and its menus, so a coordinate in a screenshot is a coordinate for click.
# resize requires the exact requested size, up to 1280x840. restart requires a clean exit and
# opens Molt again at 1280x840 with the same home and project.
set -euo pipefail
if [ -z "${MOLT_VERIFY_DISPLAY:-}" ]; then
  export MOLT_VERIFY_DISPLAY=1
  exec xvfb-run -a -s '-screen 0 1360x920x24' "$0" "$@"
fi
binary=$(realpath "$1"); mkdir -p "$2"; out=$(realpath "$2"); shift 2
tmp=$(mktemp -d); mkdir "$tmp/project"
openbox >/dev/null 2>&1 & wm=$!
sleep 1
app=""; wid=""
cleanup() { kill $app "$wm" 2>/dev/null || true; rm -rf "$tmp"; }
trap cleanup EXIT

window_size() {
  xdotool getwindowgeometry --shell "$wid" | awk -F= '/^WIDTH=/{w=$2} /^HEIGHT=/{h=$2} END{print w "x" h}'
}

check_visible() {
  local size visible
  # -screen clips the client rectangle to the root window. Compare that intersection with
  # the full client size, since some xdotool versions count the frame offset twice.
  size=$(window_size) && visible=$(import -window "$wid" -screen -silent -format '%wx%h' info:) || {
    echo "FAIL could not measure the window on screen"; exit 1
  }
  [ "$visible" = "$size" ] || { echo "FAIL only $visible of the $size window is on screen"; exit 1; }
}

resize() {
  local want=$1 got=""
  [[ "$want" =~ ^[0-9]+x[0-9]+$ ]] || { echo "FAIL not a size: $want"; exit 2; }
  [ "${want%x*}" -le 1280 ] && [ "${want#*x}" -le 840 ] || { echo "FAIL $want exceeds the 1280x840 window limit"; exit 2; }
  xdotool windowsize "$wid" "${want%x*}" "${want#*x}"
  for _ in $(seq 20); do
    got=$(window_size)
    if [ "$got" = "$want" ]; then check_visible; return; fi
    sleep 0.25
  done
  echo "FAIL the window is $got, not $want"; exit 1
}

open_window() {
  HOME="$tmp" MOLT_REDUCED_MOTION=1 LIBGL_ALWAYS_SOFTWARE=1 "$binary" "$tmp/project" >>"$out/molt.log" 2>&1 & app=$!
  wid=""
  for _ in $(seq 40); do
    wid=$(xdotool search --onlyvisible --pid "$app" 2>/dev/null | head -1 || true)
    [ -n "$wid" ] && break
    sleep 0.5
  done
  [ -n "$wid" ] || { echo "FAIL no window"; cat "$out/molt.log"; exit 1; }
  xdotool windowmove "$wid" 0 0 windowfocus --sync "$wid"
  resize 1280x840
  sleep 3
  check_visible
}

close_window() {
  local code=0
  xdotool windowfocus --sync "$wid" key alt+F4
  for _ in $(seq 20); do kill -0 "$app" 2>/dev/null || break; sleep 0.5; done
  if kill -0 "$app" 2>/dev/null; then echo "FAIL the window did not close"; exit 1; fi
  wait "$app" || code=$?
  app=""
  if [ -f "$tmp/.molt/sessions.json" ]; then cp "$tmp/.molt/sessions.json" "$out/sessions.json"; fi
  [ -z "$(ls -A "$tmp/project")" ] || { echo "FAIL Molt wrote into the project"; ls -A "$tmp/project"; exit 1; }
  [ "$code" -eq 0 ] || { echo "FAIL exit code $code"; cat "$out/molt.log"; exit 1; }
}

: >"$out/molt.log"
open_window
for step in "$@"; do
  value=${step#*:}
  case "$step" in
    key:*) xdotool key "$value" ;;
    type:*) xdotool type --delay 60 "$value" ;;
    click:*) xdotool mousemove "${value%,*}" "${value#*,}" click 1 ;;
    wait:*) sleep "$value" ;;
    resize:*) resize "$value" ;;
    restart) close_window; open_window ;;
    shot:*) check_visible; import -window root "$out/$value.png"; echo "shot $out/$value.png" ;;
    *) echo "FAIL unknown step: $step"; exit 2 ;;
  esac
  sleep 0.5
  kill -0 "$app" 2>/dev/null || { echo "FAIL the app exited during: $step"; cat "$out/molt.log"; exit 1; }
done
close_window
echo "PASS window opened, ${#} step(s), clean exit, project untouched"
