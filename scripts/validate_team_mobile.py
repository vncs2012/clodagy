#!/usr/bin/python3
"""Validate team decisions in Chromium and in an isolated Xvfb desktop."""
import argparse
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile

from validate_mobile import Mobile
from validate_team_autonomy import (
    FIRST, AutonomyChat, assert_finished, assert_no_more_work, assert_result, assert_running,
)
from validate_team_chat import (
    IMPLEMENTATION, QA, DELIVERY, MANUAL_EVIDENCE, ROOT, VERDICT_GOAL, TeamChat, stop_process, wait,
)


REJECTION_EVIDENCE = "A revisão manual encontrou o e-mail ausente no cadastro."


class RemoteFixture:
    post = Mobile.post

    def seed_workspace(self):
        super().seed_workspace()
        # Never consult the host's Tailscale or agent memory configuration.
        stub = self.bins / "tailscale"
        stub.write_text("#!/bin/sh\nexit 1\n", encoding="utf-8")
        stub.chmod(0o700)
        self.env["CLODAGY_AI_MEMORY"] = str(self.home / "disabled")
        with socket.socket() as reserved:
            reserved.bind(("127.0.0.1", 0))
            self.port = reserved.getsockname()[1]
        self.origin = f"http://127.0.0.1:{self.port}"
        self.access_key = secrets.token_hex(16)
        link = self.config / "remote-link.json"
        link.write_text(json.dumps(dict(authority=f"desktop.example.ts.net:{self.port}",
                                        key=self.access_key, port=self.port)), encoding="utf-8")
        link.chmod(0o600)

    def set_team_control(self, enabled, screenshot):
        assert self.post(dict(op="snapshot", teams=True))["teamControl"] is not enabled
        self.key("ctrl+alt+p")
        self.capture(screenshot + "-antes")
        # The scope callout now sits above this control. At 1140 × 900 the
        # checkbox is below it; the old point landed on the remote stop button.
        self.click(190, 619)  # Preferências > Acesso remoto > decisões de equipe.
        wait(lambda: self.post(dict(op="snapshot", teams=True))["teamControl"] is enabled, seconds=5)
        self.capture(screenshot)

    def browser(self, scenario, commands):
        env = dict(self.env, PATH=os.environ["PATH"],
                   CLODAGY_TEST_URL=self.origin + "/#" + self.access_key,
                   CLODAGY_TEST_HOME=str(self.home), CLODAGY_TEST_OUT=str(self.options.out or ""),
                   CLODAGY_TEST_SCENARIO=scenario, CLODAGY_TEST_EVIDENCE=MANUAL_EVIDENCE,
                   CLODAGY_TEST_REJECTION=REJECTION_EVIDENCE,
                   CLODAGY_TEST_GOAL=VERDICT_GOAL)
        if "NODE_PATH" in os.environ:
            env["NODE_PATH"] = os.environ["NODE_PATH"]
        env["PLAYWRIGHT_BROWSERS_PATH"] = os.environ.get(
            "PLAYWRIGHT_BROWSERS_PATH", str(Path.home() / ".cache/ms-playwright"))
        proc = subprocess.Popen(["node", str(ROOT / "scripts" / "validate_team_mobile.cjs")], env=env)
        try:
            for command, action in commands:
                def requested():
                    if proc.poll() is not None:
                        raise RuntimeError(f"Chromium encerrou antes de {command}: código {proc.returncode}")
                    return (self.home / command).is_file()

                wait(requested, seconds=35)
                action()
            assert proc.wait(timeout=40) == 0, "A validação em Chromium falhou."
        finally:
            stop_process(proc)


