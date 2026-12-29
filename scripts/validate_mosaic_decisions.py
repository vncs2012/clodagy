#!/usr/bin/python3
"""Acessar decisões pelo Mosaico não confirma uma ação nem cria um turno."""

import argparse
import json
import tempfile
import time
from pathlib import Path

from validate_team_chat import ROOT, TeamChat, VERDICT_GOAL, wait
from validate_team_resume import ResumeChat


def pin(gui, task):
    data = gui.read()
    data["dashboard_mosaic"] = dict(layout="two", slots=[task, None, None, None])
    gui.cfg.write_text(json.dumps(data), encoding="utf-8")


def mosaic(gui, name):
    gui.key("ctrl+alt+1")
    gui.click(250, 130)
    gui.capture(name)


class TeamDecisions(ResumeChat):
    def seed_workspace(self):
        super().seed_workspace()
        # Fixture: the team room is the next session after the initial chat.
        pin(self, 2)

    def validate(self):
        self.start_full_round()
        self.type(f"@todos {VERDICT_GOAL}")
        self.key("ctrl+Return")
        wait(lambda: self.room().get("pending"))
        mosaic(self, "plano")
        self.click(108, 361)
        assert not self.turns()
        self.click_button("start-full")
        self.wait_states(["Done", "AwaitingApproval", "Waiting"])
        mosaic(self, "liberacao")
        self.click(108, 411)
        assert len(self.turns()) == 1
        self.release_qa()
        self.wait_states(["Done", "AwaitingVerdict", "Waiting"])
        mosaic(self, "parecer")
        self.click(108, 411)
        self.capture("parecer-aberto")
        assert self.states() == ["Done", "AwaitingVerdict", "Waiting"]
        assert len(self.turns()) == 2


class CliDecision(TeamChat):
    def seed_workspace(self):
        super().seed_workspace()
        cli = self.bins / "codex"
        cli.unlink()
        cli.symlink_to(Path(__file__).resolve().with_name("validate_chat.py"))
        pin(self, 1)

    def replies(self):
        log = self.home / "Projeto" / "eventos.jsonl"
        if not log.exists():
            return []
        frames = [json.loads(line)[2] for line in log.read_text().splitlines()]
        return [frame["result"]["decision"] for frame in frames if frame.get("id") == 41]

    def validate(self):
        self.click(355, 791)
        self.type("Consultar a pasta local")
        self.key("ctrl+Return")
        time.sleep(.5)
        mosaic(self, "pedido")
        self.click(119, 455)
        self.capture("pedido-aberto")
        assert not self.replies()
        self.click(800, 532)  # Return from the details dialog.
        self.click(510, 714)  # Explicit decline.
        assert wait(self.replies) == ["decline"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--light", action="store_true")
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.project = True
    options.parallel = False
    if options.out:
        options.out.mkdir(exist_ok=True, parents=True)
    runners = (CliDecision,) if options.light else (TeamDecisions, CliDecision)
    for runner in runners:
        options.verdict = "manual" if runner is TeamDecisions else None
        with tempfile.TemporaryDirectory(prefix="clodagy-mosaic-") as folder:
            with runner(Path(folder), options) as gui:
                try:
                    gui.validate()
                except Exception:
                    gui.capture(f"falha-{runner.__name__}")
                    raise
                print(f"OK | {runner.__name__}", flush=True)


if __name__ == "__main__":
    main()
