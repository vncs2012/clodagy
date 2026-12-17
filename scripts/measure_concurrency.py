#!/usr/bin/python3
"""Mede quatro conversas com CLIs sintéticas em X11, em duas rodadas no mesmo processo."""

import argparse
import ctypes
import errno
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import statistics
import subprocess
import sys
import tempfile
import time

from linux_metrics import children, clock, counters, descendants

PROVIDERS = ("codex", "agy", "claude", "opencode")
CHUNK = "Resposta simulada para obter medidas de desempenho. "
INTERVAL = 0.125
TASKS = (
    "Cedro",
    "Jacaranda",
    "Manaca",
    "Paineira",
    "Ipe",
    "Quaresmeira",
    "Peroba",
    "Sapucaia",
)


def record(path, data):
    temp = path.with_suffix(".tmp")
    temp.write_text(json.dumps(data), encoding="utf-8")
    temp.replace(path)


def fixture(provider):
    if "--version" in sys.argv:
        print(f"{provider} 0.0.1")
        return
    if "--help" in sys.argv:
        print(
            {
                "codex": "app-server  Protocolo de teste",
                "agy": "acp  Protocolo de teste",
            }.get(provider, "CLI de teste")
        )
        return
    assert provider in ("codex", "agy"), provider
    cwd = Path.cwd()
    assert cwd.parent == Path(os.environ["CLODAGY_TEST_ROOT"]) and cwd.name in TASKS
    session = f"synthetic-{provider}-{os.getpid()}"

    def send(**frame):
        print(json.dumps(dict(jsonrpc="2.0", **frame)), flush=True)

    def chunk(text):
        if provider == "codex":
            send(
                method="item/agentMessage/delta",
                params=dict(threadId=session, turnId="t", itemId="i", delta=text),
            )
        else:
            send(
                method="session/update",
                params=dict(
                    sessionId=session,
                    update=dict(
                        sessionUpdate="agent_message_chunk",
                        content=dict(type="text", text=text),
                    ),
                ),
            )

    for line in sys.stdin:
        frame = json.loads(line)
        method, ident = frame.get("method"), frame.get("id")
        if method == "initialize":
            send(id=ident, result=dict(protocolVersion=1))
        elif method == "model/list":
            send(id=ident, result=dict(data=[], nextCursor=None))
        elif method == "thread/start":
            send(id=ident, result=dict(thread=dict(id=session)))
        elif method == "session/new":
            send(id=ident, result=dict(sessionId=session))
        elif method in ("turn/start", "session/prompt"):
            params = frame["params"]
            text = params["input" if provider == "codex" else "prompt"][0]["text"]
            assert text == "MEDIR " + cwd.name, text
            if provider == "codex":
                send(id=ident, result=dict(turn=dict(id="t", status="inProgress")))
                send(
                    method="turn/started",
                    params=dict(threadId=session, turn=dict(id="t")),
                )
            record(
                cwd / "arrived.json",
                dict(pid=os.getpid(), provider=provider, session=session),
            )
            release = cwd / "release"
            deadline = time.monotonic() + 600
            chunks = 0
            while not release.exists():
                if time.monotonic() > deadline:
                    raise TimeoutError(
                        "A conversa simulada passou do limite de segurança."
                    )
                chunk(CHUNK)
                chunks += 1
                time.sleep(INTERVAL)
            answer = f"RESULTADO-{cwd.name}-{chunks}"
            if provider == "codex":
                send(
                    method="item/completed",
                    params=dict(
                        threadId=session,
                        item=dict(id="i", type="agentMessage", text=answer),
                    ),
                )
                send(
                    method="turn/completed",
                    params=dict(
                        threadId=session, turn=dict(id="t", status="completed")
                    ),
                )
            else:
                chunk(answer)
                send(id=ident, result=dict(stopReason="end_turn"))
            record(cwd / "finished.json", dict(chunks=chunks, answer=answer))


