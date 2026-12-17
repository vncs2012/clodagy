"""Linux PSS and CPU counters for the Clodagy process tree."""

import os
import time
from pathlib import Path

clock = os.sysconf("SC_CLK_TCK")


def children(pid):
    tasks = Path(f"/proc/{pid}/task")
    result = set()
    try:
        for task in tasks.iterdir():
            try:
                result.update(map(int, (task / "children").read_text().split()))
            except FileNotFoundError:
                pass
    except FileNotFoundError:
        pass
    return result


def counters(pid):
    pss = int(
        next(
            line.split()[1]
            for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines()
            if line.startswith("Pss:")
        )
    )
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return pss / 1024, (pid, int(fields[19])), int(fields[11]) + int(fields[12])


def descendants(roots):
    found = set()
    frontier = set(roots)
    while frontier:
        found.update(frontier)
        frontier = set().union(*(children(p) for p in frontier)) - found
    return found


def observe(app_pid):
    helpers = children(app_pid)
    memory_roots = set()
    for child in helpers:
        try:
            argv = Path(f"/proc/{child}/cmdline").read_bytes().split(b"\0")
            if argv[1:2] == [b"--data-dir"] and b"serve" in argv:
                memory_roots.add(child)
        except (FileNotFoundError, ProcessLookupError):
            pass
    helpers -= memory_roots
    app = {app_pid} | helpers
    agents = descendants(set().union(*(children(p) for p in helpers)))

    def total(group):
        pss, ticks = 0, {}
        for p in group:
            try:
                m, identity, t = counters(p)
                pss += m
                ticks[identity] = t
            except (ProcessLookupError, FileNotFoundError, StopIteration):
                pass
        return pss, ticks

    return total(app), total(agents), total(descendants(memory_roots))


def measure(report, name, pid, count, seconds=2.0):
    begin = time.monotonic()
    samples = []
    while True:
        samples.append(observe(pid))
        if time.monotonic() - begin >= seconds:
            break
        time.sleep(0.2)
    elapsed = time.monotonic() - begin
    row = {"scenario": name, "sessions": count, "seconds": round(elapsed, 2)}
    for i, name in enumerate(["app", "cli", "ai_memory"]):
        row[name + "_pss_mib"] = round(max(s[i][0] for s in samples), 2)
        # Sum per-process deltas. A short-lived child leaving the sample
        # must not subtract its already observed ticks from the cohort.
        ticks = 0
        for previous, current in zip(samples, samples[1:]):
            old = previous[i][1]
            ticks += sum(
                value - old.get(identity, 0)
                for identity, value in current[i][1].items()
            )
        row[name + "_cpu_pct"] = round(100 * ticks / clock / elapsed, 2)
    row["total_pss_mib"] = round(max(sum(group[0] for group in s) for s in samples), 2)
    row["total_cpu_pct"] = round(
        sum(row[key + "_cpu_pct"] for key in ("app", "cli", "ai_memory")), 2
    )
    report.append(row)
    print(row, flush=True)
