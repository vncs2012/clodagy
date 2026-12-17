#!/usr/bin/python3
"""Exercise supervised team corrections in Xvfb using a local Codex fixture."""
import argparse
import json
import os
from pathlib import Path
import sys
import tempfile
import time

from PIL import ImageGrab

from validate_team_chat import (
    CRITERIA,
    DELIVERY,
    IMPLEMENTATION,
    QA,
    ROOT,
    TeamChat,
    VERDICT_GOAL,
    fixture,
    wait,
)


TRIAGE = "Triagem"
TRIAGE_MARKER = "TRIAGEM-EXTENSA-72"
TRIAGE_INSTRUCTION = TRIAGE_MARKER + " " + (
    "Confira a origem do cadastro e registre o encaminhamento de cada campo. " * 100
)
TRIAGE_REPORT = "TRIAGEM-PRIVADA-78: origem do cadastro conferida."
DEV_REPORT = "DEV-PRIVADO-34: implementação inicial da ficha."
FIX_REPORT = "Campo e-mail atualizado."
QA_MARKER = "QA-PRIVADO-91"
QA_REPORT = QA_MARKER + " " + ("Anotação interna sobre a conferência da ficha. " * 54)
QA_FAIL = "O teste do cadastro encontrou o campo e-mail vazio."
QA_PASS = "O teste do cadastro confirmou o preenchimento do e-mail."
CONSTRAINTS = "Altere somente o arquivo cadastro.txt."
BROKEN_CANDIDATE = "nome=Maria\nemail=\n"
FIXED_CANDIDATE = "nome=Maria\nemail=maria@example.test\n"
FULL_ROLES = [TRIAGE, IMPLEMENTATION, QA, DELIVERY]
CORRECTION_ROLES = [IMPLEMENTATION, QA, DELIVERY]
REJECTED = ["Done", "Done", "Rejected", "Blocked"]
ACCENT = (169, 205, 251)
DISCARDED_REASON = "Rascunho descartado da fixture."
BUTTONS = {
    "new-room": (30, 450, 240, 870),
    "start-full": (245, 535, 425, 870),
    "request-correction": (675, 420, 1070, 875),
    "start-correction": (30, 450, 450, 890),
}


def role(prompt):
    return prompt.partition("\nFunção na equipe\n")[2].split("\n", 1)[0]


def reply(prompt):
    home = Path(os.environ["HOME"])
    scenario = (home / "scenario").read_text(encoding="utf-8")
    candidate = Path("cadastro.txt")
    if role(prompt) == TRIAGE:
        return TRIAGE_REPORT
    if role(prompt) == IMPLEMENTATION:
        first_dev = home / "first-dev-started"
        corrected = first_dev.exists()
        first_dev.touch()
        fixed = corrected and scenario in {"full", "pass"}
        candidate.write_text(FIXED_CANDIDATE if fixed else BROKEN_CANDIDATE, encoding="utf-8")
        return FIX_REPORT if corrected else DEV_REPORT
    if role(prompt) == QA:
        qa_started = home / "first-qa-started"
        if qa_started.exists():
            wait((home / "release-qa").exists, seconds=30)
        else:
            qa_started.touch()
        approved = candidate.read_text(encoding="utf-8") == FIXED_CANDIDATE
        verdict = dict(approved=approved, evidence=QA_PASS if approved else QA_FAIL)
        return f"{QA_REPORT}\n{json.dumps(verdict, ensure_ascii=False)}"
    if role(prompt) == DELIVERY:
        return "Cadastro validado e pronto para entrega."
    raise AssertionError(f"Papel inesperado: {prompt[:240]}")


