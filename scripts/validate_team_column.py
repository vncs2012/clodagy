#!/usr/bin/python3
"""Drag cards through a disposable desktop, real Git and a simulated local skill."""
import argparse
import json
import subprocess
from pathlib import Path
import sys
import tempfile
import time

from validate_team_full_flow import FIRST, SECOND, ROLES, FullFlowChat, git
from validate_team_import import fixture as create_skill
from validate_team_chat import ROOT, wait

SKILL = "Orquestração pela skill"
URL = "https://gitlab.example.com/grupo/demo/-/issues/71"


def reply(home, cwd, scenario, role, goal, prompt):
    if scenario in ("column-queue", "column-limit"):
        number = int(goal.split()[-1])
        assert role == SKILL and "SKILL.md" in prompt and "Automação do Quadro" in prompt
        assert cwd.is_relative_to(home / "config/worktrees")
        (home / f"started-{number}").write_text(str(cwd))
        wait(lambda: (home / f"release-{number}").exists(), seconds=120)
        return json.dumps(dict(clodagy="report", evidence=f"Diagnóstico do cartão {number}"))
    assert goal == FIRST and URL in prompt and "Automação do Quadro" in prompt
    assert cwd.is_relative_to(home / "config/worktrees")
    if role == SKILL:
        assert "SKILL.md" in prompt
    if scenario == "column-block":
        return json.dumps(dict(clodagy="blocked", evidence="Qual é o perfil autorizado?"))
    if scenario == "column-report":
        return json.dumps(dict(clodagy="report", evidence="Diagnóstico sem edição"))
    if role not in (SKILL, ROLES[0]):
        assert "Parecer obrigatório" in prompt
        approved = role != "QA do cartão" or (cwd / "resultado.txt").read_text().strip() == "corrigido"
        return json.dumps(dict(approved=approved, evidence="Validado" if approved else "Faltou campo"))
    corrected = "Correção solicitada" in prompt
    (cwd / "resultado.txt").write_text("corrigido\n" if corrected else "inicial\n")
    git(cwd, "add", "resultado.txt")
    git(cwd, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.test",
        "commit", "--quiet", "-m", goal)
    if scenario == "column-reject" or (scenario == "column-retry" and not corrected):
        return json.dumps(dict(clodagy="rejected", evidence="Faltou campo"))
    return json.dumps(dict(clodagy="ready", evidence="Cadastro corrigido",
                           head=git(cwd, "rev-parse", "HEAD") if scenario != "column-stale" else "a" * 40,
                           tests=dict(approved=True, evidence="Teste automatizado passou"),
                           qa=dict(approved=True, evidence="Critério verificado")))


