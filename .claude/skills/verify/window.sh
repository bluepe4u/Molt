#!/bin/bash
# Opens a built Molt on a private X display with a throwaway HOME and an empty project, runs the given
# steps, then closes the window and reports. It never touches the real ~/.molt.
#
#   window.sh <binary> <out-dir> [step ...]
#
# Steps: key:<xdotool key>   type:<text>   click:<x>,<y>   wait:<seconds>   shot:<name>
#        resize:<width>x<height>   restart
# The window starts at 1280x840 at 0,0, so a coordinate in a screenshot is a coordinate for click.
# resize fails unless the window really ends up at that size, which is at most the 1280x840 screen. restart closes the window, requires a clean
# exit and opens Molt again at 1280x840 with the same home and project.
set -euo pipefail
if [ -z "${MOLT_VERIFY_DISPLAY:-}" ]; then
  export MOLT_VERIFY_DISPLAY=1
  exec xvfb-run -a -s '-screen 0 1280x840x24' "$0" "$@"
fi
binary=$(realpath "$1"); mkdir -p "$2"; out=$(realpath "$2"); shift 2
tmp=$(mktemp -d); mkdir "$tmp/project"
openbox >/dev/null 2>&1 & wm=$!
sleep 1
app=""; wid=""
cleanup() { kill $app "$wm" 2>/dev/null || true; rm -rf "$tmp"; }
trap cleanup EXIT

resize() {
  local want=$1 got=""
  [[ "$want" =~ ^[0-9]+x[0-9]+$ ]] || { echo "FAIL not a size: $want"; exit 2; }
  # A window larger than the private screen would be cropped in every screenshot.
  [ "${want%x*}" -le 1280 ] && [ "${want#*x}" -le 840 ] || { echo "FAIL $want does not fit the 1280x840 screen"; exit 2; }
  xdotool windowsize "$wid" "${want%x*}" "${want#*x}"
  for _ in $(seq 20); do
    got=$(xdotool getwindowgeometry --shell "$wid" | awk -F= '/^WIDTH=/{w=$2} /^HEIGHT=/{h=$2} END{print w "x" h}')
    [ "$got" = "$want" ] && return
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
    shot:*) import -window root "$out/$value.png"; echo "shot $out/$value.png" ;;
    *) echo "FAIL unknown step: $step"; exit 2 ;;
  esac
  sleep 0.5
  kill -0 "$app" 2>/dev/null || { echo "FAIL the app exited during: $step"; cat "$out/molt.log"; exit 1; }
done
close_window
echo "PASS window opened, ${#} step(s), clean exit, project untouched"
