#!/bin/sh
# Build, uninstall old desktop artifacts, and install Roxi + rterm.
# Detects the session display server (Wayland or X11) and configures the
# desktop entry, Super+D shortcut and compositor-specific settings.
# No daemon or systemd service is involved: each invocation is single-shot.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)

# Allow running directly from the GitHub raw URL, e.g.:
#   curl -fsSL https://raw.githubusercontent.com/luc444s/roxi/master/packaging/install-desktop.sh | sh
if [ ! -f "$ROOT/Cargo.toml" ]; then
    command -v git >/dev/null 2>&1 || {
        echo "rterm installer: git is required for the one-run remote install" >&2
        exit 1
    }
    tmp_root=$(mktemp -d)
    echo "Cloning https://github.com/luc444s/roxi.git ..."
    if ! git clone --depth 1 https://github.com/luc444s/roxi.git "$tmp_root/roxi" >/dev/null 2>&1; then
        echo "rterm installer: git clone failed" >&2
        rm -rf "$tmp_root"
        exit 1
    fi
    set +e
    "$tmp_root/roxi/packaging/install-desktop.sh" "$@"
    status=$?
    set -e
    rm -rf "$tmp_root"
    exit "$status"
fi

RTERM_REPO=${RTERM_REPO:-https://github.com/luc444s/rterm.git}
RTERM_DIR=${RTERM_DIR:-}
RTERM_TEMP=
if [ -z "$RTERM_DIR" ]; then
    if [ -f "$ROOT/../rterm/Cargo.toml" ]; then
        RTERM_DIR=$(CDPATH= cd -- "$ROOT/../rterm" && pwd)
    else
        command -v git >/dev/null 2>&1 || {
            echo "installer: git is required to fetch rterm" >&2
            exit 1
        }
        RTERM_TEMP=$(mktemp -d)
        echo "Cloning $RTERM_REPO ..."
        if ! git clone --depth 1 "$RTERM_REPO" "$RTERM_TEMP/rterm" >/dev/null 2>&1; then
            echo "installer: failed to clone rterm from $RTERM_REPO" >&2
            rm -rf "$RTERM_TEMP"
            exit 1
        fi
        RTERM_DIR="$RTERM_TEMP/rterm"
    fi
fi
if [ -z "$RTERM_TEMP" ]; then
    :
else
    trap 'rm -rf "$RTERM_TEMP"' EXIT HUP INT TERM
fi
if [ ! -f "$RTERM_DIR/Cargo.toml" ]; then
    echo "installer: rterm source not found at $RTERM_DIR" >&2
    exit 1
fi

usage() {
    cat <<'USAGE'
Usage: install-desktop.sh [--backend=auto|wayland|x11] [--configure-desktop]
  --backend=BACKEND     Force display backend (default: auto-detect session)
  --configure-desktop   Also change global GNOME/Forge preferences
                        (center-new-windows, Forge float/already-on-top/focus-on-hover)
                        or set ROXI_CONFIGURE_DESKTOP=1.
Environment: RTERM_DIR=/path/to/rterm (local checkout) or
             RTERM_REPO=https://github.com/luc444s/rterm.git.
USAGE
}

CONFIGURE_DESKTOP=${ROXI_CONFIGURE_DESKTOP:-0}
while [ $# -gt 0 ]; do
    case "$1" in
        --backend=*) ROXI_BACKEND=${1#--backend=} ;;
        --backend)
            shift
            [ $# -gt 0 ] || { echo "missing value for --backend" >&2; exit 2; }
            ROXI_BACKEND=$1
            ;;
        --configure-desktop) CONFIGURE_DESKTOP=1 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown argument: $1" >&2; usage >&2; exit 2 ;;
    esac
    shift
done

PREFIX=${PREFIX:-/usr/local}
BINDIR=${BINDIR:-$PREFIX/bin}
APPDIR=${APPDIR:-$PREFIX/share/applications}
ICONDIR=${ICONDIR:-$PREFIX/share/icons/hicolor/scalable/apps}
KEYBINDING_PATH=/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/roxi/
KEYBINDING_SCHEMA=org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:$KEYBINDING_PATH

# ---- Detect display server -------------------------------------------------
BACKEND=${ROXI_BACKEND:-}
if [ -z "$BACKEND" ]; then
    case "${XDG_SESSION_TYPE:-}" in
        wayland|Wayland) BACKEND=wayland ;;
        x11|X11) BACKEND=x11 ;;
    esac
fi
if [ -z "$BACKEND" ] && { [ -n "${WAYLAND_DISPLAY:-}" ] || [ -S "${XDG_RUNTIME_DIR:-/nonexistent}/wayland-0" ]; }; then
    BACKEND=wayland
fi
if [ -z "$BACKEND" ] && [ -n "${DISPLAY:-}" ]; then
    BACKEND=x11
fi
[ -n "$BACKEND" ] || BACKEND=auto

