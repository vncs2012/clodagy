#!/usr/bin/python3
"""Valida equipes concorrentes com Codex e ACP simulados em um X11 de testes.

xvfb-run -a -s '-screen 0 1280x1024x24 -nolisten tcp' scripts/validate_concurrency.py
"""

import argparse
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time

from validate_chat import dialog_button_position, wait

ROOT = Path(__file__).resolve().parents[1]
PROVIDERS = {"turn/start": "codex", "session/prompt": "agy"}
STEPS = (
    ("Implementação", "BASE-A", "codex", []),
    ("Revisão", "BASE-B", "agy", []),
    ("Testes", "DEPENDENTE-A", "agy", [0]),
    ("Entrega", "DEPENDENTE-B", "codex", [1]),
)
PROJECTS = ("Oficina", "Loja")
FAILURE = "Falha simulada da Oficina"


def write_record(path, **record):
    temporary = path.with_suffix(".tmp")
    temporary.write_text(json.dumps(record), encoding="utf-8")
    temporary.replace(path)


def fixture(provider):
    if "--version" in sys.argv:
        print(f"{provider} 0.0.1")
        return
    if "--help" in sys.argv:
        print({"codex": "app-server  Protocolo de teste", "agy": "acp  Protocolo de teste"}.get(provider, "CLI de teste"))
        return
    assert provider in PROVIDERS.values(), f"CLI inesperada: {provider}"

    def send(**frame):
        print(json.dumps({"jsonrpc": "2.0", **frame}), flush=True)

    directory = Path.cwd()
    assert directory.parent == Path(os.environ["CLODAGY_TEST_ROOT"]), directory
    assert directory.name in PROJECTS, directory
    pid = os.getpid()
    session = f"fixture-{provider}-{pid}"
    requests = 0
    for line in sys.stdin:
        frame = json.loads(line)
        method, ident = frame.get("method"), frame.get("id")
        params = frame.get("params", {})
        if method == "initialize":
            send(id=ident, result={"protocolVersion": 1})
        elif method in ("thread/start", "session/new"):
            assert Path(params["cwd"]) == directory
            result = {"thread": {"id": session}} if provider == "codex" else {"sessionId": session}
            send(id=ident, result=result)
        elif method in PROVIDERS:
            assert PROVIDERS[method] == provider and requests == 0
            requests += 1
            key = "input" if provider == "codex" else "prompt"
            prompt = params[key][0]["text"]
            step = prompt.splitlines()[0]
            assert any(step == code and provider == cli for _, code, cli, _ in STEPS), step
            if provider == "codex":
                assert params["threadId"] == session
                send(id=ident, result={"turn": {"id": "t", "status": "inProgress"}})
            else:
                assert params["sessionId"] == session
            write_record(directory / f"{step}.arrived", pid=pid, provider=provider,
                         cwd=str(directory), session=session, prompt=prompt, time=time.monotonic_ns())
            failed = directory.name == "Oficina" and step == "BASE-A"
            if failed and os.environ.get("CLODAGY_TEST_STALL") == "1":
                # Apenas o simulador deste turno fica incapaz de responder ao cancelamento.
                signal.raise_signal(signal.SIGSTOP)
            if step.startswith("BASE"):
                wait(lambda: (directory / f"{step}.release").is_file(), 40)
            answer = f"RESULTADO-{directory.name}-{step}"
            write_record(directory / f"{step}.finished", time=time.monotonic_ns(),
                         error=FAILURE if failed else None)
            if provider == "codex":
                if not failed:
                    send(method="item/completed", params={"threadId": session, "item": {
                        "type": "agentMessage", "text": answer}})
                turn = {"status": "failed", "error": {"message": FAILURE}} if failed else {"status": "completed"}
                send(method="turn/completed", params={"threadId": session, "turn": turn})
            else:
                send(method="session/update", params={"sessionId": session, "update": {
                    "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": answer}}})
                send(id=ident, result={"stopReason": "end_turn"})


