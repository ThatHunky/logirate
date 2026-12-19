#!/bin/sh
# Builds logirate and installs it for the current user, with a menu entry and a systemd user service.
set -eu
cd "$(dirname "$0")/.."
cargo build --release --locked
install -Dm755 -t "$HOME/.local/bin" target/release/logirate target/release/logirated target/release/logirate-gui
data="${XDG_DATA_HOME:-$HOME/.local/share}"
install -Dm644 assets/logirate-256.png "$data/icons/hicolor/256x256/apps/logirate.png"
mkdir -p "$data/applications"
sed "s|@BIN@|$HOME/.local/bin|" installer/logirate.desktop > "$data/applications/logirate.desktop"
unit="$HOME/.config/systemd/user/logirate.service"
first=yes
[ ! -e "$unit" ] || first=no
install -Dm644 installer/logirate.service "$unit"
systemctl --user daemon-reload
# An update keeps the "Start at login" choice made in the window.
[ "$first" = no ] || systemctl --user enable logirate.service
systemctl --user restart logirate.service
echo "logirate is installed and running. Settings: $("$HOME/.local/bin/logirate" config)"
