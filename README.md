# Roxi

**A lightweight Rofi-like launcher written in Rust.**

Roxi is a minimal, fast, terminal-native launcher designed for Linux. Inspired
by Rofi, it provides a keyboard-driven experience without relying on a specific
display server or running background daemons.

## Why Roxi?

- **Lightweight** — ~2 MiB of launcher memory usage with 10,000 entries.
- **Fast** — sub-millisecond fuzzy search over 10,000 entries (0.28–0.62 ms
  measured on the development machine).
- **Compact** — release binary under 500 KiB (496.8 KiB measured).
- **Daemonless** — runs only when needed; no daemon, no systemd service, no
  idle RAM.
- **Display-server agnostic** — the launcher itself is a pure ANSI/VT100 TUI
  with no direct dependency on X11 or Wayland. The optional desktop host uses
  `foot` on GNOME/Wayland.
- **Zero Cargo dependencies** — no crates downloaded, no Electron, no WebView.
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
- Single-shot desktop mode: `roxi --desktop` opens a centered, borderless
  launcher window for a global shortcut such as `Super+D`, with one window per
  desktop session and no resident process.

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

## Requirements

- Linux (tested on Debian 13 trixie `aarch64`).
- Stable Rust with edition 2024 support (`rust-version = "1.85"`).
- Zero Cargo dependencies: no crates are fetched.
- Optional desktop mode: `install-desktop.sh` installs the `rterm` CPU-only
  host (Wayland or X11, auto-detected); legacy `roxi --desktop` still accepts
  `foot` as fallback.

## Build and install

Building and installing are a single step with `install-desktop.sh`, which
compiles the release binary and installs the complete desktop integration:

```sh
./packaging/install-desktop.sh
```

That one command:

1. Runs `cargo build --release`.
2. Uninstalls previous desktop artifacts (`roxi`, `rterm`, `.desktop`, icon)
   and installs `roxi` + `rterm` release binaries to `/usr/local/bin`
   (configurable with `PREFIX`, `BINDIR`, `APPDIR` or `ICONDIR`).
3. Detects Wayland vs X11 (`XDG_SESSION_TYPE`, `WAYLAND_DISPLAY`, `DISPLAY`;
   override with `ROXI_BACKEND`) and installs `packaging/roxi.desktop` with the
   matching `rterm --backend=... --single-instance` command plus the
   `roxi.svg` icon.
4. On Wayland configures GNOME `center-new-windows=true` and, if Forge is
   installed, adds the `float` rule for `roxi`, enables
   `float-always-on-top-enabled` and disables `focus-on-hover-enabled`. On X11
   `rterm` centers and stacks its own borderless override-redirect window and
   detects an integer scale from `GDK_SCALE`/`xrdb`/text-scaling-factor.
   Adds the `Super+D` shortcut preserving other custom keybindings.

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
roxi --desktop        # centered desktop launcher (drun in foot)
roxi --help
roxi --version
```

### Desktop application (`--desktop` / `rterm`)

The installer configures the desktop entry and `Super+D` to run
`rterm --backend=<wayland|x11> --single-instance -e roxi -show drun`: `rterm`
is the project's minimal CPU-only terminal host with a single `wl_shm`
Wayland buffer or X11 MIT-SHM/PutImage, damage by rows, RGB565/ARGB8888 for
Wayland and ARGB8888 for X11, and no external terminal emulator. See
[`rterm/README.md`](rterm/README.md) and [`RESULTS.md`](RESULTS.md).

The legacy `roxi --desktop` (alias `--app`) command is still available: it
starts a single `foot` window with `app-id=roxi`, no decorations
(`csd.preferred=none`, `csd.size=0`), fixed size `88x22` characters, `14x10`
padding and the active theme's background; inside it runs `roxi -show drun`.
The launcher process returns immediately and the window disappears when an
application is selected or cancelled: no daemon, no systemd service, no idle
RAM.

- `ROXI_DESKTOP_TERMINAL=/path/to/foot` overrides the host terminal.
- If `WAYLAND_DISPLAY` is missing (for example when started by a GNOME
  keybinding), `--desktop` infers `wayland-0` from
  `$XDG_RUNTIME_DIR/wayland-0` and propagates it to `foot`, Roxi and launched
  applications. This is required for clients such as Firefox.
- Only one Roxi window can exist per desktop session: `roxi --desktop` takes a
  non-blocking `flock` on `$XDG_RUNTIME_DIR/roxi-desktop.lock` (inherited by
  the window) and exits silently if another window is already open. The lock is
  released automatically when the window closes, and launched applications do
  not inherit it.
- `packaging/roxi.desktop` and `packaging/roxi.svg` provide the menu entry and
  icon; `packaging/install-desktop.sh` installs them together with the
  `Super+D` keybinding.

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
    host.rs            Centered, borderless desktop window (foot)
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
packaging/
  roxi.desktop         Application menu entry
  roxi.svg             Icon
  install-desktop.sh   Desktop installation and Super+D shortcut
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
```

Real results from this machine (Debian 13 `aarch64`, Rust 1.100.1) are in
[`RESULTS.md`](RESULTS.md). Current summary: 123 tests passing, release binary
508,712 bytes (496.8 KiB), RSS 1.92 MiB with 10,000 entries, 0.00% idle CPU and
fuzzy search 283–621 µs depending on the query.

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
- Terminal restoration on panic depends on `Drop` during unwind; the standard
  panic message may print before screen restoration completes.
- The test environment had neither `hyperfine` nor `/usr/bin/time`; metrics come
  from `perf_counter_ns`, `forkpty`, `/proc` and `ps`, as detailed in
  `RESULTS.md`. Descriptor launch was verified with a real `foot` process,
  GNOME's keybinding environment and Firefox; exact window pixel position was
  not captured due to unavailable screenshot permissions, and `x86_64` was not
  built on this machine.

## License

MIT. See [`LICENSE`](LICENSE).
