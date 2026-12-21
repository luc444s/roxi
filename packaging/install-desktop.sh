#!/bin/sh
# Build the release binary and install Roxi as a desktop application,
# binding Super+D on GNOME. No daemon or systemd service is involved:
# each invocation is single-shot.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
PREFIX=${PREFIX:-/usr/local}
BINDIR=${BINDIR:-$PREFIX/bin}
APPDIR=${APPDIR:-$PREFIX/share/applications}
ICONDIR=${ICONDIR:-$PREFIX/share/icons/hicolor/scalable/apps}
KEYBINDING_PATH=/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/roxi/
KEYBINDING_SCHEMA=org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:$KEYBINDING_PATH

cd "$ROOT"
cargo build --release
install -Dm755 target/release/roxi "$BINDIR/roxi"
install -Dm644 packaging/roxi.desktop "$APPDIR/roxi.desktop"
install -Dm644 packaging/roxi.svg "$ICONDIR/roxi.svg"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APPDIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi

if command -v gsettings >/dev/null 2>&1 && [ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]; then
    # Centered, borderless, rofi-like placement on GNOME.
    gsettings set org.gnome.mutter center-new-windows true || true

    # If the Forge tiling extension is installed, keep the launcher floating so
    # the compositor centers it instead of tiling it.
    FORGE_CFG="$HOME/.config/forge/config/windows.json"
    FORGE_EXT="$HOME/.local/share/gnome-shell/extensions/forge@jmmaranan.com"
    if [ -f "$FORGE_CFG" ] && command -v python3 >/dev/null 2>&1; then
        python3 - "$FORGE_CFG" <<'PYFORGE'
import json, sys
path = sys.argv[1]
with open(path, encoding="utf-8") as handle:
    data = json.load(handle)
overrides = data.setdefault("overrides", [])
if not any(item.get("wmClass") == "roxi" and item.get("mode") == "float" for item in overrides):
    overrides.append({"wmClass": "roxi", "mode": "float"})
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(data, handle, indent=4)
        handle.write("\n")
PYFORGE
        if [ -f "$FORGE_EXT/schemas/gschemas.compiled" ]; then
            # Floated windows (Roxi) stay above others, and Forge must not steal
            # focus back to the window under the pointer every 16 ms.
            gsettings --schemadir "$FORGE_EXT/schemas" set \
                org.gnome.shell.extensions.forge float-always-on-top-enabled true || true
            gsettings --schemadir "$FORGE_EXT/schemas" set \
                org.gnome.shell.extensions.forge focus-on-hover-enabled false || true
            gsettings --schemadir "$FORGE_EXT/schemas" set \
                org.gnome.shell.extensions.forge window-overrides-reload-trigger \
                "$(date +%s)" || true
        fi
    fi

    current=$(gsettings get org.gnome.settings-daemon.plugins.media-keys custom-keybindings)
    case "$current" in
        "@as []"|"") updated="['$KEYBINDING_PATH']" ;;
        *"'$KEYBINDING_PATH'"*) updated="$current" ;;
        *)
            trimmed=${current%]}
            updated="$trimmed, '$KEYBINDING_PATH']"
            ;;
    esac
    gsettings set org.gnome.settings-daemon.plugins.media-keys custom-keybindings "$updated"
    gsettings set "$KEYBINDING_SCHEMA" name 'Roxi'
    gsettings set "$KEYBINDING_SCHEMA" command "$BINDIR/roxi --desktop"
    gsettings set "$KEYBINDING_SCHEMA" binding '<Super>d'
    echo "Roxi installed. Super+D opens the centered launcher."
else
    echo "Roxi installed. Run packaging/install-desktop.sh inside a GNOME session to bind Super+D."
fi