class DecisionFixture(RemoteFixture, TeamChat):
    def seed_workspace(self):
        super().seed_workspace()
        workspace = self.read()
        workspace["teams"][0]["steps"][1]["requires_approval"] = True
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")

    def room_named(self, name):
        return next(task["team_chat"] for project in self.read()["projects"]
                    for task in project["sessions"].values() if task["name"] == name)

    def validate(self):
        self.browser("decisions", [
            ("enable-team-control", lambda: self.set_team_control(True, "01-controle-ativado")),
            ("disable-team-control", lambda: self.set_team_control(False, "02-controle-desativado")),
            ("restore-team-control", lambda: self.set_team_control(True, "03-controle-reativado")),
        ])
        primary = self.room_named("Decisões pelo celular")
        other = self.room_named("Outra sala")
        steps = primary["run"]["steps"]
        assert [step["state"] for step in steps] == ["Done"] * 3, steps
        assert steps[1]["candidate"] and steps[1]["verdict"] == dict(
            approved=True, manual=True, evidence=MANUAL_EVIDENCE), steps[1]
        assert [step["state"] for step in other["run"]["steps"]] == ["Done", "Cancelled", "Blocked"]
        failed = self.room_named("Sala de reprovação")["run"]["steps"]
        assert [step["state"] for step in failed] == ["Done", "Rejected", "Blocked"], failed
        assert failed[1]["candidate"] and failed[1]["verdict"] == dict(
            approved=False, manual=True, evidence=REJECTION_EVIDENCE), failed[1]
        turns = self.turns()
        roles = [IMPLEMENTATION, QA, DELIVERY, IMPLEMENTATION, IMPLEMENTATION, QA]
        assert len(turns) == len(roles), turns
        for turn, role in zip(turns, roles):
            prompt = "\n".join(item["text"] for item in turn["params"]["input"] if item["type"] == "text")
            assert f"\nFunção na equipe\n{role}\n" in prompt, prompt
            assert Path(turn["cwd"]) == self.home / "Projeto"


class BatchFixture(RemoteFixture, AutonomyChat):
    def validate(self):
        baseline = self.cards(), self.sessions()
        self.open_room()
        self.select_room("Sala de validação")
        self.open_board()
        self.click(*self.open_preview())
        assert_running(self, (FIRST,), baseline[0])
        self.capture("01-lote-iniciado-no-computador")
        self.browser("batch", [
            ("enable-team-control", lambda: self.set_team_control(True, "02-controle-lote-ativado")),
            ("release-first-card", lambda: self.release(FIRST)),
        ])
        turns = assert_finished(self, (FIRST,), baseline)
        assert_no_more_work(self, turns)
        assert_result(self)
        self.open_room()
        self.open_board()
        self.capture("03-lote-encerrado-no-computador")


class WaitingBatchFixture(RemoteFixture, AutonomyChat):
    def validate(self):
        def waiting_room():
            return self.sessions()["3"]["team_chat"]

        baseline = self.cards(), self.sessions()
        waiting_board = waiting_room()["board"]
        self.set_team_control(True, "01-controle-lote-ativado")
        self.open_room()
        self.select_room("Sala de validação")
        self.open_board()
        self.click(*self.open_preview())
        assert_running(self, (FIRST,), baseline[0])
        self.select_room("Segunda sala")
        self.open_board()
        self.click(*self.open_preview())
        wait(lambda: waiting_room().get("run"))
        assert waiting_room()["run"]["steps"][0]["state"] == "Waiting"
        assert waiting_room()["board"] == waiting_board
        self.capture("02-lote-aguardando-no-computador")

        self.browser("waiting", [])
        [cancelled] = waiting_room()["run"]["steps"]
        assert cancelled["state"] == "Cancelled" and not cancelled.get("task"), cancelled
        assert waiting_room()["board"] == waiting_board
        assert [turn["title"] for turn in self.turns()] == [FIRST]
        self.capture("03-lote-cancelado-no-computador")
        self.release(FIRST)
        turns = assert_finished(self, (FIRST,), baseline)
        assert_no_more_work(self, turns)
        assert waiting_room()["board"] == waiting_board
        assert not waiting_room()["run"]["steps"][0].get("task")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, help="Pasta das capturas do desktop e do celular")
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    args.project = True
    args.light = args.parallel = False
    for scenario, fixture, verdict, autonomy in (("decisions", DecisionFixture, "manual", "stop"),
                                                  ("batch", BatchFixture, None, "stop"),
                                                  ("waiting", WaitingBatchFixture, None, "waiting")):
        out = args.out.resolve() / scenario if args.out else None
        if out:
            out.mkdir(parents=True, exist_ok=True)
        options = argparse.Namespace(**{**vars(args), "out": out, "scenario": autonomy, "verdict": verdict})
        with tempfile.TemporaryDirectory(prefix=f"clodagy-team-mobile-{scenario}-") as folder:
            with fixture(Path(folder), options) as gui:
                try:
                    gui.validate()
                except Exception:
                    gui.capture("falha")
                    raise
        print(f"OK | {scenario}", flush=True)


if __name__ == "__main__":
    main()
