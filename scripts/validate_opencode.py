#!/usr/bin/python3
"""Valida o ACP OpenCode ou Grok Build na janela X11 com uma CLI local simulada, sem conta."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def fixture():
    grok = Path(sys.argv[0]).name == "grok"
    mode = (Path.home() / "modo").read_text().strip()
    if "--version" in sys.argv:
        print("grok 1.0.116" if grok else "1.19.6")
        return
    if "--help" in sys.argv:
        if grok:
            if sys.argv[1:] == ["agent", "--help"]:
                print("  stdio   Run the agent over stdio" if mode != "terminal" else "  serve   Server")
            else:
                print("Grok Build TUI\nCommands:\n  agent   Run Grok without the interactive UI")
            return
        print("  opencode acp   start ACP server" if mode != "terminal" else "  opencode run   run a prompt",
              file=sys.stderr)
        return
    log = Path.home() / "frames.jsonl"

    def trace(value):
        with log.open("a") as f:
            print(json.dumps(value), file=f)

    trace(dict(argv=sys.argv[1:]))
    if not sys.argv[1:]:
        return

    assert sys.argv[1:] == (["agent", "stdio"] if grok else ["acp"])

    def send(**frame):
        print(json.dumps(dict(jsonrpc="2.0", **frame)), flush=True)

    def update(text):
        send(method="session/update", params=dict(sessionId="sessao-13", update=dict(
            sessionUpdate="agent_message_chunk", content=dict(type="text", text=text))))

    def models(current):
        return [dict(id="model", category="model", type="select", currentValue=current,
                     options=[dict(value="a", name="Alpha"), dict(value="b", name="Beta")])]

    active = None
    for line in sys.stdin:
        frame = json.loads(line)
        trace(frame)
        method, ident = frame.get("method"), frame.get("id")
        if method == "initialize":
            send(id=ident, result=dict(protocolVersion=3 if mode == "incompativel" else 1,
                                        agentCapabilities=dict(loadSession=True)))
        elif method == "session/new":
            if mode == "login":
                send(id=ident, error=dict(code=-32000, message="Authentication required"))
            else:
                send(id=ident, result=dict(sessionId="sessao-13", configOptions=models("a")))
        elif method == "session/load":
            assert frame["params"]["sessionId"] == "sessao-13"
            update("Duplicata do replay")
            send(id=ident, result=dict(configOptions=models("a")))
        elif method == "session/set_config_option":
            assert frame["params"] == dict(sessionId="sessao-13", configId="model", value="b")
            send(id=ident, result=dict(configOptions=models("b")))
        elif method == "session/prompt":
            active = ident
            text = frame["params"]["prompt"][0]["text"]
            if text in ["recusar", "permitir"]:
                send(id="decisao", method="session/request_permission", params=dict(
                    sessionId="sessao-13", toolCall=dict(toolCallId="a", title="Testar operação"),
                    options=[dict(optionId="nao", name="Recusar", kind="reject_once"),
                             dict(optionId="sim", name="Permitir", kind="allow_once"),
                             dict(optionId="sempre", name="Sempre", kind="allow_always")]))
            elif "aguarde" in text:
                update("Aguardando interrupção.")
            else:
                update("Segunda resposta.")
                send(id=active, result=dict(stopReason="end_turn"))
        elif ident == "decisao":
            assert frame["result"]["outcome"] == dict(outcome="selected", optionId="nao" if text == "recusar" else "sim")
            update("Decisão ")
            update("respeitada." if text == "recusar" else "confirmada.")
            send(id=active, result=dict(stopReason="end_turn"))
        elif method == "session/cancel":
            send(id=active, result=dict(stopReason="cancelled"))


def validate(base, binary, mode, out, cli="opencode"):
    tool = "Grok Build" if cli == "grok" else "OpenCode"
    from PIL import ImageGrab
    from validate_chat import wait, dialog_button_position
    from validate_navigation import click, key, project, x
    config, bins = base / "config", base / "bin"
    config.mkdir()
    bins.mkdir()
    (base / "modo").write_text(mode)
    location = base / ".grok/bin" if cli == "grok" else bins
    location.mkdir(parents=True, exist_ok=True)
    (location / cli).symlink_to(Path(__file__).resolve())
    wrapper = bins / f"{cli}-equipe"
    wrapper.write_text('#!/bin/sh\ntouch "$HOME/wrapper-executado"\n')
    wrapper.chmod(0o755)
    p = project(base, "Oficina", 1, f"Testar {tool}")
    meta = p["sessions"]["1"]
    meta.update(agent=cli, tool=tool)
    meta["chat"].update(agent=cli, caption=tool)
    if mode == "normal":
        meta["chat"]["model"] = dict(id="b", name="Beta")
    cfg = config / "workspace.json"
    cfg.write_text(json.dumps(dict(version=3, projects=[p], next=2, selected_agent=cli)))
    env = {k: os.environ[k] for k in ("DISPLAY", "XAUTHORITY", "LD_LIBRARY_PATH",
           "XDG_RUNTIME_DIR", "LIBGL_ALWAYS_SOFTWARE", "LP_NUM_THREADS") if k in os.environ}
    env.update(HOME=str(base), PATH=f"{bins}:/usr/bin:/bin", LANG="C.UTF-8",
               XDG_CONFIG_HOME=str(config), CLODAGY_CONFIG_DIR=str(config))
    app = None

    def start():
        nonlocal app
        app = subprocess.Popen([binary, "--barra-do-sistema", base / "Oficina"], env=env)
        w = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", w, 0, 0, "windowsize", w, 1130, 740, "windowfocus", w)
        time.sleep(1.3)

    def capture(label):
        if out:
            ImageGrab.grab(bbox=(0, 0, 1130, 740), xdisplay=env["DISPLAY"]).save(out / f"{label}.png")

    def events():
        f = base / "frames.jsonl"
        return [json.loads(line) for line in f.read_text().splitlines()] if f.exists() else []

    def history():
        return json.loads(cfg.read_text())["projects"][0]["sessions"]["1"]["chat"]

    def submit(t):
        click(430, 625)
        x("type", t)
        key("ctrl+Return")

    def stop():
        nonlocal app
        if app and app.poll() is None:
            key("ctrl+alt+q")
            click(*wait(lambda: dialog_button_position(destructive=True)))
            app.wait(timeout=10)
        app = None

    try:
        start()
        assert not (base / "wrapper-executado").exists()
        assert not events()
        submit("recusar")
        if mode == "terminal":
            time.sleep(1)
            assert not events()
            capture(mode)
            # The official terminal remains accessible explicitly from the chat header.
            click(1040, 72)
            wait(lambda: {"argv": []} in events())
        elif mode in ("incompativel", "login"):
            wait(lambda: history().get("outcome") == "Failed")
            methods = [e["method"] for e in events() if "method" in e]
            assert methods == (["initialize"] if mode == "incompativel" else ["initialize", "session/new"])
            assert not any(e.get("method") == "session/prompt" for e in events())
            capture(mode)
            click(1040, 72)
            wait(lambda: {"argv": []} in events())
        else:
            wait(lambda: any(e.get("method") == "session/prompt" for e in events()))
            x("mousemove", 353, 554)
            time.sleep(.45)
            capture("decisao")
            click(353, 554)
            wait(lambda: any(m["text"] == "Decisão respeitada." for m in history()["messages"]))
            capture("recusada")
            submit("permitir")
            wait(lambda: sum(e.get("method") == "session/prompt" for e in events()) == 2)
            click(430, 554)
            wait(lambda: any(m["text"] == "Decisão confirmada." for m in history()["messages"]))
            assert [e["method"] for e in events() if "method" in e][:4] == [
                "initialize", "session/new", "session/set_config_option", "session/prompt"]
            capture("permitida")
            assert history()["native_session"] == "sessao-13"
            stop()
            count = len(events())
            start()
            assert len(events()) == count
            submit("continue")
            wait(lambda: any(m["text"] == "Segunda resposta." for m in history()["messages"]))
            frames = events()[count:]
            assert any(e.get("method") == "session/load" for e in frames)
            prompt = next(e["params"]["prompt"][0]["text"] for e in frames if e.get("method") == "session/prompt")
            assert prompt == "continue"
            assert "Duplicata do replay" not in json.dumps(history(), ensure_ascii=False)
            capture("retomada")
            submit("aguarde")
            wait(lambda: sum(e.get("method") == "session/prompt" for e in events()) == 4)
            time.sleep(.4)
            click(1008, 665)
            click(*wait(lambda: dialog_button_position(destructive=True)))
            wait(lambda: any(e.get("method") == "session/cancel" for e in events()))
        assert not (base / "wrapper-executado").exists()
    finally:
        capture(mode + "-final")
        if out:
            (out / f"{mode}-frames.json").write_text(json.dumps(events(), indent=2))
            (out / f"{mode}-estado.json").write_text(cfg.read_text())
        if app and app.poll() is None:
            app.terminate()
            app.wait(timeout=10)


if __name__ == "__main__":
    if Path(sys.argv[0]).name in ("opencode", "grok"):
        fixture()
    else:
        parser = argparse.ArgumentParser()
        parser.add_argument("--binary", type=Path, default=Path("target/release/clodagy"))
        parser.add_argument("--out", type=Path)
        parser.add_argument("--mode", choices=["normal", "incompativel", "login", "terminal"])
        parser.add_argument("--cli", choices=["opencode", "grok"], default="opencode")
        a = parser.parse_args()
        if a.out:
            a.out.mkdir(parents=True, exist_ok=True)
        for mode in [a.mode] if a.mode else ["normal", "incompativel", "login", "terminal"]:
            with tempfile.TemporaryDirectory() as d:
                validate(Path(d), a.binary.resolve(), mode, a.out, a.cli)
            print("OK", mode)
