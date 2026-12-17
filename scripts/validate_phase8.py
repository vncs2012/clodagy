#!/usr/bin/python3
"""Painel, relatórios e operações Git em um X11 isolado com dados de teste."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from PIL import ImageGrab
from validate_chat import wait
from validate_navigation import ROOT, click, key, project, x


def validate(base, binary, out, light):
    config, bins = base / "config", base / "bin"
    config.mkdir()
    bins.mkdir()
    (bins / "codex").symlink_to(ROOT / "scripts" / "validate_chat.py")
    env = {k: os.environ[k] for k in ("DISPLAY", "XAUTHORITY", "LD_LIBRARY_PATH",
           "XDG_RUNTIME_DIR", "LIBGL_ALWAYS_SOFTWARE", "LP_NUM_THREADS") if k in os.environ}
    env.update(HOME=str(base), PATH=f"{bins}:/usr/bin:/bin", LANG="C.UTF-8",
               XDG_CONFIG_HOME=str(config), CLODAGY_CONFIG_DIR=str(config))
    projects = [
        project(base, "Oficina", 1, "Normalizar o e-mail do cadastro"),
        project(base, "Loja", 2, "Corrigir o cálculo do frete"),
        project(base, "Catálogo", 3, "Sincronizar estoque"),
        project(base, "Portal", 4, "Revisar acessibilidade do formulário"),
        project(base, "Documentação", 5, "Publicar exemplos de uso"),
    ]
    repo, agent = base / "Oficina", base / "cadastro"

    def git(folder, *args):
        return subprocess.check_output(["git", "-c", "user.name=Teste",
            "-c", "user.email=teste@example.invalid", *args],
            cwd=folder, env=env, text=True).strip()

    git(repo, "init", "-q", "-b", "main")
    initial = "export function normalizar(email: string) {\n  return email;\n}\n"
    changed = initial.replace("return email;", "return email.trim().toLowerCase();")
    (repo / "cadastro.ts").write_text(initial)
    git(repo, "add", ".")
    git(repo, "commit", "-qm", "Cadastrar e-mail")
    branch = "clodagy/cadastro"
    git(repo, "worktree", "add", "-q", "-b", branch, str(agent))
    meta = projects[0]["sessions"]["1"]
    meta["worktree"] = dict(dir=str(agent), branch=branch, base_commit=git(repo, "rev-parse", "HEAD"))
    source = agent / "cadastro.ts"
    now = int(time.time())
    for i, p in enumerate(projects, 1):
        task = p["sessions"][str(i)]
        chat = task["chat"]
        if i in (2, 4):
            task.update(agent="claude", tool="Claude Code")
            chat.update(agent="claude", caption="Claude Code")
        total = dict(tokens=dict(input=864*i, cache_read=130*i, cache_write=0, output=206*i),
                     usd_micros=45200*i, searches=0, subscription=False, partial=False)
        stamp = now - i * 2 * 86400
        chat["messages"] = [dict(author="Você", text=task["name"], sent_at=stamp)]
        chat["meter"] = dict(total=total, agents=[[chat["caption"], total]], serial=1,
            turns=[dict(epoch=1, key="t", number=1, label="Tarefa", agent=chat["caption"],
                        time=stamp*1000, total=total)])
    projects[1]["sessions"]["2"]["chat"].update(outcome="Failed", status="Falha no teste do frete.")
    projects[3]["sessions"]["4"]["needs_review"] = True
    projects[3]["sessions"]["4"]["chat"]["outcome"] = "Completed"
    projects[4]["sessions"]["5"]["finished"] = True
    cfg = config / "workspace.json"
    cfg.write_text(json.dumps(dict(version=3, current=0, next=6, projects=projects,
                                   light=light, selected_agent="codex")))
    app = subprocess.Popen([binary, repo], env=env, cwd=base)

    def capture(view, w=1140, h=900):
        x("mousemove", 1, h-1)
        time.sleep(.44)
        if out:
            ImageGrab.grab(bbox=(0, 0, w, h), xdisplay=env["DISPLAY"]).save(
                out / (view + ("-claro" if light else "") + ".png"))

    def confirm_compact(view, destination, before_edit, after_edit):
        x("windowsize", window, 500, 430)
        capture(view + "-500", 500, 430)

        def preview():
            return ImageGrab.grab(bbox=(52, 172, 422, 291),
                                  xdisplay=env["DISPLAY"]).tobytes()

        before = preview()
        x("mousemove", 187, 190)
        x("click", "--repeat", 4, "--delay", 65, 5)
        time.sleep(.45)
        assert preview() != before, "O conteúdo do histórico Git não rolou"
        x("mousemove", 178, 258)
        x("click", "--repeat", 4, "--delay", 65, 5)
        capture(view + "-diff-500", 500, 430)
        click(401, 359)
        time.sleep(.3)
        assert destination.read_text() == before_edit
        click(38, 310)
        click(401, 359)
        wait(lambda: destination.read_text() == after_edit)
        x("windowsize", window, 1140, 900)
        time.sleep(.55)

    try:
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", window, 0, 0, "windowsize", window, 1140, 900, "windowfocus", window)
        time.sleep(1.4)
        key("ctrl+alt+1")
        capture("painel")
        x("windowsize", window, 500, 430)
        capture("painel-500", 500, 430)
        x("windowsize", window, 1140, 900)
        time.sleep(.45)
        click(170, 124)
        capture("relatorios")
        def export():
            click(1052, 346)
            data = subprocess.check_output(["xclip", "-o", "-selection", "clipboard"],
                                           timeout=3, text=True)
            assert "Normalizar o e-mail" not in data
            return list(csv.DictReader(io.StringIO(data)))
        rows = export()
        assert len(rows) == 5 and sum(int(row["tarefas"]) for row in rows) == 5
        click(184, 343)
        rows = export()
        assert {r["grupo"] for r in rows} == {"Codex CLI", "Claude Code"}
        assert sum(int(r["tokens_entrada"]) + int(r["tokens_cache_leitura"])
                   + int(r["tokens_saida"]) for r in rows) == 18000
        click(162, 182)
        click(103, 218)
        capture("por-agente")
        rows = export()
        assert sum(int(r["tarefas"]) for r in rows) == 3, rows
        assert sum(int(r["tokens_entrada"]) for r in rows) == 5184, rows
        x("windowsize", window, 500, 430)
        capture("relatorio-500", 500, 430)
        x("windowsize", window, 1140, 900)
        time.sleep(.45)
        click(85, 126)
        click(179, 374)
        capture("falhas")
        click(1031, 466)
        wait(lambda: json.loads(cfg.read_text())["current"] == 1, 4)
        key("ctrl+alt+k")
        x("type", "normalizar")
        key("Return")
        wait(lambda: json.loads(cfg.read_text())["current"] == 0, 4)
        print("OK. CSV, consumo de 7 dias, filtro de falhas e troca de projeto.", flush=True)
        key("ctrl+alt+z")
        capture("checkpoints")
        click(355, 480)
        x("type", "Antes de normalizar o e-mail")
        click(874, 484)
        capture("checkpoint-salvo")
        source.write_text(changed)
        click(910, 568)
        capture("revisar-checkpoint")
        confirm_compact("revisar-checkpoint", source, changed, initial)
        capture("restaurado")
        click(911, 539)
        capture("reverter")
        click(183, 666)
        click(896, 714)
        wait(lambda: source.read_text() == changed, 3)
        time.sleep(.5)
        git(agent, "commit", "-qam", "Normalizar o e-mail antes do cadastro")
        click(340, 303)
        capture("integrar")
        confirm_compact("integrar", repo / "cadastro.ts", initial, changed)
        wait(lambda: git(repo, "rev-parse", "HEAD") == git(agent, "rev-parse", "HEAD"))
        assert git(repo, "branch", "--show-current") == "main"
        assert git(agent, "branch", "--show-current") == branch
        capture("integrado")
        print("OK. Checkpoint, restauração, reversão e integração local confirmada.")
    finally:
        app.terminate()
        app.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--light", action="store_true")
    args = parser.parse_args()
    if args.out:
        args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-fase8-") as root:
        validate(Path(root), args.binary.resolve(), args.out, args.light)