def validate(base, binary, screenshot, case):
    from PIL import ImageGrab
    from validate_navigation import click, key, project, x

    config = base / "config"
    config.mkdir()
    bins = base / "bin"
    bins.mkdir()
    for cli in ("codex", "agy", "claude", "opencode"):
        (bins / cli).symlink_to(Path(__file__).resolve())

    goals = ("Cadastrar cliente", "Conferir pagamento")
    projects = [project(base, name, i, goal)
                for i, (name, goal) in enumerate(zip(PROJECTS, goals), 1)]
    directories = [Path(item["dir"]) for item in projects]
    config_file = config / "workspace.json"
    config_file.write_text(json.dumps({
        "version": 3, "current": 0, "next": 3, "light": False, "selected_agent": "codex",
        "projects": projects,
        "teams": [{
            "name": "Equipes simultâneas",
            "pipeline_goal": "Validar {{objetivo}}.",
            "steps": [dict(role=role, instruction=code, agent=cli, after=after)
                      for role, code, cli, after in STEPS],
        }],
    }), encoding="utf-8")

    graphics = ("DISPLAY", "XAUTHORITY", "LD_LIBRARY_PATH", "XDG_RUNTIME_DIR",
                "LIBGL_ALWAYS_SOFTWARE", "LP_NUM_THREADS")
    env = {name: os.environ[name] for name in graphics if name in os.environ}
    env.update(HOME=str(base), XDG_CONFIG_HOME=str(config), CLODAGY_CONFIG_DIR=str(config),
               CLODAGY_TEST_ROOT=str(base), PATH=str(bins), LANG="C.UTF-8", PYTHONDONTWRITEBYTECODE="1")
    interrupt = case in ("interrupt", "stalled")
    if case == "stalled":
        env["CLODAGY_TEST_STALL"] = "1"

    def workspace():
        return json.loads(config_file.read_text(encoding="utf-8"))

    def states(index):
        run = workspace()["projects"][index].get("team_run")
        return [step["state"] for step in run["steps"]] if run else []

    def record(directory, code, event="arrived"):
        path = directory / f"{code}.{event}"
        return json.loads(path.read_text(encoding="utf-8")) if path.is_file() else None

    def primary_button():
        left, top = 80, 300
        screen = ImageGrab.grab(bbox=(left, top, 515, 865), xdisplay=env["DISPLAY"]).convert("RGB")
        pixels = screen.load()
        accent = (118, 225, 205)
        for y in range(0, screen.height - 16, 2):
            for offset in range(0, screen.width - 40, 4):
                if all(pixels[offset + dx, y] == accent and pixels[offset + dx, y + 4] == accent
                       for dx in range(0, 41, 4)):
                    return left + offset + 20, top + y + 14
        return None

    def start_team(index):
        key("ctrl+alt+e")
        click(290, 76)  # Biblioteca
        review_x, review_y = wait(primary_button)
        click(review_x + 20, review_y - 32)
        x("type", goals[index])
        click(review_x, review_y)
        start_x, start_y = wait(primary_button)
        assert (start_x, start_y) != (review_x, review_y), "A revisão da equipe não abriu."
        click(start_x - 18, start_y - 55)  # Compartilhar respostas das dependências.
        click(start_x, start_y)
        wait(lambda: states(index) == ["Running", "Running", "Waiting", "Waiting"])
        assert workspace()["projects"][index]["team_run"]["share"], "A opção de compartilhar não foi habilitada."

    def search_task(query):
        key("ctrl+alt+k")
        x("type", query)
        key("Return")

    app = subprocess.Popen([binary], cwd=base, env=env)
    try:
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", window, 0, 0, "windowsize", window, 1140, 900, "windowfocus", window)
        time.sleep(1.2)
        start_team(0)
        search_task(goals[1])
        wait(lambda: workspace()["current"] == 1)
        start_team(1)

        base_steps = ("BASE-A", "BASE-B")
        branches = [(directory, code) for directory in directories for code in base_steps]
        arrivals = [wait(lambda: record(directory, code)) for directory, code in branches]
        pids = {item["pid"] for item in arrivals}
        assert len(pids) == 4 and all(Path(f"/proc/{pid}").is_dir() for pid in pids), arrivals
        assert {item["provider"] for item in arrivals} == {"codex", "agy"}, arrivals
        assert all(not record(directory, code, "finished") for directory, code in branches)
        assert all(not record(directory, code) for directory in directories
                   for code in ("DEPENDENTE-A", "DEPENDENTE-B"))
        overlap_ns = time.monotonic_ns() - max(item["time"] for item in arrivals)
        assert overlap_ns > 0
        unsuccessful = "Interrupted" if interrupt else "Failed"
        if interrupt:
            if case == "stalled":
                status = Path(f"/proc/{arrivals[0]['pid']}/status")
                wait(lambda: any(line.startswith("State:\tT") for line in status.read_text().splitlines()))
            task = workspace()["projects"][0]["team_run"]["steps"][0]["task"]
            search_task("Oficina Implementa")
            wait(lambda: workspace()["current"] == 0 and workspace()["projects"][0]["dock"][1] == task)
            x("windowsize", window, 1130, 740)
            time.sleep(.4)
            click(1008, 660)  # Interromper a tarefa no compositor.
            click(*wait(lambda: dialog_button_position(destructive=True, display=env["DISPLAY"])))
            wait(lambda: not Path(f"/proc/{arrivals[0]['pid']}").exists())
            assert record(directories[0], "BASE-A", "finished") is None
            search_task(goals[1])
            wait(lambda: workspace()["current"] == 1)
            x("windowsize", window, 1140, 900)
        else:
            (directories[0] / "BASE-A.release").touch()
        wait(lambda: states(0) == [unsuccessful, "Running", "Blocked", "Waiting"])
        assert workspace()["current"] == 1
        assert states(1) == ["Running", "Running", "Waiting", "Waiting"]
        for (directory, code), arrival in zip(branches[1:], arrivals[1:]):
            assert Path(f"/proc/{arrival['pid']}").is_dir(), arrival
            assert not record(directory, code, "finished")
        for directory, code in branches[1:]:
            (directory / f"{code}.release").touch()
        wait(lambda: states(0) == [unsuccessful, "Done", "Blocked", "Done"]
             and states(1) == ["Done"] * 4, 15)

        saved = workspace()
        task_ids = set()
        sessions = set()
        for index, (directory, persisted) in enumerate(zip(directories, saved["projects"])):
            other = PROJECTS[1 - index]
            run = persisted["team_run"]
            assert run["parent"] == index + 1 and run["goal"] == f"Validar {goals[index]}."
            parent = persisted["sessions"][str(run["parent"])]["chat"]
            assert parent["messages"] == []
            actual = {item["name"]: item for item in parent["subagent_results"]}
            expected = set()
            for (role, code, provider, after), step in zip(STEPS, run["steps"]):
                event = record(directory, code)
                if step["state"] == "Blocked":
                    assert step["task"] is None and event is None
                    continue
                task = step["task"]
                assert task not in task_ids and event["session"] not in sessions
                task_ids.add(task)
                sessions.add(event["session"])
                meta = persisted["sessions"][str(task)]
                history = meta["chat"]
                assert meta["parent_task"] == run["parent"]
                assert history["agent"] == event["provider"] == provider
                if provider == "codex":
                    assert history["native_session"] == event["session"]
                assert event["cwd"] == str(directory) and other not in event["prompt"]
                assert f"Validar {goals[index]}." in event["prompt"]
                assert history["messages"][0]["text"] == event["prompt"]
                if after:
                    assert f"RESULTADO-{directory.name}-{STEPS[after[0]][1]}" in event["prompt"]
                expected.add(meta["name"])
                assert meta["name"].endswith(role)
                if step["state"] == unsuccessful:
                    assert history["outcome"] == actual[meta["name"]]["outcome"] == unsuccessful
                    if not interrupt:
                        assert record(directory, code, "finished")["error"] == FAILURE
                    assert history["status"] == actual[meta["name"]]["summary"]
                else:
                    answer = f"RESULTADO-{directory.name}-{code}"
                    assert history["outcome"] == actual[meta["name"]]["outcome"] == "Completed"
                    assert history["messages"][-1]["text"] == answer
                    assert actual[meta["name"]]["summary"] == answer
            assert set(actual) == expected
            expected_tasks = {str(step["task"]) for step in run["steps"] if step["task"] is not None}
            assert set(persisted["sessions"]) == {str(run["parent"])} | expected_tasks
        effect = {"failure": "Falha", "interrupt": "Interrupção",
                  "stalled": "Interrupção de CLI travada"}[case]
        print(f"OK. 4 subprocessos simultâneos de 2 CLIs, com sobreposição de pelo menos "
              f"{overlap_ns / 1_000_000:.0f} ms. "
              f"{effect} isolada, dependências e resultados conferidos em 2 projetos.", flush=True)
    finally:
        try:
            if screenshot:
                ImageGrab.grab(bbox=(0, 0, 1140, 900), xdisplay=env["DISPLAY"]).save(screenshot)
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
    parser.add_argument("--case", choices=("failure", "interrupt", "stalled"), default="failure")
    parser.add_argument("--screenshot", type=Path)
    args = parser.parse_args()
    if not os.environ.get("DISPLAY") or not shutil.which("xdotool"):
        parser.error("Execute em um Xvfb isolado com xdotool e Pillow.")
    if not os.access(args.binary, os.X_OK):
        parser.error(f"Binário indisponível: {args.binary}")
    with tempfile.TemporaryDirectory(prefix="clodagy-concorrencia-") as tmp:
        validate(Path(tmp).resolve(), args.binary.resolve(), args.screenshot, args.case)


if __name__ == "__main__":
    name = Path(sys.argv[0]).name
    if name in ("codex", "agy", "claude", "opencode"):
        fixture(name)
    else:
        main()
