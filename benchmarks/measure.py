#!/usr/bin/env python3
"""Measure Roxi using only the Python standard library and /proc.

Run from the repository root after building the release binary:

    cargo build --release
    python3 benchmarks/measure.py

It reports:
  * release binary size,
  * the fuzzy benchmark over 10,000 synthetic items,
  * CLI startup (`roxi --version`),
  * interactive `-dmenu` time to first frame on a real pseudoterminal,
  * RSS and idle CPU time read from /proc while the TUI waits for input.

The environment has no hyperfine and no /usr/bin/time, so these measurements
come from perf_counter_ns, subprocess, forkpty and /proc.
"""

from __future__ import annotations

import math
import os
import pty
import re
import select
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BINARY = ROOT / "target" / "release" / "roxi"
CLK_TCK = os.sysconf("SC_CLK_TCK")


def median(values: list[float]) -> float:
    return statistics.median(values)


def percentile(values: list[float], fraction: float) -> float:
    ordered = sorted(values)
    index = min(len(ordered) - 1, max(0, math.ceil(fraction * len(ordered)) - 1))
    return ordered[index]


def cmdline(argv: list[str], cwd: Path = ROOT, check: bool = True) -> subprocess.CompletedProcess:
    return subprocess.run(
        argv,
        cwd=cwd,
        check=check,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )


def measure_binary() -> int:
    if not BINARY.is_file():
        cmdline(["cargo", "build", "--release"])
    size = BINARY.stat().st_size
    print("## Binary")
    print()
    print(f"`target/release/roxi`: **{size} bytes** ({size / 1024:.1f} KiB)")
    print()
    return size


def measure_fuzzy() -> None:
    result = cmdline(["cargo", "bench", "--bench", "fuzzy"])
    print("## Fuzzy search benchmark (cargo bench --bench fuzzy)")
    print()
    print("```")
    print(result.stdout.strip())
    print("```")
    print()


