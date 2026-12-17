#!/usr/bin/python3
"""Teste X11 de navegação entre projetos. Usa apenas uma CLI simulada e dados temporários."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from PIL import ImageGrab
from validate_chat import wait


ROOT = Path(__file__).resolve().parents[1]


def x(*args):
    return subprocess.check_output(["xdotool", *map(str, args)], timeout=12).decode().strip()


def click(a, b):
    x("mousemove", a, b)
    time.sleep(.12)
    x("click", 1)
    time.sleep(.24)


def key(combo):
    x("key", "--clearmodifiers", combo)
    time.sleep(.22)


def project(base, folder, task, title):
    path = base / folder
    path.mkdir()
    meta = dict(name=title, agent="codex", tool="Codex CLI",
                chat=dict(agent="codex", caption="Codex CLI", messages=[]))
    return dict(dir=str(path), sessions={str(task): meta},
                dock=[{"Tabs": {"ids": [task], "selected": 0}}, task])


def validate(base, binary, out, light):
    projects = [
        project(base, "Oficina", 1, "Validar cadastro"),
        project(base, "Loja", 2, "Ajustar carrinho"),
        project(base, "Painel", 3, "Gerar catálogo"),
    ]
    projects[2]["sessions"]["3"]["chat"].update(
        outcome="Failed", status="O arquivo do catálogo não foi encontrado."
    )
    config, bins = base / "config", base / "bin"
    config.mkdir()
    bins.mkdir()
    (bins / "codex").symlink_to(ROOT / "scripts" / "validate_chat.py")
    cfg = config / "workspace.json"
    cfg.write_text(json.dumps(dict(version=3, current=0, next=4, projects=projects,
                                   light=light, selected_agent="codex")))
    env = {k: os.environ[k] for k in ("DISPLAY", "XAUTHORITY", "LD_LIBRARY_PATH",
           "XDG_RUNTIME_DIR", "LIBGL_ALWAYS_SOFTWARE", "LP_NUM_THREADS") if k in os.environ}
    env.update(HOME=str(base), PATH=f"{bins}:/usr/bin:/bin", LANG="C.UTF-8",
               XDG_CONFIG_HOME=str(config), CLODAGY_CONFIG_DIR=str(config))
    subprocess.run(["git", "init", "-q", "-b", "entrega-teste"], cwd=base / "Loja", env=env, check=True)
    if out:
        work = base / "Oficina"
        def git(*args):
            subprocess.run(["git", "-c", "user.name=Teste", "-c", "user.email=teste@example.invalid",
                            *args], cwd=work, env=env, check=True)

        git("init", "-q", "-b", "cadastro")
        source = work / "cadastro.ts"
        source.write_text("function validar(email: string) {\n  return email;\n}\n")
        (work / ".gitignore").write_text("eventos.jsonl\n")
        git("add", ".")
        git("commit", "-qm", "Base")
        source.write_text("function validar(email: string) {\n  return email.trim();\n}\n")
        (work / "cadastro.test.ts").write_text("validar(' teste ');\n")
    app = subprocess.Popen([binary, base / "Oficina"], env=env, cwd=base)
    theme = "claro" if light else "escuro"

    def current():
        return json.loads(cfg.read_text())["current"]

    def events(folder):
        path = base / folder / "eventos.jsonl"
        if not path.exists():
            return []
        return [json.loads(line)[2] for line in path.read_text().splitlines()]

    def replies():
        return [f["result"]["decision"] for f in events("Oficina") if f.get("id") == 41]

    def search(query, expected):
        key("ctrl+alt+k")
        x("type", query)
        key("Return")
        wait(lambda: current() == expected)

    def capture(view, w=1130, h=740):
        if out:
            x("mousemove", 1, h - 1)
            time.sleep(.25)
            ImageGrab.grab(bbox=(0, 0, w, h), xdisplay=env["DISPLAY"]).save(
                out / f"{view}-{theme}-{w}.png"
            )

    def sizes(view):
        if out:
            for w, h in [(1440, 900), (960, 640), (500, 430)]:
                x("windowsize", window, w, h)
                time.sleep(.38)
                capture(view, w, h)
            x("windowsize", window, 1130, 740)
            time.sleep(.45)

    try:
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", window, 0, 0, "windowsize", window, 1130, 740, "windowfocus", window)
        time.sleep(1.4)
        click(420, 625)
        x("type", "Confira a pasta da tarefa.")
        key("ctrl+Return")
        wait(lambda: any(f.get("method") == "turn/start" for f in events("Oficina")))
        time.sleep(.5)
        click(111, 195)
        wait(lambda: current() == 1)
        click(420, 625)
        draft = "testar modelo rascunho da Loja"
        x("type", draft)
        key("ctrl+alt+k")
        x("type", "oficina codex validar")
        capture("busca")
        key("Escape")
        assert current() == 1
        if out:
            x("windowsize", window, 500, 430)
            time.sleep(.4)
            key("ctrl+alt+k")
            x("type", "sem-correspondencia-552")
            capture("busca-vazia", 500, 430)
            key("Escape")
            x("windowsize", window, 1130, 740)
            time.sleep(.4)
        key("ctrl+alt+i")
        sizes("pendencias")
        key("Return")
        wait(lambda: current() == 0)
        assert replies() == []
        search("loja entrega-teste", 1)
        key("ctrl+alt+d")
        wait(lambda: current() == 0)
        assert replies() == []
        sizes("conversa")
        capture("pedido")
        if out:
            click(920, 72)  # Abrir Alterações.
            time.sleep(.8)
            def patch():
                return ImageGrab.grab(bbox=(800, 414, 1100, 605), xdisplay=env["DISPLAY"]).tobytes()

            first = patch()
            click(850, 398)  # Selecionar pelo nome do segundo arquivo.
            wait(lambda: patch() != first)
            capture("revisao")
            key("Escape")
            time.sleep(.4)
        click(452, 568)  # Recusar na conversa original.
        wait(lambda: replies() == ["decline"])
        wait(lambda: json.loads(cfg.read_text())["projects"][0]["sessions"]["1"]
             ["chat"].get("outcome") == "Completed")
        key("ctrl+alt+i")
        key("Return")
        wait(lambda: current() == 2)  # Resta a falha no Painel.
        search("loja codex", 1)
        click(420, 625)
        key("ctrl+Return")
        wait(lambda: any(f.get("method") == "turn/start" for f in events("Loja")))
        turns = [f["params"]["input"][0]["text"] for f in events("Loja")
                 if f.get("method") == "turn/start"]
        assert turns == [draft], turns
        key("ctrl+alt+i")
        wait(lambda: json.loads(cfg.read_text())["projects"][1]["sessions"]["2"]
             ["chat"].get("outcome") == "Completed")
        time.sleep(.35)
        capture("revisar")
        key("Return")
        wait(lambda: current() == 2)  # A falha tem prioridade.
        key("ctrl+alt+i")
        key("Down")
        key("Return")
        wait(lambda: current() == 1)  # Abrir a resposta recebida em segundo plano.
        key("ctrl+alt+i")
        key("Return")
        wait(lambda: current() == 2)  # A revisão já lida saiu da fila.
        assert replies() == ["decline"]
        assert not events("Painel")
        print(f"OK no tema {theme}. Busca, pendências, decisão única e rascunho preservado.")
    except Exception:
        capture("falha")
        raise
    finally:
        if app.poll() is None:
            app.terminate()
        app.wait(timeout=6)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, help="Capturas em três dimensões para revisão visual.")
    args = parser.parse_args()
    if args.out:
        args.out.mkdir(parents=True, exist_ok=True)
    for light in (False, True):
        with tempfile.TemporaryDirectory(prefix="clodagy-ui-") as directory:
            validate(Path(directory), args.binary.resolve(strict=True), args.out, light)
