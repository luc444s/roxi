#!/usr/bin/env python3
"""Compare Roxi against dmenu and Rofi using only the Python standard library.

Run from the repository root after building the release binary:

    cargo build --release
    python3 benchmarks/compare.py

The script benchmarks the line-selector mode shared by all three tools:

  * ``roxi -dmenu`` (terminal TUI over a pseudoterminal),
  * ``dmenu`` (X11 menu),
  * ``rofi -dmenu`` (X11 menu).

It reports binary size, CLI process startup (spawn to exit), time to first
frame/window for 10,000 input lines, resident memory (RSS/PSS), thread count
and idle CPU over a one-second window. Roxi's first frame is checked to show
all 10,000 results. A second section compares desktop launchers
(``rterm -e roxi -show drun``, ``dmenu_path | dmenu`` and ``rofi -show drun``).
The final section types the same 5-key query + Return into all three ``-dmenu``
UIs and measures selection latency. Tools that are not installed are reported
as skipped. ``dmenu`` and ``rofi`` require an X11 ``DISPLAY``, ``xwininfo`` and
``libXtst`` for the search test.

Override binary locations with ``ROXI_BIN``, ``RTERM_BIN``, ``DMENU_BIN`` and
``ROFI_BIN``.
"""

from __future__ import annotations

import ctypes
import ctypes.util
import math
import os
import pty
import re
import select
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CLK_TCK = os.sysconf("SC_CLK_TCK")
ITEMS = 10_000
SEARCH_QUERY = "09999"


def median(values: list[float]) -> float:
    return statistics.median(values)


def percentile(values: list[float], fraction: float) -> float:
    ordered = sorted(values)
    index = min(len(ordered) - 1, max(0, math.ceil(fraction * len(ordered)) - 1))
    return ordered[index]


def find_binary(env_name: str, names: list[str], fallback: str | None = None) -> str | None:
    override = os.environ.get(env_name)
    if override:
        return override if os.access(override, os.X_OK) else None
    if fallback and os.access(fallback, os.X_OK):
        return fallback
    for name in names:
        found = shutil.which(name)
        if found:
            return found
    return None


def read_proc(pid: int) -> dict[str, int]:
    info: dict[str, int] = {}
    try:
        with open(f"/proc/{pid}/status", "r", encoding="utf-8") as handle:
            for line in handle:
                if line.startswith(("VmRSS:", "VmHWM:", "Threads:")):
                    key, value = line.split(":", 1)
                    match = re.search(r"(\d+)", value)
                    if match:
                        info[key] = int(match.group(1))
    except (FileNotFoundError, ProcessLookupError):
        return info
    try:
        with open(f"/proc/{pid}/smaps_rollup", "r", encoding="utf-8") as handle:
            for line in handle:
                if line.startswith("Pss:"):
                    info["Pss"] = int(line.split()[1])
                    break
    except (FileNotFoundError, ProcessLookupError, PermissionError):
        pass
    return info


def process_tree(root: int) -> set[int]:
    descendants = {root}
    for _ in range(5):
        added = False
        for entry in os.listdir("/proc"):
            if not entry.isdigit():
                continue
            pid = int(entry)
            if pid in descendants:
                continue
            try:
                with open(f"/proc/{pid}/stat", "r", encoding="utf-8") as handle:
                    rest = handle.read().rsplit(")", 1)[1].split()
                if int(rest[1]) in descendants:
                    descendants.add(pid)
                    added = True
            except (FileNotFoundError, ProcessLookupError, IndexError, ValueError):
                continue
        if not added:
            break
    return descendants


def read_tree(root: int) -> dict[str, int]:
    totals: dict[str, int] = {}
    for pid in process_tree(root):
        info = read_proc(pid)
        for key, value in info.items():
            totals[key] = totals.get(key, 0) + value
    return totals


def read_cpu_tick_tree(root: int) -> int:
    return sum(read_cpu_ticks(pid) for pid in process_tree(root))


def read_cpu_ticks(pid: int) -> int:
    try:
        with open(f"/proc/{pid}/stat", "r", encoding="utf-8") as handle:
            data = handle.read()
    except (FileNotFoundError, ProcessLookupError):
        return 0
    rest = data.rsplit(")", 1)[1].split()
    return int(rest[11]) + int(rest[12])


def idle_cpu_percent(pid: int, seconds: float = 1.0) -> float | None:
    before = read_cpu_ticks(pid)
    time.sleep(seconds)
    after = read_cpu_ticks(pid)
    if not os.path.exists(f"/proc/{pid}"):
        return None
    return ((after - before) / CLK_TCK) / seconds * 100.0


def idle_cpu_tree_percent(root: int, seconds: float = 1.0) -> float | None:
    before = read_cpu_tick_tree(root)
    time.sleep(seconds)
    after = read_cpu_tick_tree(root)
    if not os.path.exists(f"/proc/{root}"):
        return None
    return ((after - before) / CLK_TCK) / seconds * 100.0


def measure_cli_startup(binary: str, version_args: list[str], runs: int = 100) -> tuple[float, float]:
    samples: list[float] = []
    for _ in range(runs):
        start = time.perf_counter_ns()
        subprocess.run(
            [binary, *version_args],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=False,
        )
        samples.append((time.perf_counter_ns() - start) / 1_000_000.0)
    return median(samples), percentile(samples, 0.95)


def make_input(path: Path, count: int) -> None:
    with open(path, "w", encoding="utf-8") as handle:
        for index in range(count):
            handle.write(f"Item {index:05d} — Aplicación de prueba\n")


def tui_run(binary: str, input_file: Path, idle_seconds: float = 0.0) -> dict[str, float | int | None]:
    """Start ``roxi -dmenu`` on a PTY and measure first frame, memory and CPU."""
    stdin_fd = os.open(input_file, os.O_RDONLY)
    env = dict(os.environ)
    env.setdefault("TERM", "xterm-256color")
    env["COLORTERM"] = "truecolor"
    argv = [binary, "-dmenu"]

    start = time.perf_counter_ns()
    pid, master = pty.fork()
    if pid == 0:
        try:
            os.dup2(stdin_fd, 0)
            os.execve(argv[0], argv, env)
        except BaseException:
            os._exit(127)
    os.close(stdin_fd)

    first_frame_ms: float | None = None
    output = bytearray()
    deadline = time.monotonic() + 5.0
    try:
        while time.monotonic() < deadline:
            ready, _, _ = select.select([master], [], [], 0.05)
            if master in ready:
                try:
                    chunk = os.read(master, 65536)
                except OSError:
                    break
                if not chunk:
                    break
                output.extend(chunk)
                if b"Esc" in output:
                    first_frame_ms = (time.perf_counter_ns() - start) / 1_000_000.0
                    break
        time.sleep(0.05)
        proc = read_proc(pid)
        cpu = idle_cpu_percent(pid, idle_seconds) if idle_seconds > 0 else None
    finally:
        try:
            os.write(master, b"\x03")
        except OSError:
            pass
        exit_deadline = time.monotonic() + 2.0
        reaped = False
        while time.monotonic() < exit_deadline:
            done_pid, _ = os.waitpid(pid, os.WNOHANG)
            if done_pid == pid:
                reaped = True
                break
            time.sleep(0.005)
        if not reaped:
            try:
                os.kill(pid, 9)
            except ProcessLookupError:
                pass
            os.waitpid(pid, 0)
        os.close(master)

    plain = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", output.decode("utf-8", "replace"))
    count_match = re.search(r"(\d+)\s+results?", plain)
    return {
        "first_ms": first_frame_ms,
        "rss_kb": proc.get("VmRSS"),
        "hwm_kb": proc.get("VmHWM"),
        "pss_kb": proc.get("Pss"),
        "threads": proc.get("Threads"),
        "idle_cpu": cpu,
        "result_count": int(count_match.group(1)) if count_match else None,
    }


def x11_window_present(marker: str, env: dict[str, str]) -> bool:
    try:
        result = subprocess.run(
            ["xwininfo", "-root", "-tree"],
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            env=env,
            timeout=2,
        )
    except (FileNotFoundError, subprocess.TimeoutExpired):
        return False
    return re.search(marker, result.stdout, re.IGNORECASE) is not None


