#!/usr/bin/python3
"""Valida checkpoints de equipe em Xvfb com Git temporário e Codex simulado."""
import argparse
import base64
import json
import os
from pathlib import Path
import sys
import tempfile

from validate_parallelism import ParallelismChat
from validate_team_chat import IMPLEMENTATION, ROOT, TeamChat, fixture, git, wait
from validate_team_correction import role


DIRTY = b"cadastro com uma edicao local anterior\n"
EDITED = b"cadastro alterado pelo Codex simulado\n"


def snapshots(project):
    return sorted((project / ".git" / "clodagy-checkpoints").glob("*/*.json"))


def snapshot(path):
    header, state = path.read_text(encoding="utf-8").split("\n", 1)
    data = json.loads(state)["files"]["cadastro.txt"]["Regular"]["bytes"]
    return json.loads(header), base64.b64decode(data)


def reply(prompt):
    home = Path(os.environ["HOME"])
    project = home / "Projeto"
    source = project / "cadastro.txt"
    assert role(prompt) == IMPLEMENTATION and Path.cwd() == project
    assert source.read_bytes() == DIRTY
    records = snapshots(project)
    if (home / "sem-checkpoint").exists():
        assert not records
    else:
        [record] = records
        assert snapshot(record)[1] == DIRTY
    source.write_bytes(EDITED)
    return "Alteração do cadastro pronta para conferência."


class CheckpointChat(ParallelismChat):
    def seed_workspace(self):
        TeamChat.seed_workspace(self)
        self.seed_candidate(self.project)
        (self.project / "cadastro.txt").write_bytes(DIRTY)
        (self.project / "local.txt").write_text("revisar depois\n", encoding="utf-8")
        workspace = self.read()
        workspace["teams"][0]["steps"] = [
            dict(role=IMPLEMENTATION, agent="codex",
                 instruction="Implemente a atualização solicitada no cadastro.", after=[]),
        ]
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")
        simulated = self.bins / "codex"
        simulated.unlink()
        simulated.symlink_to(Path(__file__).resolve())
        if self.options.scenario == "sem-checkpoint":
            (self.home / "sem-checkpoint").touch()


def validate(gui):
    active = gui.options.scenario == "automatico"
    source = gui.project / "cadastro.txt"
    head = git(gui.project, "rev-parse", "HEAD", env=gui.env)
    gui.review_round()
    assert source.read_bytes() == DIRTY and not snapshots(gui.project)
    if not active:
        gui.click(790, 228)  # Checkpoints.
        gui.capture("sem-checkpoint-configuracao")
        gui.click(270, 338)  # Desmarque Implementação.
        gui.click(790, 228)
        gui.capture("sem-checkpoint-desmarcado")
    gui.click_button("start-full")
    try:
        gui.wait_states(["Done"])
    except AssertionError:
        gui.capture(f"{gui.options.scenario}-falha")
        raise AssertionError(gui.steps())
    [step] = gui.steps()
    [turn] = gui.turns()
    assert Path(turn["cwd"]) == gui.project
    assert source.read_bytes() == EDITED
    assert step.get("auto_checkpoint", False) == active and not step.get("checkout")
    if not active:
        assert not step.get("checkpoint") and not snapshots(gui.project)
        print("OK. Checkpoint desativado na revisão e nenhuma cópia criada.")
        return

    [record] = snapshots(gui.project)
    header, contents = snapshot(record)
    assert header == {"task": step["task"], "record": step["checkpoint"]}
    assert record.parent.name == str(step["task"]) and contents == DIRTY
    assert header["record"]["label"] == f"Automático · Antes de {IMPLEMENTATION}"
    gui.team_tab(360)
    gui.capture("automatico-etapa")
    gui.click(900, 393)   # Ver checkpoint.
    gui.capture("automatico-historico")
    gui.click(958, 604)   # Revisar.
    gui.capture("automatico-previa")
    gui.click(947, 745)   # Restaurar arquivos, ainda desabilitado.
    assert source.read_bytes() == EDITED
    gui.click(232, 696)   # Confirme a prévia.
    gui.click(*wait(lambda: gui.primary((874, 726, 1020, 782))))
    wait(lambda: source.read_bytes() == DIRTY)
    assert git(gui.project, "rev-parse", "HEAD", env=gui.env) == head
    assert (gui.project / "local.txt").read_text(encoding="utf-8") == "revisar depois\n"
    recovery = next(other for other in snapshots(gui.project) if other != record)
    assert snapshot(recovery)[1] == EDITED
    gui.capture("automatico-restaurado")
    print("OK. Checkpoint automático da subtarefa preservou e restaurou a edição local anterior.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--case", choices=("automatico", "sem-checkpoint"))
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.project = True
    options.light = options.parallel = options.verdict = False
    if options.out is not None:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    for case in (options.case,) if options.case else ("automatico", "sem-checkpoint"):
        options.scenario = case
        with tempfile.TemporaryDirectory(prefix="clodagy-checkpoint-equipe-") as folder:
            with CheckpointChat(Path(folder), options) as gui:
                validate(gui)


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fixture(reply)
    else:
        main()
