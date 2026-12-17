#!/usr/bin/python3
"""Validate review of automatic memory suggestions in Xvfb with a simulated Codex."""
import argparse
import json
from pathlib import Path
import sys
import tempfile
import time

from PIL import ImageChops, ImageGrab

from validate_team_chat import (
    DELIVERY,
    IMPLEMENTATION,
    QA,
    ROOT,
    VERDICT_EVIDENCE,
    VERDICT_GOAL,
    TeamChat,
    fixture,
    wait,
)
from validate_team_correction import CorrectionChat, role


EXCERPT = "No cadastro, verificar o comprovante de validade. MEMORIA-AUTORIZADA-41."
OTHER_ROLE = "No cadastro, inspecionar a regra reservada. MEMORIA-PAPEL-42."
OTHER_TEAM = "No cadastro, inspecionar a regra reservada. MEMORIA-EQUIPE-43."
OTHER_PROJECT = "No cadastro, inspecionar a regra reservada. MEMORIA-PROJETO-44."
PRIVATE_NOTES = (OTHER_ROLE, OTHER_TEAM, OTHER_PROJECT)
SOURCE_HEADER = "Referência local escolhida para esta etapa."
USAGE = {"inputTokens": 250, "cachedInputTokens": 100, "outputTokens": 15}


class SuggestionsChat(CorrectionChat):
    height = 1000

    def seed_workspace(self):
        TeamChat.seed_workspace(self)
        data = self.read()
        current = data["projects"][0]
        team = data["teams"][0]["name"]
        current["lessons"] = [dict(task=41, role=QA, team=team, text=EXCERPT)]
        other = self.home / "Outro projeto"
        other.mkdir()
        remote = dict(dir=str(other), sessions={}, dock=[{"Tabs": {"ids": [], "selected": 0}}, None])
        if self.options.scoped_notes:
            current["lessons"].extend([
                dict(task=42, role=IMPLEMENTATION, team=team, text=OTHER_ROLE),
                dict(task=43, role=QA, team="Outra equipe", text=OTHER_TEAM),
            ])
            remote["lessons"] = [dict(task=44, role=QA, team=team, text=OTHER_PROJECT)]
        data["projects"].append(remote)
        self.cfg.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")
        (self.bins / "codex").unlink()
        (self.bins / "codex").symlink_to(Path(__file__).resolve())
        self.env["CLODAGY_AI_MEMORY"] = str(self.home / "sem-ai-memory")

    def scroll(self, notches):
        self.x("mousemove", 1111, 750, "click", "--repeat", abs(notches), 5 if notches > 0 else 4)
        time.sleep(.55)

    def review(self):
        self.start_full_round()
        self.type(f"@todos {VERDICT_GOAL}")
        self.key("ctrl+Return")
        wait(lambda: self.room().get("pending"))
        self.click(self.width // 2, 454)  # Nó QA antes de expandir o formulário.
        self.click(140, 273)
        assert not self.turns() and not self.steps()

    def screen(self, box):
        self.x("mousemove", 1, self.height - 1)
        time.sleep(.25)
        return ImageGrab.grab(bbox=box, xdisplay=self.display).convert("RGB")

    def knowledge_panel(self):
        # A área da ficha termina antes do caminho temporário mostrado na revisão.
        shot = self.screen((0, 0, self.width, self.height))
        outside = shot.getpixel((24, 675))
        top = 650
        assert shot.getpixel((43, top)) != outside, "Abra a ficha de contexto no QA."
        bottom = next((y for y in range(top, self.height - 24)
                       if shot.getpixel((43, y)) == outside), None)
        assert bottom is not None, "O painel de conhecimento deve caber antes de abrir a prévia."
        return shot.crop((43, top, self.width - 43, bottom))


def assert_receipts(gui):
    steps = gui.steps()
    assert [step["role"] for step in steps] == [IMPLEMENTATION, QA, DELIVERY]
    assert all(step["task"] for step in steps)
    assert len({step["task"] for step in steps}) == 3
    assert all(step["usage"]["tokens"] == dict(input=150, cache_read=100, cache_write=0, output=15)
               for step in steps)
    assert steps[1]["verdict"] == dict(approved=True, evidence=VERDICT_EVIDENCE["pass"], manual=False)


def validate(gui, baseline=None):
    prefix = "" if gui.options.scoped_notes else "controle-"
    gui.review()
    gui.capture(f"{prefix}sugestoes")
    panel = gui.knowledge_panel()
    if baseline is not None:
        assert panel.size == baseline.size, "Notas fora do escopo alteraram o tamanho do painel."
        assert ImageChops.difference(panel, baseline).getbbox() is None, (
            "Notas de outro papel, equipe ou projeto alteraram o painel de sugestões do QA."
        )
    preview_area = (50, 835, 850, 970)
    before_preview = gui.screen(preview_area)
    gui.click(158, 807)  # Sugestão automática, abaixo da consulta manual.
    gui.capture(f"{prefix}previa")
    assert ImageChops.difference(gui.screen(preview_area), before_preview).getbbox(), (
        "A sugestão automática deve abrir a prévia."
    )
    assert not gui.turns() and not gui.steps()
    gui.scroll(5)
    draft_area = (53, 590, 600, 630)
    before_draft = gui.screen(draft_area)
    gui.click(151, 550)  # Usar início como rascunho.
    gui.capture(f"{prefix}rascunho")
    assert ImageChops.difference(gui.screen(draft_area), before_draft).getbbox(), (
        "O trecho selecionado deve preencher o rascunho antes de poder ser anexado."
    )
    assert not gui.turns() and not gui.steps()
    if gui.options.scoped_notes:
        gui.click(135, 670)  # Adicionar trecho à etapa.
        gui.capture("anexo")
        assert not gui.turns() and not gui.steps()

    gui.scroll(-20)
    gui.click(140, 273)
    gui.click_button("start-full")
    gui.wait_states(["Done"] * 3)
    prompts = gui.prompts()
    assert list(map(role, prompts)) == [IMPLEMENTATION, QA, DELIVERY]
    expected = [False, gui.options.scoped_notes, False]
    assert [EXCERPT in prompt for prompt in prompts] == expected, (
        "O aprendizado só deve chegar ao QA após a confirmação do anexo."
    )
    assert [SOURCE_HEADER in prompt for prompt in prompts] == expected
    assert all(note not in prompt for note in PRIVATE_NOTES for prompt in prompts)
    assert_receipts(gui)
    gui.capture(f"{prefix}concluida")
    return panel


def main():
    if Path(sys.argv[0]).name == "codex":
        fixture(usage=USAGE)
        return
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/clodagy")
    parser.add_argument("--out", type=Path, help="Pasta para as capturas de tela.")
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.light = options.parallel = False
    options.project = True
    options.verdict = "pass"
    if options.out:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    baseline = None
    for options.scoped_notes in (False, True):
        with tempfile.TemporaryDirectory(prefix="clodagy-team-suggestions-") as temp:
            with SuggestionsChat(Path(temp), options) as gui:
                try:
                    baseline = validate(gui, baseline)
                except Exception:
                    gui.capture("falha" if options.scoped_notes else "controle-falha")
                    raise
    print("OK | sugestão automática revisada, notas restritas ausentes e anexo exclusivo para QA")


if __name__ == "__main__":
    main()
