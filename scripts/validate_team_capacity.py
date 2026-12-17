#!/usr/bin/python3
"""Validate global team capacity and token pauses in an isolated Xvfb session."""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import sys
import tempfile
import time

from PIL import ImageGrab

from validate_navigation import project
from validate_team_chat import ROOT, TeamChat, fixture, wait
from validate_team_correction import role


PROJECTS = (("Oficina", "Cadastrar cliente"), ("Loja", "Conferir pagamento"))
EXECUTE = "Implementação"
REVIEW = "Revisão"
USAGE = {"inputTokens": 80, "outputTokens": 20}


def reply(prompt):
    home = Path(os.environ["HOME"])
    if (home / "scenario").read_text(encoding="utf-8") == "global":
        directory = Path.cwd().name
        assert directory in dict(PROJECTS) and role(prompt) == EXECUTE, (directory, prompt)
        wait((home / f"release-{directory}").exists, seconds=45)
    return "Os dados da etapa foram conferidos."


class CapacityChat(TeamChat):
    width = 1140
    height = 920

    def seed_workspace(self):
        case = self.options.case
        tokens = case == "tokens"
        limits = {"tokens": 90} if tokens else {"concurrent": 1}
        steps = [dict(role=EXECUTE, agent="codex", instruction="Confira o cadastro.", after=[])]
        if tokens:
            steps.append(dict(role=REVIEW, agent="codex", instruction="Revise o cadastro.", after=[0]))
        pairs = PROJECTS[:1] if tokens else PROJECTS
        projects = [project(self.home, name, index, title)
                    for index, (name, title) in enumerate(pairs, 1)]
        self.cfg.write_text(json.dumps(dict(
            version=3, current=0, next=len(projects) + 1, light=False, selected_agent="codex",
            projects=projects, team_limits=limits, teams=[
                dict(name="Conferência da equipe", pipeline_goal="Validar {{objetivo}}.", steps=steps)
            ],
        ), ensure_ascii=False), encoding="utf-8")
        (self.home / "scenario").write_text(case, encoding="utf-8")
        simulated = self.bins / "codex"
        simulated.unlink()
        simulated.symlink_to(Path(__file__).resolve())

    def primary(self):
        left, top, right, bottom = 80, 300, 515, 885
        image = ImageGrab.grab(bbox=(left, top, right, bottom), xdisplay=self.display).convert("RGB")
        pixels = image.load()
        accent = (169, 205, 251)
        for y in range(0, image.height - 16, 2):
            for x in range(0, image.width - 40, 4):
                if pixels[x, y] == accent and all(
                    pixels[x + dx, y + dy] == accent
                    for dx in range(0, 41, 4) for dy in (0, 4)
                ):
                    return left + x + 20, top + y + 14
        return None

    def select_project(self, index):
        self.key("ctrl+alt+k")
        self.type(PROJECTS[index][1])
        self.key("Return")
        wait(lambda: self.read()["current"] == index)

    def start_team(self, index):
        self.key("ctrl+alt+e")
        self.click(290, 76)  # Biblioteca
        review = wait(self.primary)
        self.click(review[0] + 20, review[1] - 32)
        self.type(PROJECTS[index][1])
        self.click(*review)
        start = wait(self.primary)
        assert start != review, "A revisão da equipe não abriu."
        self.click(*start)
        wait(lambda: self.team_steps(index))

    def team_steps(self, index):
        run = self.read()["projects"][index].get("team_run")
        return run["steps"] if run else []

    def team_states(self, index):
        return [step["state"] for step in self.team_steps(index)]

    def sends(self):
        return Counter((Path(turn["cwd"]).name, role(turn["params"]["input"][0]["text"]))
                       for turn in self.turns())

    def release(self, name):
        (self.home / f"release-{name}").touch()


def validate_global(gui):
    gui.start_team(0)
    wait(lambda: gui.team_states(0) == ["Running"] and gui.sends() == {("Oficina", EXECUTE): 1})
    gui.select_project(1)
    gui.start_team(1)
    time.sleep(.65)
    states = [gui.team_states(0), gui.team_states(1)]
    assert states == [["Running"], ["Waiting"]], states
    assert gui.team_steps(1)[0]["task"] is None
    assert gui.sends() == {("Oficina", EXECUTE): 1}
    gui.capture("01-vaga-global-ocupada")

    gui.release("Oficina")
    wait(lambda: gui.team_states(0) == ["Done"] and gui.team_states(1) == ["Running"])
    expected = {("Oficina", EXECUTE): 1, ("Loja", EXECUTE): 1}
    wait(lambda: gui.sends() == expected)
    gui.capture("02-vaga-global-liberada")
    gui.release("Loja")
    wait(lambda: gui.team_states(1) == ["Done"])
    time.sleep(.65)
    assert gui.sends() == expected

    workspace = gui.read()
    tasks = set()
    for index, saved in enumerate(workspace["projects"], 1):
        (step,) = saved["team_run"]["steps"]
        assert saved["team_run"]["parent"] == index and step["task"] not in tasks
        assert set(saved["sessions"]) == {str(index), str(step["task"])}
        assert saved["sessions"][str(step["task"])]["parent_task"] == index
        tasks.add(step["task"])
    assert workspace["team_limits"]["concurrent"] == 1
    print("OK. Uma vaga global em dois projetos, espera sem tarefa e um único envio por executor.",
          flush=True)


def validate_tokens(gui):
    gui.start_team(0)
    terminal = {"Interrupted", "Done", "Failed", "Blocked"}
    wait(lambda: all(state in terminal for state in gui.team_states(0)))
    states = gui.team_states(0)
    assert states == ["Done", "Interrupted"], states
    first, second = gui.team_steps(0)
    assert first["usage"]["tokens"]["input"] == USAGE["inputTokens"], first["usage"]
    assert first["usage"]["tokens"]["output"] == USAGE["outputTokens"], first["usage"]
    assert second["pause"] == "Tokens" and second["task"] is None and "90 tokens" in second["error"]
    gui.capture("03-teto-de-tokens")
    time.sleep(.65)
    assert gui.sends() == {("Oficina", EXECUTE): 1}
    assert set(gui.read()["projects"][0]["sessions"]) == {"1", str(first["task"])}
    print("OK. 100 tokens medidos, teto 90, etapa seguinte interrompida sem envio.", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, help="Pasta das capturas")
    parser.add_argument("--case", choices=("global", "tokens", "both"), default="both")
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    if not os.access(options.binary, os.X_OK):
        parser.error(f"Binário indisponível: {options.binary}")
    if options.out is not None:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    options.light = False
    cases = ("global", "tokens") if options.case == "both" else (options.case,)
    for case in cases:
        options.case = case
        with tempfile.TemporaryDirectory(prefix=f"clodagy-team-capacity-{case}-") as folder:
            with CapacityChat(Path(folder), options) as gui:
                try:
                    if case == "global":
                        validate_global(gui)
                    else:
                        validate_tokens(gui)
                except Exception:
                    gui.capture(f"falha-{case}")
                    raise


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        home = Path(os.environ["HOME"])
        tokens = (home / "scenario").read_text(encoding="utf-8") == "tokens"
        fixture(reply=reply, usage=USAGE if tokens else None)
    else:
        main()
