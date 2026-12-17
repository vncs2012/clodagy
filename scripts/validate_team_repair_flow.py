#!/usr/bin/python3
"""Exercise corrections in the classic team flow with manual release and a local recipe."""
import argparse
import json
from pathlib import Path
import tempfile

from validate_team_chat import DELIVERY, IMPLEMENTATION, QA, ROOT, VERDICT_GOAL, git, wait
from validate_team_correction import BROKEN_CANDIDATE, QA_FAIL, QA_PASS, CorrectionChat, role
from validate_team_resume import ResumeChat


RECIPE = dict(
    name="Conferir cadastro corrigido",
    kind="Validation",
    folder=".",
    command=(
        'grep -Fx "email=maria@example.test" cadastro.txt || exit 1\n'
        'touch "$HOME/recipe-checked"\n'
        'for n in $(seq 1 150); do\n'
        '    test -f "$HOME/release-recipe" && exit 0\n'
        '    sleep .1\n'
        'done\n'
        'exit 2'
    ),
)


class ClassicTeam(CorrectionChat):
    def seed_workspace(self):
        super().seed_workspace()
        workspace = self.read()
        project = workspace["projects"][0]
        team = workspace["teams"][0]
        team["steps"][2]["requires_approval"] = True
        project["recipes"] = [RECIPE]
        folder = self.home / "Projeto"
        head = git(folder, "rev-parse", "HEAD", env=self.env)
        (folder / "cadastro.txt").write_text(BROKEN_CANDIDATE, encoding="utf-8")
        (self.home / "first-dev-started").touch()
        receipts = []
        for i, (step, state) in enumerate(zip(team["steps"], ("Done", "Done", "Rejected", "Blocked"))):
            task = i + 2 if i < 3 else None
            receipts.append(dict(
                role=step["role"], after=step["after"], executor="Codex CLI", state=state, task=task,
                requires_approval=step.get("requires_approval", False),
                requires_verdict=step.get("requires_verdict", False),
                omit_dependency_results=step.get("omit_dependency_results", False),
            ))
            if task:
                project["sessions"][str(task)] = dict(
                    name=step["role"], agent="codex", tool="Codex CLI", parent_task=1, finished=True,
                    chat=dict(agent="codex", caption="Codex CLI", messages=[]),
                )
        receipts[2].update(
            verdict=dict(approved=False, evidence=QA_FAIL, manual=False),
            candidate=dict(head=head, fingerprint="v1:reproved-fixture"),
            validation_recipe=RECIPE,
        )
        project["team_run"] = dict(
            parent=1, name=team["name"], goal=VERDICT_GOAL, share=False,
            constraints=team["constraints"], criteria=team["criteria"],
            plan=team["steps"], steps=receipts,
        )
        workspace["next"] = 5
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")

    def run(self):
        return self.read()["projects"][0]["team_run"]

    def steps(self):
        return self.run()["steps"]


def validate(gui):
    before = gui.run()
    gui.key("ctrl+alt+e")
    gui.capture("classico-reprovado")
    gui.click_button("request-correction")
    gui.capture("classico-revisao")
    assert gui.run() == before and not gui.turns()
    gui.click_button("start-correction")
    gui.wait_states(["Done", "AwaitingApproval", "Waiting"])
    assert list(map(role, gui.prompts())) == [IMPLEMENTATION]
    _, qa, delivery = gui.steps()
    assert qa["requires_approval"] and qa["requires_verdict"] and qa["omit_dependency_results"]
    assert qa["validation_recipe"] == RECIPE
    assert qa["task"] is None and delivery["task"] is None
    assert not (gui.home / "recipe-checked").exists()

    prefix = ["Done"]
    if gui.options.resume:
        gui.stop()
        gui.start()
        gui.key("ctrl+alt+e")
        gui.wait_states(["Done", "Interrupted", "Interrupted"])
        gui.capture("classico-interrompido")
        gui.click(*wait(lambda: ResumeChat.primary(gui, (30, 135, 490, 330))))
        gui.capture("classico-previa")
        gui.click_button("start-correction")
        prefix = []
        gui.wait_states(["AwaitingApproval", "Waiting"])
        assert list(map(role, gui.prompts())) == [IMPLEMENTATION]
        assert gui.steps()[0]["validation_recipe"] == RECIPE
        archive = gui.read()["projects"][0]["team_history"]
        assert [row["kind"] for row in archive] == ["Round", "Correction"]
        assert archive[0]["steps"][2]["verdict"]["evidence"] == QA_FAIL
        assert archive[1]["steps"][0]["task"]
        assert gui.run()["info"]["kind"] == "Resume"

    gui.capture("classico-liberacao-qa")
    # Ambos ficam no mesmo card lateral. Aqui a ação é "Liberar etapa".
    gui.click_button("request-correction")
    wait((gui.home / "recipe-checked").exists, seconds=12)
    gui.wait_states(prefix + ["AwaitingVerdict", "Waiting"])
    assert list(map(role, gui.prompts())) == [IMPLEMENTATION, QA]
    assert gui.steps()[-1]["task"] is None
    (gui.home / "release-recipe").touch()

    gui.wait_states(prefix + ["Done", "Done"])
    assert list(map(role, gui.prompts())) == [IMPLEMENTATION, QA, DELIVERY]
    qa = gui.steps()[-2]
    assert qa["verdict"] == dict(approved=True, evidence=QA_PASS, manual=False)
    assert qa["validation_recipe"] == RECIPE
    assert qa["validation"]["code"] == 0 and qa["validation"]["task"]
    assert all(qa["validation"][key] == qa["candidate"][key] for key in ("head", "fingerprint"))
    assert gui.run()["previous"][0]["steps"] == before["steps"]
    gui.capture("classico-entrega-liberada")
    print("OK | fluxo clássico, liberação manual de QA, receita no mesmo candidato e entrega")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/clodagy")
    parser.add_argument("--out", type=Path, help="Pasta para as capturas de tela")
    parser.add_argument("--resume", action="store_true", help="Reiniciar antes da liberação do QA")
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.scenario = "pass"
    options.project = True
    options.light = options.parallel = options.short = False
    if options.out is not None:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-classic-repair-") as folder:
        with ClassicTeam(Path(folder), options) as gui:
            try:
                validate(gui)
            except Exception:
                gui.capture("classico-falha")
                raise


if __name__ == "__main__":
    main()