class CorrectionChat(TeamChat):
    def seed_workspace(self):
        self.options.verdict = None
        super().seed_workspace()
        workspace = self.read()
        team = workspace["teams"][0]
        triage = TRIAGE_MARKER + " Confira a origem." if self.options.short else TRIAGE_INSTRUCTION
        team.update(constraints=CONSTRAINTS, criteria=CRITERIA, steps=[
            dict(role=TRIAGE, agent="codex", instruction=triage, after=[]),
            dict(role=IMPLEMENTATION, agent="codex", instruction="Implemente os campos obrigatórios.",
                 after=[0]),
            dict(role=QA, agent="codex", instruction="Valide os campos do candidato sem editá-lo.",
                 after=[1], requires_verdict=True, omit_dependency_results=True),
            dict(role=DELIVERY, agent="codex", instruction="Resuma a entrega aprovada.", after=[2]),
        ])
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")
        self.seed_candidate(self.home / "Projeto")
        fixture_path = self.bins / "codex"
        fixture_path.unlink()
        fixture_path.symlink_to(Path(__file__).resolve())
        (self.home / "scenario").write_text(self.options.scenario, encoding="utf-8")

    def button(self, name):
        left, top, right, bottom = BUTTONS[name]
        pixels = ImageGrab.grab(bbox=(left, top, right, bottom), xdisplay=self.display).convert(
            "RGB"
        ).load()
        for y in range(0, bottom - top - 15, 2):
            for x in range(0, right - left - 40, 4):
                if all(pixels[x + dx, y + dy] == ACCENT
                       for dx in range(0, 41, 4) for dy in (0, 3)):
                    return left + x + 20, top + y + 12
        return None

    def click_button(self, name):
        self.click(*wait(lambda: self.button(name)))

    def prompts(self):
        return [
            "\n".join(item["text"] for item in turn["params"]["input"] if item["type"] == "text")
            for turn in self.turns()
        ]

    def start_full_round(self):
        self.key("ctrl+alt+e")
        self.click(395, 120)
        self.click_button("new-room")
        wait(self.room)

    def confirm_full_round(self):
        before = self.turns()
        self.type(f"@todos {VERDICT_GOAL}")
        self.key("ctrl+Return")
        wait(lambda: self.room().get("pending"))
        assert self.turns() == before
        self.click_button("start-full")

    def run(self):
        return self.room()["run"]

    def wait_states(self, states):
        try:
            wait(lambda: self.states() == states, seconds=22)
        except AssertionError as error:
            raise AssertionError(f"Esperado {states}; obtido {self.states()}") from error


def utf8_volume(prompts):
    return sum(len(prompt.encode("utf-8")) for prompt in prompts)


