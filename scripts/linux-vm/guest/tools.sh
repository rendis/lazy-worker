#!/bin/bash
# The build tools of the test machine: the packages that .github/workflows/check.yml installs, Rust, Node, and what
# drives and looks at the desktop.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
sudo apt-get update -qq
sudo apt-get install -y -qq build-essential pkg-config meson ninja-build glslc spirv-headers libclang-dev libwebkit2gtk-4.1-dev \
  libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libsecret-1-dev libpipewire-0.3-dev libgstreamer1.0-dev \
  libgstreamer-plugins-base1.0-dev gstreamer1.0-plugins-good gstreamer1.0-plugins-bad libvulkan-dev libssl-dev \
  nodejs npm x11-utils libsecret-tools
[ -x ~/.cargo/bin/cargo ] || curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal -c clippy
node --version; ~/.cargo/bin/cargo --version; lsb_release -ds; gnome-shell --version
