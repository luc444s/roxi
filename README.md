# Roxi

[![GitHub](https://img.shields.io/badge/GitHub-luc444s%2Froxi-181717?logo=github)](https://github.com/luc444s/roxi)

**A lightweight Rofi-like launcher written in Rust.**

Roxi is a lightweight, rofi-like launcher using **~5 MB of RAM** — specifically
**5.96 MiB RSS / 3.23 MiB PSS** end-to-end for the desktop launcher
(`rterm` + Roxi, Wayland RGB565), or **1.92 MiB RSS** for the core with 10,000
entries. Fast, minimal, terminal-native and designed for Linux, with no daemon,
no systemd service, no GPU and no heavy GUI framework.

## Why Roxi?

- **Lightweight** — **5.96 MiB RSS / 3.23 MiB PSS** end-to-end for the desktop
  launcher; **1.92 MiB RSS** for the core with 10,000 entries, and **0.00%**
  idle CPU.
- **Fast** — sub-millisecond fuzzy search over 10,000 entries (0.28–0.62 ms
  measured on the development machine).
- **Compact** — core release binary under 500 KiB (496.8 KiB); `rterm` release
  host 918,256 bytes.
- **Daemonless** — runs only when needed; no daemon, no systemd service, no
  idle RAM.
- **Display-server agnostic** — the launcher itself is a pure ANSI/VT100 TUI
  with no direct dependency on X11 or Wayland. The optional `rterm` desktop
  host speaks both Wayland (`wl_shm`) and X11 (`x11rb` + MIT-SHM/PutImage) on
  CPU only.
- **Zero core dependencies** — the `roxi` crate has no Cargo dependencies;
  the optional `rterm` host uses eight minimal crates (`libc`, `unicode-width`,
  `vte`, `ab_glyph`, `wayland-client`, `wayland-protocols`, `xkbcommon`,
  `x11rb`). No Electron, no WebView.
- **Written in Rust**, with a hand-written terminal layer and no intermediate
  shell.
- **Keyboard-first by design**, with optional mouse and hover support.

Just a launcher that launches things.

Roxi 0.1 includes:

- `drun`: discover and launch XDG `.desktop` applications.
- `run`: index `$PATH` and execute programs with literal arguments.
- `dmenu`: filter lines from `stdin` and print the selection to `stdout`.
- `/themes`: three built-in themes (Catppuccin Mocha, Nord Dark, black & white)
  with persistent selection.
- Full mouse support: click to select/launch, wheel scrolling, hover selection.
- Single-shot desktop mode: `install-desktop.sh` installs the `roxi` + `rterm`
  pair and binds `Super+D` to a centered, borderless launcher window (Wayland
  or X11 auto-detected), with one window per desktop session and no resident
  process. The legacy `roxi --desktop` foot host remains available.

The TUI uses differential rendering, raw mode, the alternate screen,
truecolor/ANSI palettes, and RAII restoration of the terminal (cursor,
alternate screen, termios, mouse reporting and signal mask), including panic
unwinding.

## Screenshots

![Roxi drun in Catppuccin Mocha](docs/screenshots/drun-catppuccin.png)

| Nord Dark (`drun` search) | Black & white (`dmenu`) |
| --- | --- |
| ![Roxi drun in Nord Dark](docs/screenshots/drun-nord-dark.png) | ![Roxi dmenu in monochrome](docs/screenshots/dmenu-mono.png) |

![Roxi theme picker opened with /themes](docs/screenshots/themes.png)

## Initial benchmarks

Measured for Roxi 0.1 on Debian 13 trixie `aarch64` with Rust 1.100.1 using
`benchmarks/measure.py` (release profile as defined in `Cargo.toml`):

| Benchmark | Result |
| --- | --- |
| Release binary | **496.8 KiB** (508,712 bytes) |
| Warm process startup (`roxi --version`, spawn to exit) | **0.660 ms** median (p95 0.750 ms) |
| Interactive TUI startup, 100 entries (`-dmenu` first frame) | **1.817 ms** median (p95 2.221 ms) |
| Interactive TUI startup, 10,000 entries (`-dmenu` first frame) | **2.976 ms** median (p95 3.589 ms) |
| Resident memory, 10,000 entries | **1.92 MiB** median (peak 1.92 MiB) |
| Idle CPU, 10,000 entries | **0.00 %** (1 s idle window) |
| Fuzzy search over 10,000 entries | **283–621 µs** (0.28–0.62 ms) depending on the query |

```sh
cargo bench --bench fuzzy
python3 benchmarks/measure.py
```

The complete per-query search table, startup samples and methodology notes are
in [`RESULTS.md`](RESULTS.md).

## Comparison with dmenu and Rofi

`benchmarks/compare.py` measures the shared line-selector mode (`-dmenu`)
against installed `dmenu` and `rofi` binaries. Results on Linux Mint 22.3
`x86_64` with dmenu 5.2 and Rofi 1.7.5, 10,000 input lines:

| Tool | Binary | First frame / window | RSS | PSS | Threads | Idle CPU |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Roxi (`roxi -dmenu`, PTY) | **555.2 KiB** | **4.75 ms** | **3.16 MiB** | **1.67 MiB** | 1 | **0.00 %** |
| dmenu (X11) | 34.4 KiB | 47.26 ms | 9.68 MiB | 5.31 MiB | 1 | 0.00 % |
| Rofi (`rofi -dmenu`, X11) | 507.6 KiB | 81.07 ms | 17.89 MiB | 9.67 MiB | 4 | 0.00 % |

The harness verifies that Roxi's first frame reports all **10,000** results
(passed 15/15 runs). Desktop launcher mode (`rterm -e roxi -show drun`,
`dmenu_path | dmenu`, `rofi -show drun`, all on X11):

| Tool | First window | RSS | PSS | Threads | Idle CPU |
| --- | ---: | ---: | ---: | ---: | ---: |
| Roxi (`rterm` 972.7 KiB + `roxi`) | **9.77 ms** | **7.00 MiB** | **2.89 MiB** | 2 | **0.00 %** |
| dmenu (`dmenu_path \| dmenu`) | 52.34 ms | 10.61 MiB | 4.47 MiB | 2 | 0.00 % |
| Rofi (`rofi -show drun`) | 73.54 ms | 18.36 MiB | 9.70 MiB | 4 | 0.00 % |

Roxi `-dmenu` renders in a terminal PTY while dmenu/Rofi map an X11 window,
so latency is an order-of-magnitude comparison across display servers. Memory
and idle CPU are read from `/proc/<pid>` (process tree for desktop launchers)
after the UI is ready, medians of 3 runs.

Search latency with the same 5-keystroke query `09999` + Return over 10,000
lines (menu already open, 7 runs; includes per-key search and redraw work):

| Tool | Median | p95 | Correct selection |
| --- | ---: | ---: | ---: |
| Roxi (`roxi -dmenu`, PTY) | **11.73 ms** | 14.05 ms | 7/7 |
| dmenu (X11) | 22.53 ms | 30.38 ms | 7/7 |
| Rofi (`rofi -dmenu`, X11) | 32.44 ms | 65.92 ms | 7/7 |

Every item in that list contains `—` and `ó`. Before Roxi learned to keep its
ASCII-query fast path on non-ASCII candidates, the same query took **50.35 ms**
(Unicode DP fallback); after the optimization it takes **11.73 ms** (and
**8.14 ms** on an ASCII-only list):

| Query over 10,000 accented items | Before | After |
| --- | ---: | ---: |
| `0` | 7.54 ms | **2.49 ms** |
| `09` | 15.51 ms | **4.55 ms** |
| `09999` | 49.58 ms | **9.91 ms** |

```sh
cargo build --release
python3 benchmarks/compare.py
# Optional: ROFI_BIN=/path/to/rofi DMENU_BIN=/path/to/dmenu
```

## Desktop host benchmarks (rterm R4)

Measured on the same machine for `rterm --backend=wayland -e roxi -show drun`
(88×22, scale 2×, release build; `--format=auto` selects RGB565 on GNOME/mutter
and falls back to ARGB8888 otherwise):

| Metric | R3 (ARGB8888) | R4 auto (RGB565) |
| --- | ---: | ---: |
| Total `rterm` + `roxi` RSS / PSS / USS | 9.01 / 4.92 / 2.070 MiB | **5.96 / 3.23 / 1.785 MiB** |
| `wl_shm` buffer | 5.61 MiB | **2.81 MiB** |
| Idle CPU | 0.00 % | **0.00 %** |
| Startup latency (median, 25 runs) | 9.16 ms | 9.32 ms |
| Full-frame render (ARGB / RGB565) | 560.1 µs | 452.5 µs / **408.1 µs** |
| One dirty row render (ARGB / RGB565) | — | 17.8 µs / **16.0 µs** |
| Framebuffer bytes per full frame | 11,770,880 B | 5,885,440 B (ARGB) / **2,942,720 B** (RGB565) |
| Framebuffer bytes per dirty row | — | 267,520 B (ARGB) / **133,760 B** (RGB565) |

R4 renders directly into the mapped `wl_shm` buffer, tracks dirty rows, maps
the system font with `mmap`, compacts `Cell`/`Attrs` (12/8 bytes) and reuses
input/grid buffers. X11 (`--backend=x11`) is CPU-only as well, with ARGB8888
over MIT-SHM (or `PutImage` fallback), centered override-redirect window,
keyboard and pointer input. Full methodology and per-process figures are in
[`RESULTS.md`](RESULTS.md).

## Requirements

- Linux (tested on Debian 13 trixie `aarch64`).
- Stable Rust with edition 2024 support (`roxi` 1.85, workspace/`rterm` 1.86).
- `roxi` core has zero Cargo dependencies; `rterm` fetches its eight minimal
  crates listed above.
- Optional desktop mode: `install-desktop.sh` installs the `rterm` CPU-only
  host (Wayland or X11, auto-detected); legacy `roxi --desktop` still accepts
  `foot` as fallback. X11 needs an X server (`DISPLAY`), Wayland needs a
  compositor (`WAYLAND_DISPLAY` or `$XDG_RUNTIME_DIR/wayland-0`), and both need
  a monospace system font; Wayland also uses system `libxkbcommon`.

## One-run install from GitHub

Clone, build, uninstall previous desktop artifacts and install the complete
launcher in a single command:

```sh
git clone --depth 1 --recurse-submodules --shallow-submodules https://github.com/luc444s/roxi.git /tmp/roxi && /tmp/roxi/packaging/install-desktop.sh
```

Or pipe the installer directly from the repository (it clones the repo into a
temporary directory itself):

```sh
curl -fsSL https://raw.githubusercontent.com/luc444s/roxi/master/packaging/install-desktop.sh | sh
```

The script detects Wayland/X11, builds `roxi` + `rterm`, installs the `.desktop`
entry, icon and `Super+D` shortcut. Run it from your desktop session; use
`ROXI_BACKEND=wayland` or `ROXI_BACKEND=x11` to force the backend. Global
GNOME/Forge preferences are **opt-in**: pass `--configure-desktop` (or set
`ROXI_CONFIGURE_DESKTOP=1`) to let the installer change
`center-new-windows`, Forge's `float` rule / always-on-top and
`focus-on-hover-enabled`. Repository:
[github.com/luc444s/roxi](https://github.com/luc444s/roxi).

## Build and install

Inside an existing checkout, building and installing are a single step with
`install-desktop.sh`, which compiles the release binaries and installs the
complete desktop integration:

```sh
./packaging/install-desktop.sh
```

That one command:

1. Runs `cargo build --release -p roxi -p rterm`.
2. Uninstalls previous desktop artifacts (`roxi`, `rterm`, `.desktop`, icon)
   and installs `roxi` + `rterm` release binaries to `/usr/local/bin`
   (configurable with `PREFIX`, `BINDIR`, `APPDIR` or `ICONDIR`).
3. Detects Wayland vs X11 (`XDG_SESSION_TYPE`, `WAYLAND_DISPLAY`, `DISPLAY`;
   override with `ROXI_BACKEND`) and installs `packaging/roxi.desktop` with the
   matching `rterm --backend=... --single-instance` command plus the
   `roxi.svg` icon.
4. Adds the `Super+D` shortcut preserving other custom keybindings. Optional
   opt-in global preferences (`--configure-desktop` or
   `ROXI_CONFIGURE_DESKTOP=1`): on Wayland sets GNOME
   `center-new-windows=true` and, if Forge is installed, adds the `float` rule
   for `roxi`, enables `float-always-on-top-enabled` and disables
   `focus-on-hover-enabled`. Without the flag, no global GNOME/Forge
   preferences are modified. On X11 `rterm` centers and stacks its own
   borderless override-redirect window and detects an integer scale from
   `GDK_SCALE`/`xrdb`/text-scaling-factor.

The installer creates no service and no resident process. The script is
idempotent and preserves other custom keybindings. Example with a custom prefix:

```sh
PREFIX="$HOME/.local" ./packaging/install-desktop.sh
```

The release profile in `Cargo.toml` is exactly:

```toml
[profile.release]
opt-level = 3
lto = true
codegen-units = 1
strip = true
panic = "unwind"
```

`.cargo/config.toml` adds `-Wl,-z,max-page-size=4096` only for
`aarch64-unknown-linux-gnu`: Debian arm64 uses 4 KiB pages and GNU ld otherwise
aligns segments to 64 KiB, wasting ~47 KiB. Remove that section if targeting a
64 KiB-page arm64 kernel.

## Usage

```sh
roxi                  # application menu (same as -show drun)
roxi -show drun       # .desktop applications
roxi -show run        # $PATH executables
roxi -dmenu           # line selector from stdin

rterm --backend=auto --single-instance -e roxi -show drun
rterm --backend=wayland --format=rgb565 -e roxi -show drun
rterm --backend=wayland --format=argb8888 -e roxi -show drun
rterm --backend=x11 --scale 2 -e roxi -show drun

roxi --desktop        # legacy foot host (kept for compatibility)
roxi --help
roxi --version
```

### Desktop application (`rterm`)

The installer configures `packaging/roxi.desktop` and `Super+D` to run the
minimum command for the detected session:

```sh
rterm --backend=wayland --single-instance -e roxi -show drun
# or on X11:
rterm --backend=x11 --single-instance --scale=<n> -e roxi -show drun
```

`rterm` is the project's minimal terminal host: it spawns the command directly
in a PTY (no shell), parses ANSI/VT100 incrementally with `vte`, renders by CPU
with `ab_glyph` and draws directly into the mapped framebuffer:

- **Wayland**: `wayland-client` + `wayland-protocols` (`xdg-shell`, `wl_shm`,
  `wl_seat`, `wl_output`, `wl_pointer`, `wl_keyboard`), one `wl_shm` buffer per
  size/scale (recreated only after `wl_buffer.release`), `surface.damage()` for
  dirty rows only, no frame callbacks at idle, title `Roxi`, app_id `roxi`.
  `--format=auto` uses RGB565 when the compositor advertises it (GNOME does)
  and falls back to ARGB8888; `--format=rgb565`/`--format=argb8888` force each
  format for benchmarks/visual comparisons.
- **X11**: `x11rb`, MIT-SHM render buffer with `PutImage` fallback, centered
  borderless override-redirect window stacked above, ARGB8888, X11 keymap and
  pointer input. `--scale N` sets integer HiDPI scale (the installer detects it
  from `GDK_SCALE`, `xrdb` or GNOME text-scaling-factor).
- **Common**: auto-detects Wayland vs X11 (`XDG_SESSION_TYPE`,
  `WAYLAND_DISPLAY`/`wayland-0`, `DISPLAY`), infers `WAYLAND_DISPLAY=wayland-0`
  when launched from a GNOME keybinding without it, preserves the full
  environment for launched apps, cleans up the PTY child on exit/SIGINT/SIGTERM,
  and `--single-instance` uses a non-blocking `flock` on
  `$XDG_RUNTIME_DIR/roxi-desktop.lock` shared with the legacy command: if a
  launcher window is already open (even on another workspace), the new
  invocation terminates it, waits for the lock, and opens a fresh window on the
  currently active workspace.
- **Rendering/input**: `Attrs` 8 bytes, `Cell` 12 bytes, mmap'd system font
  (no heap copy), glyph cache, colors 16/256/24-bit, bold/dim/underline/reverse,
  wide/combining Unicode, SGR `1006` mouse reports; no GPU/EGL/Vulkan/dmabuf.

The installer creates no daemon or systemd service; each invocation is
single-shot and exits when an application is launched or cancelled.

The legacy `roxi --desktop` (alias `--app`) command is still available: it
starts a single `foot` window with `app-id=roxi`, no decorations
(`csd.preferred=none`, `csd.size=0`), fixed size `88x22` characters, `14x10`
padding and the active theme's background; inside it runs `roxi -show drun`.
It takes the shared `roxi-desktop.lock`, infers `WAYLAND_DISPLAY` when missing
and accepts `ROXI_DESKTOP_TERMINAL=/path/to/foot`.

### `dmenu`

`stdin` contains the list, one entry per line (empty lines are ignored).
Interaction and drawing use `/dev/tty`. `stdout` receives only the selected
line followed by `\n`. On cancellation the output is empty and the exit code is
`1`.

```sh
printf 'Firefox\nNeovim\nZellij\n' | roxi -dmenu
```

### `run`

Indexes executable files from `$PATH`, respecting directory precedence,
deduplicating by name and sorting alphabetically so the empty query is
deterministic. The first token of the query filters programs; the rest is
tokenized with single/double quotes and backslashes, **without** variable,
command, glob or `~` expansion. Before launching, the terminal is restored and
Roxi replaces itself with `exec`, so interactive programs work normally and
the parent shell waits for the command.

```sh
roxi -show run
# type, for example:  demo --flag "two words" '$HOME'
```

### `drun`

Searches `.desktop` files in `$XDG_DATA_HOME/applications` (or
`$HOME/.local/share/applications`) and in each
`$XDG_DATA_DIRS/applications` directory (default `/usr/local/share` and
`/usr/share`). Directories are scanned in precedence order; the first file
claiming a desktop ID wins, even if it is later `Hidden=true` or filtered out,
so lower-priority copies do not reappear. Nested IDs use `-` instead of `/`.

Supported fields: `Type=Application`, `Name`, `GenericName`, `Keywords`,
`Exec`, `Icon`, `Terminal`, `TryExec`, `Path`, `Hidden`, `NoDisplay`,
`OnlyShowIn`, `NotShowIn`, localized keys (`Name[es]`, etc.), `.desktop` string
escape rules and field codes `%f %F %u %U %i %c %k %%` (unknown or deprecated
codes are removed). `Hidden`, `NoDisplay`, `OnlyShowIn`, `NotShowIn` and
`TryExec` are applied during discovery.

Applications are launched detached (`setsid`, stdio to `/dev/null`, Roxi does
not wait). For `Terminal=true`, the command is wrapped in an emulator:

1. `ROXI_TERMINAL` (highest priority).
2. `TERMINAL`.
3. First available emulator in `PATH`:
   `xdg-terminal-exec`, `foot`, `kitty`, `alacritty`, `wezterm`, `konsole`,
   `gnome-terminal`, `xfce4-terminal`, `x-terminal-emulator`, `xterm`.

`ROXI_TERMINAL` may include the independent placeholders `{cmd}` and `{args}`;
for example:

```sh
ROXI_TERMINAL='foot --app-id=roxi {cmd} {args}' roxi
```

Without placeholders, the style is inferred from the emulator name (`-e`,
`--` or `start --`). To preserve arguments containing spaces, use `{cmd}` and
`{args}` as separate tokens; `{args}` inside another token is joined with
spaces and does not preserve grouping.

## Keys

| Key | Action |
| --- | --- |
| `↑` / `↓`, `Ctrl+P` / `Ctrl+N`, `Ctrl+K` / `Ctrl+J` | Navigate with wraparound |
| `PageUp` / `PageDown` | Move one page, clamped at the ends |
| `Enter` | Launch / execute / select |
| `Esc` (with 30 ms disambiguation), `Ctrl+C` | Cancel with exit code `1` |
| `←` / `→`, `Home` / `End` | Move the editing cursor |
| `Backspace`, `Delete` | Delete before / after the cursor |
| `Ctrl+U` | Clear the whole query |
| `Ctrl+W` | Delete the previous word |
| `/themes [filter]` | Open the theme picker; `Enter` applies and saves |
| Hover | Selects the row under the pointer without launching it |
| Left click | Selects and launches/applies the clicked row |
| Mouse wheel | Scrolls the selection three rows up/down (no wraparound) |

Supports incremental UTF-8 decoding, CSI/SS3 sequences (`arrows`, `Home`,
`End`, `PageUp`, `PageDown`, `Delete`), standalone `Esc` versus the start of a
sequence, and visual width for wide and combining characters.

### Mouse

Roxi enables terminal mouse reporting (`1003` any-event + SGR `1006`) on entry
and always disables it on exit, cancellation, signals or when launching a
program, restoring normal terminal behavior:

- **Hover** over a result row (or a `/themes` row) selects it without
  launching; `Enter` or a click confirms it. Moving over the header, input or
  footer does not change the selection.
- **Left click** selects and launches/applies the clicked row.
- **Wheel up/down** moves the selection three rows without wraparound.
- Decodes both SGR `ESC [ < b ; x ; y M/m` and legacy X10 `ESC [ M Cb Cx Cy`
  reports, even when split across reads; movement events are marked as such and
  drags with a pressed button do not activate rows.
- Clicks outside the list are ignored; unsupported buttons (right, middle,
  horizontal wheel) do nothing.
- At rest, without mouse movement, the process stays blocked in `poll(2)`.

## Themes and environment

Roxi includes three themes:

| Value | Theme | Notes |
| --- | --- | --- |
| `catppuccin-mocha` (default) | Catppuccin Mocha | Official Mocha palette with mauve/yellow accents |
| `nord-dark` | Nord Dark | Polar Night/Frost/Aurora palette |
| `mono` | Black and white | Pure black background and white text; inverted selection (white background, black text) |

The interactive way to choose a theme is to type `/themes` in the query
(works in `drun`, `run` and `dmenu`). The list shows the three themes; use
`↑`/`↓` to choose and `Enter` to apply instantly and save as the default theme.
You can also filter directly, for example `/themes nord` or `/themes mono`.
After applying, the query is cleared and the current mode's list returns.

The saved theme is written as `theme = nord-dark` in
`$XDG_CONFIG_HOME/roxi/config` (or `~/.config/roxi/config` if
`XDG_CONFIG_HOME` is unset or not an absolute path). Precedence at startup:

1. `ROXI_THEME` (if it contains a valid theme).
2. Theme saved in the configuration file.
3. `catppuccin-mocha`.

```sh
# Choose and save a theme inside the TUI
./target/release/roxi
# (type /themes, move to Nord Dark and press Enter)

# Override the saved theme for one run only
ROXI_THEME=mono ./target/release/roxi -dmenu <<< $'one\ntwo'
```

Aliases `catppuccin`, `mocha`, `nord`, `bw`, `black-and-white` and
`blanco-y-negro` are also accepted in `ROXI_THEME` and the configuration file.
Unknown values are ignored and the next precedence level is used.

- `COLORTERM=truecolor` or `COLORTERM=24bit` enables 24-bit colors; otherwise
  an equivalent 16-color ANSI palette is used for Catppuccin and Nord. `mono`
  is identical in both modes.
- `NO_COLOR` is not interpreted in phase 1.0; use `ROXI_THEME=mono` for
  monochrome output.
- Every theme paints the entire screen background, not just the text: `#1e1e2e`
  for Catppuccin Mocha, `#2e3440` for Nord Dark and pure black for `mono`.
- Rendering uses the alternate screen, hides the cursor and writes each frame
  in at most one `write_all` call, emitting only changed rows.

## Architecture

```text
src/
  main.rs              Thin entrypoint: CLI -> mode -> app -> exit code
  lib.rs               `roxi` library crate for tests and benchmark
  cli.rs               Manual argument parsing
  config.rs            Persistent XDG configuration (saved theme)
  app.rs               State, UTF-8 editing, layout, event loop and drawing
  error.rs             Shared error type
  process.rs           Detached spawning and shell-free exec
  search/
    mod.rs             Search engine and deterministic ordering
    fuzzy.rs           Reusable DP matcher, no per-candidate allocations
  desktop/
    mod.rs             Re-exports
    parser.rs          `.desktop` parser and localized keys
    exec.rs            Shell-free tokenization and field codes
    host.rs            Legacy centered desktop window (foot)
    instance.rs        One-window-per-session lock (flock)
  modes/
    mod.rs             `Mode` trait and `Item`
    drun.rs            XDG discovery and launching
    run.rs             `$PATH` index and execution
    dmenu.rs           stdin list and stdout selection
  terminal/
    mod.rs             Re-exports
    raw.rs             termios/ioctl/poll FFI, RAII RawMode
    input.rs           Incremental key decoder
    ansi.rs            Colors, SGR and visual widths
    theme.rs           Catppuccin Mocha, Nord Dark and mono; ROXI_THEME
    renderer.rs        Frame, Line, differential rendering and RAII
    signals.rs         signalfd for INT/TERM/HUP/WINCH without handlers
tests/
  common/mod.rs        Crates-free forkpty/execve harness
  dmenu.rs             Real TUI over PTY: filtering, editing, signals, resize
  desktop.rs           --desktop launch, Wayland, single instance and errors
  run.rs               PATH, quoting, no expansion, restoration and exec
  drun.rs              XDG, filters, graphical launch and Terminal=true
benchmarks/
  fuzzy.rs             10,000-entry benchmark
  measure.py           Binary size, startup, RSS, idle CPU and benchmark
  compare.py           dmenu vs Rofi vs Roxi comparison harness
rterm/                 Minimal CPU-only terminal host (library + binary)
  src/
    cli.rs             --backend=auto|wayland|x11, --format, --single-instance, -e
    grid.rs            Compact Cell (12 B) / Attrs (8 B), wide/Unicode grid
    vt.rs              Incremental ANSI/VT100 terminal over vte
    pty.rs             Direct PTY spawn without shell (libc)
    input.rs           Key/UTF-8/Modifiers -> VT sequences + normalized events
    mouse.rs           SGR 1006 mouse encoding
    render.rs          ab_glyph CPU rasterizer, ARGB8888/RGB565, dirty rows
    font.rs            Monospace discovery and mmap font loading
    wayland.rs         Single wl_shm buffer, damage rows, RGB565/ARGB8888
    wayland_input.rs   xkbcommon keyboard + wl_pointer
    x11.rs             x11rb MIT-SHM/PutImage, override-redirect window, X11 input
    window.rs          Common backend trait
    lock.rs            --single-instance flock
    host.rs            poll loop for PTY + window backend + signalfd
  tests/
    cli.rs             Binary CLI/errors integration tests
    render.rs          Colors, formats, glyph cache, direct/dirty-row rendering
packaging/
  roxi.desktop         Application menu entry (Exec rewritten by installer)
  roxi.svg             Icon
  install-desktop.sh   Builds + uninstalls old + installs roxi/rterm + detects
                       Wayland/X11 + configures .desktop and Super+D;
                       GNOME/Forge global prefs only with --configure-desktop
```

Key decisions:

- **Signals without unsafe handlers**: `SIGINT`, `SIGTERM`, `SIGHUP` and
  `SIGWINCH` are blocked with `pthread_sigmask` and read through `signalfd`.
  Dropping the guard closes the descriptor and restores the original mask.
- **True idle blocking**: the loop sleeps in `poll(2)` with no timeout; it only
  arms 30 ms when an `ESC` byte is pending disambiguation. It repaints only
  when state changes or `SIGWINCH` arrives.
- **Deterministic search**: exact match > prefix > consecutive > word start >
  scattered; case-insensitive; ties broken by original index. The ASCII path
  uses per-query bitmasks and visits only matching positions; the general path
  preserves Unicode folding.
- **No shell**: neither `run` nor `drun` goes through `sh -c`. Arguments are
  split in Rust and passed as a real `argv`.
- **RAII restoration**: `RawMode`, `SignalFd` and `Renderer` restore their state
  in `Drop`, including panic unwinding. On the normal path they are dropped
  explicitly before `exec` or detaching a process.

## Validation

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
cargo bench --bench fuzzy
python3 benchmarks/measure.py
python3 benchmarks/compare.py
```

Real results from this machine (Debian 13 `aarch64`, Rust 1.100.1) are in
[`RESULTS.md`](RESULTS.md). Current workspace summary: **170 tests passing**
(128 `roxi` + 42 `rterm`); cross-compiled `roxi` passes its full 123-test suite
on `x86_64` and `i686` under QEMU user-mode. `roxi` release binary 508,712
bytes (496.8 KiB), `rterm` 918,256 bytes; `roxi` RSS 1.92 MiB with 10,000
entries; `rterm` + `roxi` desktop host 5.96 MiB RSS / 3.23 MiB PSS / 1.785 MiB
USS and 0.00% idle CPU; fuzzy search 283–621 µs depending on the query.

## Phase 1.0 limitations

- Linux only: uses `signalfd` and 64-bit Linux/glibc FFI for
  `termios`/`ioctl`/`poll`.
- `drun` does not implement `Actions`, D-Bus/XDG activation, `StartupWMClass`,
  graphical icons, or opening files/URLs from Roxi. Only `Type=Application`
  entries are launched, with field codes expanded without file/URL arguments.
- `run` does not index builtins, aliases, shell functions or relative paths
  without `./`; scripts need a shebang and the executable bit. There is no
  `~`, variable, command or glob expansion.
- `dmenu` reads all input into memory before opening the TUI and rejects
  invalid UTF-8 with an error.
- No daemon, persistent cache, custom indexing, history, animations,
  configurable themes, icons, window switcher or plugins.
- `rterm` is a terminal host, not a full terminal emulator: it implements the
  ANSI/VT subset Roxi needs (plus common sequences) and has no IME, clipboard,
  scrollback persistence, text selection, ligatures or sixel. The X11 backend
  uses the core X11 keymap (no compose/IME). The in-process Roxi fast path is
  not implemented; the universal ANSI/TUI host is kept.
- Terminal restoration on panic depends on `Drop` during unwind; the standard
  panic message may print before screen restoration completes.
- The test environment had neither `hyperfine` nor `/usr/bin/time`; metrics come
  from `perf_counter_ns`, `forkpty`, `/proc` and `ps`, as detailed in
  `RESULTS.md`. Desktop launch was verified with the real GNOME/mutter Wayland
  session (`rterm --backend=wayland`, GNOME keybinding environment, Firefox)
  and with X11 under Xvfb (`rterm --backend=x11`, centered window and Escape
  input via xdotool); legacy `roxi --desktop` was verified with a real `foot`
  process. Exact Wayland window pixel position was not captured due to
  unavailable screenshot permissions. `roxi` was cross-compiled and tested on
  `x86_64` and `i686` under QEMU user-mode; `rterm` was cross-checked (not
  linked/run) for those targets because the target `libxkbcommon` was not
  installed in the cross sysroot. See `RESULTS.md`.

## License

MIT. See [`LICENSE`](LICENSE).
