#!/usr/bin/python3
"""Exercita equipes em X11 com um provedor simulado e dois projetos temporários."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from PIL import ImageGrab
from validate_chat import wait
from validate_navigation import ROOT, click, key, project, x


def fixture():
    if "--version" in sys.argv:
        print("codex 0.0.1")
        return
    if "--help" in sys.argv:
        print("app-server  Interface de teste")
        return

    def send(**data):
        print(json.dumps({"jsonrpc": "2.0", **data}), flush=True)

    for line in sys.stdin:
        f = json.loads(line)
        method, ident = f.get("method"), f.get("id")
        if method == "initialize":
            send(id=ident, result={"protocolVersion": 1})
        elif method == "thread/start":
            send(id=ident, result={"thread": {"id": "s"}, "model": "fixture"})
        elif method == "turn/start":
            text = f["params"]["input"][0]["text"]
            with open("turns", "a") as log:
                log.write(json.dumps(f["params"]) + "\n")
            send(id=ident, result={"turn": {"id": "t", "status": "inProgress"}})
            if "Etapa inicial" in text:
                wait(lambda: Path("liberar").exists(), 25)
            if "Falhar de propósito" in text:
                turn = {"status": "failed", "error": {"message": "Teste interrompido"}}
            else:
                answer = ("A revisão e os testes do cadastro foram concluídos. A entrega está pronta para conferência."
                          if "Verificar os resultados" in text else "RESPOSTA-DO-TESTE")
                send(method="item/completed", params={"threadId": "s", "item": {
                    "type": "agentMessage", "text": answer}})
                turn = {"status": "completed"}
            send(method="turn/completed", params={"threadId": "s", "turn": turn})


def validate(base, binary, out, light, scenario):
    config, bins = base / "config", base / "bin"
    config.mkdir()
    bins.mkdir()
    (bins / "codex").symlink_to(Path(__file__).resolve())
    first = base / "Oficina"
    projects = [project(base, "Oficina", 1, "Implementar cadastro"),
                project(base, "Loja", 2, "Conferir pagamento")]
    steps = [dict(role=role, agent="codex", instruction=text, after=after)
             for role, text, after in [
                 ("Implementação", "Etapa inicial", []),
                 ("Revisão", "Conferir alterações", [0]),
                 ("Testes", "Executar testes", [0]),
                 ("Entrega", "Verificar os resultados", [1, 2])]]
    steps[0].update(model={"id": "modelo-local", "name": "Modelo de teste"}, effort="medium")
    failure = scenario == "failure"
    share = scenario == "success"
    pipeline = scenario.startswith("pipeline")
    if failure:
        steps[1]["instruction"] = "Falhar de propósito"
    team = dict(name="Entrega de código", steps=steps)
    if pipeline:
        steps[1]["requires_approval"] = True
        team["pipeline_goal"] = "Conferir {{modulo}} e validar {{modulo}}."
    cfg = config / "workspace.json"
    cfg.write_text(json.dumps(dict(version=3, projects=projects, next=3,
                                   light=light, selected_agent="codex",
                                   teams=[team])))
    env = {k: os.environ[k] for k in ("DISPLAY", "XAUTHORITY", "LD_LIBRARY_PATH",
           "XDG_RUNTIME_DIR", "LIBGL_ALWAYS_SOFTWARE", "LP_NUM_THREADS") if k in os.environ}
    env.update(HOME=str(base), PATH=f"{bins}:/usr/bin:/bin", LANG="C.UTF-8",
               XDG_CONFIG_HOME=str(config), CLODAGY_CONFIG_DIR=str(config),
               PYTHONDONTWRITEBYTECODE="1")

    def start():
        app = subprocess.Popen([binary], cwd=base, env=env)
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", window, 0, 0, "windowsize", window, 1140, 900, "windowfocus", window)
        time.sleep(1.2)
        key("ctrl+alt+e")
        if not read()["projects"][0].get("team_run"):
            click(290, 76)  # Biblioteca
        return app, window

    def read():
        return json.loads(cfg.read_text())

    def inputs():
        if not (first / "turns").exists():
            return []
        return [json.loads(line) for line in (first / "turns").read_text().splitlines()]

    def capture(name, w=1140, h=900):
        if out:
            x("mousemove", 1, h - 1)
            time.sleep(.3)
            ImageGrab.grab(bbox=(0, 0, w, h), xdisplay=env["DISPLAY"]).save(
                out / f"{name}-{'claro' if light else 'escuro'}.png")

    def primary_button(area):
        color = (0, 108, 98) if light else (118, 225, 205)
        screenshot = ImageGrab.grab(bbox=area, xdisplay=env["DISPLAY"]).convert("RGB")
        pixels = screenshot.load()
        for y in range(0, screenshot.height - 16, 2):
            for i in range(0, screenshot.width - 40, 4):
                # The primary button has an uninterrupted accent strip above its label.
                if all(pixels[i + offset, y] == color for offset in range(0, 41, 4)):
                    return area[0] + i + 20, area[1] + y + 14
        raise AssertionError(f"Botão principal não encontrado em {area}")

    def states():
        return [s["state"] for s in read()["projects"][0]["team_run"]["steps"]]

    app, window = start()
    try:
        capture("equipe")
        x("windowsize", window, 500, 430)
        time.sleep(.45)
        capture("equipe-500", 500, 430)
        x("windowsize", window, 1140, 900)
        time.sleep(.45)
        click(520, 198)  # Campo Nome da equipe na barra compacta do editor.
        key("ctrl+a")
        x("type", "Entrega local")
        click(995, 198)  # Salvar equipe, ao lado do nome.
        wait(lambda: read()["teams"][0]["name"] == "Entrega local")
        if pipeline:
            template = read()["teams"][0]
            assert template["pipeline_goal"] == team["pipeline_goal"]
            capture("pipeline-preparar")
            rev_x, rev_y = primary_button((80, 670, 520, 860))
            click(rev_x, rev_y)
            assert not inputs()
            click(202, rev_y - 33)
            x("type", "Cadastros")
            click(rev_x, rev_y)
            capture("pipeline-revisar")
            assert not inputs()
            click(*primary_button((80, 540, 520, 860)))
            wait(lambda: len(inputs()) == 1)
            (first / "liberar").touch()
            wait(lambda: states() == ["Done", "AwaitingApproval", "Done", "Waiting"])
            assert len(inputs()) == 2
            assert read()["projects"][0]["team_run"]["steps"][1]["task"] is None
            capture("pipeline-pendente")
            if scenario == "pipeline-restart":
                app.terminate()
                app.wait(timeout=8)
                app, window = start()
                wait(lambda: states() == ["Done", "Interrupted", "Done", "Interrupted"])
                assert len(inputs()) == 2
                capture("pipeline-restaurado")
            elif scenario == "pipeline-cancel":
                click(862, 228)  # Cancelar pendentes
                wait(lambda: states() == ["Done", "Cancelled", "Done", "Cancelled"])
                assert len(inputs()) == 2
            else:
                click(*primary_button((660, 370, 1100, 770)))
                wait(lambda: states() == ["Done"] * 4)
                items = inputs()
                assert len(items) == 4
                assert all("Conferir Cadastros e validar Cadastros." in t["input"][0]["text"]
                           for t in items)
                assert "Conferir alterações" in items[2]["input"][0]["text"]
                assert "Verificar os resultados" in items[3]["input"][0]["text"]
                capture("pipeline-concluido")
            assert read()["teams"][0] == template
            print("Pipeline reutilizável com liberação por etapa", states(), flush=True)
            return
        click(450, 817)  # Objetivo comum na edição da equipe da conversa ativa.
        x("type", "Validar o cadastro")
        click(*primary_button((80, 670, 520, 890)))
        capture("revisar")
        assert not inputs()
        launch_x, launch_y = primary_button((80, 490, 520, 860))
        if share:
            click(110, launch_y - 57)
        click(launch_x, launch_y)
        wait(lambda: len(inputs()) == 1)
        capture("aguardando")
        assert inputs()[0]["model"] == "modelo-local" and inputs()[0]["effort"] == "medium"
        assert read()["projects"][0]["team_run"]["share"] == share

        wait(lambda: states() == ["Running", "Waiting", "Waiting", "Waiting"])
        if scenario == "restart":
            app.terminate()
            app.wait(timeout=8)
            app, window = start()
            wait(lambda: states() == ["Interrupted"] * 4)
            capture("interrompida")
            assert len(inputs()) == 1
            print("Reinício durante a execução sem disparar as etapas em espera.")
            return
        if scenario == "cancel":
            click(692, 228)  # Cancelar pendentes
            wait(lambda: states() == ["Running"] + ["Cancelled"] * 3)
            (first / "liberar").touch()
            wait(lambda: states() == ["Done"] + ["Cancelled"] * 3)
            capture("cancelada")
            assert len(inputs()) == 1
            print("Cancelamento das etapas em espera preservou a execução iniciada.")
            return
        key("ctrl+alt+k")
        x("type", "pagamento")
        key("Return")
        wait(lambda: read()["current"] == 1)
        assert len(inputs()) == 1
        (first / "liberar").touch()
        final = ["Done", "Failed", "Done", "Blocked"] if failure else ["Done"] * 4
        wait(lambda: states() == final)
        items = inputs()
        assert len(items) == (3 if failure else 4)
        assert not (base / "Loja/turns").exists()
        assert read()["current"] == 1
        assert [t["input"][0]["text"].count("RESPOSTA-DO-TESTE") for t in items] == (
            [0, 0, 0] if failure else [0, 1, 1, 2])
        parent = read()["projects"][0]["sessions"]["1"]["chat"]
        assert len(parent["subagent_results"]) == len(items)
        assert all(r.get("details", {}).get("instruction") for r in parent["subagent_results"])
        key("ctrl+alt+k")
        x("type", "Implementar cadastro")
        key("Return")
        wait(lambda: read()["current"] == 0)
        key("ctrl+alt+e")
        capture("resultado")
        if not failure:
            # Select the review node, then enter its conversation from the step list.
            click(70, 260)  # Fluxo na lateral da sala
            click(648, 275)
            capture("etapa")
            click(728, 563)  # Abrir a conversa na linha da revisão.
            selected = read()["projects"][0]["team_run"]["steps"][1]["task"]
            wait(lambda: read()["projects"][0]["dock"][1] == selected)
            assert inputs() == items
            key("ctrl+alt+k")
            x("type", "Implementar cadastro")
            key("Return")
            wait(lambda: read()["projects"][0]["dock"][1] == 1)
            key("ctrl+alt+e")
        app.terminate()
        app.wait(timeout=8)
        app, window = start()
        capture("restaurada")
        assert read()["teams"][0]["name"] == "Entrega local"
        assert states() == final
        assert inputs() == items
        x("windowsize", window, 500, 430)
        time.sleep(.35)
        capture("restaurada-500", 500, 430)
        if out:
            x("windowsize", window, 500, 840)
            time.sleep(.35)
            capture("compacta", 500, 840)
        x("windowsize", window, 1140, 900)
        time.sleep(.35)
        key("Escape")
        capture("historico")
        print("Equipes, troca de projeto, dependências e retomada", final, flush=True)
    finally:
        app.terminate()
        app.wait(timeout=8)


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fixture()
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
        parser.add_argument("--out", type=Path)
        parser.add_argument("--light", action="store_true")
        parser.add_argument("--case", choices=["success", "failure", "cancel", "restart",
                                               "pipeline", "pipeline-restart", "pipeline-cancel"],
                            default="success")
        args = parser.parse_args()
        if args.out:
            args.out.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="clodagy-equipes-") as root:
            validate(Path(root), args.binary.resolve(), args.out, args.light, args.case)