# X11 has no wl_output scale; detect an integer HiDPI scale when possible.
X11_SCALE=
if [ "$BACKEND" = x11 ]; then
    X11_SCALE=${ROXI_SCALE:-}
    if [ -z "$X11_SCALE" ]; then
        case "${GDK_SCALE:-}" in
            1|2|3|4) X11_SCALE=$GDK_SCALE ;;
        esac
    fi
    if [ -z "$X11_SCALE" ] && command -v xrdb >/dev/null 2>&1; then
        X11_SCALE=$(DISPLAY=${DISPLAY:-} xrdb -query 2>/dev/null | awk '
            $1 == "Xft.dpi:" {
                s = int($2 / 96 + 0.5)
                if (s >= 1 && s <= 4) print s
                exit
            }')
    fi
    if [ -z "$X11_SCALE" ] && command -v gsettings >/dev/null 2>&1 && [ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]; then
        factor=$(gsettings get org.gnome.desktop.interface text-scaling-factor 2>/dev/null | tr -d "'")
        if [ -n "$factor" ]; then
            X11_SCALE=$(awk -v f="$factor" 'BEGIN { s = int(f + 0.5); if (s >= 1 && s <= 4) print s }')
        fi
    fi
    [ -n "$X11_SCALE" ] || X11_SCALE=1
fi

cd "$ROOT"
cargo build --release -p roxi
(cd "$RTERM_DIR" && cargo build --release)

# ---- Uninstall previous installation ---------------------------------------
rm -f "$BINDIR/roxi" "$BINDIR/rterm" "$APPDIR/roxi.desktop" "$ICONDIR/roxi.svg"

# ---- Install new binaries and desktop entry --------------------------------
install -Dm755 target/release/roxi "$BINDIR/roxi"
install -Dm755 "$RTERM_DIR/target/release/rterm" "$BINDIR/rterm"
install -Dm644 packaging/roxi.svg "$ICONDIR/roxi.svg"

LAUNCH="$BINDIR/rterm --backend=$BACKEND --single-instance"
if [ "$BACKEND" = x11 ] && [ -n "$X11_SCALE" ]; then
    LAUNCH="$LAUNCH --scale=$X11_SCALE"
fi
LAUNCH="$LAUNCH -e $BINDIR/roxi -show drun"

tmp_desktop=$(mktemp)
sed "s|^Exec=.*|Exec=$LAUNCH|" packaging/roxi.desktop > "$tmp_desktop"
install -Dm644 "$tmp_desktop" "$APPDIR/roxi.desktop"
rm -f "$tmp_desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APPDIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi

# ---- Session-specific configuration ----------------------------------------
if command -v gsettings >/dev/null 2>&1 && [ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]; then
    if [ "$CONFIGURE_DESKTOP" = 1 ]; then
        if [ "$BACKEND" = wayland ] || [ "$BACKEND" = auto ]; then
            # GNOME centers new Wayland windows; rterm has no absolute positioning.
            gsettings set org.gnome.mutter center-new-windows true || true
        fi

        # If the Forge tiling extension is installed, keep the launcher floating
        # and on top and stop focus-on-hover from stealing focus back.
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
                gsettings --schemadir "$FORGE_EXT/schemas" set \
                    org.gnome.shell.extensions.forge float-always-on-top-enabled true || true
                gsettings --schemadir "$FORGE_EXT/schemas" set \
                    org.gnome.shell.extensions.forge focus-on-hover-enabled false || true
                gsettings --schemadir "$FORGE_EXT/schemas" set \
                    org.gnome.shell.extensions.forge window-overrides-reload-trigger \
                    "$(date +%s)" || true
            fi
        fi
    else
        echo "GNOME/Forge global preferences left unchanged (use --configure-desktop or ROXI_CONFIGURE_DESKTOP=1 to apply)."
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
    gsettings set "$KEYBINDING_SCHEMA" command "$LAUNCH"
    gsettings set "$KEYBINDING_SCHEMA" binding '<Super>d'
    echo "Roxi installed ($BACKEND). Super+D opens the centered launcher."
else
    echo "Roxi installed ($BACKEND). Run packaging/install-desktop.sh inside a GNOME session to bind Super+D."
fi

# ---- i3 configuration ------------------------------------------------------
I3_CONFIG="${XDG_CONFIG_HOME:-$HOME/.config}/i3/config"
if [ -f "$I3_CONFIG" ]; then
    if grep -qE '^[[:space:]]*bindsym[[:space:]]+Mod4\+d[[:space:]].*rterm.*roxi' "$I3_CONFIG"; then
        echo "i3 shortcut already configured (Super+D)."
    elif grep -qE '^[[:space:]]*bindsym[[:space:]]+Mod4\+d[[:space:]]' "$I3_CONFIG"; then
        echo "i3 already binds Mod4+d to another command; leaving it unchanged." >&2
    else
        {
            printf '\n# Roxi launcher (rterm) — Super+D\n'
            printf 'bindsym Mod4+d exec --no-startup-id %s\n' "$LAUNCH"
        } >> "$I3_CONFIG"
        echo "i3 binding added: Super+D opens Roxi."
    fi
    if command -v i3-msg >/dev/null 2>&1; then
        i3-msg reload >/dev/null 2>&1 || true
    fi
fi
