#!/usr/bin/python3
"""Validate message order, isolated side chats and team navigation on a disposable X display."""
import argparse
import os
from pathlib import Path
import sys
import tempfile
import time

from validate_team_chat import ROOT, TeamChat, VERDICT_GOAL, fixture, wait
from validate_team_resume import ResumeChat


FIRST = "Verificar o cadastro sem alterar os arquivos"
NEXT = "Resumir a conferencia"
SECOND = "Conferir campos obrigatorios"
THIRD = "Verificar os campos opcionais"
DRAFT = "Aguardar minha revisao"
FAIL = "Falha simulada"
QUESTION = "Que teste voce sugere?"
EXCERPT = "Apenas o campo de email"
SUGGESTION = "Teste o cadastro com o e-mail vazio."


def reply(text):
    if text == FIRST:
        wait((Path(os.environ["HOME"]) / "liberar").exists, seconds=60)
        return "Os campos obrigatórios foram conferidos."
    if text == FAIL:
        return None
    if QUESTION in text:
        return SUGGESTION
    return "Conferência concluída."


class Individual(TeamChat):
    def seed_workspace(self):
        super().seed_workspace()
        cli = self.bins / "codex"
        cli.unlink()
        cli.symlink_to(Path(__file__).resolve())

    def task(self):
        return self.read()["projects"][0]["sessions"]["1"]

    def queued(self):
        return self.task().get("message_queue", [])

    def texts(self):
        return [item["text"] for item in self.queued()]

    def prompts(self):
        return [turn["params"]["input"][0]["text"] for turn in self.turns()]

    def submit(self, text):
        self.click(355, 791)
        self.type(text)
        self.key("ctrl+Return")
        wait(self.turns)

    def add(self, text, y):
        self.click(319, y)
        self.click(353, y - 48)
        self.type(text)
        self.click(301, y)
        wait(lambda: self.texts() and self.texts()[-1] == text)


def queue(gui):
    gui.click(313, 748)
    gui.add(NEXT, 740)
    gui.add(THIRD, 683)
    gui.click(440, 739)  # Edit the second item.
    gui.click(371, 580)
    gui.key("ctrl+a")
    gui.type(SECOND)
    gui.click(301, 626)
    wait(lambda: gui.texts() == [NEXT, SECOND])
    gui.click(294, 738)  # Move it up.
    wait(lambda: gui.texts() == [SECOND, NEXT])
    assert not gui.turns()
    gui.capture("01-fila")
    gui.submit(FIRST)
    gui.click(366, 790)
    gui.type(DRAFT)
    gui.click(471, 602)  # Schedule after the busy turn.
    gui.capture("02-agendada")
    assert gui.prompts() == [FIRST]
    gui.release_fixture()
    wait(lambda: len(gui.turns()) == 3 and not gui.queued())
    assert gui.prompts() == [FIRST, SECOND, NEXT]
    assert len({t["params"]["threadId"] for t in gui.turns()}) == 1
    assert gui.task()["draft"] == DRAFT
    gui.capture("03-concluida")
    gui.stop()
    gui.start()
    assert gui.prompts() == [FIRST, SECOND, NEXT] and not gui.queued()
    assert gui.task()["draft"] == DRAFT


def failure(gui):
    gui.click(313, 748)
    gui.add(FAIL, 740)
    gui.add(NEXT, 683)
    gui.click(443, 627)
    wait(lambda: gui.task_outcome(1) == "Failed")
    assert gui.texts() == [FAIL, NEXT] and gui.queued()[0]["unconfirmed"]
    gui.capture("04-pausa")
    gui.stop()
    gui.start()
    gui.click(313, 748)
    gui.capture("05-reinicio")
    assert gui.prompts() == [FAIL] and gui.texts() == [FAIL, NEXT]
    assert gui.queued()[0]["unconfirmed"]


def interrupted(gui):
    gui.click(313, 748)
    gui.add(FIRST, 740)
    gui.add(NEXT, 683)
    gui.click(443, 627)
    wait(gui.turns)
    # The simulated CLI hasn't returned yet. Kill the desktop without a clean exit.
    gui.app.kill()
    gui.stop()
    assert gui.queued()[0]["unconfirmed"]
    gui.release_fixture()
    gui.start()
    gui.click(313, 748)
    time.sleep(.5)
    gui.capture("interrupcao")
    assert gui.prompts() == [FIRST] and gui.texts() == [FIRST, NEXT]
    assert gui.queued()[0]["unconfirmed"]


