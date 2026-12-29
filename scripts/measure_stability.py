#!/usr/bin/python3
"""Mede navegação repetida e repouso do Clodagy em um display X11 de testes."""

import argparse
from contextlib import contextmanager
import hashlib
import json
import math
import os
import signal
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

from PIL import ImageGrab

from linux_metrics import clock, counters
from validate_navigation import ROOT, x


PROJECTS = 24
TASKS_PER_PROJECT = 30
TURNS_PER_TASK = 12
INPUT_INTERVAL = 0.65
SAMPLE_INTERVAL = 2
WINDOW = (1130, 740)
BODY = (304, 155, 1050, 510)
# Center of each dashboard tab at WINDOW with the system title bar.
REPORTS_TAB = (190, 129)
OVERVIEW_TAB = (86, 129)
UI_TIMEOUT = 3


def usage(multiplier):
    return dict(
        tokens=dict(
            input=680 * multiplier,
            cache_read=240 * multiplier,
            cache_write=12 * multiplier,
            output=105 * multiplier,
        ),
        searches=multiplier,
        usd_micros=980 * multiplier,
        subscription=False,
        partial=False,
    )


def fixture(base):
    config = base / "config"
    runtime = base / "runtime"
    config.mkdir()
    runtime.mkdir(mode=0o700)
    projects = []
    now = int(time.time())
    for project_index in range(PROJECTS):
        work = base / f"Projeto sintético {project_index + 1:02}"
        work.mkdir()
        tasks = {}
        first = project_index * TASKS_PER_PROJECT + 1
        for task_id in range(first, first + TASKS_PER_PROJECT):
            messages, turns = [], []
            timestamp = now - (task_id % 42 + 1) * 86400
            for index in range(TURNS_PER_TASK):
                number = index + 1
                sent_at = timestamp + index * 120
                messages.extend(
                    [
                        dict(
                            author="Você",
                            sent_at=sent_at,
                            text=f"Confira a etapa {number} da tarefa de teste {task_id}.",
                        ),
                        dict(
                            author="Codex CLI",
                            sent_at=sent_at + 2,
                            reply_duration_ms=2000,
                            text=f"### Etapa {number}\n\nRevisei o resultado sintético e conferi a saída esperada.",
                        ),
                    ]
                )
                turns.append(
                    dict(
                        epoch=1,
                        key=f"turn-{number}",
                        number=number,
                        label=f"Etapa de teste {number}",
                        agent="Codex CLI",
                        time=(sent_at + 2) * 1000,
                        total=usage(1),
                    )
                )
            tasks[str(task_id)] = dict(
                name=f"Tarefa de teste {task_id:03}",
                agent="codex",
                tool="Codex CLI",
                finished=task_id % 3 == 0,
                chat=dict(
                    agent="codex",
                    caption="Codex CLI",
                    outcome="Completed",
                    messages=messages,
                    meter=dict(
                        epoch=1,
                        serial=TURNS_PER_TASK,
                        total=usage(TURNS_PER_TASK),
                        turns=turns,
                        agents=[["Codex CLI", usage(TURNS_PER_TASK)]],
                    ),
                ),
            )
        projects.append(
            dict(
                dir=str(work),
                sessions=tasks,
                dock=[{"Tabs": {"ids": [first, first + 1], "selected": 0}}, 1],
            )
        )
    (config / "workspace.json").write_text(
        json.dumps(
            dict(
                version=3,
                current=0,
                next=PROJECTS * TASKS_PER_PROJECT + 1,
                selected_agent="codex",
                projects=projects,
            )
        ),
        encoding="utf-8",
    )
    return Path(projects[0]["dir"]), config, runtime


def snapshot(pid, origin, phase, visits, previous):
    pss, _, ticks = counters(pid)
    proc = Path(f"/proc/{pid}")
    values = dict(
        line.split(":", 1)
        for line in (proc / "status").read_text().splitlines()
        if ":" in line
    )
    now = time.monotonic() - origin
    return dict(
        seconds=now,
        phase=phase,
        visits=dict(visits),
        cpu_ticks=ticks,
        cpu_pct=(
            round(
                100
                * (ticks - previous["cpu_ticks"])
                / clock
                / (now - previous["seconds"]),
                2,
            )
            if previous
            else None
        ),
        pss_mib=round(pss, 3),
        rss_mib=round(int(values["VmRSS"].split()[0]) / 1024, 3),
        fds=len(list((proc / "fd").iterdir())),
        threads=int(values["Threads"]),
    )


def navigate(window, page):
    if page == "tasks":
        x("key", "--clearmodifiers", "Escape")
    elif page == "dashboard":
        x("key", "--clearmodifiers", "ctrl+alt+1")
    else:
        x(
            "mousemove",
            "--window",
            window,
            *(REPORTS_TAB if page == "reports" else OVERVIEW_TAB),
        )
        time.sleep(0.05)
        x("mousedown", 1, "mouseup", 1)


