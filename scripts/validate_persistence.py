#!/usr/bin/python3
"""Exercita criação, desconexão e encerramento de um terminal persistente via X11."""

import argparse
import json
import os
import shlex
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

from PIL import ImageGrab
from linux_metrics import clock, counters
from validate_chat import dialog_button_position, wait
from validate_navigation import ROOT, click, key, project, x


def validate(base, binary, tmux, out):
    work = base / "Oficina"
    config, bins, stub = base / "cfg", base / "bin", base / "stub"
    for folder in (config, bins, stub):
        folder.mkdir()
    (bins / "tmux").symlink_to(tmux)
    (stub / "codex").symlink_to(ROOT / "scripts/validate_chat.py")
    cli = bins / "codex"
    cli.write_text(f"""#!/bin/sh
if [ "$#" = 0 ]; then exec /usr/bin/python3 {shlex.quote(str(ROOT / "scripts/terminal_fixture.py"))}; fi
exec {shlex.quote(str(stub / "codex"))} "$@"
""")
    cli.chmod(0o700)
    case = project(base, "Oficina", 1, "Validar cadastro")
    cfg = config / "workspace.json"
    cfg.write_text(json.dumps(dict(version=3, projects=[case], next=2, selected_agent="codex")))
    env = {
        k: os.environ[k]
        for k in (
            "DISPLAY",
            "XAUTHORITY",
            "LD_LIBRARY_PATH",
            "XDG_RUNTIME_DIR",
            "LIBGL_ALWAYS_SOFTWARE",
            "LP_NUM_THREADS",
        )
        if k in os.environ
    }
    env.update(
        HOME=str(base),
        XDG_CONFIG_HOME=str(config),
        CLODAGY_CONFIG_DIR=str(config),
        PATH=f"{bins}:/usr/bin:/bin",
        LANG="C.UTF-8",
    )
    app = None
    window = None

    def launch():
        nonlocal app, window
        app = subprocess.Popen([binary, "--barra-do-sistema", work], env=env, cwd=base)
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", window, 0, 0, "windowsize", window, 1130, 740, "windowfocus", window)
        time.sleep(1.4)

    def tasks():
        return json.loads(cfg.read_text())["projects"][0]["sessions"]

    def capture(label, w=1130, h=740):
        if out:
            x("mousemove", 2, 738)
            time.sleep(0.3)
            ImageGrab.grab(bbox=(0, 0, w, h), xdisplay=env["DISPLAY"]).save(out / (label + ".png"))

    def fixture_pid():
        files = list(work.glob("terminal-*.jsonl"))
        if files:
            assert len(files) == 1, "A CLI foi duplicada."
            return int(files[0].stem.split("-")[-1])

    def inputs():
        pid = fixture_pid()
        if not pid:
            return []
        lines = (work / f"terminal-{pid}.jsonl").read_text().splitlines()
        return [v for k, v in map(json.loads, lines) if k == "input"]

    try:
        launch()
        assert not fixture_pid()
        click(100, 75)
        time.sleep(0.3)
        x("type", "Servico de cadastro")
        click(669, 455)
        capture("novo-persistente")
        click(369, 504)
        click(742, 595)
        pid = wait(fixture_pid)
        wait(lambda: "2" in tasks() and tasks()["2"].get("persistent"))
        time.sleep(0.65)
        key("s")
        wait(lambda: inputs() == ["73"])
        key("ctrl+alt+s")
        time.sleep(0.6)
        capture("inventario-conectado")
        click(263, 250)
        time.sleep(0.6)
        capture("inventario-desconectado")
        key("ctrl+alt+q")
        app.wait(timeout=8)
        assert Path(f"/proc/{pid}").is_dir()
        if out:
            socket = config / "tmux-terminals" / tasks()["2"]["persistent"]["2"]
            server, pane = map(
                int,
                subprocess.check_output(
                    [
                        tmux,
                        "-N",
                        "-S",
                        socket,
                        "display-message",
                        "-p",
                        "-t",
                        "=clodagy:0.0",
                        "#{pid} #{pane_pid}",
                    ],
                    env=env,
                    text=True,
                    timeout=5,
                ).split(),
            )
            procs = {"tmux": server, "supervisor": pane, "cli_de_teste": pid}
            start = {name: counters(proc) for name, proc in procs.items()}
            since = time.monotonic()
            time.sleep(2)
            end = {name: counters(proc) for name, proc in procs.items()}
            elapsed = time.monotonic() - since
            measured = {"segundos": round(elapsed, 3), "processos": {}}
            for name in procs:
                pss, identity, ticks = end[name]
                assert identity == start[name][1]
                measured["processos"][name] = {
                    "pss_mib": round(pss, 2),
                    "cpu_pct": round(100 * (ticks - start[name][2]) / clock / elapsed, 2),
                }
            (out / "repouso-desconectado.json").write_text(json.dumps(measured, indent=2) + "\n")
        launch()
        assert fixture_pid() == pid and inputs() == ["73"]
        key("ctrl+alt+s")
        time.sleep(0.65)
        click(148, 248)
        time.sleep(0.7)
        key("j")
        wait(lambda: inputs() == ["73", "6a"])
        capture("terminal-reconectado")
        key("ctrl+alt+q")
        click(*wait(lambda: dialog_button_position(destructive=True)))
        app.wait(timeout=8)
        assert Path(f"/proc/{pid}").is_dir()
        launch()
        key("ctrl+alt+s")
        time.sleep(0.65)
        x("windowsize", window, 500, 430)
        time.sleep(0.4)
        capture("inventario-500", 500, 430)
        x("windowsize", window, 1130, 740)
        time.sleep(0.4)
        # Simulate a crash before the task metadata was saved. Only this test's
        # temporary workspace is modified, while its GUI is fully shut down.
        key("ctrl+alt+q")
        app.wait(timeout=8)
        state = json.loads(cfg.read_text())
        del state["projects"][0]["sessions"]["2"]["persistent"]
        cfg.write_text(json.dumps(state))
        launch()
        key("ctrl+alt+s")
        time.sleep(0.7)
        capture("terminal-sem-registro")
        click(160, 224)

        def recovered():
            return next((key for key, task in tasks().items() if task.get("persistent")), None)

        task = wait(recovered)
        assert Path(tasks()[task]["local_dir"]).resolve() == work.resolve()
        time.sleep(0.5)
        key("k")
        wait(lambda: inputs() == ["73", "6a", "6b"])
        key("ctrl+alt+s")
        time.sleep(0.6)
        click(263, 250)
        time.sleep(0.5)
        click(245, 248)
        capture("confirmar-encerramento")
        key("Escape")
        assert Path(f"/proc/{pid}").is_dir()
        click(245, 248)
        click(*wait(lambda: dialog_button_position(destructive=True)))
        wait(lambda: not Path(f"/proc/{pid}").exists())
        time.sleep(0.5)
        capture("sessao-encerrada")
        assert fixture_pid() == pid
        click(160, 249)
        wait(lambda: task not in tasks())
        assert not Path(f"/proc/{pid}").exists()
        print(
            "OK. Reconexão e recuperação pela pasta preservaram PID e entrada. "
            "Sair manteve a CLI viva e encerrar a sessão finalizou o processo."
        )
    except Exception:
        capture("persistencia-falha")
        raise
    finally:
        if app is not None and app.poll() is None:
            app.terminate()
            app.wait(timeout=8)
        for socket in (config / "tmux-terminals").glob("*"):
            if socket.is_socket():
                subprocess.run(
                    [tmux, "-N", "-S", socket, "kill-server"],
                    env=env,
                    cwd=base,
                    timeout=7,
                    stderr=subprocess.DEVNULL,
                )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--tmux", type=Path, default=shutil.which("tmux"))
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    if not args.tmux:
        parser.error("Informe o binário tmux de teste com --tmux.")
    if args.out:
        args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-persist-") as directory:
        validate(
            Path(directory), args.binary.resolve(strict=True), args.tmux.resolve(strict=True), args.out
        )