class ColumnChat(FullFlowChat):
    def seed_workspace(self):
        super().seed_workspace()
        self.env["CLODAGY_AI_MEMORY"] = str(self.home / "disabled")
        state = self.read()
        project = state["projects"][0]
        room = project["sessions"]["2"]["team_chat"]
        if self.options.scenario != "column-team":
            skill = self.home / ".agents" / "skills" / "seu-bugnaldo"
            create_skill(skill, None)
            entry = str(skill / "SKILL.md")
            step = dict(role=SKILL, instruction="Siga o roteiro da equipe.", agent="codex",
                        after=[], skill_entry=entry)
            room["team"] = dict(name="seu-bugnaldo · Fluxo completo", steps=[step], skill_path=entry)
            state["teams"] = [room["team"]]
        if self.options.scenario in ("column-claude", "column-models"):
            from validate_team_continuation import CLAUDE
            for name in ("claude", "claude-empresa"):
                (self.bins / name).symlink_to(Path(__file__).resolve())
            room["team"]["steps"][0]["agent"] = CLAUDE
            room["coordinator"] = CLAUDE
            caption = "Claude Code · claude-empresa"
            session = project["sessions"]["2"]
            session.update(agent=CLAUDE, tool=caption)
            session["chat"].update(agent=CLAUDE, caption=caption)
        board = room["board"]
        if self.options.scenario == "column-confirm":
            board["mode"] = "Confirm"
        board["cards"][0].update(member=None, source=dict(url=URL, labels=["cadastro"]))
        if self.options.scenario in ("column-queue", "column-limit"):
            board.update(last_id=5, cards=[
                dict(id=i, title=f"Tarefa {i}", details="", member=0, status="Todo", last_task=None,
                     rules=dict(areas="cadastro" if i <= 2 else "", after=[]))
                for i in range(1, 6)
            ])
            if self.options.scenario == "column-limit":
                for card in board["cards"]:
                    card["rules"] = dict(areas="", after=[1] if card["id"] == 4 else [])
        if self.options.scenario == "column-large":
            project_dir = self.home / "Projeto"
            # Reuse one blob to cross both the 4 MiB debug listing and 64 MiB content limits.
            blob = subprocess.check_output(["git", "hash-object", "-w", "--stdin"],
                                           cwd=project_dir, input=b"x" * 4096).decode().strip()
            index = "".join(f"100644 {blob}\tmodulo/arquivo-rastreado-{n:05}.txt\n"
                            for n in range(23000))
            subprocess.run(["git", "update-index", "--index-info"], input=index.encode(),
                           cwd=project_dir, check=True)
            git(project_dir, "checkout-index", "--all")
            git(project_dir, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.test",
                "commit", "--quiet", "-m", "Projeto grande")
        remote = "https://gitlab.example.com/grupo/demo.git"
        if self.options.scenario in ("column-shared", "column-foreign", "column-https"):
            profiles = self.home / "local.json"
            profiles.write_text(json.dumps(dict(projetos=dict(
                alpha=dict(gitlab_host="gitlab.example.com", board="grupo/demo",
                           repositorio="code/alpha", etiqueta_projeto="PROJETO::ALPHA-1"),
                beta=dict(gitlab_host="gitlab.example.com", board="grupo/demo",
                          repositorio="code/beta", etiqueta_projeto="PROJETO::BETA-2"),
            ))))
            self.env["GRT_CONFIG"] = str(profiles)
            board["cards"][0]["source"]["labels"] = ["ALPHA::BETA", "PROJETO::ALPHA-1"]
            remote = "ssh://git@gitlab.example.com:322/code/alpha.git"
            if self.options.scenario == "column-https":
                remote = "https://tester:fixture-only@gitlab.example.com/code/alpha.git"
            elif self.options.scenario == "column-foreign":
                git(self.home / "Projeto", "remote", "add", "secondary", remote)
                remote = "ssh://git@gitlab.example.com:322/code/beta.git"
            else:
                board["cards"][0].update(status="Blocked", flow_failure="Bloqueio anterior")
        git(self.home / "Projeto", "remote", "add", "origin", remote)
        self.cfg.write_text(json.dumps(state, ensure_ascii=False))


def choose_models(gui):
    team = gui.room()["team"]
    gui.click(812, 134)  # Configuração de arraste e da sala
    gui.x("mousemove", 850, 482, "click", "--repeat", 8, "5")
    time.sleep(.6)
    gui.click(825, 509)  # Perfil e modelo do orquestrador
    gui.click(424, 456)  # Consultar CLI
    gui.click(365, 534)  # Confiar e consultar
    time.sleep(1)
    gui.click(808, 470)
    gui.click(380, 544)  # Modelo simulado
    gui.click(807, 515)
    gui.click(371, 588)  # Médio
    gui.click(380, 622)
    wait(lambda: gui.room()["board"].get("models"))
    gui.click(430, 230)  # Menu do primeiro cartão
    gui.click(480, 312)  # Modelo do cartão
    gui.click(805, 466)
    gui.click(370, 574)  # Outro modelo
    gui.click(805, 525)
    gui.click(361, 638)  # Extra alto
    gui.capture("modelo-cartao")
    gui.click(365, 636)
    wait(lambda: gui.cards()[FIRST].get("models"))
    assert not gui.turns()
    gui.quit()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.team_tab(610)
    board = gui.room()["board"]
    assert gui.room()["team"] == team
    assert board["models"]["0"]["model"]["id"] == "fixture"
    assert board["models"]["0"]["effort"] == "medium"
    choice = gui.cards()[FIRST]["models"]["0"]
    assert choice["model"]["id"] == "other" and choice["effort"] == "xhigh", choice
    assert not gui.cards()[SECOND].get("models") and not gui.turns()
    gui.capture("modelos-reaberto")


