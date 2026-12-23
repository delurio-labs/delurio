#!/usr/bin/env bash
# The libraries GPUI's Linux build links, on Debian and Ubuntu.
set -euo pipefail
sudo apt-get update
sudo apt-get install --yes --no-install-recommends \
  pkg-config libfontconfig-dev libwayland-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev
