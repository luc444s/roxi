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
and idle CPU over a one-second window. Tools that are not installed are
reported as skipped. ``dmenu`` and ``rofi`` require an X11 ``DISPLAY``.

Override binary locations with ``ROXI_BIN``, ``DMENU_BIN`` and ``ROFI_BIN``.
"""

from __future__ import annotations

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
    except FileNotFoundError:
        return info
    try:
        with open(f"/proc/{pid}/smaps_rollup", "r", encoding="utf-8") as handle:
            for line in handle:
                if line.startswith("Pss:"):
                    info["Pss"] = int(line.split()[1])
                    break
    except (FileNotFoundError, PermissionError):
        pass
    return info


def read_cpu_ticks(pid: int) -> int:
    try:
        with open(f"/proc/{pid}/stat", "r", encoding="utf-8") as handle:
            data = handle.read()
    except FileNotFoundError:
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

    return {
        "first_ms": first_frame_ms,
        "rss_kb": proc.get("VmRSS"),
        "hwm_kb": proc.get("VmHWM"),
        "pss_kb": proc.get("Pss"),
        "threads": proc.get("Threads"),
        "idle_cpu": cpu,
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
    return marker.lower() in result.stdout.lower()


def x11_run(binary: str, args: list[str], marker: str, input_file: Path, idle_seconds: float = 0.0) -> dict[str, float | int | None]:
    """Start an X11 menu with stdin attached to a file; detect its window."""
    env = dict(os.environ)
    env.setdefault("DISPLAY", ":0")
    with open(input_file, "rb") as stdin:
        start = time.perf_counter_ns()
        proc = subprocess.Popen(
            [binary, *args],
            stdin=stdin,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            env=env,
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
            proc_info = read_proc(proc.pid)
            cpu = idle_cpu_percent(proc.pid, idle_seconds) if idle_seconds > 0 else None
        finally:
            if proc.poll() is None:
                proc.send_signal(signal.SIGTERM)
                try:
                    proc.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()

    return {
        "first_ms": first_ms,
        "rss_kb": proc_info.get("VmRSS"),
        "hwm_kb": proc_info.get("VmHWM"),
        "pss_kb": proc_info.get("Pss"),
        "threads": proc_info.get("Threads"),
        "idle_cpu": cpu,
    }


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
    dmenu = find_binary("DMENU_BIN", ["dmenu"])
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
    with tempfile.TemporaryDirectory() as tmp:
        input_file = Path(tmp) / "items.txt"
        make_input(input_file, ITEMS)

        x11_ready = have_x11 and bool(shutil.which("xwininfo"))
        startup_runs = 15
        memory_runs = 3
        rows: list[dict[str, object]] = []

        # Roxi runs inside a PTY.
        roxi_runs = [tui_run(roxi, input_file) for _ in range(startup_runs)]
        rows.append(summarize_runs("Roxi (`roxi -dmenu`, PTY)", roxi_runs, startup_runs))
        roxi_mem = [tui_run(roxi, input_file, idle_seconds=1.0) for _ in range(memory_runs)]
        rows.append(summarize_runs("Roxi (RSS/CPU)", roxi_mem, memory_runs))

        if dmenu and x11_ready:
            dmenu_runs = [x11_run(dmenu, [], "dmenu", input_file) for _ in range(startup_runs)]
            rows.append(summarize_runs("dmenu (X11)", dmenu_runs, startup_runs))
            dmenu_mem = [x11_run(dmenu, [], "dmenu", input_file, idle_seconds=1.0) for _ in range(memory_runs)]
            rows.append(summarize_runs("dmenu (RSS/CPU)", dmenu_mem, memory_runs))
        elif dmenu:
            print("[skip] dmenu: needs X11 DISPLAY and xwininfo.")
            print()

        if rofi and x11_ready:
            rofi_runs = [x11_run(rofi, ["-dmenu"], "rofi", input_file) for _ in range(startup_runs)]
            rows.append(summarize_runs("Rofi (`rofi -dmenu`, X11)", rofi_runs, startup_runs))
            rofi_mem = [x11_run(rofi, ["-dmenu"], "rofi", input_file, idle_seconds=1.0) for _ in range(memory_runs)]
            rows.append(summarize_runs("Rofi (RSS/CPU)", rofi_mem, memory_runs))
        elif rofi:
            print("[skip] Rofi: needs X11 DISPLAY and xwininfo.")
            print()

    # Print startup table from the non-memory rows and resource table from the
    # memory rows. Rows whose label ends with "(RSS/CPU)" carry the long idle
    # samples; the others carry the 15 interactive startup samples.
    startup_rows = [r for r in rows if not str(r["label"]).endswith("(RSS/CPU)")]
    memory_rows = [r for r in rows if str(r["label"]).endswith("(RSS/CPU)")]
    base_by_name: dict[str, dict[str, object]] = {}
    for row in startup_rows:
        base_by_name[str(row["label"]).split(" (", 1)[0]] = row

    print("### Time to first frame / window")
    print()
    print("| Tool | Runs | Median | p95 |")
    print("| --- | ---: | ---: | ---: |")
    for row in startup_rows:
        print(f"| {row['label']} | {row['samples']} | **{fmt_ms(row['first_median'])}** | {fmt_ms(row['first_p95'])} |")
    print()
    print("Roxi is measured on an 80x24 PTY until the full first frame is written")
    print("(footer token `Esc`); dmenu and Rofi are measured until `xwininfo` sees")
    print("their mapped X11 window. They use different display servers, so treat")
    print("the latency as an order-of-magnitude comparison.")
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
    print("a 1-second window with the list open and waiting for input.")
    print()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
