#!/usr/bin/python3
"""Validate team worktree integration and automatic checkpoints in Xvfb."""
import argparse
import base64
import json
import os
from pathlib import Path
import sys
import subprocess
import tempfile
import traceback

from PIL import ImageGrab

from validate_parallelism import FIRST, QA, SECOND, WRITES, ParallelismChat, folders_if_ready
from validate_team_chat import DELIVERY, INITIAL_CODE, ROOT, TeamChat, fixture, git, wait
from validate_team_correction import ACCENT, role


FILES = {"cadastro.txt": INITIAL_CODE, "campos.txt": "campos iniciais\n"}
WRITER_LABELS = {FIRST: "a", SECOND: "b"}
STEPS = [(FIRST, []), (SECOND, []), (QA, [0, 1]), (DELIVERY, [2])]
SCENARIOS = ("success", "conflict", "checkpoint-failure")
DIRTY = "edição da pasta principal\n"


def filename(task, scenario):
    return "campos.txt" if task == SECOND and scenario != "conflict" else "cadastro.txt"


def tracked_contents(folder):
    return {name: (folder / name).read_text(encoding="utf-8") for name in FILES}


def expected_edits(*tasks, scenario):
    return FILES | {filename(task, scenario): WRITES[task] for task in tasks}


def checkpoint_storage(folder, env=None):
    return Path(git(folder, "rev-parse", "--absolute-git-dir", env=env)) / "clodagy-checkpoints"


def verify_checkpoint(folder, env=None):
    storage = checkpoint_storage(folder, env=env)
    [record] = storage.glob("*/*.json")
    header, raw_state = record.read_text(encoding="utf-8").split("\n", 1)
    header = json.loads(header)
    state = json.loads(raw_state)
    assert record.parent.name == str(header["task"])
    assert record.stem == header["record"]["id"]
    assert state["binding"]["root"]["path"] == str(folder)
    assert state["binding"]["admin"]["path"] == str(storage.parent)
    assert state["binding"]["head"].strip() == git(folder, "rev-parse", "HEAD", env=env)
    assert state["binding"]["branch"].strip() == git(folder, "symbolic-ref", "HEAD", env=env)
    checkpoint_files = {
        name: (subprocess.check_output(["git", "cat-file", "blob", f":{name}"], cwd=folder, env=env)
               if "Indexed" in file else base64.b64decode(file["Regular"]["bytes"])).decode("utf-8")
        for name, file in state["files"].items()
    }
    assert checkpoint_files == FILES
    return header


def reply(prompt):
    home = Path(os.environ["HOME"])
    scenario = (home / "scenario").read_text(encoding="utf-8")
    task = role(prompt)
    folder = Path.cwd()
    if task in WRITER_LABELS:
        label = WRITER_LABELS[task]
        assert tracked_contents(folder) == FILES
        checkpoint = verify_checkpoint(folder)
        (folder / filename(task, scenario)).write_text(WRITES[task], encoding="utf-8")
        (home / f"started-{label}").write_text(json.dumps(checkpoint), encoding="utf-8")
        wait((home / f"release-{label}").exists, seconds=45)
        return f"Alteração de {task} pronta para integração."
    assert scenario == "success", f"{task} enviado no cenário {scenario}"
    assert tracked_contents(folder) == expected_edits(FIRST, SECOND, scenario=scenario)
    if task == QA:
        return json.dumps({"approved": True, "evidence": "As duas alterações estão na worktree."})
    if task == DELIVERY:
        return "Cadastro e campos integrados, conferidos e prontos para entrega."
    raise AssertionError(f"Etapa inesperada: {task!r}")


class IntegrationChat(ParallelismChat):
    def seed_workspace(self):
        TeamChat.seed_workspace(self)
        self.seed_candidate(self.project)
        (self.project / "campos.txt").write_text(FILES["campos.txt"], encoding="utf-8")
        git(self.project, "add", "--", "campos.txt", env=self.env)
        git(self.project, "commit", "--quiet", "-m", "Campos iniciais", env=self.env)
        workspace = self.read()
        workspace["teams"][0]["steps"] = [
            dict(role=label, agent="codex", instruction=f"Execute a etapa {label}.",
                 after=dependencies, requires_verdict=label == QA)
            for label, dependencies in STEPS
        ]
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")
        simulated = self.bins / "codex"
        simulated.unlink()
        simulated.symlink_to(Path(__file__).resolve())
        (self.home / "scenario").write_text(self.options.scenario, encoding="utf-8")

    def prepare_writers(self):
        self.review_round()
        self.select_mode(372)
        self.click(66, 510)  # Cadastro A em pasta própria.
        self.click(66, 560)  # Cadastro B em pasta própria.
        self.click(66, 710)  # Integrar dependências.
        worktrees = self.config / "worktrees"
        assert not worktrees.exists() and not self.turns()
        self.capture(f"{self.options.scenario}-01-preparo")
        self.click(*wait(lambda: self.primary((58, 710, 180, 960))))
        prepared = wait(lambda: folders_if_ready(worktrees))
        assert not self.turns() and self.room().get("pending")
        return dict(zip(WRITER_LABELS, prepared, strict=True))

    def start_reviewed_round(self):
        def start_button():
            button = self.primary((40, 660, 175, 830))
            if button:
                return button
            # Files can appear before the UI finishes the asynchronous preparation.
            self.click(330, 273)
            return None

        self.click(*wait(start_button))