def validate_queue(gui):
    def active():
        return {int(f.name.split("-")[1]) for f in gui.home.glob("started-*")
                if not (gui.home / f.name.replace("started", "release")).exists()}

    def release(n):
        (gui.home / f"release-{n}").touch()
        wait(lambda: gui.cards()[f"Tarefa {n}"]["status"] == "Review", seconds=20)

    limited = gui.options.scenario == "column-limit"
    if limited:
        gui.click(810, 134)
        gui.click(809, 518)
        gui.capture("limite")
        gui.key("Escape")
        wait(lambda: gui.room()["board"].get("schedule", {}).get("limit") == 2)
        gui.quit()
        gui.start()
        gui.key("ctrl+alt+e")
        gui.team_tab(610)
        assert gui.room()["board"]["schedule"]["limit"] == 2
    for n in range(1, 5 if limited else 6):
        y = 263
        gui.x("mousemove", 293, y, "sleep", .2, "mousedown", 1, "sleep", .15,
              "mousemove", 335, y, "sleep", .2, "mousemove", 500, 453,
              "sleep", .3, "mouseup", 1)
        time.sleep(.55)
        gui.capture(f"fila-{n}")
        if limited:
            if n < 3:
                wait(lambda: n in active(), seconds=18)
            assert 3 not in active() and 4 not in active()
            continue
        if n in (1, 3, 4):
            wait(lambda: n in active(), seconds=18)
        assert 2 not in active() and 5 not in active()
    if limited:
        assert active() == {1, 2}
        release(1)
        wait(lambda: active() == {2, 3})
        release(2)
        release(3)
        time.sleep(.7)
        gui.capture("aguarda-dependencia")
        assert not active() and len(gui.turns()) == 3
        gui.click(759, 289)
        gui.click(*wait(lambda: gui.primary((280, 370, 890, 780))))
        wait(lambda: active() == {4}, seconds=15)
        release(4)
        assert gui.cards()["Tarefa 1"]["status"] == "Done"
        return
    assert active() == {1, 3, 4}, active()
    assert len(gui.room()["parallel"]) == 2
    gui.capture("tres-simultaneos")
    gui.click(544, 608)  # Focar execução do terceiro cartão
    wait(lambda: gui.room()["board"]["active"] == 3)
    assert active() == {1, 3, 4}
    release(3)
    wait(lambda: active() == {1, 4, 5})
    gui.capture("reposicao")
    release(1)
    wait(lambda: active() == {2, 4, 5})
    release(5)
    release(4)
    release(2)
    assert not gui.room().get("parallel") and not gui.room()["board"]["active"]
    assert len(gui.turns()) == 5 and len({turn["cwd"] for turn in gui.turns()}) == 5
    assert len(gui.room()["history"]) == 4
    assert len({card["last_task"] for card in gui.cards().values()}) == 5
    for n in range(1, 6):
        assert f"cartão {n}" in gui.cards()[f"Tarefa {n}"]["report"]
    gui.capture("fila-concluida")


