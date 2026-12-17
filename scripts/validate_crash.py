#!/usr/bin/python3
"""Ensaio X11 de encerramento por SIGKILL e recuperação do workspace."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from validate_recovery import HEIGHT, PROMPT, WIDTH, fake_codex, task
from validate_chat import wait
from validate_navigation import ROOT, click, key, x


def validate(base, binary):
    config, bins, project = (base / name for name in ("config", "bin", "Projeto"))
    for directory in (config, bins, project):
        directory.mkdir()
    (bins / "codex").symlink_to(Path(__file__).resolve())
    workspace = config / "workspace.json"
    backup = config / "workspace.json.bak"
    fixture = {
        "version": 3, "next": 2, "selected_agent": "codex",
        "projects": [{
            "dir": str(project), "sessions": {"1": task("Ensaio de recuperação")},
            "dock": [{"Tabs": {"ids": [1], "selected": 0}}, 1],
        }],
    }
    workspace.write_text(json.dumps(fixture))
    env = {k: os.environ[k] for k in (
        "DISPLAY", "XAUTHORITY", "LD_LIBRARY_PATH", "XDG_RUNTIME_DIR",
        "LIBGL_ALWAYS_SOFTWARE", "LP_NUM_THREADS",
    ) if k in os.environ}
    env.update(HOME=str(base), PATH=f"{bins}:/usr/bin:/bin", LANG="C.UTF-8",
               XDG_CONFIG_HOME=str(config), CLODAGY_CONFIG_DIR=str(config))
    app = None

    def start():
        nonlocal app
        app = subprocess.Popen([binary, "--barra-do-sistema", project], env=env, cwd=base)
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", window, 0, 0, "windowsize", window, WIDTH, HEIGHT, "windowfocus", window)
        time.sleep(.5)

    def saved_task():
        return json.loads(workspace.read_text())["projects"][0]["sessions"]["1"]

    def events():
        log = base / "events.jsonl"
        return [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []

    def prompts():
        return [event["text"] for event in events() if "text" in event]

    try:
        start()
        wait(backup.exists)
        click(420, 625)
        x("type", PROMPT)
        key("ctrl+Return")
        wait(lambda: prompts() == [PROMPT] and saved_task().get("turn_pending"))
        app.kill()
        assert app.wait(timeout=6) == -9
        (base / "allow-reply").touch()
        recorded = events()

        start()
        wait(lambda: saved_task()["chat"].get("outcome") == "Interrupted")
        recovered = saved_task()
        assert recovered["chat"]["messages"][-1]["text"] == PROMPT
        assert not recovered.get("turn_pending")
        assert events() == recorded
        app.kill()
        assert app.wait(timeout=6) == -9

        # Simulate bad primary bytes without depending on the backup's generation at SIGKILL.
        backup.write_text(json.dumps(fixture))
        damaged = b"{\x00gravacao incompleta"
        workspace.write_bytes(damaged)
        start()
        wait(lambda: (config / "workspace.corrompido.1.json").exists())
        wait(lambda: workspace.read_bytes() != damaged)
        assert (config / "workspace.corrompido.1.json").read_bytes() == damaged
        assert saved_task()["name"] == "Ensaio de recuperação"
        assert events() == recorded
        # A second failure while the window is open must not rotate the damaged
        # primary over the only valid backup. Only a real draft edit should save.
        wait(lambda: "current" in json.loads(workspace.read_bytes()))
        good = backup.read_bytes()
        assert json.loads(good)["projects"][0]["sessions"]["1"]["name"] == "Ensaio de recuperação"
        workspace.write_bytes(damaged)
        click(420, 625)
        x("type", "rascunho local")
        wait(lambda: workspace.read_bytes() != damaged and saved_task().get("draft") == "rascunho local")
        assert backup.read_bytes() == good
        assert (config / "workspace.corrompido.2.json").read_bytes() == damaged
        app.kill()
        assert app.wait(timeout=6) == -9
        workspace.write_bytes(damaged)
        start()
        wait(lambda: (config / "workspace.corrompido.3.json").exists())
        assert saved_task()["name"] == "Ensaio de recuperação"
        assert not saved_task().get("draft")
        assert events() == recorded
        print("OK. SIGKILL sem reenvio, backup intacto após dano em uso e nova restauração.")
    finally:
        if app is not None and app.poll() is None:
            app.kill()
            app.wait(timeout=6)
        # Release the fake worker if it outlived the GUI that was killed.
        (base / "allow-reply").touch()


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fake_codex()
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
        args = parser.parse_args()
        with tempfile.TemporaryDirectory(prefix="clodagy-crash-") as scratch:
            validate(Path(scratch), args.binary.resolve(strict=True))