class ArgComparison(ctypes.Structure):
    _fields_ = [
        ("arg", ctypes.c_uint),
        ("op", ctypes.c_int),
        ("datum_a", ctypes.c_uint64),
        ("datum_b", ctypes.c_uint64),
    ]


def network_guard():
    """Bloqueia sockets IPv4 e IPv6 no app e descendentes, mantendo o socket Unix do X11."""
    lib = ctypes.CDLL("libseccomp.so.2")
    lib.seccomp_init.argtypes = [ctypes.c_uint32]
    lib.seccomp_init.restype = ctypes.c_void_p
    lib.seccomp_rule_add_array.argtypes = [
        ctypes.c_void_p,
        ctypes.c_uint32,
        ctypes.c_int,
        ctypes.c_uint,
        ctypes.POINTER(ArgComparison),
    ]
    lib.seccomp_syscall_resolve_name.argtypes = [ctypes.c_char_p]
    lib.seccomp_load.argtypes = [ctypes.c_void_p]
    lib.seccomp_release.argtypes = [ctypes.c_void_p]

    def install():
        context = lib.seccomp_init(0x7FFF0000)  # SCMP_ACT_ALLOW
        if not context:
            raise RuntimeError("Falha ao iniciar o filtro seccomp.")
        try:
            action = 0x00050000 | errno.EPERM  # SCMP_ACT_ERRNO
            syscall = lib.seccomp_syscall_resolve_name(b"socket")
            for family in (socket.AF_INET, socket.AF_INET6):
                comparison = ArgComparison(0, 4, family, 0)  # SCMP_CMP_EQ
                if lib.seccomp_rule_add_array(
                    context, action, syscall, 1, ctypes.byref(comparison)
                ):
                    raise RuntimeError("Falha ao preparar o bloqueio de rede.")
            if lib.seccomp_load(context):
                raise RuntimeError("Falha ao aplicar o bloqueio de rede.")
        finally:
            lib.seccomp_release(context)

    return install


def process(pid):
    mem, identity, ticks = counters(pid)
    proc = Path(f"/proc/{pid}")
    status = dict(
        line.split(":", 1)
        for line in (proc / "status").read_text().splitlines()
        if ":" in line
    )
    return dict(
        pid=pid,
        identity=identity,
        ticks=ticks,
        pss_mib=mem,
        rss_mib=int(status["VmRSS"].split()[0]) / 1024,
        fds=len(list((proc / "fd").iterdir())),
        threads=int(status["Threads"]),
    )


def group(pids):
    result = []
    for pid in sorted(pids):
        try:
            result.append(process(pid))
        except (FileNotFoundError, ProcessLookupError, StopIteration, KeyError):
            continue
    return result


def summarize(rows):
    duration = rows[-1]["seconds"] - rows[0]["seconds"]
    output = dict(seconds=round(duration, 3), groups={})
    for name in ("app", "cli", "helpers"):
        groups = [row[name] for row in rows]
        ticks = 0
        for previous, current in zip(groups, groups[1:]):
            old = {tuple(p["identity"]): p["ticks"] for p in previous}
            ticks += sum(p["ticks"] - old.get(tuple(p["identity"]), 0) for p in current)
        metrics = dict(cpu_pct=round(100 * ticks / duration / clock, 3))
        for metric in ("pss_mib", "rss_mib", "fds", "threads"):
            vals = [sum(p[metric] for p in members) for members in groups]
            metrics[metric] = dict(
                min=round(min(vals), 3),
                median=round(statistics.median(vals), 3),
                max=round(max(vals), 3),
                end=round(vals[-1], 3),
            )
        metrics["pids_end"] = [p["pid"] for p in groups[-1]]
        output["groups"][name] = metrics
    return output


