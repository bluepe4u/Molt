#!/bin/bash
# System libraries for building Molt and driving its window on Ubuntu (cloud sessions, CI-like machines).
# Can also be used as the cloud environment's setup script.
set -euo pipefail
sudo=""; [ "$(id -u)" -eq 0 ] || sudo="sudo"
$sudo apt-get update -qq
$sudo apt-get install -y -qq pkg-config libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libx11-dev \
  libgl1-mesa-dev libgl1-mesa-dri xvfb xauth xdotool openbox imagemagick >/dev/null
echo "Molt: Linux build and display packages are installed"
