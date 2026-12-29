#!/usr/bin/python3
"""Exercise skill import in X11 with a temporary HOME and local responses only."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import time

from PIL import ImageGrab
from validate_chat import wait
from validate_installed_clis import claude_events
from validate_navigation import ROOT, click, key, project, x
from validate_team_chat import fixture as codex_fixture


QA_EVIDENCE = "O cadastro atende aos cenários de validação."


def codex_reply(text):
    if "\nFunção na equipe\nValidação QA\n" in text:
        return json.dumps(dict(approved=True, evidence=QA_EVIDENCE), ensure_ascii=False)
    return "RESPOSTA-DO-TESTE"


def fixture(folder, source):
    folder.mkdir(parents=True)
    if source:
        shutil.copyfile(source / "SKILL.md", folder / "SKILL.md")
        for kind in ("codex", "claude", "antigravity"):
            rel = Path("assets") / f"{kind}-agents"
            shutil.copytree(source / rel, folder / rel, symlinks=True)
        if (source / "references").is_dir():
            shutil.copytree(source / "references", folder / "references", symlinks=True)
        return
    (folder / "SKILL.md").write_text("---\nname: seu-bugnaldo\n---\nExemplo de equipe.")
    for role in ("junior", "pleno", "senior", "tester", "revisor", "qa", "triagem"):
        name = f"bugnaldo-{role}"
        text = "Verifique a tarefa. " * (810 if role == "qa" else 80)
        profiles = folder / "assets"
        for path, data in [
            (profiles / f"codex-agents/{name}.toml",
             f'name = "{name}"\nmodel = "modelo-teste"\nmodel_reasoning_effort = "high"\n'
             f'developer_instructions = "{text}"'),
            (profiles / f"claude-agents/{name}.md", text),
            (profiles / f"antigravity-agents/{name}/agent.md", text),
        ]:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(data)


class LocalPlanner(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        raw = self.rfile.read(int(self.headers["Content-Length"]))
        if self.path.split("?")[0] != "/v1/messages":
            self.send_error(404)
            return
        request = json.loads(raw)
        if (request.get("tools") or b"DOCUMENTO-23" not in raw
                or b"OFICINA-17" in raw or b"bugnaldo" in raw):
            self.send_error(400)
            return
        self.server.requests += 1
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for event, fields in claude_events(request["model"]):
            if event == "content_block_delta":
                fields["delta"]["text"] = json.dumps(dict(name="Conferência", steps=[
                    dict(role="Revisar", instruction="Conferir o documento.", after=[]),
                    dict(role="Resumir", instruction="Resumir o resultado.", after=[1])]))
            data = json.dumps(dict(type=event, **fields))
            self.wfile.write(f"event: {event}\ndata: {data}\n\n".encode())
            self.wfile.flush()


def validate(root, options, server):
    config, bins = root / "config", root / "bin"
    config.mkdir()
    bins.mkdir()
    (bins / "codex").symlink_to(Path(__file__).resolve())
    (bins / "agy").symlink_to(ROOT / "scripts/validate_chat.py")
    (bins / "claude").symlink_to(shutil.which("claude") if server else ROOT / "scripts/validate_chat.py")
    work = project(root, "Oficina", 1, "OFICINA-17")
    skill = root / ".agents/skills/seu-bugnaldo"
    fixture(skill, options.skill)
    plain = root / "Oficina/.claude/skills/analisar-documentos"
    plain.mkdir(parents=True)
    (plain / "SKILL.md").write_text("Leia DOCUMENTO-23 e resuma os resultados.")
    cfg = config / "workspace.json"
    cfg.write_text(json.dumps(dict(version=3, current=0, next=2, projects=[work],
                                   light=options.light, selected_agent="codex")))
    env = {k: os.environ[k] for k in ("DISPLAY", "XAUTHORITY", "LD_LIBRARY_PATH",
           "XDG_RUNTIME_DIR", "LIBGL_ALWAYS_SOFTWARE", "LP_NUM_THREADS") if k in os.environ}
    env.update(HOME=str(root), PATH=f"{bins}:/usr/bin:/bin", LANG="C.UTF-8",
               XDG_CONFIG_HOME=str(config), CLODAGY_CONFIG_DIR=str(config),
               PYTHONDONTWRITEBYTECODE="1")
    if server:
        env.update(CLAUDE_CONFIG_DIR=str(root / ".claude"),
                   ANTHROPIC_BASE_URL=f"http://127.0.0.1:{server.server_port}",
                   ANTHROPIC_API_KEY="local-test-only", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
                   DISABLE_AUTOUPDATER="1", HTTPS_PROXY="http://127.0.0.1:1",
                   HTTP_PROXY="http://127.0.0.1:1", NO_PROXY="127.0.0.1,localhost")

    def read():
        return json.loads(cfg.read_text())

    def teams():
        return read().get("teams", [])

    def receipts():
        run = read()["projects"][0].get("team_run") or {}
        return run.get("steps", [])

    def states():
        return [s["state"] for s in receipts()]

    def capture(name):
        if options.out:
            x("mousemove", 1, 898)
            time.sleep(.3)
            ImageGrab.grab(bbox=(0, 0, 1140, 900), xdisplay=env["DISPLAY"]).save(
                options.out / f"{name}-{'claro' if options.light else 'escuro'}.png")

    def primary(top=340, left=30, width=210):
        color = (0, 108, 98) if options.light else (118, 225, 205)
        shot = ImageGrab.grab(bbox=(left, top, left + width, 870), xdisplay=env["DISPLAY"]).convert("RGB")
        pixels = shot.load()
        for y in range(0, shot.height - 16, 2):
            for i in range(0, shot.width - 40, 4):
                # Ignore the thin accent border of a selected graph node.
                if pixels[i, y] == color and all(
                    pixels[i + n, y + dy] == color for n in range(0, 41, 4) for dy in (0, 3)
                ):
                    return left + 20 + i, top + y + 14
        return None

    def save_draft():
        click(*wait(lambda: primary(top=165, left=825, width=220)))

    def choose(name):
        # The Importar skill button follows the template selector, which is
        # only present after the first save. Locate its accent-colored text.
        capture("biblioteca")
        color = (0, 108, 98) if options.light else (118, 225, 205)
        pixels = ImageGrab.grab(xdisplay=env["DISPLAY"]).convert("RGB").load()
        points = [(x, y) for y in range(150, 270) for x in range(294, 710)
                  if pixels[x, y] == color]
        assert points, "Importar skill não visível na biblioteca"
        click(*points[len(points) // 2])
        time.sleep(.4)
        x("type", name)
        key("Return")
        wait(primary)

    turns = root / "turns.jsonl"
    app = subprocess.Popen([options.binary, root / "Oficina"], env=env, cwd=root)
    try:
        win = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", win, 0, 0, "windowsize", win, 1140, 900, "windowfocus", win)
        time.sleep(1.4)
        key("ctrl+alt+e")
        click(290, 76)  # Biblioteca
        choose("documentos")
        capture("manual")
        if server:
            click(170, 214)
            capture("pedido")
            assert server.requests == 0 and not teams()
            click(*wait(primary))
            wait(lambda: server.requests == 1, 15)
            button = wait(primary, 15)
            capture("sugestao")
            click(*button)
            assert not teams() and not turns.exists()
            save_draft()
            wait(teams)
            suggestion = teams()[0]
            assert suggestion["name"] == "Conferência"
            assert [s["after"] for s in suggestion["steps"]] == [[], [0]]
            assert all(s["requires_approval"] and s["agent"] == "codex" for s in suggestion["steps"])
            assert all(not s.get("requires_verdict") for s in suggestion["steps"])
            assert server.requests == 1 and not turns.exists()
            return
        key("Escape")
        choose("seu-bugnaldo")
        capture("fluxo-completo")
        assert not teams() and not turns.exists()
        click(211, 214)  # Implementar
        click(590, 258)
        capture("implementacao")
        click(408, 258)
        click(508, 258)
        click(713, 458)  # Revisão independente
        click(361, 611)  # Sol médio para o revisor
        capture("alto-risco")
        click(*wait(primary))
        capture("rascunho")
        click(476, 261)  # Desfazer importação
        assert not teams() and not turns.exists()
        choose("seu-bugnaldo")
        click(211, 214)
        for px in (408, 508, 590):
            click(px, 258)
        click(713, 458)
        click(361, 611)
        click(361, 611)  # Restaurar o perfil da skill
        click(361, 611)
        click(*wait(primary))
        save_draft()
        wait(teams)
        capture("equipe-salva")
        first = teams()[0]
        steps = first["steps"]
        assert first["skill_path"] == str(skill / "SKILL.md")
        assert [s["role"] for s in steps] == [
            "Triagem", "Dev sênior", "Roteiro QA", "Testes", "Revisão", "Validação QA"]
        assert [s["after"] for s in steps] == [[], [0], [0], [1], [1], [2, 3, 4]]
        assert steps[1]["model"]["id"] == "gpt-6.2-sol" and steps[1]["effort"] == "medium"
        assert steps[4]["omit_dependency_results"]
        assert steps[4]["model"]["id"] == "gpt-6.2-sol" and steps[4]["effort"] == "medium"
        assert all(s["requires_approval"] for s in steps[1:])
        assert [s["role"] for s in steps if s.get("requires_verdict")] == [
            "Testes", "Revisão", "Validação QA"]
        assert len(steps[2]["instruction"]) > 16000 and not turns.exists()

        click(327, 261)  # Reimportar como outra equipe
        wait(primary)
        click(301, 214)  # Só QA
        capture("qa")
        click(*wait(primary))
        save_draft()
        wait(lambda: len(teams()) == 2)
        assert teams()[0] == first
        assert teams()[1]["pipeline_goal"] == "{{tarefa}}"
        assert [s["role"] for s in teams()[1]["steps"] if s.get("requires_verdict")] == ["Validação QA"]
        (skill / "SKILL.md").write_text("Alteração posterior na cópia descartável.")
        x("mousemove", 1070, 700, "click", "--repeat", 10, 5)
        time.sleep(.5)
        capture("objetivo")
        a, b = wait(lambda: primary(700))
        click(a, b - 49)
        x("type", "Oficina-17")
        click(a, b)
        capture("revisar")
        assert not turns.exists()
        click(*wait(primary))
        wait(lambda: states() == ["Done", "AwaitingApproval"])
        assert len(turns.read_text().splitlines()) == 1
        release_x, release_y = wait(lambda: primary(top=360, left=670, width=420))
        click(release_x + 40, release_y - 48)
        x("type", "Candidato-42")
        capture("liberar")
        click(release_x, release_y)
        wait(lambda: states() == ["Done", "AwaitingVerdict"])
        qa = receipts()[1]
        assert qa["requires_verdict"]
        assert qa["verdict"] == dict(approved=True, evidence=QA_EVIDENCE, manual=False)
        assert qa.get("candidate") is None
        history = read()["projects"][0]["sessions"][str(qa["task"])]["chat"]
        assert history["outcome"] == "Completed"
        prompts = ["\n".join(i["text"] for i in json.loads(line)["params"]["input"]
                             if i["type"] == "text") for line in turns.read_text().splitlines()]
        assert len(prompts) == 2 and all("Oficina-17" in p for p in prompts)
        assert "MOMENTO: ROTEIRO" in prompts[0] and "Candidato-42" not in prompts[0]
        assert "MOMENTO: VALIDAÇÃO" in prompts[1] and "Candidato-42" in prompts[1]
        assert "RESPOSTA-DO-TESTE" not in prompts[1]
        assert '"approved":true' in prompts[1] and '"evidence":' in prompts[1]
        assert all(s["instruction"].strip() in p for s, p in zip(teams()[1]["steps"], prompts))
        capture("resultado")
    except Exception:
        capture("falha")
        raise
    finally:
        app.terminate()
        app.wait(timeout=7)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--light", action="store_true")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--skill", type=Path, help="Pasta da seu-bugnaldo com os três conjuntos de perfis")
    mode.add_argument("--claude", action="store_true", help="Usar o Claude Code instalado com canal HTTP local e skill fictícia")
    args = parser.parse_args()
    args.binary = args.binary.resolve()
    if args.out:
        args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-import-") as temp:
        if args.claude:
            with ThreadingHTTPServer(("127.0.0.1", 0), LocalPlanner) as service:
                service.requests = 0
                threading.Thread(target=service.serve_forever, daemon=True).start()
                try:
                    validate(Path(temp), args, service)
                finally:
                    service.shutdown()
        else:
            validate(Path(temp), args, None)
    print("Importação assistida com provedor local OK." if args.claude
          else "Importação, execução de QA e decisão pendente sem Git OK.")


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        codex_fixture(codex_reply)
    else:
        main()