def validate(gui):
    scenario = gui.options.scenario
    gui.start_full_round()
    gui.confirm_full_round()
    gui.wait_states(REJECTED)
    before = gui.run()
    old_turns = gui.turns()
    old_qa = before["steps"][2]
    assert old_qa["verdict"] == dict(approved=False, evidence=QA_FAIL, manual=False)
    assert old_qa["candidate"]["fingerprint"] and not before["steps"][3]["task"]
    assert list(map(role, gui.prompts())) == FULL_ROLES[:-1]
    if scenario == "full":
        (gui.home / "release-qa").touch()
        gui.click(392, 779)  # Compositor da conversa após a primeira reprovação.
        gui.confirm_full_round()
        gui.wait_states(["Done"] * len(FULL_ROLES))
        prompts = gui.prompts()[len(old_turns):]
        assert list(map(role, prompts)) == FULL_ROLES
        assert TRIAGE_MARKER in prompts[0]
        return utf8_volume(prompts)

    gui.team_tab(364)  # Fluxo seleciona automaticamente a etapa reprovada.
    gui.capture(f"{scenario}-reprovação-original")
    gui.click_button("request-correction")
    gui.capture(f"{scenario}-revisão")
    time.sleep(.6)
    assert gui.run() == before and gui.turns() == old_turns
    assert not gui.room().get("pending")
    if scenario == "pass":
        gui.click(160, 525)  # Expande regras, critérios e instruções da etapa.
        gui.capture("pass-regras")
        gui.click(160, 525)
        gui.click(280, 232)  # Motivo da correção.
        gui.key("ctrl+a")
        gui.type(DISCARDED_REASON)
        start_y = wait(lambda: gui.button("start-correction"))[1]
        gui.click(225, start_y)  # Voltar sem enviar.
        wait(lambda: gui.button("request-correction"))
        assert gui.run() == before and gui.turns() == old_turns
        gui.click_button("request-correction")
    gui.click_button("start-correction")
    wait(lambda: len(gui.turns()) == len(old_turns) + 2, seconds=22)
    gui.wait_states(["Done", "Running", "Waiting"])
    assert role(gui.prompts()[-1]) == QA
    [waiting_delivery] = [step for step in gui.steps() if step["role"] == DELIVERY]
    assert waiting_delivery["state"] == "Waiting" and waiting_delivery["task"] is None
    (gui.home / "release-qa").touch()

    approved = scenario == "pass"
    expected = ["Done", "Done", "Done" if approved else "Blocked"]
    if not approved:
        expected[1] = "Rejected"
    gui.wait_states(expected)
    run = gui.run()
    [previous] = run["previous"]
    assert previous["steps"] == before["steps"]
    for step in previous["steps"] + run["steps"]:
        if step["task"] is None:
            assert not step.get("usage")
        else:
            assert step["usage"]["tokens"] == dict(input=150, cache_read=100, cache_write=0, output=15)
    assert previous["failed"] == 2 and previous["developer"] == 1
    assert previous["reason"] == f"QA · Parecer desfavorável. {QA_FAIL}"
    dev, qa, delivery = run["steps"]
    assert dev["task"] != before["steps"][1]["task"]
    assert qa["task"] != old_qa["task"]
    assert qa["requires_verdict"] and qa["omit_dependency_results"]
    assert qa["candidate"]
    assert (qa["candidate"]["fingerprint"] != old_qa["candidate"]["fingerprint"]) == approved
    assert qa["verdict"]["evidence"] == (QA_PASS if approved else QA_FAIL)
    assert qa["verdict"]["approved"] == approved
    assert bool(delivery["task"]) == approved
    prompts = gui.prompts()[len(old_turns):]
    assert list(map(role, prompts)) == (CORRECTION_ROLES if approved else CORRECTION_ROLES[:-1])
    assert QA_FAIL in prompts[0]
    assert FIX_REPORT not in prompts[1]
    assert all(QA_FAIL not in prompt for prompt in prompts[1:])
    for prompt in prompts:
        private_context = (TRIAGE_MARKER, TRIAGE_REPORT, DEV_REPORT, QA_MARKER, DISCARDED_REASON)
        assert all(private not in prompt for private in private_context)
        assert all(common in prompt for common in (CONSTRAINTS, CRITERIA))
    turns = gui.turns()
    thread_ids = [turn["params"]["threadId"] for turn in turns]
    assert len(set(thread_ids)) == len(thread_ids)

    if approved:
        gui.capture("correcao-concluida")
    if not approved:
        gui.capture("repetição-reprovada")
        assert gui.button("request-correction") is None
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.wait_states(expected)
    time.sleep(.6)
    assert gui.run() == run and gui.turns() == turns
    gui.capture(f"{scenario}-restaurada")
    return utf8_volume(prompts)


def main():
    if Path(sys.argv[0]).name == "codex":
        # Fixed events test receipt accounting only. The volume comparison
        # below measures the actual UTF-8 prompts, never these simulated tokens.
        fixture(reply=reply, usage={"inputTokens": 250, "cachedInputTokens": 100, "outputTokens": 15})
        return
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/clodagy")
    parser.add_argument("--out", type=Path, help="Pasta para as capturas de tela")
    parser.add_argument("--case", choices=("full", "pass", "repeat"), help="Executar apenas um cenário")
    parser.add_argument("--short", action="store_true", help="Usar triagem curta nos dois fluxos")
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.project = True
    options.light = options.parallel = False
    if options.out is not None:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    measured = {}
    cases = ("full", "pass") if options.short else ("full", "pass", "repeat")
    for scenario in (options.case,) if options.case else cases:
        options.scenario = scenario
        with tempfile.TemporaryDirectory(prefix="clodagy-team-correction-") as folder:
            with CorrectionChat(Path(folder), options) as gui:
                try:
                    measured[scenario] = validate(gui)
                except Exception:
                    gui.capture(f"{scenario}-falha")
                    raise
        print(f"OK | {scenario} | {measured[scenario]} bytes UTF-8 em prompts")
    if {"pass", "full"} <= measured.keys():
        if not options.short:
            assert measured["pass"] < measured["full"]
        print(f"Correção aprovada: {measured['pass']} bytes ante {measured['full']} da rodada completa.")


if __name__ == "__main__":
    main()