def x11_run(
    binary: str,
    args: list[str],
    marker: str,
    input_file: Path | None,
    idle_seconds: float = 0.0,
    tree: bool = False,
) -> dict[str, float | int | None]:
    """Start an X11 menu/launcher and detect its mapped window."""
    env = dict(os.environ)
    env.setdefault("DISPLAY", ":0")
    stdin_handle = open(input_file, "rb") if input_file else None
    stdin = stdin_handle if stdin_handle else subprocess.DEVNULL
    start = time.perf_counter_ns()
    proc = subprocess.Popen(
        [binary, *args],
        stdin=stdin,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        env=env,
        start_new_session=True,
    )
    first_ms: float | None = None
    deadline = time.monotonic() + 5.0
    try:
        while time.monotonic() < deadline:
            if proc.poll() is not None:
                break
            if x11_window_present(marker, env):
                first_ms = (time.perf_counter_ns() - start) / 1_000_000.0
                break
            time.sleep(0.002)
        time.sleep(0.25)
        if tree:
            proc_info = read_tree(proc.pid)
            cpu = idle_cpu_tree_percent(proc.pid, idle_seconds) if idle_seconds > 0 else None
        else:
            proc_info = read_proc(proc.pid)
            cpu = idle_cpu_percent(proc.pid, idle_seconds) if idle_seconds > 0 else None
    finally:
        if proc.poll() is None:
            try:
                os.killpg(proc.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                proc.wait(timeout=2)
            except subprocess.TimeoutExpired:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                proc.wait()
        if stdin_handle:
            stdin_handle.close()

    return {
        "first_ms": first_ms,
        "rss_kb": proc_info.get("VmRSS"),
        "hwm_kb": proc_info.get("VmHWM"),
        "pss_kb": proc_info.get("Pss"),
        "threads": proc_info.get("Threads"),
        "idle_cpu": cpu,
    }


def x11_send_keys(text: str) -> bool:
    """Send text plus Return through XTest to the focused X11 client."""
    x11_name = ctypes.util.find_library("X11")
    xtst_name = ctypes.util.find_library("Xtst")
    if not x11_name or not xtst_name:
        return False
    x11 = ctypes.CDLL(x11_name)
    xtst = ctypes.CDLL(xtst_name)
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XStringToKeysym.restype = ctypes.c_ulong
    x11.XStringToKeysym.argtypes = [ctypes.c_char_p]
    x11.XKeysymToKeycode.restype = ctypes.c_uint
    x11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
    x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
    xtst.XTestFakeKeyEvent.argtypes = [
        ctypes.c_void_p,
        ctypes.c_uint,
        ctypes.c_int,
        ctypes.c_ulong,
    ]
    display = x11.XOpenDisplay(os.environ.get("DISPLAY", ":0").encode())
    if not display:
        return False
    for name in [*text, "Return"]:
        keysym = x11.XStringToKeysym(name.encode())
        keycode = x11.XKeysymToKeycode(display, keysym)
        if keycode == 0:
            return False
        xtst.XTestFakeKeyEvent(display, keycode, 1, 0)
        xtst.XTestFakeKeyEvent(display, keycode, 0, 0)
    x11.XSync(display, 0)
    return True


def x11_search_run(
    binary: str,
    args: list[str],
    marker: str,
    input_file: Path,
    query: str,
    settle: float = 0.3,
) -> tuple[float | None, str]:
    """Open an X11 menu, type query + Return, return latency and selection."""
    env = dict(os.environ)
    env.setdefault("DISPLAY", ":0")
    with open(input_file, "rb") as stdin:
        proc = subprocess.Popen(
            [binary, *args],
            stdin=stdin,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            env=env,
            text=True,
        )
        try:
            deadline = time.monotonic() + 5.0
            while time.monotonic() < deadline:
                if proc.poll() is not None:
                    break
                if x11_window_present(marker, env):
                    break
                time.sleep(0.002)
            time.sleep(settle)
            start = time.perf_counter_ns()
            if not x11_send_keys(query):
                return None, ""
            try:
                output, _ = proc.communicate(timeout=3)
            except subprocess.TimeoutExpired:
                proc.kill()
                output, _ = proc.communicate()
            elapsed_ms = (time.perf_counter_ns() - start) / 1_000_000.0
            return elapsed_ms, output.strip()
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()


def tui_search_run(binary: str, input_file: Path, query: str) -> tuple[float | None, str]:
    """Open `roxi -dmenu` on a PTY, type query + Return, return latency/selection."""
    stdin_fd = os.open(input_file, os.O_RDONLY)
    output_file = tempfile.TemporaryFile()
    pid, master = pty.fork()
    if pid == 0:
        try:
            os.dup2(stdin_fd, 0)
            os.dup2(output_file.fileno(), 1)
            devnull = os.open("/dev/null", os.O_WRONLY)
            os.dup2(devnull, 2)
            env = dict(os.environ)
            env.setdefault("TERM", "xterm-256color")
            argv = [binary, "-dmenu"]
            os.execve(argv[0], argv, env)
        except BaseException:
            os._exit(127)
    os.close(stdin_fd)
    screen = bytearray()
    try:
        deadline = time.monotonic() + 5.0
        while time.monotonic() < deadline:
            ready, _, _ = select.select([master], [], [], 0.05)
            if not ready:
                continue
            try:
                chunk = os.read(master, 65536)
            except OSError:
                break
            if not chunk:
                break
            screen.extend(chunk)
            if b"Esc" in screen:
                break
        time.sleep(0.05)
        start = time.perf_counter_ns()
        os.write(master, query.encode("utf-8") + b"\r")
        reaped = False
        while time.perf_counter_ns() - start < 3_000_000_000:
            ready, _, _ = select.select([master], [], [], 0.001)
            if ready:
                try:
                    os.read(master, 65536)
                except OSError:
                    pass
            done_pid, _ = os.waitpid(pid, os.WNOHANG)
            if done_pid == pid:
                reaped = True
                break
        elapsed_ms = (time.perf_counter_ns() - start) / 1_000_000.0
        if not reaped:
            try:
                os.kill(pid, 9)
            except ProcessLookupError:
                pass
            os.waitpid(pid, 0)
            elapsed_ms = None
    finally:
        try:
            os.close(master)
        except OSError:
            pass
        output_file.seek(0)
        selected = output_file.read().decode("utf-8", "replace").strip()
        output_file.close()
    return elapsed_ms, selected


def summarize_runs(label: str, runs: list[dict[str, float | int | None]], startup_runs: int) -> dict[str, object]:
    first = [r["first_ms"] for r in runs if r["first_ms"] is not None]
    rss = [r["rss_kb"] for r in runs if r["rss_kb"]]
    hwm = [r["hwm_kb"] for r in runs if r["hwm_kb"]]
    pss = [r["pss_kb"] for r in runs if r["pss_kb"]]
    threads = [r["threads"] for r in runs if r["threads"]]
    cpu = [r["idle_cpu"] for r in runs if r["idle_cpu"] is not None]
    return {
        "label": label,
        "startup_runs": startup_runs,
        "first_median": median(first) if first else None,
        "first_p95": percentile(first, 0.95) if first else None,
        "rss_mib": median(rss) / 1024 if rss else None,
        "hwm_mib": median(hwm) / 1024 if hwm else None,
        "pss_mib": median(pss) / 1024 if pss else None,
        "threads": int(median(threads)) if threads else None,
        "idle_cpu": median(cpu) if cpu else None,
        "samples": len(first),
    }


def fmt_ms(value: float | None) -> str:
    return "n/a" if value is None else f"{value:.2f} ms"


def fmt_mib(value: float | None) -> str:
    return "n/a" if value is None else f"{value:.2f} MiB"


def print_interactive_tables(rows: list[dict[str, object]], latency_note: str) -> None:
    # Rows whose label ends with "(RSS/CPU)" carry the long idle samples; the
    # others carry the interactive startup samples.
    startup_rows = [r for r in rows if not str(r["label"]).endswith("(RSS/CPU)")]
    memory_rows = [r for r in rows if str(r["label"]).endswith("(RSS/CPU)")]

    print("### Time to first frame / window")
    print()
    print("| Tool | Runs | Median | p95 |")
    print("| --- | ---: | ---: | ---: |")
    for row in startup_rows:
        print(f"| {row['label']} | {row['samples']} | **{fmt_ms(row['first_median'])}** | {fmt_ms(row['first_p95'])} |")
    print()
    print(latency_note)
    print()

    print("### Memory, threads and idle CPU")
    print()
    print("| Tool | RSS | PSS | Peak RSS | Threads | Idle CPU | Runs |")
    print("| --- | ---: | ---: | ---: | ---: | ---: | ---: |")
    for row in memory_rows:
        display = str(row["label"]).replace(" (RSS/CPU)", "")
        cpu = row["idle_cpu"]
        cpu_text = "n/a" if cpu is None else f"**{cpu:.2f} %**"
        print(
            f"| {display} | **{fmt_mib(row['rss_mib'])}** | {fmt_mib(row['pss_mib'])} | "
            f"{fmt_mib(row['hwm_mib'])} | {row['threads']} | {cpu_text} | {row['samples']} |"
        )
    print()
    print("RSS/PSS/peak RSS/threads are read from `/proc/<pid>` after the window")
    print("or TUI is ready; idle CPU is the delta of `/proc/<pid>/stat` ticks over")
    print("a 1-second window with the menu open and waiting for input. For")
    print("multi-process launchers the figures sum the whole process tree.")
    print()


def main() -> int:
    roxi = find_binary(
        "ROXI_BIN",
        ["roxi"],
        fallback=str(ROOT / "target" / "release" / "roxi"),
    )
    if not roxi or not os.access(roxi, os.X_OK):
        cmd = subprocess.run(["cargo", "build", "--release"], cwd=ROOT, check=False)
        if cmd.returncode != 0:
            return cmd.returncode
        roxi = str(ROOT / "target" / "release" / "roxi")
    rterm = find_binary(
        "RTERM_BIN",
        ["rterm"],
        fallback=str(ROOT / "target" / "release" / "rterm"),
    )
    dmenu = find_binary("DMENU_BIN", ["dmenu"])
    dmenu_path = shutil.which("dmenu_path")
    rofi = find_binary("ROFI_BIN", ["rofi"])
    have_x11 = bool(os.environ.get("DISPLAY")) and bool(shutil.which("xwininfo"))

    tools: list[tuple[str, str, str]] = [("Roxi", roxi, "roxi")]
    if dmenu:
        tools.append(("dmenu", dmenu, "dmenu"))
    if rofi:
        tools.append(("Rofi", rofi, "rofi"))

    print("# Roxi vs dmenu vs Rofi")
    print()
    print(f"- platform: `{os.uname().machine}` / `{os.uname().sysname}`")
    print(f"- python: {sys.version.split()[0]}")
    for name, path, kind in tools:
        if kind == "rofi":
            version = subprocess.run([path, "-v"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, check=False).stdout.strip()
        elif kind == "dmenu":
            version = subprocess.run([path, "-v"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, check=False).stdout.strip()
        else:
            version = subprocess.run([path, "--version"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, check=False).stdout.strip()
        print(f"- {name}: `{path}` ({version or 'unknown version'})")
    if not have_x11:
        print("- X11: `DISPLAY`/`xwininfo` unavailable; X11 tools will be skipped.")
    if not rofi:
        print("- Rofi: not installed (`ROFI_BIN` not set); skipped.")
    if not dmenu:
        print("- dmenu: not installed (`DMENU_BIN` not set); skipped.")
    print()

    print("## Binary size")
    print()
    print("| Tool | Path | Size |")
    print("| --- | --- | ---: |")
    for name, path, _ in tools:
        size = os.path.getsize(path)
        print(f"| {name} | `{path}` | **{size / 1024:.1f} KiB** ({size:,} bytes) |")
    if rterm:
        size = os.path.getsize(rterm)
        print(f"| Roxi desktop host (`rterm`) | `{rterm}` | **{size / 1024:.1f} KiB** ({size:,} bytes) |")
    print()

    print("## CLI startup (spawn to exit, warm)")
    print()
    print("| Tool | Command | Runs | Median | p95 |")
    print("| --- | --- | ---: | ---: | ---: |")
    for name, path, kind in tools:
        if kind == "roxi":
            args = ["--version"]
        else:
            args = ["-v"]
        med, p95 = measure_cli_startup(path, args)
        shown = " ".join([Path(path).name, *args])
        print(f"| {name} | `{shown}` | 100 | **{med:.3f} ms** | {p95:.3f} ms |")
    print()
    print("Note: `rofi -v` loads its GTK/GIO stack, while `dmenu -v` and")
    print("`roxi --version` only print a version string, so this row is not an")
    print("apples-to-apples UI startup metric; the interactive table below is.")
    print()

    print(f"## Interactive `-dmenu` with {ITEMS:,} lines")
    print()
    startup_runs = 15
    memory_runs = 3
    with tempfile.TemporaryDirectory() as tmp:
        input_file = Path(tmp) / "items.txt"
        make_input(input_file, ITEMS)

        x11_ready = have_x11 and bool(shutil.which("xwininfo"))
        rows: list[dict[str, object]] = []

        # Roxi runs inside a PTY.
        roxi_runs = [tui_run(roxi, input_file) for _ in range(startup_runs)]
        counts = [r.get("result_count") for r in roxi_runs]
        print(f"- Roxi reports {ITEMS:,} results in first frame: "
              f"{sum(1 for c in counts if c == ITEMS)}/{startup_runs}")
        if any(c != ITEMS for c in counts):
            print(f"[warn] Roxi first-frame result count differed from {ITEMS}: {sorted(set(counts))}")
        print()
        rows.append(summarize_runs("Roxi (`roxi -dmenu`, PTY)", roxi_runs, startup_runs))
        roxi_mem = [tui_run(roxi, input_file, idle_seconds=1.0) for _ in range(memory_runs)]
        rows.append(summarize_runs("Roxi (RSS/CPU)", roxi_mem, memory_runs))

        if dmenu and x11_ready:
            dmenu_marker = r'\("dmenu"\s+"dmenu"\)'
            dmenu_runs = [x11_run(dmenu, [], dmenu_marker, input_file) for _ in range(startup_runs)]
            rows.append(summarize_runs("dmenu (X11)", dmenu_runs, startup_runs))
            dmenu_mem = [x11_run(dmenu, [], dmenu_marker, input_file, idle_seconds=1.0) for _ in range(memory_runs)]
            rows.append(summarize_runs("dmenu (RSS/CPU)", dmenu_mem, memory_runs))
        elif dmenu:
            print("[skip] dmenu: needs X11 DISPLAY and xwininfo.")
            print()

        if rofi and x11_ready:
            rofi_marker = r'\("rofi"\s+"rofi"\)'
            rofi_runs = [x11_run(rofi, ["-dmenu"], rofi_marker, input_file) for _ in range(startup_runs)]
            rows.append(summarize_runs("Rofi (`rofi -dmenu`, X11)", rofi_runs, startup_runs))
            rofi_mem = [x11_run(rofi, ["-dmenu"], rofi_marker, input_file, idle_seconds=1.0) for _ in range(memory_runs)]
            rows.append(summarize_runs("Rofi (RSS/CPU)", rofi_mem, memory_runs))
        elif rofi:
            print("[skip] Rofi: needs X11 DISPLAY and xwininfo.")
            print()

    print_interactive_tables(
        rows,
        "Roxi is measured on an 80x24 PTY until the full first frame is written\n"
        "(footer token `Esc`); dmenu and Rofi are measured until `xwininfo` sees\n"
        "their mapped X11 window. They use different display servers, so treat\n"
        "the latency as an order-of-magnitude comparison.",
    )

    print("## Desktop launcher mode")
    print()
    desktop_rows: list[dict[str, object]] = []
    x11_ready = have_x11 and bool(shutil.which("xwininfo"))
    if rterm and x11_ready:
        roxi_marker = r'\("roxi"\s+"roxi"\)'
        roxi_args = ["--backend=x11", "--single-instance", "-e", roxi, "-show", "drun"]
        roxi_desktop_runs = [
            x11_run(rterm, roxi_args, roxi_marker, None, tree=True)
            for _ in range(startup_runs)
        ]
        desktop_rows.append(
            summarize_runs("Roxi (`rterm -e roxi -show drun`, X11)", roxi_desktop_runs, startup_runs)
        )
        roxi_desktop_mem = [
            x11_run(rterm, roxi_args, roxi_marker, None, idle_seconds=1.0, tree=True)
            for _ in range(memory_runs)
        ]
        desktop_rows.append(summarize_runs("Roxi desktop (RSS/CPU)", roxi_desktop_mem, memory_runs))
    elif rterm:
        print("[skip] Roxi desktop: needs X11 DISPLAY and xwininfo.")
        print()

    if dmenu and dmenu_path and x11_ready:
        dmenu_run_marker = r'\("dmenu"\s+"dmenu"\)'
        # Same list source as dmenu_run, but kept in the foreground so the
        # shell and dmenu remain in one measurable process tree.
        dmenu_run_args = ["-c", "dmenu_path | dmenu"]
        dmenu_run_runs = [
            x11_run("/bin/sh", dmenu_run_args, dmenu_run_marker, None, tree=True)
            for _ in range(startup_runs)
        ]
        desktop_rows.append(summarize_runs("dmenu (`dmenu_path | dmenu`, X11)", dmenu_run_runs, startup_runs))
        dmenu_run_mem = [
            x11_run("/bin/sh", dmenu_run_args, dmenu_run_marker, None, idle_seconds=1.0, tree=True)
            for _ in range(memory_runs)
        ]
        desktop_rows.append(summarize_runs("dmenu_run (RSS/CPU)", dmenu_run_mem, memory_runs))

    if rofi and x11_ready:
        rofi_marker = r'\("rofi"\s+"rofi"\)'
        rofi_drun_runs = [
            x11_run(rofi, ["-show", "drun"], rofi_marker, None, tree=True)
            for _ in range(startup_runs)
        ]
        desktop_rows.append(summarize_runs("Rofi (`rofi -show drun`, X11)", rofi_drun_runs, startup_runs))
        rofi_drun_mem = [
            x11_run(rofi, ["-show", "drun"], rofi_marker, None, idle_seconds=1.0, tree=True)
            for _ in range(memory_runs)
        ]
        desktop_rows.append(summarize_runs("Rofi drun (RSS/CPU)", rofi_drun_mem, memory_runs))
    if desktop_rows:
        print_interactive_tables(
            desktop_rows,
            "All desktop measurements use X11 and stop the clock when `xwininfo`\n"
            "sees the mapped window. `dmenu_run` reads `$PATH`; Rofi and Roxi read\n"
            "installed `.desktop` applications (machine-dependent list size).",
        )
    else:
        print("[skip] no desktop launchers available to benchmark.")
        print()

    print(f"## Search selection: type `{SEARCH_QUERY}` (5 keys) + Return over {ITEMS:,} lines")
    print()
    expected_item = "Item 09999 — Aplicación de prueba"
    search_trials = 7
    search_rows: list[tuple[str, list[float], int, int]] = []
    if have_x11:
        x11_ready = bool(shutil.which("xwininfo"))
    else:
        x11_ready = False
    with tempfile.TemporaryDirectory() as tmp:
        input_file = Path(tmp) / "items.txt"
        make_input(input_file, ITEMS)

        roxi_times: list[float] = []
        roxi_ok = 0
        for _ in range(search_trials):
            elapsed, selected = tui_search_run(roxi, input_file, SEARCH_QUERY)
            if elapsed is not None:
                roxi_times.append(elapsed)
            if selected == expected_item:
                roxi_ok += 1
        search_rows.append(("Roxi (`roxi -dmenu`, PTY)", roxi_times, roxi_ok, search_trials))

        if dmenu and x11_ready:
            dmenu_marker = r'\("dmenu"\s+"dmenu"\)'
            dmenu_times: list[float] = []
            dmenu_ok = 0
            for _ in range(search_trials):
                elapsed, selected = x11_search_run(
                    dmenu, [], dmenu_marker, input_file, SEARCH_QUERY
                )
                if elapsed is not None:
                    dmenu_times.append(elapsed)
                if selected == expected_item:
                    dmenu_ok += 1
            search_rows.append(("dmenu (X11)", dmenu_times, dmenu_ok, search_trials))

        if rofi and x11_ready:
            rofi_marker = r'\("rofi"\s+"rofi"\)'
            rofi_times: list[float] = []
            rofi_ok = 0
            for _ in range(search_trials):
                elapsed, selected = x11_search_run(
                    rofi, ["-dmenu"], rofi_marker, input_file, SEARCH_QUERY
                )
                if elapsed is not None:
                    rofi_times.append(elapsed)
                if selected == expected_item:
                    rofi_ok += 1
            search_rows.append(("Rofi (`rofi -dmenu`, X11)", rofi_times, rofi_ok, search_trials))

    print("| Tool | Runs | Median | p95 | Selected expected item |")
    print("| --- | ---: | ---: | ---: | ---: |")
    for label, times, ok, trials in search_rows:
        med = median(times) if times else None
        p95 = percentile(times, 0.95) if times else None
        print(f"| {label} | {len(times)} | **{fmt_ms(med)}** | {fmt_ms(p95)} | {ok}/{trials} |")
    print()
    print("All tools receive the same 5-keystroke query `09999` followed by Return")
    print("with the menu already open and 10,000 input lines loaded; the clock")
    print("runs from the first key to the selected line written to stdout.")
    print("Roxi receives the event over a PTY; dmenu and Rofi receive XTest key")
    print("events over X11. This includes per-key search and redraw work.")
    print()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
