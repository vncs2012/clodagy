#!/usr/bin/python3
"""Exercise supervised team resume in Xvfb with a disposable Git project and simulated Codex."""
import argparse
import json
from pathlib import Path
import tempfile
import time

from PIL import ImageGrab

from validate_team_chat import (
    DELIVERY,
    IMPLEMENTATION,
    IMPLEMENTED_CODE,
    QA,
    ROOT,
    VERDICT_EVIDENCE,
    VERDICT_GOAL,
    TeamChat,
    git,
    wait,
)
from validate_team_correction import ACCENT, CorrectionChat, role


class ResumeChat(CorrectionChat):
    def seed_workspace(self):
        TeamChat.seed_workspace(self)
        workspace = self.read()
        _, qa, _ = workspace["teams"][0]["steps"]
        qa.update(requires_approval=True, omit_dependency_results=True)
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")

    def open_flow(self):
        self.click(155, 214)

    def primary(self, box):
        """Locate a filled primary action inside its own section of the dark UI."""
        left, top, right, bottom = box
        shot = ImageGrab.grab(bbox=box, xdisplay=self.display).convert("RGB")
        pixels = shot.load()
        for y in range(0, bottom - top - 14, 2):
            for x in range(0, right - left - 40, 4):
                if pixels[x, y] == ACCENT and all(
                    pixels[x + dx, y + dy] == ACCENT
                    for dx in range(0, 41, 4) for dy in (0, 3)
                ):
                    return left + x + 20, top + y + 12
        return None

    def release_qa(self):
        self.click(*wait(lambda: self.primary((675, 420, 1070, 875))))

    def resume_action(self):
        return self.primary((30, 230, 1100, 340))

    def confirmation(self):
        return self.primary((30, 300, 440, 875))

    def open_preview(self):
        self.click(*wait(self.resume_action))
        return wait(self.confirmation)

    def discard_preview(self, confirm):
        self.click(confirm[0] + 164, confirm[1])
        wait(self.resume_action)

    def sessions(self):
        return set(self.read()["projects"][0]["sessions"])


def interrupt(gui):
    gui.start_full_round()
    gui.confirm_full_round()
    gui.wait_states(["Done", "AwaitingApproval", "Waiting"])
    original = gui.run()
    dev, qa, delivery = original["steps"]
    old_turns = gui.turns()
    assert list(map(role, gui.prompts())) == [IMPLEMENTATION]
    assert dev["task"] and gui.task_outcome(dev["task"]) == "Completed"
    assert qa["requires_approval"] and qa["task"] is None and delivery["task"] is None
    original_sessions = gui.sessions()
    gui.open_flow()
    gui.capture("01-aguardando-liberacao-qa")

    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.wait_states(["Done", "Interrupted", "Interrupted"])
    interrupted = gui.run()
    assert interrupted["steps"][0] == dev
    assert all(interrupted[field] == original[field] for field in ("parent", "name", "goal"))
    assert any("Rodada interrompida" in post["text"] for post in gui.room()["posts"])
    assert gui.turns() == old_turns and gui.sessions() == original_sessions
    gui.open_flow()
    gui.capture("02-rodada-interrompida")
    return interrupted, old_turns


def validate(gui):
    interrupted, before = interrupt(gui)
    original_room, original_sessions = gui.room(), gui.sessions()

    def unchanged():
        time.sleep(.6)
        assert gui.room() == original_room
        assert gui.sessions() == original_sessions
        assert gui.turns() == before

    confirm = gui.open_preview()
    gui.capture("03-previa-retomada")
    unchanged()
    gui.discard_preview(confirm)
    gui.capture("04-previa-descartada")
    unchanged()

    confirm = gui.open_preview()
    project = gui.home / "Projeto"
    original_head = git(project, "rev-parse", "HEAD", env=gui.env)
    git(project, "commit", "--quiet", "--allow-empty", "-m", "Versão alterada na prévia",
        env=gui.env)
    head = git(project, "rev-parse", "HEAD", env=gui.env)
    assert head != original_head
    gui.click(*confirm)
    gui.capture("05-previa-versao-alterada")
    unchanged()
    assert gui.confirmation() is None
    gui.discard_preview(confirm)

    gui.click(*gui.open_preview())
    gui.wait_states(["AwaitingApproval", "Waiting"])
    qa, delivery = gui.steps()
    assert qa["role"] == QA and qa["requires_approval"] and qa["requires_verdict"]
    assert qa["after"] == [] and qa["omit_dependency_results"]
    assert delivery["role"] == DELIVERY and delivery["after"] == [0]
    assert qa["task"] is None and delivery["task"] is None
    assert gui.run()["goal"] == interrupted["goal"]
    assert gui.turns() == before and gui.sessions() == original_sessions
    [saved] = gui.room()["history"]
    for field in ("parent", "name", "goal", "steps"):
        assert saved[field] == interrupted[field], field
    gui.capture("06-retomada-aguardando-liberacao")
    time.sleep(.6)
    assert gui.turns() == before and gui.sessions() == original_sessions

    gui.release_qa()
    gui.wait_states(["Done", "Done"])
    qa, delivery = gui.steps()
    assert qa["verdict"] == dict(approved=True, evidence=VERDICT_EVIDENCE["pass"], manual=False)
    assert qa["candidate"]["head"] == head and qa["candidate"]["fingerprint"]
    new_tasks = {str(qa["task"]), str(delivery["task"])}
    assert len(new_tasks) == 2 and gui.sessions() - original_sessions == new_tasks
    assert all(gui.task_outcome(step["task"]) == "Completed" for step in (qa, delivery))
    turns = gui.turns()
    assert turns[:1] == before and list(map(role, gui.prompts())) == [IMPLEMENTATION, QA, DELIVERY]
    assert len({turn["params"]["threadId"] for turn in turns}) == len(turns)
    for turn in turns[1:]:
        assert Path(turn["cwd"]) == project
        assert turn["code"] == dict(head=head, contents=IMPLEMENTED_CODE)
    assert gui.room()["history"] == [saved]
    gui.capture("07-retomada-concluida")

    finished = gui.room()
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.wait_states(["Done", "Done"])
    time.sleep(.6)
    assert gui.room() == finished and gui.turns() == turns
    gui.open_flow()
    gui.capture("08-retomada-restaurada")
    gui.click(306, 214)  # Histórico na barra da conversa.
    gui.capture("09-historico-restaurado")
    assert gui.room() == finished and gui.turns() == turns


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, help="Pasta das capturas")
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.project = True
    options.light = options.parallel = False
    options.verdict = "pass"
    if options.out is not None:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-team-resume-") as folder:
        with ResumeChat(Path(folder), options) as gui:
            try:
                validate(gui)
            except Exception:
                gui.capture("falha")
                raise
    print(f"OK | {VERDICT_GOAL} | retomada descartada e confirmada, só QA e Entrega enviados")


if __name__ == "__main__":
    main()
