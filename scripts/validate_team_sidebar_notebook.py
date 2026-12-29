#!/usr/bin/python3
"""Valida navegação na parte inferior da lateral de Equipes em notebooks."""

import argparse
from copy import deepcopy
import json
from pathlib import Path
from types import SimpleNamespace
import tempfile
import time

from PIL import ImageChops, ImageGrab

from validate_team_chat import ROOT, wait
from validate_team_decisions import DecisionRoom


class NotebookSidebarRoom(DecisionRoom):
    """Duas salas descartáveis para comprovar que a lateral troca de sala."""

    def seed_workspace(self):
        super().seed_workspace()
        workspace = self.read()
        project = workspace["projects"][0]
        alternate = deepcopy(project["sessions"]["2"])
        alternate["name"] = "Sala alternativa"
        alternate["team_chat"]["team"]["name"] = "Equipe alternativa"
        alternate["team_chat"]["draft"] = "Rascunho privado da sala alternativa"
        project["sessions"]["3"] = alternate
        workspace["next"] = 4
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")


def visible_area(gui):
    """Captura o conteúdo sem a barra de status, para verificar transições."""
    gui.x("mousemove", gui.width - 4, gui.height - 4)
    time.sleep(.1)
    return ImageGrab.grab(
        bbox=(235, 48, gui.width - 8, gui.height - 30), xdisplay=gui.display
    ).convert("RGB")


def changed_from(gui, image):
    return ImageChops.difference(image, visible_area(gui)).getbbox() is not None


def active_tab(gui):
    return gui.read()["projects"][0]["dock"][1]


def room_snapshot(gui):
    sessions = gui.read()["projects"][0]["sessions"]
    return {
        key: {
            "draft": meta["team_chat"]["draft"],
            "cards": meta["team_chat"]["board"]["cards"],
        }
        for key, meta in sessions.items()
        if meta.get("team_chat")
    }


def assert_untouched(gui, before):
    assert room_snapshot(gui) == before, "A navegação alterou rascunho ou cartões."
    assert not gui.turns(), "Navegar pela lateral não deve iniciar turnos."


def footer(gui):
    return ImageGrab.grab(
        bbox=(19, gui.height - 72, 217, gui.height - 40), xdisplay=gui.display
    ).convert("RGB")


def validate_viewport(gui, width, height):
    gui.width, gui.height = width, height
    gui.x("windowsize", gui.window, width, height)
    time.sleep(.45)

    before = room_snapshot(gui)
    assert set(before) == {"2", "3"}, before
    assert active_tab(gui) == 2, gui.read()["projects"][0]["dock"]
    assert not gui.turns()

    # O rodapé deve abrir o gerenciamento sem precisar rolar.
    manage = (200, height - 56)
    gui.capture(f"lateral-{width}x{height}")
    start = visible_area(gui)
    gui.click(*manage)
    wait(lambda: changed_from(gui, start), seconds=4)
    gui.key("Escape")
    wait(lambda: not changed_from(gui, start), seconds=4)
    assert_untouched(gui, before)

    # Agentes abre a visão do orquestrador sem editar o rascunho.
    gui.click(110, 440)
    wait(lambda: not gui.new_card_action(), seconds=4)
    assert_untouched(gui, before)
    gui.team_tab(610)
    wait(gui.new_card_action, seconds=4)

    # O id persistido comprova a troca para a primeira sala da lista.
    gui.click(110, 569)
    wait(lambda: active_tab(gui) == 3, seconds=4)
    wait(lambda: not gui.new_card_action(), seconds=4)
    assert_untouched(gui, before)

    # A lista rola até Supervisão, mas nenhum botão do rodapé se desloca.
    initial = footer(gui)
    gui.x("mousemove", 125, height // 2, "click", "--repeat", 14, "--delay", 35, 5)
    time.sleep(.45)
    gui.capture(f"supervisao-{width}x{height}")
    assert ImageChops.difference(initial, footer(gui)).getbbox() is None
    gui.click(110, height - 149)
    wait(gui.new_card_action, seconds=4)
    assert_untouched(gui, before)

    # Abrir o formulário de uma nova sala ainda não cria outra conversa.
    gui.click(85, height - 56)
    wait(lambda: gui.primary((45, 460, width // 2, height - 45)), seconds=4)
    assert not gui.new_card_action()
    gui.capture(f"nova-conversa-{width}x{height}")
    assert active_tab(gui) == 3
    assert_untouched(gui, before)


def validate(args):
    if args.out:
        args.out.mkdir(exist_ok=True, parents=True)
    binary = args.binary.resolve(strict=True)
    for width, height in ((1130, 740), (1280, 720), (1366, 768)):
        options = SimpleNamespace(
            light=args.light,
            project=True,
            parallel=False,
            verdict=None,
            scenario="narrow",
            binary=binary,
            out=args.out,
        )
        with tempfile.TemporaryDirectory(prefix="clodagy-team-sidebar-") as folder:
            with NotebookSidebarRoom(Path(folder), options) as gui:
                gui.key("ctrl+alt+e")
                gui.team_tab(610)
                wait(gui.new_card_action, seconds=4)
                validate_viewport(gui, width, height)
    print("OK | lateral inferior, troca de conversa, gerenciamento e supervisão | 0 turnos")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--light", action="store_true")
    validate(parser.parse_args())
