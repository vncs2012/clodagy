#!/usr/bin/python3
"""Validate team round and correction limits in Xvfb with disposable workspaces."""
import argparse
import json
import os
from pathlib import Path
import sys
import tempfile
import time

from validate_team_chat import QA, ROOT, fixture, wait
from validate_team_correction import (
    CORRECTION_ROLES,
    FULL_ROLES,
    QA_FAIL,
    REJECTED,
    CorrectionChat,
    reply as correction_reply,
    role,
)
from validate_team_resume import ResumeChat, interrupt

SECOND_FAILURE = "O campo e-mail foi corrigido. Agora falta o telefone obrigatório."
SIMULATED_USAGE = {"inputTokens": 250, "cachedInputTokens": 100, "outputTokens": 15}
TOKENS_PER_STAGE = SIMULATED_USAGE["inputTokens"] + SIMULATED_USAGE["outputTokens"]


def reply(prompt):
    home = Path(os.environ["HOME"])
    later_qa = role(prompt) == QA and (home / "first-qa-started").exists()
    answer = correction_reply(prompt)
    if later_qa:
        return json.dumps(dict(approved=False, evidence=SECOND_FAILURE), ensure_ascii=False)
    return answer


def write_limits(gui, **limits):
    workspace = gui.read()
    workspace["team_limits"] = limits
    gui.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")


class LimitedResume(ResumeChat):
    def seed_workspace(self):
        super().seed_workspace()
        write_limits(self, rounds=1)


class LimitedCorrection(CorrectionChat):
    def seed_workspace(self):
        super().seed_workspace()
        write_limits(self, retries=1)
        simulated = self.bins / "codex"
        simulated.unlink()
        simulated.symlink_to(Path(__file__).resolve())


def assert_budget(run, *, rounds, retries, tokens=0, measured=0, started=0, partial=False):
    budget = run["info"]["budget"]
    expected = dict(rounds=rounds, retries=retries, tokens=tokens, measured=measured,
                    started=started, partial=partial)
    assert budget == expected, f"Orçamento esperado {expected}. Obtido {budget}."


def assert_preserved(gui, previous_room, previous_turns, previous_sessions):
    assert gui.room() == previous_room
    assert gui.turns() == previous_turns
    assert gui.read()["projects"][0]["sessions"].keys() == previous_sessions


def validate_resume(gui):
    run, turns = interrupt(gui)
    assert_budget(run, rounds=1, retries=0)
    room, sessions = gui.room(), gui.sessions()
    assert not room.get("history")
    time.sleep(.8)
    assert gui.resume_action() is None, "O teto de uma rodada deveria impedir a retomada."
    gui.click(98, 335)  # Deve permanecer no Fluxo ao clicar em Retomar rodada desativado.
    assert gui.confirmation() is None
    assert_preserved(gui, room, turns, sessions)
    gui.capture("rodadas-03-limite-impede-retomada")

    # Preserve the same candidate and interrupted run. Only the ceiling changes.
    gui.stop()
    write_limits(gui, rounds=2)
    gui.start()
    gui.key("ctrl+alt+e")
    gui.wait_states(["Done", "Interrupted", "Interrupted"])
    gui.open_flow()
    wait(gui.resume_action)
    assert_preserved(gui, room, turns, sessions)
    gui.capture("rodadas-04-retomada-disponivel-com-teto-dois")


def validate_corrections(gui):
    gui.start_full_round()
    gui.confirm_full_round()
    gui.wait_states(REJECTED)
    original = gui.run()
    assert_budget(original, rounds=1, retries=0)
    assert original["steps"][2]["verdict"]["evidence"] == QA_FAIL
    initial_turns = gui.turns()
    assert list(map(role, gui.prompts())) == FULL_ROLES[:-1]
    gui.click(155, 214)  # Fluxo com a etapa reprovada selecionada.
    gui.click_button("request-correction")
    gui.capture("correcoes-01-primeira-correcao-permitida")
    assert gui.run() == original and gui.turns() == initial_turns
    (gui.home / "release-qa").touch()
    gui.click_button("start-correction")
    states = ["Done", "Rejected", "Blocked"]
    gui.wait_states(states)

    corrected = gui.run()
    partial = any(step.get("usage", {}).get("partial") for step in original["steps"])
    assert_budget(corrected, rounds=2, retries=1, tokens=3 * TOKENS_PER_STAGE,
                  measured=3, started=3, partial=partial)
    assert corrected["steps"][1]["verdict"]["evidence"] == SECOND_FAILURE
    assert corrected["steps"][2]["task"] is None
    [previous] = corrected["previous"]
    assert previous["steps"] == original["steps"]
    [archive] = gui.room()["history"]
    assert archive["steps"] == original["steps"]
    room = gui.room()
    turns = gui.turns()
    sessions = set(gui.read()["projects"][0]["sessions"])
    assert turns[:len(initial_turns)] == initial_turns
    assert list(map(role, gui.prompts()[len(initial_turns):])) == CORRECTION_ROLES[:-1]
    time.sleep(.8)
    assert gui.button("request-correction") is None, "O teto deveria impedir a segunda correção."
    assert_preserved(gui, room, turns, sessions)
    gui.capture("correcoes-02-limite-impede-segunda-correcao")

    # The different failure is eligible with a second correction available.
    gui.stop()
    write_limits(gui, retries=2)
    gui.start()
    gui.key("ctrl+alt+e")
    gui.wait_states(states)
    gui.click(155, 214)
    wait(lambda: gui.button("request-correction"))
    assert_preserved(gui, room, turns, sessions)
    gui.capture("correcoes-03-segunda-correcao-disponivel-com-teto-dois")


def main():
    if Path(sys.argv[0]).name == "codex":
        fixture(reply=reply, usage=SIMULATED_USAGE)
        return
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    cases = {
        "resume": (LimitedResume, validate_resume),
        "correction": (LimitedCorrection, validate_corrections),
    }
    parser.add_argument("--scenario", choices=cases)
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.project = options.short = True
    options.light = options.parallel = False
    if options.out:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    for case in (options.scenario,) if options.scenario else cases:
        options.verdict = "pass"
        options.scenario = "pass"
        Desktop, validate = cases[case]
        with tempfile.TemporaryDirectory(prefix=f"clodagy-budget-{case}-") as folder:
            with Desktop(Path(folder), options) as gui:
                try:
                    validate(gui)
                except Exception:
                    gui.capture(f"{case}-falha")
                    raise
        print(f"OK | {case}")


if __name__ == "__main__":
    main()
