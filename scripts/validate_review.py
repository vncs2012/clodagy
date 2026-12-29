#!/usr/bin/python3
"""Revisão por turno, comentários e coincidências entre worktrees locais."""

import argparse
import json
import os
import tempfile
import time
import subprocess
from pathlib import Path
from PIL import ImageGrab
from validate_chat import wait, dialog_button_position
from validate_navigation import ROOT, click, key, x, project


def screen():
    return ImageGrab.grab(bbox=(0, 0, 1130, 740), xdisplay=os.environ["DISPLAY"]).convert("RGB")


def snap(name):
    if not args.out:
        return
    x("mousemove", 2, 710)
    time.sleep(0.25)
    screen().save(args.out / f"review-{name}.png")


def green_y(column=801, top=390, bottom=698):
    pixels = screen().load()
    lines = []
    for y in range(top, bottom):
        r, g, b = pixels[column, y]
        if g > b > r and g - r > 12 and pixels[column + 22, y] == (r, g, b):
            lines.append(y)
    if lines:
        return lines[len(lines) // 2]


def review_environment(base):
    config = base / "config"
    bins = base / "bin"
    config.mkdir()
    bins.mkdir()
    (bins / "codex").symlink_to(ROOT / "scripts" / "validate_chat.py")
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
    return config / "workspace.json", env


def trial(base):
    p = project(base, "Oficina", 1, "Validar cadastro")
    work = base / "Oficina"
    cfg, env = review_environment(base)
    cfg.write_text(
        json.dumps(dict(version=3, current=0, next=2, projects=[p], light=False, selected_agent="codex"))
    )

    def git(*args):
        subprocess.run(
            ["git", "-c", "user.name=Clodagy", "-c", "user.email=fixture@example.invalid", *args],
            env=env,
            cwd=work,
            check=True,
        )

    def events():
        path = work / "eventos.jsonl"
        return [json.loads(line)[2] for line in path.read_text().splitlines()] if path.exists() else []

    def turns():
        return [m["params"]["input"][0]["text"] for m in events() if m.get("method") == "turn/start"]

    git("init", "-q", "-b", "cadastro")
    (work / ".gitignore").write_text("eventos.jsonl\n")
    src = work / "cadastro.ts"
    src.write_text("function validar(email: string) {\n  return email;\n}\n")
    git("add", ".")
    git("commit", "-qm", "base")
    anterior = work / "anterior.ts"
    anterior.write_text("const anterior = 1;\n")
    app = subprocess.Popen([args.binary.resolve(strict=True), work], env=env, cwd=base)
    try:
        win = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", win, 0, 0, "windowsize", win, 1130, 740, "windowfocus", win)
        time.sleep(1.4)
        click(420, 625)
        x("type", "Conferir o cadastro")
        key("ctrl+Return")
        wait(lambda: turns())
        time.sleep(0.8)
        src.write_text("function validar(email: string) {\n  return email.trim();\n}\n")
        snap("pedido")
        click(484, 554)
        wait(lambda: any(m.get("id") == 41 for m in events()))
        wait(
            lambda: json.loads(cfg.read_text())["projects"][0]["sessions"]["1"]["chat"].get("outcome")
            == "Completed"
        )
        time.sleep(0.5)
        click(420, 625)
        draft = "testar modelo preservar"
        x("type", draft)
        click(920, 72)
        time.sleep(0.9)
        snap("todos")
        click(898, 157)
        time.sleep(0.7)
        snap("turno")
        for width, height in ((700, 740), (500, 430), (1130, 740)):
            x("windowsize", win, width, height)
            time.sleep(0.65)
            if width == 500:
                x("mousemove", 235, 390, "click", "--repeat", 5, "5")
                y = wait(lambda: green_y(400, 304, 410), seconds=4)
                click(235, y)
                if args.out:
                    screen().crop((0, 0, width, height)).save(args.out / "review-comentario-500.png")
                key("Escape")
            if args.out:
                screen().crop((0, 0, width, height)).save(args.out / f"review-turno-{width}.png")
        click(926, wait(green_y, 3))
        time.sleep(0.4)
        text = "Inclua um teste com espacos"
        x("type", text)
        snap("comentario")
        revised = "function validar(email: string) {\n  return email.trim().toLowerCase();\n}\n"
        src.write_text(revised)
        click(*wait(dialog_button_position, seconds=3))
        time.sleep(0.7)
        wait(dialog_button_position)
        snap("mudou")
        assert len(turns()) == 1
        assert dialog_button_position(), "O editor deveria continuar aberto após a mudança de versão."
        key("Escape")
        time.sleep(3.8)
        snap("atualizado")
        click(926, wait(green_y, 3))
        time.sleep(0.4)
        snap("reselecao")
        click(*wait(dialog_button_position, seconds=3))
        time.sleep(0.6)
        wait(lambda: not dialog_button_position())
        snap("rascunho")
        assert len(turns()) == 1
        key("Escape")
        time.sleep(0.55)
        click(552, 590)
        key("ctrl+Return")
        wait(lambda: len(turns()) == 2)
        note = turns()[1]
        assert note.startswith(draft + "\n\n"), note
        assert text in note and note.count(text) == 1, note
        assert "cadastro.ts" in note and "linha 2" in note and "diff " in note, note
        assert "email.trim" not in note and "anterior.ts" not in note, note
        assert src.read_text() == revised and anterior.read_text() == "const anterior = 1;\n"
        print(
            "OK. Comentário preservado após mudança de versão, referência e rascunho enviados somente por Ctrl+Enter."
        )
    except Exception:
        snap("falha")
        print("turnos", turns())
        raise
    finally:
        app.terminate()
        app.wait(timeout=6)


def trial_overlap(base):
    fixture = project(base, "Oficina", 1, "Ajustar cadastro")
    work = base / "Oficina"
    cfg, env = review_environment(base)

    def git(*args, cwd=work):
        return subprocess.check_output(
            [
                "git", "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false",
                "-c", "user.name=Clodagy", "-c", "user.email=fixture@example.invalid", *args,
            ],
            env=env,
            cwd=cwd,
            text=True,
        ).strip()

    git("init", "-q", "-b", "principal")
    sources = ("cadastro.ts", "somente-a.ts", "somente-b.ts")
    original = "export const estado = 'base';\n"
    for name in sources:
        (work / name).write_text(original)
    git("add", ".")
    git("commit", "-qm", "base")
    revision = git("rev-parse", "HEAD")

    tasks = fixture["sessions"]
    tasks["2"] = dict(tasks["1"], name="Revisar checkout")
    folders = (base / "checkout-a", base / "checkout-b")
    checkout_a, checkout_b = folders
    for index, directory in enumerate(folders, 1):
        branch = f"tarefa-{index}"
        git("worktree", "add", "-qb", branch, str(directory))
        tasks[str(index)]["worktree"] = dict(dir=str(directory), branch=branch, base_commit=revision)
    fixture["dock"] = [{"Tabs": {"ids": [1, 2], "selected": 0}}, 1]
    cfg.write_text(json.dumps(dict(version=3, current=0, next=3, projects=[fixture], light=False)))

    (checkout_a / "cadastro.ts").write_text("export const estado = 'A';\n")
    (checkout_a / "somente-a.ts").write_text("export const estado = 'apenas A';\n")
    (checkout_b / "somente-b.ts").write_text("export const estado = 'apenas B';\n")

    def active():
        state = json.loads(cfg.read_text())
        assert len(state["projects"]) == 1
        tabs = state["projects"][0]["dock"][0]["Tabs"]
        return tabs["ids"][tabs["selected"]]

    def warning_visible(bounds):
        sample = screen().crop(bounds)
        return any(
            r >= 210 and 170 <= g <= 191 and 112 <= b <= 136
            for _, (r, g, b) in sample.getcolors(sample.width * sample.height)
        )

    wide_warning = (780, 360, 1125, 475)
    narrow_warning = (14, 140, 485, 407)
    app = subprocess.Popen([args.binary.resolve(strict=True), work], env=env, cwd=base)
    try:
        win = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", win, 0, 0, "windowsize", win, 1130, 740, "windowfocus", win)
        time.sleep(1.4)
        assert active() == 1
        click(920, 109)
        time.sleep(1.25)
        snap("overlap-exclusivos")
        assert not warning_visible(wide_warning)

        (checkout_b / "cadastro.ts").write_text("export const estado = 'B';\n")
        key("Escape")
        click(920, 109)
        wait(lambda: warning_visible(wide_warning))
        snap("overlap-compartilhado")
        assert active() == 1

        x("windowsize", win, 500, 430)
        time.sleep(.55)
        geometry = x("getwindowgeometry", "--shell", win).splitlines()
        assert "WIDTH=500" in geometry and "HEIGHT=430" in geometry, geometry
        if args.out:
            x("mousemove", 2, 413)
            screen().crop((0, 0, 500, 430)).save(args.out / "review-overlap-500.png")
        assert warning_visible(narrow_warning)
        # O alerta não pode impedir a leitura do diff na altura mínima.
        x("mousemove", 385, 205, "click", "--repeat", 6, "5")
        wait(lambda: green_y(400, 222, 402), seconds=4)
        if args.out:
            screen().crop((0, 0, 500, 430)).save(args.out / "review-overlap-diff-500.png")
        x("mousemove", 385, 205, "click", "--repeat", 6, "4")
        time.sleep(.6)
        click(195, 314)  # Abrir a outra tarefa pelo aviso na janela compacta.
        wait(lambda: active() == 2)
        x("windowsize", win, 1130, 740)
        time.sleep(.55)
        snap("overlap-abriu-outra-tarefa")
        assert git("status", "--porcelain") == ""
        assert git("diff", "--name-only", cwd=checkout_a) == "cadastro.ts\nsomente-a.ts"
        assert git("diff", "--name-only", cwd=checkout_b) == "cadastro.ts\nsomente-b.ts"
        print("OK. Duas tarefas com worktrees próprias e navegação pelo aviso de arquivo compartilhado.")
    except Exception:
        snap("overlap-falha")
        raise
    finally:
        app.terminate()
        app.wait(timeout=6)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--overlap", action="store_true", help="Verifica coincidências entre worktrees.")
    args = parser.parse_args()
    if args.out:
        args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-review-x11-") as tmp:
        (trial_overlap if args.overlap else trial)(Path(tmp))
