#!/usr/bin/python3
"""Valida o quadro em janelas de notebook, o arraste manual e a fila sem executar agentes."""

from validate_team_autonomy import AutonomyChat, DRAFT
from validate_team_chat import wait
from pathlib import Path
from types import SimpleNamespace
import argparse, tempfile, json, time
from PIL import ImageGrab, ImageChops


class DecisionRoom(AutonomyChat):
    screen = "1920x1080x24"

    def seed_workspace(self):
        super().seed_workspace()
        ws = self.read()
        meta = ws["projects"][0]["sessions"]["2"]
        meta["name"] = "Equipe Bugnaldo"
        team = meta["team_chat"]["team"]
        for s, title in zip(team["steps"], ["Desenvolvimento", "Testes", "Revisão"]):
            s["role"] = title
        board = meta["team_chat"]["board"]
        names = [
            "Exportar histórico em CSV",
            "Ordenar clientes por nome",
            "Validar o formulário de cadastro",
            "Testar busca por e-mail",
            "Corrigir cadastro duplicado",
            "Permitir testes no banco local",
            "Ajustar contraste do menu",
            "Atualizar textos de ajuda",
        ]
        board["cards"] = [
            dict(
                id=i + 1,
                title=title,
                details="",
                member=[0, 1, 0, 1, 2, 1, 0, 2][i],
                status=[
                    "Todo",
                    "Todo",
                    "Doing",
                    "Doing",
                    "Review",
                    "Blocked",
                    "Done",
                    "Done",
                ][i],
                last_task=None,
            )
            for i, title in enumerate(names)
        ]
        board["last_id"] = len(names)
        self.cfg.write_text(json.dumps(ws))


def validate(args):
    args.out.mkdir(exist_ok=True, parents=True)
    opt = SimpleNamespace(
        light=args.light,
        project=True,
        parallel=False,
        verdict=None,
        scenario="narrow",
        binary=args.binary.resolve(),
        out=args.out,
    )
    with tempfile.TemporaryDirectory() as folder:
        with DecisionRoom(Path(folder), opt) as gui:
            gui.key("ctrl+alt+e")
            gui.team_tab(610)
            def resize(width, height):
                gui.width, gui.height = width, height
                gui.x("windowsize", gui.window, width, height)
                time.sleep(.5)

            def grab(box):
                return ImageGrab.grab(bbox=box, xdisplay=gui.display).convert("RGB")

            def switch_to_queue():
                gui.click(gui.width - 210, 82)
                wait(lambda: not gui.new_card_action(), seconds=4)
                assert not gui.turns()

            # Keep the rail, the board and its four lanes when a single point
            # of height changes. Exclude the bottom edge and the status bar.
            for width, height in [(1440, 939), (1440, 940), (1130, 740), (1366, 768)]:
                resize(width, height)
                wait(gui.new_card_action, seconds=4)
                gui.capture(f"quadro-{width}x{height}")
                if height == 939:
                    first = grab((0, 100, width, 500))
                elif height == 940:
                    # A subpixel shift can change a channel by 1–2 levels.
                    delta = ImageChops.difference(first, grab((0, 100, width, 500)))
                    assert all(peak <= 2 for _, peak in delta.getextrema()), delta.getextrema()
                switch_to_queue()
                gui.capture(f"decisoes-{width}x{height}")
                gui.team_tab(610)
                wait(gui.new_card_action, seconds=4)
            gui.click(gui.width - 80, 82)
            gui.key("Escape")
            wait(gui.new_card_action, seconds=4)
            assert gui.room()["draft"] == DRAFT
            gui.capture("quadro")
            assert not gui.turns()
            gui.x(
                "mousemove",
                332,
                263,
                "sleep",
                0.2,
                "mousedown",
                1,
                "sleep",
                0.15,
                "mousemove",
                363,
                263,
                "sleep",
                0.2,
                "mousemove",
                934,
                360,
                "sleep",
                0.3,
                "mouseup",
                1,
            )
            time.sleep(0.7)
            gui.capture("arraste")
            cards = gui.room()["board"]["cards"]
            assert next(c for c in cards if c["id"] == 1)["status"] == "Blocked", [
                (c["id"], c["status"]) for c in cards
            ]
            assert next(c for c in cards if c["id"] == 5)["status"] == "Review"
            switch_to_queue()
            gui.capture("decisoes")

            def details():
                return ImageGrab.grab(
                    bbox=(590, 126, 1260, 222), xdisplay=gui.display
                ).convert("RGB")

            previous = details()
            gui.click(385, 205)  # O bloqueio recém-criado, acima da revisão selecionada.
            assert ImageChops.difference(
                previous, details()
            ).getbbox(), "A seleção deve atualizar o painel"
            gui.capture("outra-decisao")
            assert not gui.turns()
            resize(500, 430)
            gui.capture("compacto")
            assert not gui.turns() and gui.room()["board"]["cards"] == cards


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--light", action="store_true")
    validate(parser.parse_args())
