#!/usr/bin/python3
"""Validate team worktree routing and sequential dispatch in a disposable Xvfb session."""
import argparse
import json
import os
from pathlib import Path
import sys
import tempfile
import time

from validate_team_chat import INITIAL_CODE, ROOT, VERDICT_GOAL, TeamChat, fixture, git, wait
from validate_team_correction import role
from validate_team_resume import ResumeChat


FIRST = "Cadastro A"
SECOND = "Cadastro B"
QA = "QA"
TESTS = "Testes"
INTEGRATION = "Integração"
WRITES = {FIRST: "cadastro A\n", SECOND: "cadastro B\n"}
STEPS = [
    (FIRST, []),
    (SECOND, []),
    (QA, [0]),
    (TESTS, [2]),
    (INTEGRATION, [1, 3]),
]


def reply(prompt):
    home = Path(os.environ["HOME"])
    task = role(prompt)
    candidate = Path("cadastro.txt")
    if task in WRITES:
        label = "a" if task == FIRST else "b"
        candidate.write_text(WRITES[task], encoding="utf-8")
        (home / f"started-{label}").touch()
        wait((home / f"release-{label}").exists, seconds=45)
        return f"Cadastro preparado por {task}."
    if task in (QA, TESTS):
        assert candidate.read_text(encoding="utf-8") == WRITES[FIRST]
        if task == QA:
            return json.dumps({"approved": True, "evidence": "Cadastro A conferido."})
        return "Cadastro A passou nos testes."
    raise AssertionError(f"Etapa inesperada: {task!r}")


class ParallelismChat(ResumeChat):
    width = 1240
    height = 1000

    @property
    def project(self):
        return self.home / "Projeto"

    def seed_workspace(self):
        TeamChat.seed_workspace(self)
        if self.options.scenario != "sequence":
            self.seed_candidate(self.project)
            steps = STEPS
        else:
            (self.project / "cadastro.txt").write_text(INITIAL_CODE, encoding="utf-8")
            steps = STEPS[:2]
        workspace = self.read()
        if self.options.scenario == "recipe":
            steps = [(FIRST, []), (QA, [0]), (TESTS, [1])]
            workspace["projects"][0]["recipes"] = [
                dict(name="Conferir Cadastro A", kind="Validation", folder=".",
                     command="grep -qx 'cadastro A' cadastro.txt")
            ]
        workspace["teams"][0]["steps"] = [
            dict(role=label, agent="codex", instruction=f"Execute a etapa {label}.",
                 after=dependencies, requires_verdict=label == QA)
            for label, dependencies in steps
        ]
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")
        simulated = self.bins / "codex"
        simulated.unlink()
        simulated.symlink_to(Path(__file__).resolve())

    def review_round(self):
        self.start_full_round()
        self.type(f"@todos {VERDICT_GOAL}")
        self.key("ctrl+Return")
        wait(lambda: self.room().get("pending"))
        assert not self.turns()
        self.capture(f"{self.options.scenario}-00-previa")

    def start_barrier(self, label):
        wait((self.home / f"started-{label}").exists, seconds=20)

    def release(self, label):
        (self.home / f"release-{label}").touch()

    def role_directories(self):
        return {role(prompt): Path(turn["cwd"]) for prompt, turn in zip(self.prompts(), self.turns())}

    def open_flow(self):
        self.click(66, 260)

    def toggle_parallelism(self):
        self.click(574, 130)

    def select_mode(self, x):
        self.toggle_parallelism()
        # The verdict badge wraps the checkpoints action onto a second row.
        self.click(x, 177 if self.options.scenario == "sequence" else 213)

    def start_reviewed_round(self):
        self.toggle_parallelism()
        self.click_button("start-full")

    def prepare_worktrees(self):
        self.review_round()
        self.select_mode(602)
        self.click(272, 435)  # Cadastro A em pasta própria.
        self.click(272, 485)  # Cadastro B em pasta própria.
        worktrees = self.config / "worktrees"
        assert not worktrees.exists() and not self.turns()
        self.capture(f"{self.options.scenario}-01-rotas-e-integracao")
        self.click(*wait(lambda: self.primary((258, 690, 408, 920))))
        prepared = wait(lambda: folders_if_ready(worktrees))
        assert not self.turns() and self.room().get("pending")
        self.capture(f"{self.options.scenario}-02-pastas-preparadas")
        return prepared


def validate_worktrees(gui):
    base = git(gui.project, "rev-parse", "HEAD", env=gui.env)
    dirty = "alteração local da principal\n"
    (gui.project / "cadastro.txt").write_text(dirty, encoding="utf-8")
    (gui.project / "somente-local.txt").write_text("fora do commit\n", encoding="utf-8")
    prepared = gui.prepare_worktrees()
    for path in prepared:
        assert (path / "cadastro.txt").read_text(encoding="utf-8") == INITIAL_CODE
        assert not (path / "somente-local.txt").exists()
        assert git(path, "rev-parse", "HEAD", env=gui.env) == base
    gui.start_reviewed_round()
    gui.start_barrier("a")
    gui.start_barrier("b")
    gui.wait_states(["Running", "Running", "Waiting", "Waiting", "Blocked"])
    directories = gui.role_directories()
    assert set(directories) == {FIRST, SECOND}
    assert set(directories.values()) == set(prepared)
    assert all((directories[task] / "cadastro.txt").read_text(encoding="utf-8") == contents
               for task, contents in WRITES.items())
    gui.open_flow()
    time.sleep(1)
    gui.capture("worktrees-03-escritores-simultaneos")
    gui.key("ctrl+alt+i")
    gui.capture("worktrees-04-pendencias")
    gui.key("ctrl+alt+e")
    gui.release("a")
    gui.release("b")
    gui.wait_states(["Done", "Done", "Done", "Done", "Blocked"])

    a, b, qa, tests, integration = gui.steps()
    assert a["checkout_writer"] and b["checkout_writer"]
    assert a["checkout"]["branch"] != b["checkout"]["branch"]
    assert a["checkout"]["base_commit"] == b["checkout"]["base_commit"] == base
    assert a["checkout"] == qa["checkout"] == tests["checkout"]
    assert not qa.get("checkout_writer") and not tests.get("checkout_writer")
    assert qa["verdict"]["approved"]
    assert integration["task"] is None and "integração manual" in integration["error"]
    assert gui.role_directories() == {
        FIRST: directories[FIRST], SECOND: directories[SECOND],
        QA: directories[FIRST], TESTS: directories[FIRST],
    }
    assert (gui.project / "cadastro.txt").read_text(encoding="utf-8") == dirty
    assert (gui.project / "somente-local.txt").read_text(encoding="utf-8") == "fora do commit\n"
    assert git(gui.project, "rev-parse", "HEAD", env=gui.env) == base
    gui.open_flow()
    time.sleep(1)
    gui.capture("worktrees-05-fluxo-e-sobreposicao")


