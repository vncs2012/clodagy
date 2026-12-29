#!/usr/bin/python3
"""Ensaio X11 de rascunhos, pendências de leitura e busca de mensagens após reiniciar."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from PIL import ImageGrab
from validate_chat import dialog_button_position, wait
from validate_navigation import ROOT, click, key, x


PROMPT = "Solicitar verificacao atual"
REPLY = "Resposta recuperada da verificacao"
DRAFT = "Rascunho local ainda nao enviado"
ARCHIVED = "Mensagem historica de inventario"
WIDTH, HEIGHT = 1130, 740


def fake_codex():
    if "--help" in sys.argv:
        print("app-server  chat de teste\nresume  retomada de teste")
        return
    if "--version" in sys.argv:
        print("fixture 0.0.1")
        return

    base = Path(os.environ["CLODAGY_CONFIG_DIR"]).parent

    def log(event):
        with (base / "events.jsonl").open("a") as log_file:
            print(json.dumps(event), file=log_file)

    def reply(**frame):
        print(json.dumps({"jsonrpc": "2.0", **frame}), flush=True)

    log({"process": os.getpid()})
    for line in sys.stdin:
        frame = json.loads(line)
        method = frame.get("method")
        ident = frame.get("id")
        if method == "initialize":
            reply(id=ident, result={"protocolVersion": 1})
        elif method == "thread/start":
            reply(id=ident, result={"thread": {"id": "fixture"}, "model": "local"})
        elif method == "thread/resume":
            thread_id = frame["params"]["threadId"]
            log({"resumed_thread": thread_id})
            reply(id=ident, result={"thread": {"id": thread_id}, "model": "local"})
        elif method == "turn/start":
            raw_text = frame["params"]["input"][0]["text"]
            # A continuação inclui o pedido anterior no contexto. Conte só o turno atual.
            text = raw_text.rsplit("Mensagem atual do usuário:\n", 1)[-1]
            log({"text": text, "raw_text": raw_text})
            reply(id=ident, result={"turn": {"id": "t", "status": "inProgress"}})
            if text == PROMPT:
                wait((base / "allow-reply").exists, seconds=20)
            reply(method="item/completed", params={"threadId": "fixture",
                "item": {"type": "agentMessage", "text": REPLY if text == PROMPT else "Envio manual recebido"}})
            reply(method="turn/completed", params={"threadId": "fixture", "turn": {"status": "completed"}})


def task(name, messages=(), **history):
    return {"name": name, "agent": "codex", "tool": "Codex CLI",
            "chat": {"agent": "codex", "caption": "Codex CLI", "messages": list(messages), **history}}


def validate(base, binary, out):
    config, bins, oficina, loja = (base / name for name in ("config", "bin", "Oficina", "Loja"))
    for directory in (config, bins, oficina, loja):
        directory.mkdir()
    (bins / "codex").symlink_to(Path(__file__).resolve())
    archive = [{"author": "Codex CLI", "text": ARCHIVED}]
    archive.extend({"author": "Codex CLI", "text": f"Registro posterior de auditoria {i}"}
                   for i in range(1, 24))
    workspace = config / "workspace.json"
    workspace.write_text(json.dumps({
        "version": 3, "current": 0, "next": 5, "selected_agent": "codex",
        "projects": [
            {"dir": str(oficina), "sessions": {"1": task("Escrever roteiro"), "4": task("Espaco neutro")},
             "dock": [{"Tabs": {"ids": [4, 1], "selected": 1}}, 1]},
            {"dir": str(loja), "sessions": {
                "2": task("Conferir lote"),
                "3": {**task("Inventario arquivado", archive, discarded=60, outcome="Completed"),
                      "finished": True},
             }, "dock": [{"Tabs": {"ids": [2], "selected": 0}}, 2]},
        ],
    }))
    env = {k: os.environ[k] for k in ("DISPLAY", "XAUTHORITY", "LD_LIBRARY_PATH", "XDG_RUNTIME_DIR",
           "LIBGL_ALWAYS_SOFTWARE", "LP_NUM_THREADS") if k in os.environ}
    env.update(HOME=str(base), PATH=f"{bins}:/usr/bin:/bin", LANG="C.UTF-8",
               XDG_CONFIG_HOME=str(config), CLODAGY_CONFIG_DIR=str(config))
    app = None

    def start():
        nonlocal app
        app = subprocess.Popen([binary, "--barra-do-sistema", oficina], env=env, cwd=base)
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", window, 0, 0, "windowsize", window, WIDTH, HEIGHT, "windowfocus", window)
        time.sleep(1.3)

    def state():
        return json.loads(workspace.read_text())

    def saved(task_id):
        return next(project["sessions"][str(task_id)] for project in state()["projects"]
                    if str(task_id) in project["sessions"])

    def events():
        path = base / "events.jsonl"
        return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []

    def prompts():
        return [event["text"] for event in events() if "text" in event]

    def search(text, messages=False):
        key("ctrl+alt+k")
        if messages:
            click(404, 177)
        x("type", text)
        time.sleep(.28)

    def compose(text):
        click(420, 625)
        x("type", text)

    def capture(name):
        if out:
            x("mousemove", 1, HEIGHT - 1)
            time.sleep(.3)
            ImageGrab.grab(bbox=(0, 0, WIDTH, HEIGHT), xdisplay=env["DISPLAY"]).save(out / f"{name}.png")

    try:
        start()
        compose(DRAFT)
        wait(lambda: saved(1).get("draft") == DRAFT)
        key("ctrl+alt+w")
        wait(lambda: state()["projects"][0]["dock"][0]["Tabs"]["ids"] == [4])
        assert saved(1)["draft"] == DRAFT and prompts() == []

        search("conferir lote")
        key("Return")
        wait(lambda: state()["current"] == 1)
        compose(PROMPT)
        key("ctrl+Return")
        wait(lambda: prompts() == [PROMPT])
        search("espaco neutro")
        key("Return")
        wait(lambda: state()["current"] == 0)
        (base / "allow-reply").touch()
        wait(lambda: saved(2).get("needs_review") is True)
        assert saved(2)["chat"]["messages"][-1]["text"] == REPLY

        key("ctrl+alt+q")
        if app.poll() is None:
            position = dialog_button_position(destructive=True, display=env["DISPLAY"])
            if position:
                click(*position)
        assert app.wait(timeout=6) == 0
        snapshot = events()
        start()
        assert saved(2).get("needs_review") is True
        assert saved(1).get("draft") == DRAFT
        assert state()["projects"][0]["dock"][0]["Tabs"]["ids"] == [4]
        assert events() == snapshot

        key("ctrl+alt+i")
        capture("retomada-pendencias")
        search("recuperada da verificacao", messages=True)
        capture("retomada-busca")
        key("Return")
        wait(lambda: state()["current"] == 1 and not saved(2).get("needs_review"))
        assert not saved(2).get("finished") and events() == snapshot

        search("historica de inventario", messages=True)
        key("Return")
        wait(lambda: state()["projects"][1]["dock"][1] == 3)
        capture("retomada-mensagem-exata")
        assert events() == snapshot

        search("escrever roteiro")
        key("Return")
        wait(lambda: state()["current"] == 0 and state()["projects"][0]["dock"][1] == 1)
        capture("retomada-rascunho")
        assert saved(1)["chat"]["messages"] == [] and events() == snapshot
        click(420, 625)
        key("ctrl+Return")
        wait(lambda: prompts() == [PROMPT, DRAFT])
        wait(lambda: not saved(1).get("draft"))

        # A tarefa 2 já tinha uma conversa antes da reinicialização.
        search("conferir lote")
        key("Return")
        wait(lambda: state()["current"] == 1 and state()["projects"][1]["dock"][1] == 2)
        follow_up = "Conferir resultado do lote"
        compose(follow_up)
        wait(lambda: saved(2).get("draft") == follow_up)
        assert prompts() == [PROMPT, DRAFT]
        key("ctrl+Return")
        wait(lambda: saved(2)["chat"]["messages"][-1]["text"] == "Envio manual recebido")
        assert [e["resumed_thread"] for e in events() if "resumed_thread" in e] == ["fixture"]
        assert prompts() == [PROMPT, DRAFT, follow_up]
        print("OK. Reinício sem reenvio, busca, rascunho e continuação manual na conversa original.")
    except Exception:
        capture("retomada-falha")
        raise
    finally:
        if app is not None and app.poll() is None:
            app.terminate()
            app.wait(timeout=6)


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fake_codex()
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
        parser.add_argument("--out", type=Path, help="Diretório para capturas da retomada.")
        args = parser.parse_args()
        if args.out:
            args.out.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="clodagy-retomada-") as scratch:
            validate(Path(scratch), args.binary.resolve(strict=True), args.out)
