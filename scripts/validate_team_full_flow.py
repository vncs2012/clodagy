#!/usr/bin/python3
"""Validate two isolated full-flow board cards with a disposable Codex fixture."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from validate_team_autonomy import AutonomyChat, TOKENS
from validate_team_chat import ROOT, wait

FIRST = "Corrigir cadastro 71"
SECOND = "Corrigir recibo 82"
ROLES = ("Implementacao", "Testes", "Revisao")


def git(cwd, *args):
    return subprocess.check_output(
        ["git", *args], cwd=cwd, text=True, stderr=subprocess.PIPE
    ).strip()


def fixture():
    if "--version" in sys.argv:
        print("codex 0.0.1")
        return
    if "--help" in sys.argv:
        print("app-server  Interface de teste")
        return
    if "app-server" not in sys.argv[1:]:
        raise SystemExit("A fixture só aceita app-server, --version e --help.")

    def send(**frame):
        print(json.dumps({"jsonrpc": "2.0", **frame}, ensure_ascii=False), flush=True)

    home = Path(os.environ["HOME"])
    scenario = (home / "scenario").read_text(encoding="utf-8")
    thread = f"fixture-{os.getpid()}"
    for line in sys.stdin:
        request = json.loads(line)
        method, request_id = request.get("method"), request.get("id")
        params = request.get("params", {})
        if method == "initialize":
            send(id=request_id, result={"protocolVersion": 1})
        elif method == "account/read":
            send(id=request_id, result={"account": {"type": "chatgpt"}})
        elif method == "skills/list":
            send(id=request_id, result={"data": []})
        elif method == "model/list":
            send(id=request_id, result={"data": [{
                "id": "fixture", "model": "fixture", "displayName": "Modelo simulado",
                "defaultReasoningEffort": "medium",
                "supportedReasoningEfforts": [{"reasoningEffort": "medium"}],
            }], "nextCursor": None})
        elif method in ("thread/start", "thread/resume"):
            send(id=request_id, result={"thread": {"id": thread}, "model": "fixture",
                                       "reasoningEffort": "medium"})
        elif method == "turn/start":
            turn = f"turn-{os.getpid()}"
            prompt = "\n".join(item["text"] for item in params["input"] if item["type"] == "text")
            role = prompt.partition("\nFunção na equipe\n")[2].split("\n", 1)[0]
            goal = prompt.partition("\nObjetivo comum\n")[2].split("\n", 1)[0]
            cwd = Path.cwd()
            if scenario.startswith("column-"):
                from validate_team_column import reply
                answer = reply(home, cwd, scenario, role, goal, prompt)
            else:
                assert role in ROLES and goal in (FIRST, SECOND), (role, goal, prompt)
            if not scenario.startswith("column-") and role == ROLES[0]:
                filename = f"resultado-{goal[-2:]}.txt" if scenario == "integration" else "resultado.txt"
                (cwd / filename).write_text(goal + "\n", encoding="utf-8")
                git(cwd, "add", filename)
                git(cwd, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.test",
                    "commit", "--quiet", "-m", goal)
                if scenario == "dirty" and goal == FIRST:
                    (cwd / "nao-registrado.txt").write_text("alteração pendente", encoding="utf-8")
            head = git(cwd, "rev-parse", "HEAD")
            with (home / "turns.jsonl").open("a", encoding="utf-8") as log:
                log.write(json.dumps(dict(role=role, title=goal, cwd=str(cwd), head=head),
                                     ensure_ascii=False) + "\n")
            running = {"id": turn, "status": "inProgress"}
            send(id=request_id, result={"turn": running})
            send(method="turn/started", params={"threadId": thread, "turn": running})
            approved = not (scenario == "failure" and goal == FIRST and role == "Testes")
            if not scenario.startswith("column-"):
                answer = "Implementado." if role == ROLES[0] else json.dumps({
                    "approved": approved, "evidence": f"HEAD {head} verificado pela fixture."
                })
            send(method="item/completed", params={"threadId": thread, "turnId": turn, "item": {
                "id": f"{turn}-message", "type": "agentMessage", "text": answer,
            }})
            send(method="thread/tokenUsage/updated", params={
                "threadId": thread, "turnId": turn,
                "tokenUsage": {"total": TOKENS, "last": TOKENS},
            })
            send(method="turn/completed", params={
                "threadId": thread, "turn": {"id": turn, "status": "completed"},
            })
        elif request_id is not None:
            send(id=request_id, error={"code": -32601, "message": f"Método não simulado: {method}"})


class FullFlowChat(AutonomyChat):
    def seed_workspace(self):
        super().seed_workspace()
        workspace = self.read()
        team = dict(name="Oficina", steps=[
            dict(role=ROLES[0], agent="codex", instruction="Implemente e crie um commit.", after=[]),
            dict(role=ROLES[1], agent="codex", instruction="Teste o candidato.", after=[0],
                 requires_verdict=True),
            dict(role=ROLES[2], agent="codex", instruction="Revise o candidato.", after=[0],
                 requires_verdict=True, omit_dependency_results=True),
        ])
        project = workspace["projects"][0]
        command = "test -s resultado-*.txt" if self.options.scenario == "integration" else "test -s resultado.txt"
        project["recipes"] = [dict(name="Verificar resultado", command=command,
                                   folder=".", kind="Validation")]
        room = project["sessions"]["2"]["team_chat"]
        room["team"] = team
        room["board"] = dict(cards=[
            dict(id=i, title=title, details="Confira o resultado.", member=0,
                 status="Todo", last_task=None)
            for i, title in enumerate((FIRST, SECOND), 1)
        ], last_id=2, active=None)
        workspace["teams"] = [team]
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")
        project_dir = self.home / "Projeto"
        git(project_dir, "init", "--quiet")
        git(project_dir, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.test",
            "commit", "--quiet", "--allow-empty", "-m", "Base")
        (self.home / "scenario").write_text(self.options.scenario, encoding="utf-8")
        simulated = self.bins / "codex"
        simulated.unlink()
        simulated.symlink_to(Path(__file__).resolve())

    def open_room(self):
        self.key("ctrl+alt+e")
        assert [step["role"] for step in self.room()["team"]["steps"]] == list(ROLES)

    def open_full_flow(self):
        # Lote com validação fica ao lado de Autonomia.
        x, y = wait(self.new_card_action)
        self.click(x + 290, y)
        time.sleep(.6)
        self.click(324, 572)  # Etapa com parecer
        self.click(325, 610)  # Testes
        self.click(324, 629)  # Receita de validação
        self.click(324, 668)  # Verificar resultado
        return wait(self.start_batch_action, seconds=20)


def validate(gui):
    gui.open_room()
    gui.open_board()
    gui.capture("01-quadro")
    confirm = gui.open_full_flow()
    assert not gui.turns() and gui.cards()[FIRST]["status"] == "Todo"
    gui.capture("02-previa")
    gui.click(*confirm)
    expected = "Blocked" if gui.options.scenario in ("failure", "dirty") else "Review"
    wait(lambda: gui.cards()[FIRST]["status"] == expected, seconds=90)
    if gui.options.scenario in ("failure", "dirty"):
        assert gui.cards()[SECOND]["status"] == "Todo"
        time.sleep(1)
        assert all(turn["title"] == FIRST for turn in gui.turns())
    else:
        wait(lambda: gui.cards()[SECOND]["status"] == "Review", seconds=90)
        turns = gui.turns()
        assert len(turns) == 6, turns
        paths = set()
        for title in (FIRST, SECOND):
            matches = [turn for turn in turns if turn["title"] == title]
            assert {turn["role"] for turn in matches} == set(ROLES), matches
            assert len({turn["cwd"] for turn in matches}) == 1, matches
            assert len({turn["head"] for turn in matches}) == 1, matches
            card = gui.cards()[title]
            assert card["review"]["candidate"]["head"] == matches[0]["head"], card
            assert card["review"]["candidate"]["fingerprint"].startswith("v1:"), card
            assert Path(card["review"]["worktree"]) == Path(matches[0]["cwd"]), card
            evidence = card["review"]["steps"]
            assert {step["role"] for step in evidence} == set(ROLES), evidence
            assert all(step["state"] == "Concluída" for step in evidence), evidence
            assert any(step.get("validation") for step in evidence), evidence
            assert all(step.get("verdict") for step in evidence if step["role"] != ROLES[0])
            paths.add(matches[0]["cwd"])
        assert len(paths) == 2, paths
        assert all(Path(path) != gui.home / "Projeto" for path in paths)
        assert not list((gui.home / "Projeto").glob("resultado*.txt"))
    gui.capture("03-resultado")
    cards = gui.cards()
    gui.quit()
    gui.start()
    gui.open_room()
    gui.open_board()
    assert gui.cards() == cards
    if gui.options.scenario == "integration":
        gui.capture("04-reaberto")
        gui.click(766, 378)  # Revisar integração no primeiro cartão em Sua decisão.
        time.sleep(2)
        gui.capture("05-integracao")
        expected_head = cards[FIRST]["review"]["candidate"]["head"]
        gui.click(182, 679)
        gui.click(890, 729)
        wait(lambda: git(gui.home / "Projeto", "rev-parse", "HEAD") == expected_head, seconds=20)
        wait(lambda: gui.cards()[FIRST]["status"] == "Done", seconds=20)
        assert gui.cards()[FIRST]["review"] == cards[FIRST]["review"]
        assert gui.cards()[SECOND]["status"] == "Review"
        gui.capture("06-integrado")
        gui.key("Escape")  # Voltar ao quadro após a confirmação Git.
        gui.click(766, 378)  # Revisar integração no primeiro cartão em Sua decisão.
        time.sleep(2)
        gui.capture("07-segunda-integracao")
        from PIL import ImageGrab
        warning = ImageGrab.grab(bbox=(175, 475, 965, 510), xdisplay=gui.display).convert("RGB")
        assert sum(1 for pixel in warning.getdata()
                   if pixel[0] > 150 and pixel[0] > pixel[1] * 1.3
                   and pixel[0] > pixel[2] * 1.3) > 30
        assert gui.primary((800, 520, 970, 600)) is None
        assert git(gui.home / "Projeto", "rev-parse", "HEAD") == expected_head
        assert gui.cards()[SECOND]["status"] == "Review"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--scenario", choices=("standard", "failure", "dirty", "integration"),
                        default="standard")
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.project = True
    options.light = options.parallel = False
    options.verdict = None
    if options.out:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-full-flow-") as folder:
        with FullFlowChat(Path(folder), options) as gui:
            try:
                validate(gui)
            except Exception:
                gui.capture("falha")
                raise
    print(f"OK | fluxo completo de cartões | {options.scenario}")


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fixture()
    else:
        main()
