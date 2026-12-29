#!/usr/bin/python3
"""Ensaio X11 de um PTY acoplado e um servidor em porta local temporária."""

import argparse
import io
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import tempfile
import time

from PIL import Image, ImageGrab
from validate_chat import wait
from validate_navigation import ROOT, click, key, project, x


def validate(base, binary, out, clipboard=False, light=False):
    config, bins, stub = base / "config", base / "bin", base / "stub"
    for folder in (config, bins, stub):
        folder.mkdir()
    agent = "claude" if clipboard else "codex"
    (stub / agent).symlink_to(ROOT / "scripts/validate_chat.py")
    cli = bins / agent
    cli.write_text(f"""#!/bin/sh
if [ "$#" = 0 ]; then exec /usr/bin/python3 {shlex.quote(str(ROOT / 'scripts/terminal_fixture.py'))}; fi
exec {shlex.quote(str(stub / agent))} "$@"
""")
    cli.chmod(0o700)
    case = project(base, "Oficina", 1, "Validar cadastro")
    if clipboard:
        task = case["sessions"]["1"]
        task.update(agent=agent, tool="Claude Code")
        task["chat"].update(agent=agent, caption="Claude Code")
    work = base / "Oficina"
    port_file = work / "porta.txt"
    (work / "servidor.py").write_text("""
from pathlib import Path
import socket, time
with socket.socket() as server:
    server.bind(("127.0.0.1", 0))
    server.listen(1)
    port = str(server.getsockname()[1])
    with Path("porta.txt").open("a") as log:
        print(port, file=log)
    print("Servidor local em", port, flush=True)
    time.sleep(90)
""")
    case["recipes"] = [
        dict(name="Servidor local", folder=".", command="python3 servidor.py", kind="Server")
    ]
    cfg = config / "workspace.json"
    cfg.write_text(json.dumps(dict(version=3, next=2, light=light, selected_agent=agent, projects=[case])))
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
        PATH=f"{bins}:/usr/bin:/bin",
        LANG="C.UTF-8",
        XDG_CONFIG_HOME=str(config),
        CLODAGY_CONFIG_DIR=str(config),
    )
    app = subprocess.Popen([binary, "--barra-do-sistema", work], cwd=base, env=env)

    def state():
        return json.loads(cfg.read_text())["projects"][0]

    def events(kind):
        logs = list(work.glob("terminal-*.jsonl"))
        if not logs:
            return []
        assert len(logs) == 1, "O terminal foi duplicado."
        return [v for k, v in map(json.loads, logs[0].read_text().splitlines()) if k == kind]

    def capture(name, w=1130, h=740):
        if out:
            x("mousemove", 30, 600)
            time.sleep(0.32)
            ImageGrab.grab(bbox=(0, 0, w, h), xdisplay=env["DISPLAY"]).save(out / f"{name}.png")

    try:
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", window, 0, 0, "windowsize", window, 1130, 740, "windowfocus", window)
        time.sleep(1.5)
        click(430, 622)
        x("type", "revisar rascunho")
        click(1047, 72)
        wait(lambda: events("size"))
        time.sleep(0.45)
        capture("dock")
        lines = events("size")[-1][1]
        key("s")
        wait(lambda: events("input") == ["73"])
        click(1064, 521)
        wait(lambda: events("size")[-1][1] > lines)
        key("j")
        wait(lambda: events("input") == ["73", "6a"])
        capture("full")
        expected = ["73", "6a"]
        key("shift+Return")
        expected.append("0a")
        wait(lambda: events("input") == expected)
        key("Return")
        expected.append("0d")
        wait(lambda: events("input") == expected)
        if clipboard:
            clip = [shutil.which("xclip"), "-selection", "clipboard"]
            x("mousemove", 262, 153, "mousedown", 1, "sleep", ".1",
              "mousemove", 504, 153, "sleep", ".15", "mouseup", 1)
            key("ctrl+c")
            copied = subprocess.check_output([*clip, "-out"], timeout=4).decode()
            assert copied.strip() == "Confirmação · sessão local", copied

            message = "ação\nsegunda linha"
            subprocess.run([*clip, "-in"], input=message.encode(), check=True, stdout=subprocess.DEVNULL)
            key("ctrl+shift+v")
            expected.append(f"\x1b[200~{message}\x1b[201~".encode().hex())
            wait(lambda: events("input") == expected)

            png = io.BytesIO()
            Image.new("RGB", (48, 24), "#356783").save(png, "PNG")
            subprocess.run([*clip, "-in", "-target", "image/png"], input=png.getvalue(),
                           check=True, stdout=subprocess.DEVNULL)
            key("ctrl+v")
            wait(lambda: len(events("input")) > len(expected))
            screenshot = next(config.glob("anexos/*/*/print-1.png"))
            expected.append(f"\x1b[200~{shlex.quote(str(screenshot))}\x1b[201~".encode().hex())
            assert events("input") == expected
            with Image.open(screenshot) as received:
                assert received.size == (48, 24) and received.getpixel((0, 0))[:3] == (53, 103, 131)

            files = [work / "Minha ação.txt", work / "Outro arquivo.txt"]
            for path in files:
                path.touch()
            uris = "\r\n".join(path.as_uri() for path in files) + "\r\n"
            subprocess.run([*clip, "-in", "-target", "text/uri-list"], input=uris.encode(),
                           check=True, stdout=subprocess.DEVNULL)
            x("mousemove", 600, 300, "click", 3)
            time.sleep(0.35)
            capture("menu-terminal")
            click(688, 367)
            paths = shlex.join(map(str, files)) + " "
            expected.append(f"\x1b[200~{paths}\x1b[201~".encode().hex())
            wait(lambda: events("input") == expected)

            x("mousemove", 600, 300, "click", 3)
            time.sleep(0.3)
            click(688, 392)
            time.sleep(0.45)
            subprocess.run([*clip, "-in"], input=str(files[0]).encode(), check=True,
                           stdout=subprocess.DEVNULL)
            key("ctrl+a")
            key("ctrl+v")
            key("Return")
            path = shlex.quote(str(files[0])) + " "
            expected.append(f"\x1b[200~{path}\x1b[201~".encode().hex())
            wait(lambda: events("input") == expected)
        click(461, 66)
        wait(lambda: events("size")[-1][1] == lines)
        key("k")
        expected.append("6b")
        wait(lambda: events("input") == expected)
        key("ctrl+alt+k")
        x("type", "localizar")
        key("Escape")
        click(1100, 520)
        capture("hidden")
        assert events("input") == expected
        assert events("cwd") == [str(work)]
        assert not port_file.exists()
        key("ctrl+alt+l")
        capture("receitas")
        click(795, 588)
        wait(lambda: port_file.exists() and port_file.read_text().strip())
        port = port_file.read_text().strip()
        wait(lambda: "2" in state()["sessions"])
        time.sleep(0.6)
        capture("server")
        click(397, 109)
        time.sleep(0.4)
        capture("ports")
        click(436, 386)
        capture("confirm")
        assert not state()["sessions"]["2"].get("preview_url")
        click(756, 434)
        wait(lambda: state()["sessions"]["2"].get("preview_url") == f"http://127.0.0.1:{port}/")
        key("ctrl+alt+l")
        click(507, 433)
        x("type", "--", port)
        click(788, 578)
        time.sleep(0.55)
        capture("busy")
        assert port_file.read_text().splitlines() == [port]
        assert len(state()["sessions"]) == 2 and not state()["recipes"][0].get("port")
        x("windowsize", window, 500, 430)
        time.sleep(0.45)
        capture("receitas-compactas", 500, 430)
        print("OK. Mesmo PTY, Shift+Enter e Enter distintos, receita manual, URL confirmada e porta ocupada.")
        if clipboard:
            print("OK. Cópia, colagem de texto e PNG, caminhos com espaços e rascunho sem envio.")
    except Exception:
        capture("falha-terminal")
        raise
    finally:
        if app.poll() is None:
            app.terminate()
        app.wait(timeout=6)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--light", action="store_true", help="Executa no tema claro.")
    parser.add_argument("--clipboard", action="store_true", help="Valida texto, prints e caminhos no Claude simulado com xclip.")
    args = parser.parse_args()
    if args.clipboard and not shutil.which("xclip"):
        parser.error("--clipboard requer xclip")
    if args.out:
        args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-terminal-") as tmp:
        validate(Path(tmp), args.binary.resolve(strict=True), args.out, args.clipboard, args.light)
