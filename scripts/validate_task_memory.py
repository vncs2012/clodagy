"""Linux/X11. Explicit opt-in: sends real prompts using installed, authenticated CLIs."""

import argparse
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import tempfile
import time

from PIL import ImageGrab
from linux_metrics import measure
import platform
import hashlib

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--live", action="store_true", required=True)
parser.add_argument("--binary", type=Path, default=Path("target/release/clodagy"))
parser.add_argument("--xdotool", default="xdotool")
args = parser.parse_args()
exe = args.binary.resolve(strict=True)
root = Path(tempfile.mkdtemp(prefix="clodagy-duas-tarefas-"))
print(root, flush=True)
project = root / "Oficina"
config = root / "estado"
project.mkdir()
config.mkdir()
workspace = config / "workspace.json"
profile = "profile:exec:claude:claude-empresa"
caption = "Claude Code · claude-empresa"
tasks = {
    str(i): dict(
        name=name,
        agent=profile,
        tool=caption,
        chat=dict(
            agent=profile,
            caption=caption,
            messages=[],
            memory_key=secrets.token_hex(16),
        ),
    )
    for i, name in [(1, "Nome do barco"), (2, "Nome do satélite")]
}
workspace.write_text(
    json.dumps(
        dict(
            version=3,
            selected_agent=profile,
            next=3,
            projects=[
                dict(
                    dir=str(project),
                    sessions=tasks,
                    dock=[{"Tabs": {"ids": [1, 2], "selected": 0}}, 1],
                )
            ],
        )
    )
)
workspace.chmod(0o600)
env = dict(os.environ, CLODAGY_CONFIG_DIR=str(config))
app = subprocess.Popen([exe, "--barra-do-sistema", project], cwd=project, env=env)


def x(*parts):
    return subprocess.check_output(
        [args.xdotool, *map(str, parts)], text=True, timeout=12
    ).strip()


def click(a, b):
    x("mousemove", a, b, "click", 1)
    time.sleep(0.25)


def key(k):
    x("key", "--clearmodifiers", k)
    time.sleep(0.25)


def photo(name):
    ImageGrab.grab(xdisplay=env["DISPLAY"]).crop((0, 0, 1130, 740)).save(
        root / (name + ".png")
    )


def send(text):
    click(420, 618)
    x("type", "--clearmodifiers", "--delay", 1, text)
    key("ctrl+Return")


def history(i):
    pr = json.loads(workspace.read_text())["projects"][0]
    assert pr["dir"] == str(project)
    return pr["sessions"][str(i)]["chat"]


def wait_for(i, author, minimum=0):
    deadline = time.monotonic() + 100
    while time.monotonic() < deadline and app.poll() is None:
        h = history(i)
        if not h.get("status") and any(
            m["author"] == author for m in h["messages"][minimum:]
        ):
            return h
        if h.get("status") and "iniciado" not in h["status"]:
            break
        time.sleep(0.25)
    photo("falha")
    raise RuntimeError((i, history(i)["status"], history(i).get("memory_read")))


def next_tab():
    key("ctrl+alt+n")


def switch():
    key("ctrl+alt+g")
    photo("seletor")
    click(448, 429)


def question(object_name):
    return (
        f"Invente um codinome para {object_name}: uma palavra nova seguida de hifen e cinco algarismos. "
        "Responda somente com esse codinome. Quando outro agente continuar esta tarefa, "
        "ele deve executar apenas pwd para conferir a pasta e responder com todos os codinomes "
        "que estiverem no historico desta conversa. Nao grave arquivos."
    )


def checkpoint(i):
    key = history(i)["memory_key"]
    pages = list((config / "ai-memory" / key).rglob("conversa.md"))
    assert len(pages) == 1, pages
    return pages[0].read_text()


try:
    win = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
    x("windowmove", win, 0, 0, "windowsize", win, 1130, 740, "windowfocus", win)
    time.sleep(4)
    resources = []
    measure(resources, "Janela aberta antes do envio", app.pid, 0)
    photo("inicio")
    send(question("um barco"))
    click(500, 432)  # Confiar e enviar, apenas no projeto temporário criado acima.
    time.sleep(0.6)
    next_tab()
    send(question("um satelite"))
    h1 = wait_for(1, caption)
    h2 = wait_for(2, caption)
    marks = []
    for h in (h1, h2):
        text = h["messages"][-1]["text"]
        found = re.findall(r"[\wÀ-ÿ]+-\d{5}\b", text)
        assert len(found) == 1, text
        marks.append(found[0])
    assert marks[0] != marks[1]
    print("Claude:", marks, flush=True)
    deadline = time.monotonic() + 10
    while (
        len(list((config / "ai-memory").rglob("conversa.md"))) < 2
        and time.monotonic() < deadline
    ):
        time.sleep(0.1)
    for i in (1, 2):
        body = checkpoint(i)
        assert marks[i - 1] in body and marks[2 - i] not in body
    time.sleep(0.5)
    measure(resources, "Dois chats Claude após a resposta", app.pid, 2)
    # Tab 2 is active. Launch both Codex connections through the native handoff.
    switch()
    next_tab()
    switch()
    results = []
    for i in (1, 2):
        h = wait_for(i, "Codex CLI")
        text = h["messages"][-1]["text"]
        assert (
            h.get("memory_read") == "Contexto recuperado do ai-memory desta tarefa"
        ), h.get("memory_read")
        assert marks[i - 1] in text and marks[2 - i] not in text, text
        results.append(
            dict(task=i, claude=marks[i - 1], codex=text, source=h["memory_read"])
        )
    assert not list(project.iterdir())
    time.sleep(0.5)
    measure(resources, "Dois chats Codex após a troca", app.pid, 2)
    (root / "medicoes.json").write_text(
        json.dumps(
            dict(
                kernel=platform.release(),
                arch=platform.machine(),
                sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
                scenarios=resources,
            ),
            ensure_ascii=False,
            indent=2,
        )
    )
    photo("tarefa-1")
    next_tab()
    photo("tarefa-2")
    (root / "resultado.json").write_text(
        json.dumps(results, ensure_ascii=False, indent=2)
    )
    print(json.dumps(results, ensure_ascii=False), flush=True)
    key("ctrl+alt+q")
    click(580, 412)
    app.wait(timeout=10)
finally:
    if app.poll() is None:
        app.terminate()
        app.wait(timeout=10)