def measure_version_startup(runs: int = 100) -> None:
    samples_ms: list[float] = []
    for _ in range(runs):
        start = time.perf_counter_ns()
        subprocess.run(
            [str(BINARY), "--version"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=True,
        )
        samples_ms.append((time.perf_counter_ns() - start) / 1_000_000.0)
    print("## `roxi --version` process startup (spawn to exit, warm)")
    print()
    print(f"- runs: {runs}")
    print(f"- median: **{median(samples_ms):.3f} ms**")
    print(f"- p95: {percentile(samples_ms, 0.95):.3f} ms")
    print(f"- min: {min(samples_ms):.3f} ms")
    print(f"- max: {max(samples_ms):.3f} ms")
    print()


def read_status(pid: int) -> dict[str, int]:
    result: dict[str, int] = {}
    try:
        with open(f"/proc/{pid}/status", "r", encoding="utf-8") as handle:
            for line in handle:
                if line.startswith(("VmRSS:", "VmHWM:", "VmSize:")):
                    key, value = line.split(":", 1)
                    match = re.search(r"(\d+)", value)
                    if match:
                        result[key] = int(match.group(1))
    except FileNotFoundError:
        pass
    return result


def read_cpu_ticks(pid: int) -> int:
    try:
        with open(f"/proc/{pid}/stat", "r", encoding="utf-8") as handle:
            data = handle.read()
    except FileNotFoundError:
        return 0
    # The command name may contain spaces in parentheses; split after ')'.
    rest = data.rsplit(")", 1)[1].split()
    # rest[0] is field 3 (state); utime is field 14 -> rest[11],
    # stime is field 15 -> rest[12].
    return int(rest[11]) + int(rest[12])


def tui_run(input_file: Path, cols: int = 80, rows: int = 24, idle_seconds: float = 0.0):
    """Start `roxi -dmenu` on a pty, measure first frame and optionally RSS/CPU.

    stdin is a regular file, so reading the list cannot block on a pipe.
    stdout/stderr are left on the slave pty only in the parent's view; the
    screen is read from the pty master. `roxi` itself renders to /dev/tty.
    """
    stdin_fd = os.open(input_file, os.O_RDONLY)
    env = dict(os.environ)
    env.setdefault("TERM", "xterm-256color")
    env["COLORTERM"] = "truecolor"
    argv = [str(BINARY), "-dmenu"]

    start = time.perf_counter_ns()
    pid, master = pty.fork()
    if pid == 0:
        try:
            os.dup2(stdin_fd, 0)
            os.execve(argv[0], argv, env)
        except BaseException:
            os._exit(127)

    os.close(stdin_fd)
    first_byte_ms: float | None = None
    first_frame_ms: float | None = None
    output = bytearray()
    deadline = time.monotonic() + 5.0
    try:
        while time.monotonic() < deadline:
            ready, _, _ = select.select([master], [], [], 0.1)
            if master in ready:
                try:
                    chunk = os.read(master, 65536)
                except OSError:
                    break
                if not chunk:
                    break
                if first_byte_ms is None:
                    first_byte_ms = (time.perf_counter_ns() - start) / 1_000_000.0
                output.extend(chunk)
                # The footer ends with "Esc Exit" once the full first frame
                # has been written.
                if first_frame_ms is None and b"Esc" in output:
                    first_frame_ms = (time.perf_counter_ns() - start) / 1_000_000.0
                    break
        status = read_status(pid)
        cpu_percent = None
        if idle_seconds > 0 and first_frame_ms is not None:
            ticks_before = read_cpu_ticks(pid)
            time.sleep(idle_seconds)
            ticks_after = read_cpu_ticks(pid)
            delta = max(0, ticks_after - ticks_before)
            cpu_percent = (delta / CLK_TCK) / idle_seconds * 100.0
    finally:
        try:
            os.write(master, b"\x03")
        except OSError:
            pass
        # Wait for roxi to restore the terminal and exit, bounded.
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

    return first_byte_ms, first_frame_ms, status, cpu_percent


def make_input(path: Path, count: int) -> None:
    with open(path, "w", encoding="utf-8") as handle:
        for index in range(count):
            handle.write(f"Item {index:05d} — Aplicación de prueba\n")
        # Force the footer regardless of the count.
        if count == 0:
            handle.write("\n")


def measure_tui() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        small = Path(tmp) / "small.txt"
        large = Path(tmp) / "large.txt"
        make_input(small, 100)
        make_input(large, 10_000)

        print("## Interactive TUI startup (`roxi -dmenu`, 80x24 pty)")
        print()
        for label, path, runs in [
            ("100 items", small, 21),
            ("10,000 items", large, 21),
        ]:
            first_bytes: list[float] = []
            frames: list[float] = []
            rss: list[int] = []
            for _ in range(runs):
                first_byte, frame, status, _ = tui_run(path)
                if first_byte is not None:
                    first_bytes.append(first_byte)
                if frame is not None:
                    frames.append(frame)
                if "VmRSS" in status:
                    rss.append(status["VmRSS"])
            print(f"### {label}")
            print()
            print(f"- runs: {runs}")
            print(f"- first output byte, median: **{median(first_bytes):.3f} ms**")
            print(f"- full first frame, median: **{median(frames):.3f} ms**")
            print(f"- full first frame, p95: {percentile(frames, 0.95):.3f} ms")
            print(f"- VmRSS after first frame, median: **{median(rss) / 1024:.2f} MiB**")
            print()

        print("### Resident memory and idle CPU (10,000 items)")
        print()
        rss_values: list[int] = []
        hwm_values: list[int] = []
        cpu_values: list[float] = []
        for _ in range(3):
            _, frame, status, cpu = tui_run(large, idle_seconds=1.0)
            if frame is not None:
                rss_values.append(status.get("VmRSS", 0))
                hwm_values.append(status.get("VmHWM", 0))
            if cpu is not None:
                cpu_values.append(cpu)
        print(f"- runs: {len(rss_values)}, idle window: 1.0 s each")
        print(f"- VmRSS median: **{median(rss_values) / 1024:.2f} MiB**")
        print(f"- VmHWM (peak RSS) median: {median(hwm_values) / 1024:.2f} MiB")
        print(f"- idle CPU median: **{median(cpu_values):.2f}%**")
        print()


def main() -> int:
    if not BINARY.is_file():
        cmdline(["cargo", "build", "--release"])
    print("# Roxi measurements")
    print()
    print(f"- platform: `{os.uname().machine}` / `{os.uname().sysname}`")
    print(f"- python: {sys.version.split()[0]}")
    print()
    measure_binary()
    measure_version_startup()
    measure_tui()
    measure_fuzzy()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