def measure(base, args, samples, diagnostic):
    from PIL import ImageGrab
    from validate_chat import dialog_button_position, wait
    from validate_navigation import click, key, project, x

    config, bins, runtime = [base / name for name in ("config", "bin", "runtime")]
    for directory in (config, bins, runtime):
        directory.mkdir(mode=0o700)
    for provider in PROVIDERS:
        (bins / provider).symlink_to(Path(__file__).resolve())
    titles = ("Repouso", *TASKS)
    projects = [
        project(base, name, index, name) for index, name in enumerate(titles, 1)
    ]
    for index, item in enumerate(projects[1:], 1):
        # Load the exact draft before opening each project. Typing into the
        # compositor while another conversation streams can lose focus.
        session = item["sessions"][str(index + 1)]
        session["draft"] = "MEDIR " + titles[index]
        if index % 2 == 0:
            session.update(
                agent="agy",
                tool="Antigravity CLI",
                chat=dict(agent="agy", caption="Antigravity CLI", messages=[]),
            )
    workspace_file = config / "workspace.json"
    record(
        workspace_file,
        dict(
            version=3,
            current=0,
            next=len(projects) + 1,
            light=False,
            selected_agent="codex",
            projects=projects,
        ),
    )
    graphics = (
        "DISPLAY",
        "XAUTHORITY",
        "LD_LIBRARY_PATH",
        "LIBGL_ALWAYS_SOFTWARE",
        "LP_NUM_THREADS",
    )
    env = {name: os.environ[name] for name in graphics if name in os.environ}
    env.update(
        HOME=str(base),
        XDG_CONFIG_HOME=str(config),
        CLODAGY_CONFIG_DIR=str(config),
        CLODAGY_TEST_ROOT=str(base),
        XDG_RUNTIME_DIR=str(runtime),
        PATH=str(bins),
        LANG="C.UTF-8",
        PYTHONDONTWRITEBYTECODE="1",
        PYTHONPATH=str(Path(__file__).parent),
    )
    app = subprocess.Popen([args.binary], cwd=base, env=env, preexec_fn=network_guard())
    begin = time.monotonic()
    cli_pids = set()
    summaries = {}
    evidence = {}

    def workspace():
        return json.loads(workspace_file.read_text(encoding="utf-8"))

    def read_event(name, kind):
        path = base / name / f"{kind}.json"
        if path.is_file():
            return json.loads(path.read_text(encoding="utf-8"))

    def select(title):
        if workspace()["current"] == titles.index(title):
            return
        key("ctrl+alt+k")
        x("type", title)
        key("Return")
        wait(lambda: workspace()["current"] == titles.index(title))

    def take(phase, duration, expected=()):
        rows = []
        start = time.monotonic()
        while True:
            if app.poll() is not None:
                raise RuntimeError(
                    f"O Clodagy saiu durante {phase} ({app.returncode})."
                )
            family = descendants(children(app.pid))
            row = dict(
                phase=phase,
                seconds=time.monotonic() - begin,
                app=group({app.pid}),
                cli=group(family & cli_pids),
                helpers=group(family - cli_pids),
            )
            if expected and not set(expected) <= {p["pid"] for p in row["cli"]}:
                raise AssertionError(f"Um subprocesso esperado saiu durante {phase}.")
            samples.write(json.dumps(row) + "\n")
            samples.flush()
            rows.append(row)
            if time.monotonic() - start >= duration:
                break
            time.sleep(args.sample)
        summaries[phase] = summarize(rows)
        print(json.dumps({phase: summaries[phase]}), flush=True)

    def completion(names):
        saved = workspace()
        for name in names:
            index = titles.index(name)
            history = saved["projects"][index]["sessions"][str(index + 1)]["chat"]
            result = read_event(name, "finished")
            if not result or history.get("outcome") != "Completed":
                return False
            if not history["messages"][-1]["text"].endswith(result["answer"]):
                return False
        return True

    def exited(pid):
        return not Path(f"/proc/{pid}").exists()

    try:
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[
            0
        ]
        x(
            "windowmove",
            window,
            0,
            0,
            "windowsize",
            window,
            1130,
            740,
            "windowfocus",
            window,
        )
        x("mousemove", 1138, 746)
        time.sleep(3)
        take("idle_initial", args.idle)
        for round_number, offset in enumerate((0, 4), 1):
            names = TASKS[offset : offset + 4]
            arrivals = {}
            for name in names:
                select(name)
                click(854, 664)  # Enviar o rascunho desta conversa.
                arrivals[name] = wait(lambda: read_event(name, "arrived"))
            running = set(item["pid"] for item in arrivals.values())
            assert len(running) == 4 and not (running & cli_pids), arrivals
            assert sorted(item["provider"] for item in arrivals.values()) == [
                "agy",
                "agy",
                "codex",
                "codex",
            ]
            cli_pids.update(running)
            x("mousemove", 1138, 746)
            take(f"active_{round_number}", args.active, running)
            for name in names:
                (base / name / "release").touch()
            wait(lambda: completion(names), 20)
            evidence[f"round_{round_number}"] = {
                name: {**arrivals[name], **read_event(name, "finished")}
                for name in names
            }
            assert all(
                result["chunks"] >= args.active * 0.75 / INTERVAL
                for result in evidence[f"round_{round_number}"].values()
            ), evidence[f"round_{round_number}"]
            select("Repouso")
            x("mousemove", 1138, 746)
            take(f"idle_after_{round_number}", args.idle)
        closed = {}
        for name in TASKS[:4]:
            select(name)
            pid = evidence["round_1"][name]["pid"]
            parent = next((p for p in children(app.pid) if pid in children(p)), None)
            key("ctrl+alt+w")
            click(
                *wait(
                    lambda: dialog_button_position(
                        destructive=True, display=env["DISPLAY"]
                    )
                )
            )
            wait(lambda: exited(pid) and (parent is None or exited(parent)))
            assert completion((name,)), name
            closed[name] = dict(cli_pid=pid, helper_pid=parent)
        select("Repouso")
        x("mousemove", 1138, 746)
        take("idle_after_closing_four_tabs", args.idle)

        remaining = descendants(children(app.pid))
        key("ctrl+alt+q")
        click(
            *wait(
                lambda: dialog_button_position(destructive=True, display=env["DISPLAY"])
            )
        )
        returncode = app.wait(timeout=10)
        assert returncode == 0, returncode
        wait(lambda: all(exited(pid) for pid in remaining))
        with args.binary.open("rb") as executable:
            checksum = hashlib.file_digest(executable, "sha256").hexdigest()
        return dict(
            app_pid=app.pid,
            app_sha256=checksum,
            max_updates_per_process_per_second=1 / INTERVAL,
            phases=summaries,
            tasks=evidence,
            closed_tabs=closed,
            shutdown=dict(returncode=returncode, descendants_exited=sorted(remaining)),
        )
    except Exception:
        ImageGrab.grab(xdisplay=env["DISPLAY"]).save(diagnostic)
        raise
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
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--active", type=float, default=60)
    parser.add_argument("--idle", type=float, default=30)
    parser.add_argument("--sample", type=float, default=1)
    args = parser.parse_args()
    args.binary = args.binary.resolve()
    if not os.access(args.binary, os.X_OK):
        parser.error(f"Binário indisponível: {args.binary}")
    if not os.environ.get("DISPLAY") or not shutil.which("xdotool"):
        parser.error("Execute com xvfb-run, xdotool e Pillow.")
    if not (0 < args.sample <= min(args.active, args.idle) and args.active < 550):
        parser.error("Intervalos inválidos para a amostragem.")
    args.output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-medicao-") as temp:
        with (args.output / "samples.jsonl").open("w", encoding="utf-8") as samples:
            result = measure(Path(temp), args, samples, args.output / "failure.png")
    record(args.output / "summary.json", result)


if __name__ == "__main__":
    executable = Path(sys.argv[0]).name
    if executable in PROVIDERS:
        fixture(executable)
    else:
        main()
