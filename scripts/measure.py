#!/usr/bin/env python3
"""Memory and CPU used by a running EdgeMon, counting every process it started.

Usage: python3 scripts/measure.py native [seconds]

Memory is PSS: shared libraries are split between the programs using them, so
adding up several processes does not count anything twice. CPU is a share of the
whole processor (all cores = 100 %).
"""

import os
import sys
import time

MEMORY_BUDGET_MB = 150
CPU_BUDGET_PERCENT = 1.0
PROC = os.environ.get("EDGEMON_PROC", "/proc")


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


def tree(name):
    """Pids of the processes called `name` and everything they started."""
    pids = [p for p in os.listdir(PROC) if p.isdigit()]
    found = {int(p) for p in pids if read(p, "comm").strip() == name}
    parents = {int(p): info[0] for p in pids if (info := stat(p))}
    while True:
        children = {p for p, parent in parents.items() if parent in found} - found
        if not children:
            return sorted(found)
        found |= children


def pss_kb(pid):
    for line in read(pid, "smaps_rollup").splitlines():
        if line.startswith("Pss:"):
            return int(line.split()[1])
    return None


def measure(variant, seconds, ticks_per_second, cores, sleep=time.sleep, clock=time.monotonic):
    name = f"edgemon-{variant}"
    if not tree(name):
        return None

    last = {pid: info[1] for pid in tree(name) if (info := stat(pid))}
    used = 0
    totals, per_process, unreadable = [], {}, set()
    start = clock()
    while True:
        sleep(min(5, max(seconds - (clock() - start), 0)))
        total = 0
        running = tree(name)
        if not running:
            return {"exited": True}
        for pid in running:
            if info := stat(pid):
                used += info[1] - last.get(pid, info[1])
                last[pid] = info[1]
            kb = pss_kb(pid)
            if kb is None:
                unreadable.add(pid)
                continue
            total += kb
            label = read(pid, "comm").strip()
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
    result = measure(variant, seconds, os.sysconf("SC_CLK_TCK"), os.cpu_count())
    if result is None:
        sys.exit(f"EdgeMon {variant} is not running.")
    if result.get("exited"):
        sys.exit(f"EdgeMon {variant} closed during the measurement. No result; start it and try again.")
    report(variant, result)


if __name__ == "__main__":
    main()