def folders_if_ready(worktrees):
    if worktrees.is_dir():
        paths = sorted(worktrees.iterdir())
        if len(paths) == 2 and all((path / "cadastro.txt").is_file() for path in paths):
            return paths


def validate_sequence(gui):
    gui.review_round()
    gui.select_mode(492)
    gui.capture("sequence-01-revisao")
    gui.start_reviewed_round()
    gui.start_barrier("a")
    gui.wait_states(["Running", "Waiting"])
    time.sleep(.9)
    assert gui.role_directories() == {FIRST: gui.project}
    assert not (gui.home / "started-b").exists()
    assert not (gui.project / ".git").exists() and not (gui.config / "worktrees").exists()
    assert gui.run()["info"]["sequential"]
    gui.open_flow()
    gui.capture("sequence-02-segunda-etapa-em-espera")

    gui.release("a")
    gui.start_barrier("b")
    gui.wait_states(["Done", "Running"])
    assert gui.role_directories() == {FIRST: gui.project, SECOND: gui.project}
    gui.release("b")
    gui.wait_states(["Done", "Done"])
    assert (gui.project / "cadastro.txt").read_text(encoding="utf-8") == WRITES[SECOND]
    gui.capture("sequence-03-rodada-concluida")


def validate_changed(gui):
    first, second = gui.prepare_worktrees()
    assert first.name.startswith("cadastro-a-") and second.name.startswith("cadastro-b-")
    changed = "edição externa após o preparo\n"
    (first / "cadastro.txt").write_text(changed, encoding="utf-8")
    gui.start_reviewed_round()
    gui.start_barrier("b")
    gui.wait_states(["Blocked", "Running", "Blocked", "Blocked", "Blocked"])
    assert gui.steps()[0]["task"] is None
    assert "mudou desde o preparo" in gui.steps()[0]["error"]
    assert not (gui.home / "started-a").exists()
    assert gui.role_directories() == {SECOND: second}
    gui.release("b")
    gui.wait_states(["Blocked", "Done", "Blocked", "Blocked", "Blocked"])
    assert (first / "cadastro.txt").read_text(encoding="utf-8") == changed
    gui.open_flow()
    gui.capture("changed-03-candidato-alterado")


def validate_recipe(gui):
    gui.review_round()
    gui.select_mode(602)
    gui.click(272, 435)
    gui.click(*wait(lambda: gui.primary((258, 560, 408, 850))))
    folder = wait(lambda: next((gui.config / "worktrees").glob("cadastro-a-*"), None))
    wait((folder / "cadastro.txt").is_file)
    gui.capture("recipe-01-pasta")
    gui.toggle_parallelism()
    gui.click(600, 345)  # QA in the middle of the three-step graph.
    gui.click(382, 131)  # Regras, evidências e conhecimento.
    gui.click(600, 474)
    gui.click(600, 543)
    gui.click(382, 131)
    gui.capture("recipe-02-previa")
    gui.x("mousemove", 1050, 600, "click", "--repeat", 6, 5)
    time.sleep(.7)
    gui.click_button("start-full")
    gui.start_barrier("a")
    gui.release("a")
    gui.wait_states(["Done", "Done", "Done"])
    qa = gui.steps()[1]
    assert set(gui.role_directories().values()) == {folder}
    receipt = qa["validation"]
    assert receipt["code"] == 0
    assert all(receipt[key] == qa["candidate"][key] for key in ("head", "fingerprint"))
    task = gui.read()["projects"][0]["sessions"][str(receipt["task"])]
    assert Path(task["local_dir"]) == folder
    assert (gui.project / "cadastro.txt").read_text(encoding="utf-8") == INITIAL_CODE
    gui.open_flow()
    gui.capture("recipe-03-resultado")


def main():
    if Path(sys.argv[0]).name == "codex":
        fixture(reply=reply)
        return
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    checks = {"worktrees": validate_worktrees, "sequence": validate_sequence,
              "changed": validate_changed, "recipe": validate_recipe}
    parser.add_argument("--scenario", choices=checks)
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.project = True
    options.light = options.parallel = False
    options.verdict = None
    if options.out:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    scenarios = (options.scenario,) if options.scenario else checks
    for scenario in scenarios:
        options.scenario = scenario
        with tempfile.TemporaryDirectory(prefix=f"clodagy-{scenario}-") as folder:
            with ParallelismChat(Path(folder), options) as gui:
                try:
                    checks[scenario](gui)
                except Exception:
                    gui.capture(f"{scenario}-falha")
                    raise
        print(f"OK | {scenario}")


if __name__ == "__main__":
    main()
