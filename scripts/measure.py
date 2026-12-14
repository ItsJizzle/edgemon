#!/usr/bin/env python3
"""Memory and CPU used by a running EdgeMon, counting every process it started.

Usage: python3 scripts/measure.py native [seconds]

On Linux memory is PSS: shared libraries are split between the programs using
them, so adding up several processes does not count anything twice. On macOS it
is the footprint, the figure Activity Monitor shows. CPU is a share of the whole
processor (all cores = 100 %).
"""

import os
import re
import subprocess
import sys
import time

MEMORY_BUDGET_MB = 150
CPU_BUDGET_PERCENT = 1.0
PROC = os.environ.get("EDGEMON_PROC", "/proc")
# A made-up /proc (for the tests) is read the Linux way on any system.
MAC = sys.platform == "darwin" and "EDGEMON_PROC" not in os.environ


def read(pid, name):
    try:
        with open(f"{PROC}/{pid}/{name}", encoding="utf-8", errors="replace") as f:
            return f.read()
    except OSError:
        return ""


def stat(pid):
    """(parent pid, CPU ticks used so far), or None if the process has gone."""
    text = read(pid, "stat")
    if ")" not in text:
        return None
    # The name sits in brackets and may contain spaces, so split after it.
    fields = text.rsplit(")", 1)[1].split()
    return int(fields[1]), int(fields[11]) + int(fields[12])


def pss_kb(pid):
    for line in read(pid, "smaps_rollup").splitlines():
        if line.startswith("Pss:"):
            return int(line.split()[1])
    return None


def parse_ps(text):
    """{pid: (parent, CPU seconds, name)} from `ps -axo pid=,ppid=,time=,comm=`."""
    table = {}
    for line in text.splitlines():
        parts = line.split(None, 3)
        if len(parts) < 4:
            continue
        pid, parent, used, command = parts
        minutes, seconds = used.split(":")
        name = command.rsplit("/", 1)[-1]
        table[int(pid)] = (int(parent), int(minutes) * 60 + float(seconds), name)
    return table


def parse_footprint(text):
    """Kilobytes from `footprint -f bytes`, or None."""
    found = re.search(r"Footprint: (\d+) B", text)
    return int(found.group(1)) // 1024 if found else None


def output(*command):
    return subprocess.run(command, capture_output=True, text=True, check=False).stdout


def processes():
    """{pid: (parent, CPU time used so far, name)} for everything running."""
    if MAC:
        return parse_ps(output("ps", "-axo", "pid=,ppid=,time=,comm="))
    table = {}
    for pid in os.listdir(PROC):
        if pid.isdigit() and (info := stat(pid)):
            table[int(pid)] = (*info, read(pid, "comm").strip())
    return table


def memory_kb(pid):
    if MAC:
        return parse_footprint(output("footprint", "-f", "bytes", "--noCategories", str(pid)))
    return pss_kb(pid)


def family(name, table):
    """Pids of the processes called `name` and everything they started."""
    found = {pid for pid, (_, _, label) in table.items() if label == name}
    while True:
        children = {p for p, (parent, _, _) in table.items() if parent in found} - found
        if not children:
            return sorted(found)
        found |= children


def tree(name):
    return family(name, processes())


def measure(variant, seconds, ticks_per_second, cores, sleep=time.sleep, clock=time.monotonic):
    name = f"edgemon-{variant}"
    table = processes()
    if not family(name, table):
        return None

    last = {pid: table[pid][1] for pid in family(name, table)}
    used = 0
    totals, per_process, unreadable = [], {}, set()
    start = clock()
    while True:
        sleep(min(5, max(seconds - (clock() - start), 0)))
        total = 0
        table = processes()
        running = family(name, table)
        if not running:
            return {"exited": True}
        for pid in running:
            _, spent, label = table[pid]
            used += spent - last.get(pid, spent)
            last[pid] = spent
            kb = memory_kb(pid)
            if kb is None:
                unreadable.add(pid)
                continue
            total += kb
            per_process[(pid, label)] = kb
        totals.append(total)
        if clock() - start >= seconds:
            break

    elapsed = max(clock() - start, 1e-9)
    core_seconds = used / ticks_per_second
    return {
        "processes": per_process,
        "unreadable": unreadable,
        "memory_mb": sum(totals) / len(totals) / 1024,
        "peak_mb": max(totals) / 1024,
        "cpu_machine": 100 * core_seconds / elapsed / cores,
        "cpu_core": 100 * core_seconds / elapsed,
    }


def report(variant, result):
    verdict = lambda ok: "within budget" if ok else "OVER BUDGET"
    print(f"EdgeMon {variant}: {len(result['processes'])} process(es)")
    for (pid, label), kb in sorted(result["processes"].items(), key=lambda item: -item[1]):
        print(f"    {kb / 1024:7.1f} MB  {label} ({pid})")
    print(f"Memory: {result['memory_mb']:.1f} MB average, {result['peak_mb']:.1f} MB peak"
          f"  (budget {MEMORY_BUDGET_MB} MB: {verdict(result['memory_mb'] < MEMORY_BUDGET_MB)})")
    print(f"CPU:    {result['cpu_machine']:.2f} % of the whole processor"
          f" ({result['cpu_core']:.1f} % of one core)"
          f"  (budget {CPU_BUDGET_PERCENT:g} %: {verdict(result['cpu_machine'] < CPU_BUDGET_PERCENT)})")
    if result["unreadable"]:
        print(f"Warning: could not read memory for {sorted(result['unreadable'])}; the total is too low.")


def main():
    if len(sys.argv) < 2 or sys.argv[1] != "native":
        sys.exit(__doc__)
    variant = sys.argv[1]
    seconds = float(sys.argv[2]) if len(sys.argv) > 2 else 60
    print(f"Measuring for {seconds:g} seconds. Leave the computer alone...")
    # macOS reports CPU time in seconds, Linux in ticks.
    ticks = 1 if MAC else os.sysconf("SC_CLK_TCK")
    result = measure(variant, seconds, ticks, os.cpu_count())
    if result is None:
        sys.exit(f"EdgeMon {variant} is not running.")
    if result.get("exited"):
        sys.exit(f"EdgeMon {variant} closed during the measurement. No result; start it and try again.")
    report(variant, result)


if __name__ == "__main__":
    main()