def wait_frame(app, display, page, previous=None, expected=None):
    start = time.monotonic()
    last = None
    while time.monotonic() - start < UI_TIMEOUT:
        if app.poll() is not None:
            raise RuntimeError(
                f"O Clodagy saiu durante a navegação ({app.returncode})."
            )
        frame = hashlib.sha256(
            ImageGrab.grab(bbox=BODY, xdisplay=display).tobytes()
        ).digest()
        if expected is not None and frame == expected:
            return frame
        if expected is None and frame != previous and frame == last:
            return frame
        last = frame
        time.sleep(0.035)
    raise TimeoutError(f"A área de conteúdo de {page} não atingiu o quadro esperado.")


def summaries(rows):
    first, last = rows[0], rows[-1]
    elapsed = last["seconds"] - first["seconds"]
    return dict(
        seconds=round(elapsed, 3),
        cpu_pct=round(
            100 * (last["cpu_ticks"] - first["cpu_ticks"]) / clock / elapsed, 2
        ),
        resources={
            metric: dict(
                first=first[metric],
                last=last[metric],
                low=min(row[metric] for row in rows),
                high=max(row[metric] for row in rows),
            )
            for metric in ("pss_mib", "rss_mib", "fds", "threads")
        },
    )


def measure(app, display, seconds, idle_seconds, report, out):
    window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
    x("windowmove", window, 0, 0, "windowsize", window, *WINDOW, "windowfocus", window)
    x("mousemove", "--window", window, 1090, 680)
    time.sleep(2)
    signatures = {"tasks": wait_frame(app, display, "tasks")}
    for page, previous in (("dashboard", "tasks"), ("reports", "dashboard")):
        navigate(window, page)
        signatures[page] = wait_frame(app, display, page, previous=signatures[previous])
    if len(set(signatures.values())) != 3:
        raise RuntimeError(
            "As áreas de conteúdo de tarefas, painel e relatórios devem ser distintas."
        )

    path = (
        ("overview_tab", "dashboard"),
        ("tasks", "tasks"),
        ("dashboard", "dashboard"),
        ("reports", "reports"),
    )
    visits = dict.fromkeys(signatures, 0)

    def transition(control, page):
        started = time.monotonic()
        navigate(window, control)
        wait_frame(app, display, page, expected=signatures[page])
        return round((time.monotonic() - started) * 1000, 2)

    for _ in range(3):
        for control, page in path:
            transition(control, page)
    transition("overview_tab", "dashboard")
    transition("tasks", "tasks")
    x("mousemove", "--window", window, 1090, 680)
    time.sleep(0.5)
    origin = time.monotonic()

    next_checkpoint = 0

    def sample(phase):
        nonlocal next_checkpoint
        previous = report["samples"][-1] if report["samples"] else None
        row = snapshot(
            app.pid,
            origin,
            phase,
            visits,
            previous if previous and previous["phase"] == phase else None,
        )
        report["samples"].append(row)
        if (
            not previous
            or previous["phase"] != phase
            or row["seconds"] >= next_checkpoint
        ):
            # Keep an interrupted run distinguishable from a finished measurement.
            # Only rewrite a bounded-size summary while the test is running.
            save_report(
                out,
                dict(
                    status="running",
                    last_sample=row,
                    phases=report["phases"],
                    requested_navigation_seconds=seconds,
                    requested_idle_seconds=idle_seconds,
                ),
            )
            next_checkpoint = row["seconds"] + 30
        return row

    def idle(phase):
        start = sample(phase)
        deadline = origin + start["seconds"] + idle_seconds
        while True:
            time.sleep(max(0, min(SAMPLE_INTERVAL, deadline - time.monotonic())))
            end = sample(phase)
            if end["seconds"] >= deadline - origin:
                break
        report["phases"][phase] = summaries(
            [row for row in report["samples"] if row["phase"] == phase]
        )

    idle("initial_idle")
    start = sample("navigation")
    next_sample = start["seconds"] + SAMPLE_INTERVAL
    end = start["seconds"] + seconds
    index = 2  # Start on the dashboard after the initial idle on the tasks page.
    while time.monotonic() - origin < end:
        started = time.monotonic()
        control, page = path[index]
        elapsed = transition(control, page)
        visits[page] += 1
        report["transitions"].append(
            dict(seconds=started - origin, page=page, latency_ms=elapsed)
        )
        index = (index + 1) % len(path)
        now = time.monotonic() - origin
        if now >= next_sample:
            sample("navigation")
            next_sample += SAMPLE_INTERVAL
        time.sleep(
            max(0, min(started + INPUT_INTERVAL, origin + end) - time.monotonic())
        )
    sample("navigation")
    report["phases"]["navigation"] = summaries(
        [row for row in report["samples"] if row["phase"] == "navigation"]
    )

    if index == 0:
        transition("overview_tab", "dashboard")
    if index != 2:
        transition("tasks", "tasks")
    x("mousemove", "--window", window, 1090, 680)
    time.sleep(0.5)
    idle("final_idle")
    report["visits"] = visits
    latencies = sorted(row["latency_ms"] for row in report["transitions"])
    report["navigation_latency_ms"] = dict(
        p50=statistics.median(latencies),
        p95=latencies[math.ceil(len(latencies) * 0.95) - 1],
        max=latencies[-1],
    )