def confirm_integration(gui, base, branch, approved_head, writers, combined):
    # Remove the edits planted by this test, after verifying they were preserved.
    (gui.project / "cadastro.txt").write_text(FILES["cadastro.txt"], encoding="utf-8")
    (gui.project / "somente-local.txt").unlink()
    assert git(gui.project, "status", "--porcelain", env=gui.env) == ""
    assert approved_head != base
    assert git(combined, "rev-parse", "HEAD", env=gui.env) == approved_head

    def integration_button(fill):
        top = 830
        stripe = ImageGrab.grab(bbox=(885, top, 886, 900), xdisplay=gui.display).convert("RGB")
        for y in range(stripe.height - 16):
            if all(stripe.getpixel((0, y + offset)) == fill for offset in (0, 8, 16)):
                return 950, top + y + 14
        return None

    gui.click(110, 310)  # Revisar integração.
    disabled = (144, 168, 199)
    # A prévia precisa crescer e centralizar sozinha, sem Tab ou movimento do mouse.
    wait(lambda: integration_button(disabled))
    gui.capture("success-04-previa-integracao")
    # O diálogo pode terminar de centralizar durante a captura, em especial
    # quando várias telas virtuais disputam a CPU. Use a posição já renderizada.
    button = wait(lambda: integration_button(disabled))
    gui.click(*button)  # O botão ainda está desabilitado.
    assert git(gui.project, "rev-parse", "HEAD", env=gui.env) == base
    assert tracked_contents(gui.project) == FILES
    button = wait(lambda: integration_button(disabled))
    gui.click(340, button[1] - 48)  # Rótulo de "Revisei os commits e autorizo atualizar a branch".
    button = wait(lambda: integration_button(ACCENT))
    gui.capture("success-05-integracao-autorizada")
    assert git(gui.project, "rev-parse", "HEAD", env=gui.env) == base
    gui.click(*button)  # Integrar localmente.
    wait(lambda: git(gui.project, "rev-parse", "HEAD", env=gui.env) == approved_head)
    assert git(gui.project, "branch", "--show-current", env=gui.env) == branch
    assert git(gui.project, "status", "--porcelain", env=gui.env) == ""
    assert tracked_contents(gui.project) == expected_edits(FIRST, SECOND, scenario="success")
    assert git(combined, "rev-parse", "HEAD", env=gui.env) == approved_head
    for task, path in writers.items():
        assert git(path, "rev-parse", "HEAD", env=gui.env) == base
        assert tracked_contents(path) == expected_edits(task, scenario="success")
    gui.capture("success-06-integracao-concluida")