def aside(gui):
    gui.submit(FIRST)
    gui.click(364, 790)
    gui.type(DRAFT)
    gui.click(1116, 74)
    gui.click(954, 213)
    gui.click(380, 425)
    gui.type(QUESTION)
    gui.click(502, 538)
    gui.type(EXCERPT)
    gui.capture("06-previa")
    assert gui.prompts() == [FIRST]
    gui.click(733, 633)
    wait(lambda: gui.task_outcome(2) == "Completed")
    one, side = gui.turns()
    assert one["params"]["threadId"] != side["params"]["threadId"]
    assert one["cwd"] == side["cwd"]
    assert gui.prompts()[1] == QUESTION + "\n\nTrechos selecionados da conversa principal:\n" + EXCERPT
    assert gui.task()["draft"] == DRAFT and not gui.task()["chat"].get("outcome")
    assert SUGGESTION not in str(gui.task()["chat"])
    gui.capture("07-lateral")
    gui.click(893, 294)
    wait(lambda: SUGGESTION in gui.task().get("draft", ""))
    assert gui.task()["draft"].startswith(DRAFT)
    gui.release_fixture()
    wait(lambda: gui.task_outcome(1) == "Completed")
    assert len(gui.turns()) == 2
    gui.capture("08-rascunho")


class Activity(Individual):
    seed_workspace = TeamChat.seed_workspace


def excerpt(gui):
    # The regular Codex fixture emits both a file event and an answer.
    gui.submit("Quais campos precisam de revisao?")
    wait(lambda: gui.task_outcome(1) == "Completed")
    gui.click(286, 274)
    gui.click(390, 306)
    gui.capture("14-atividade")
    gui.click(402, 355)
    gui.capture("15-trecho")
    gui.click(354, 426)
    gui.type(QUESTION)
    gui.click(446, 550)
    gui.key("ctrl+a")
    gui.type(EXCERPT)
    gui.capture("16-editado")
    gui.click(733, 636)
    wait(lambda: gui.task_outcome(2) == "Completed")
    assert len(gui.turns()) == 2
    assert gui.prompts()[1] == QUESTION + "\n\nTrechos selecionados da conversa principal:\n" + EXCERPT


def decisions(gui):
    gui.start_full_round()
    gui.type(f"@todos {VERDICT_GOAL}")
    gui.key("ctrl+Return")
    wait(lambda: gui.room().get("pending"))
    gui.key("ctrl+alt+i")
    gui.capture("09-plano")
    gui.click(114, 263)
    assert not gui.turns()
    gui.click_button("start-full")
    gui.wait_states(["Done", "AwaitingApproval", "Waiting"])
    gui.key("ctrl+alt+i")
    gui.capture("10-liberacao")
    gui.key("ctrl+alt+d")
    gui.capture("11-etapa")
    assert len(gui.turns()) == 1
    gui.release_qa()
    gui.wait_states(["Done", "AwaitingVerdict", "Waiting"])
    gui.key("ctrl+alt+i")
    gui.click(249, 198)
    gui.click(133, 158)
    gui.type("QA")
    gui.capture("12-parecer")
    gui.click(129, 265)
    gui.capture("13-evidencia")
    assert len(gui.turns()) == 2
    assert gui.states() == ["Done", "AwaitingVerdict", "Waiting"]


def main():
    if Path(sys.argv[0]).name == "codex":
        fixture(reply=reply)
        return
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    cases = (queue, failure, interrupted, aside, decisions, excerpt)
    parser.add_argument("--case", choices=[case.__name__ for case in cases])
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.project = True
    options.light = options.parallel = False
    if options.out:
        options.out.mkdir(exist_ok=True, parents=True)
    for case in cases:
        if options.case and options.case != case.__name__:
            continue
        options.verdict = "manual" if case == decisions else None
        runner = {decisions: ResumeChat, excerpt: Activity}.get(case, Individual)
        with tempfile.TemporaryDirectory(prefix="clodagy-produtividade-") as folder:
            with runner(Path(folder), options) as gui:
                try:
                    case(gui)
                except Exception:
                    gui.capture(f"falha-{case.__name__}")
                    print(f"{case.__name__}: {len(gui.turns())} turno(s)", flush=True)
                    raise
                print(f"OK {case.__name__} · {len(gui.turns())} turno(s)", flush=True)


if __name__ == "__main__":
    main()
