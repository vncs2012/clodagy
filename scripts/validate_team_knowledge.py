#!/usr/bin/python3
"""Validate reviewed GALES excerpts and project lessons with a fake Codex."""
import argparse
from pathlib import Path
import tempfile
import time

from validate_team_board import BoardChat
from validate_team_chat import ROOT, TeamChat, VERDICT_GOAL, wait


EXCERPT = "GALES-FIXTURE-26: confira a regra de validade do cadastro."
OTHER_SOURCE = "GALES-FIXTURE-88: regra alheia ao cadastro."
LESSON = "Verificar a validade do cadastro antes de concluir o QA."


def seed_catalog(gui):
    root = gui.home / "fontes"
    routines = root / "conhecimento-gales" / "rotinas"
    routines.mkdir(parents=True)
    (routines / "01-cadastro.md").write_text(EXCERPT, encoding="utf-8")
    (routines / "02-outro.md").write_text(OTHER_SOURCE, encoding="utf-8")
    gui.env["QA_SOURCES_ROOT"] = str(root)
    return routines


def validate(gui, routines):
    def primary():
        return BoardChat.primary(gui, (245, 475, 425, 870))

    gui.key("ctrl+alt+e")
    gui.click(395, 120)
    gui.click(*wait(lambda: BoardChat.primary(gui, (30, 430, 260, 865))))
    wait(gui.room)
    gui.type(f"@todos {VERDICT_GOAL}")
    gui.key("ctrl+Return")
    wait(lambda: gui.room().get("pending"))
    gui.capture("revisao")
    gui.click(413, 381)  # Nó QA na revisão
    gui.click(348, 228)  # Regras, evidências e conhecimento
    gui.capture("conhecimento")
    gui.click(325, 639)  # Consultar GALES
    gui.capture("catalogo")
    gui.click(326, 698)  # Rotina 01-cadastro.md
    gui.capture("previa")
    gui.click(342, 849)  # Usar início como rascunho
    gui.x("mousemove", 803, 761, "click", "--repeat", 5, 5)
    time.sleep(.5)
    gui.capture("rascunho")
    gui.click(335, 568)  # Adicionar trecho à etapa
    gui.capture("anexo")
    assert not gui.turns()
    gui.x("mousemove", 803, 400, "click", "--repeat", 14, 4)
    time.sleep(.5)
    gui.click(348, 228)
    gui.click(*wait(primary))
    wait(lambda: gui.states() == ["Done"] * 3)
    turns = gui.turns()
    assert len(turns) == 3
    prompts = ["\n".join(i["text"] for i in turn["params"]["input"] if i["type"] == "text")
               for turn in turns]
    assert [EXCERPT in p for p in prompts] == [False, True, False]
    assert "\nFunção na equipe\nQA\n" in prompts[1]
    assert all(OTHER_SOURCE not in p and str(routines) not in p for p in prompts)
    assert (routines / "01-cadastro.md").read_text(encoding="utf-8") == EXCERPT
    assert (routines / "02-outro.md").read_text(encoding="utf-8") == OTHER_SOURCE

    gui.team_tab(364)  # Fluxo
    gui.click(665, 335)  # Nó QA
    gui.capture("fluxo")
    gui.x("mousemove", 1111, 760, "click", "--repeat", 8, 5)
    time.sleep(.5)
    gui.capture("aprendizado-fechado")
    gui.click(338, 833)  # Aprendizados do projeto
    gui.x("mousemove", 1111, 760, "click", "--repeat", 8, 5)
    time.sleep(.5)
    gui.capture("aprendizado")
    gui.click(395, 788)
    gui.type(LESSON)
    gui.click(338, 834)  # Salvar aprendizado
    qa_task = gui.steps()[1]["task"]
    wait(lambda: gui.read()["projects"][0].get("lessons") == [
        dict(task=qa_task, role="QA", text=LESSON)])
    gui.capture("aprendizado-salvo")
    assert gui.turns() == turns
    print("OK | catálogo fictício GALES, anexo exclusivo para QA e aprendizado salvo no projeto")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/clodagy")
    parser.add_argument("--out", type=Path)
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.light = options.parallel = False
    options.verdict = "pass"
    options.project = True
    if options.out:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-team-knowledge-") as folder:
        gui = TeamChat(Path(folder), options)
        routines = seed_catalog(gui)
        with gui:
            try:
                validate(gui, routines)
            except Exception:
                gui.capture("falha")
                raise


if __name__ == "__main__":
    main()