def validate(gui):
    scenario = gui.options.scenario
    base = git(gui.project, "rev-parse", "HEAD", env=gui.env)
    main_branch = git(gui.project, "branch", "--show-current", env=gui.env)
    (gui.project / "cadastro.txt").write_text(DIRTY, encoding="utf-8")
    local_file = gui.project / "somente-local.txt"
    local_file.write_text("fora do commit\n", encoding="utf-8")
    main_status = git(gui.project, "status", "--porcelain", env=gui.env)
    writers = gui.prepare_writers()
    for task, folder in writers.items():
        suffix = WRITER_LABELS[task]
        assert folder.name.startswith(f"cadastro-{suffix}-")
        assert tracked_contents(folder) == FILES
        assert git(folder, "rev-parse", "HEAD", env=gui.env) == base
        assert not checkpoint_storage(folder, env=gui.env).exists()
        assert not (folder / local_file.name).exists()

    blocked_writer = scenario == "checkpoint-failure"
    if blocked_writer:
        obstruction = checkpoint_storage(writers[FIRST], env=gui.env)
        obstruction.write_text("Impede a criação do diretório.\n", encoding="utf-8")
    active_writers = (SECOND,) if blocked_writer else (FIRST, SECOND)

    gui.start_reviewed_round()
    for task in active_writers:
        gui.start_barrier(WRITER_LABELS[task])
    directories = gui.role_directories()
    assert directories == {task: writers[task] for task in active_writers}, directories
    assert len(gui.turns()) == len(active_writers)
    for task in active_writers:
        assert tracked_contents(writers[task]) == expected_edits(task, scenario=scenario)
    gui.open_flow()
    gui.capture(f"{scenario}-02-escritores")
    for task in active_writers:
        gui.release(WRITER_LABELS[task])

    expected_states = {
        "success": ["Done", "Done", "Done", "Done"],
        "conflict": ["Done", "Done", "Blocked", "Blocked"],
        "checkpoint-failure": ["Interrupted", "Done", "Blocked", "Blocked"],
    }
    gui.wait_states(expected_states[scenario])
    first, second, qa, delivery = gui.steps()
    assert not any(step.get("checkout_writer") for step in (qa, delivery))
    for task, step in zip(writers, (first, second), strict=True):
        folder = writers[task]
        assert step["checkout_writer"] and step["auto_checkpoint"]
        assert step["checkout"]["base_commit"] == base
        assert git(folder, "rev-parse", "HEAD", env=gui.env) == base
        assert git(folder, "branch", "--show-current", env=gui.env) == step["checkout"]["branch"]
        if task in active_writers:
            checkpoint = json.loads(
                (gui.home / f"started-{WRITER_LABELS[task]}").read_text(encoding="utf-8")
            )
            assert checkpoint == verify_checkpoint(folder, env=gui.env)
            assert step["task"] == checkpoint["task"] and step["checkpoint"] == checkpoint["record"]
            assert gui.task_outcome(step["task"]) == "Completed"
            assert tracked_contents(folder) == expected_edits(task, scenario=scenario)
            assert git(folder, "status", "--porcelain", env=gui.env) == f"M {filename(task, scenario)}"
        else:
            assert not (gui.home / "started-a").exists()
            assert tracked_contents(folder) == FILES
            assert git(folder, "status", "--porcelain", env=gui.env) == ""
    assert tracked_contents(gui.project) == FILES | {"cadastro.txt": DIRTY}
    assert local_file.read_text(encoding="utf-8") == "fora do commit\n"
    assert git(gui.project, "rev-parse", "HEAD", env=gui.env) == base
    assert git(gui.project, "branch", "--show-current", env=gui.env) == main_branch
    assert git(gui.project, "status", "--porcelain", env=gui.env) == main_status

    if scenario == "success":
        assert len(gui.turns()) == 4
        combined = gui.role_directories()[QA]
        assert combined not in {gui.project, *writers.values()}
        assert combined.parent == (gui.config / "worktrees")
        assert gui.role_directories() == writers | {QA: combined, DELIVERY: combined}
        assert qa["combined"] and qa["checkout"] == delivery["checkout"]
        assert qa["checkout"]["base_commit"] == base and Path(qa["checkout"]["dir"]) == combined
        assert qa["verdict"]["approved"] and qa["task"] and delivery["task"]
        assert gui.task_outcome(qa["task"]) == gui.task_outcome(delivery["task"]) == "Completed"
        assert tracked_contents(combined) == expected_edits(FIRST, SECOND, scenario=scenario)
        assert not (combined / local_file.name).exists()
        assert git(combined, "status", "--porcelain", env=gui.env) == ""
    else:
        assert gui.role_directories() == directories and len(gui.turns()) == len(active_writers)
        assert qa["task"] is None and delivery["task"] is None
        if scenario == "conflict":
            assert "conflito" in qa["error"].casefold(), qa
        else:
            assert "checkpoint" in first["error"].casefold() and "privado" in first["error"], first
            assert not first.get("checkpoint")
            assert obstruction.is_file()
    gui.capture(f"{scenario}-03-resultado")
    if scenario == "success":
        confirm_integration(gui, base, main_branch, qa["candidate"]["head"], writers, combined)


def main():
    if Path(sys.argv[0]).name == "codex":
        try:
            fixture(reply=reply)
        except Exception:
            with (Path(os.environ["HOME"]) / f"fixture-error-{os.getpid()}").open(
                "w", encoding="utf-8"
            ) as log:
                traceback.print_exc(file=log)
            raise
        return
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, help="Pasta das capturas")
    parser.add_argument("--scenario", choices=SCENARIOS)
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    if not options.binary.is_file() or not os.access(options.binary, os.X_OK):
        parser.error(f"Binário indisponível: {options.binary}")
    options.project = True
    options.light = options.parallel = False
    options.verdict = None
    if options.out:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    scenarios = (options.scenario,) if options.scenario else SCENARIOS
    for scenario in scenarios:
        options.scenario = scenario
        with tempfile.TemporaryDirectory(prefix=f"clodagy-{scenario}-") as folder:
            with IntegrationChat(Path(folder), options) as gui:
                try:
                    validate(gui)
                except Exception:
                    gui.capture(f"{scenario}-falha")
                    for log in gui.home.glob("fixture-error-*"):
                        print(log.read_text(encoding="utf-8"), file=sys.stderr, end="")
                    raise
        print(f"OK | {scenario}", flush=True)


if __name__ == "__main__":
    main()