def validate(gui):
    scenario = gui.options.scenario
    gui.key("ctrl+alt+e")
    gui.team_tab(610 if scenario != "column-team" else 595)
    gui.capture("inicio")
    if scenario in ("column-queue", "column-limit"):
        return validate_queue(gui)
    if scenario == "column-models":
        choose_models(gui)
    # Drag from the title, above the clickable issue link.
    y = 306 if scenario == "column-team" else 263

    def drag():
        x = 770 if scenario == "column-shared" else 316
        gui.x("mousemove", x, y, "sleep", .2, "mousedown", 1, "sleep", .15,
              "mousemove", x + 19, y, "sleep", .2, "mousemove", 505, 455,
              "sleep", .3, "mouseup", 1)

    drag()
    if scenario in ("column-confirm", "column-claude", "column-models"):
        time.sleep(.6)
        gui.capture("confirmacao")
        assert not gui.turns() and gui.cards()[FIRST]["status"] == "Todo"
        gui.key("Escape")
        assert not gui.turns() and gui.cards()[FIRST]["status"] == "Todo"
        drag()
        gui.click(*wait(lambda: gui.primary((280, 370, 890, 780))))
    time.sleep(.9)
    gui.capture("execucao")
    if scenario == "column-foreign":
        wait(lambda: gui.cards()[FIRST]["status"] == "Blocked")
        assert not gui.turns()
        assert "code/alpha" in gui.cards()[FIRST]["flow_failure"]
        return
    expected = "Blocked" if scenario in ("column-block", "column-reject", "column-stale") else "Review"
    def finished():
        card = gui.cards()[FIRST]
        return card["status"] in ("Blocked", "Review") and card.get("flow_failure") != "Bloqueio anterior"
    wait(finished, seconds=90 if scenario == "column-large" else 45)
    card = gui.cards()[FIRST]
    assert card["status"] == expected, card
    assert not gui.room()["board"]["active"] and gui.cards()[SECOND]["status"] == "Todo"
    assert not (gui.home / "Projeto/resultado.txt").exists()
    turns = gui.turns()
    assert len({t["cwd"] for t in turns}) == 1
    assert len(turns) == {"column-team": 8, "column-retry": 2, "column-reject": 2}.get(scenario, 1), turns
    if scenario == "column-large":
        [checkpoint] = (gui.home / "Projeto/.git/worktrees").glob("*/clodagy-checkpoints/*/*.json")
        assert checkpoint.stat().st_size < 10 * 1024**2
    gui.capture("resultado")
    if expected == "Blocked":
        assert card["flow_failure"] and not card.get("review")
    elif scenario == "column-report":
        assert card["report"] and not card.get("review")
        gui.click(756, 356)
        gui.click(*wait(lambda: gui.primary((280, 370, 890, 780))))
        wait(lambda: gui.cards()[FIRST]["status"] == "Done")
    else:
        if scenario in ("column-claude", "column-models"):
            assert Path(turns[0]["args"][0]).name == "claude-empresa"
            assert card["review"]["candidate"]["head"] == git(turns[0]["cwd"], "rev-parse", "HEAD")
            # The grant covers another drag in this room only for this session.
            drag()
            wait(lambda: gui.cards()[SECOND]["status"] == "Review", seconds=18)
            assert len(gui.turns()) == 2 and gui.turns()[1]["cwd"] != turns[0]["cwd"]
            assert gui.cards()[FIRST] == card and gui.cards()[SECOND]["report"]
            if scenario == "column-models":
                for turn, model, effort in zip(gui.turns(), ["other", "fixture"], ["xhigh", "medium"]):
                    assert not {"--resume", "--continue"}.intersection(turn["args"])
                    assert any(r.get("model") == model for r in turn["controls"]), turn["controls"]
                    assert any(r.get("settings", {}).get("effortLevel") == effort
                               for r in turn["controls"]), turn["controls"]
            gui.capture("segundo-cartao")
            return
        assert card["review"]["candidate"]["head"] == turns[-1]["head"]
        assert len(card["review"]["steps"]) == (4 if scenario == "column-team" else 1)
        if scenario == "column-retry":
            gui.click(gui.width - 210, 82)  # Decisões
            gui.click(599, 412)  # Ver alterações
            time.sleep(.9)
            gui.capture("fila-revisao")
            assert gui.cards()[FIRST]["status"] == "Review"
            gui.team_tab(610)
            gui.click(771, 382)  # Revisar integração no cartão
            time.sleep(1.5)
            gui.capture("integracao")
            gui.click(182, 689)
            gui.click(890, 739)
            wait(lambda: gui.cards()[FIRST]["status"] == "Done", seconds=12)
            assert (gui.home / "Projeto/resultado.txt").read_text().strip() == "corrigido"
            gui.capture("concluido")


if __name__ == "__main__":
    if Path(sys.argv[0]).name in ("claude", "claude-empresa"):
        import validate_team_continuation as protocol
        def respond(prompt):
            if SECOND in prompt:
                assert URL not in prompt and "Automação do Quadro" in prompt
                return json.dumps(dict(clodagy="report", evidence="Diagnóstico do segundo cartão"))
            return reply(Path.home(), Path.cwd(), "column-claude", SKILL, FIRST, prompt)

        protocol.respond = respond
        protocol.claude_fixture(models=[
            dict(value=value, displayName=name, supportsEffort=True,
                 supportedEffortLevels=["medium", "xhigh"])
            for value, name in [("fixture", "Modelo simulado"), ("other", "Outro modelo")]
        ])
        raise SystemExit
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--scenario", choices=["retry", "reject", "report", "team", "confirm", "block", "stale", "claude", "models", "queue", "limit", "shared", "foreign", "https", "large"], default="retry")
    parser.add_argument("--light", action="store_true")
    options = parser.parse_args()
    options.scenario = "column-" + options.scenario
    options.binary = options.binary.resolve()
    options.project = True
    options.parallel = False
    options.verdict = None
    if options.out:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-column-") as folder:
        with ColumnChat(Path(folder), options) as gui:
            try:
                validate(gui)
            except Exception:
                gui.capture("falha")
                print(gui.states(), gui.cards().get(FIRST), gui.turns())
                raise
    print("OK", options.scenario)