def save_report(path, report):
    with tempfile.TemporaryDirectory(dir=path.parent) as directory:
        tmp = Path(directory) / "report.json"
        tmp.write_text(
            json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
        tmp.replace(path)


@contextmanager
def isolated_app(base, binary, work, config, runtime):
    env = {
        key: os.environ[key]
        for key in ("DISPLAY", "XAUTHORITY", "LD_LIBRARY_PATH")
        if key in os.environ
    }
    env.update(
        HOME=str(base),
        PATH="/usr/bin:/bin",
        LANG="C.UTF-8",
        TZ="UTC",
        XDG_CONFIG_HOME=str(config),
        CLODAGY_CONFIG_DIR=str(config),
        XDG_RUNTIME_DIR=str(runtime),
        CLODAGY_AI_MEMORY=str(base / "absent"),
        LIBGL_ALWAYS_SOFTWARE="1",
        LP_NUM_THREADS=os.getenv("LP_NUM_THREADS", "2"),
    )
    app = subprocess.Popen([binary, "--barra-do-sistema", work], cwd=work, env=env)
    try:
        yield app
    finally:
        if app.poll() is None:
            app.terminate()
            try:
                app.wait(timeout=6)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument(
        "--seconds", type=float, default=180, help="Tempo de navegação medida."
    )
    parser.add_argument(
        "--idle-seconds", type=float, default=10, help="Duração de cada repouso."
    )
    args = parser.parse_args()
    if not all(
        math.isfinite(value) and value > 0
        for value in (args.seconds, args.idle_seconds)
    ):
        parser.error("As durações devem ser positivas e finitas.")
    if "DISPLAY" not in os.environ:
        parser.error("Execute com xvfb-run ou em um display X11 isolado de testes.")

    binary = args.binary.resolve(strict=True)
    report = dict(
        status="running",
        binary=str(binary),
        window=list(WINDOW),
        pid_scope="clodagy_only",
        requested_navigation_seconds=args.seconds,
        requested_idle_seconds=args.idle_seconds,
        tick_rate_hz=clock,
        sample_interval_seconds=SAMPLE_INTERVAL,
        input_interval_seconds=INPUT_INTERVAL,
        fixture=dict(
            projects=PROJECTS,
            tasks=PROJECTS * TASKS_PER_PROJECT,
            messages=PROJECTS * TASKS_PER_PROJECT * TURNS_PER_TASK * 2,
            usage_turns=PROJECTS * TASKS_PER_PROJECT * TURNS_PER_TASK,
        ),
        phases={},
        samples=[],
        transitions=[],
    )

    def stop(signum, _frame):
        raise SystemExit(128 + signum)

    signal.signal(signal.SIGTERM, stop)
    save_report(args.out, report)
    with tempfile.TemporaryDirectory(prefix="clodagy-stability-") as directory:
        base = Path(directory)
        work, config, runtime = fixture(base)
        with isolated_app(base, binary, work, config, runtime) as app:
            report["software_gl_threads"] = os.getenv("LP_NUM_THREADS", "2")
            try:
                measure(
                    app,
                    os.environ["DISPLAY"],
                    args.seconds,
                    args.idle_seconds,
                    report,
                    args.out,
                )
                report["status"] = "completed"
            except (SystemExit, KeyboardInterrupt):
                report["status"] = "interrupted"
                raise
            except Exception as exc:
                report["status"] = "failed"
                report["error"] = str(exc)
                if isinstance(exc, TimeoutError):
                    ImageGrab.grab(
                        bbox=(0, 0, *WINDOW), xdisplay=os.environ["DISPLAY"]
                    ).save(args.out.with_suffix(".timeout.png"))
                raise
            finally:
                save_report(args.out, report)
    print(
        json.dumps(
            dict(
                fases=report["phases"],
                visitas=report["visits"],
                latencia_ms=report["navigation_latency_ms"],
            ),
            ensure_ascii=False,
        )
    )


if __name__ == "__main__":
    main()
