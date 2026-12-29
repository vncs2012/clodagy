#!/usr/bin/python3
"""Visão geral com projetos, salas homônimas e histórico sintéticos."""

import argparse
from copy import deepcopy
import json
from pathlib import Path
import tempfile

from PIL import ImageGrab

from validate_team_chat import ROOT, wait
from validate_team_workspace import ProjectFlow


DRAFT = "Manter este rascunho na sala original."
TITLE = "Revisão do cadastro"


class OverviewChat(ProjectFlow):
    def seed_workspace(self):
        super().seed_workspace()
        state = self.read()
        team = state["teams"][1]
        other = self.home / "Portal"
        other.mkdir()
        first = state["projects"][0]
        history = first["sessions"]["2"]["chat"]["messages"]
        history.extend(dict(author="Codex CLI", text=f"Conferência {n} concluída.") for n in range(1, 37))

        def room(name):
            return dict(
                name=name, agent="codex", tool="Codex CLI",
                chat=dict(agent="codex", caption="Codex CLI", messages=[]),
                team_chat=dict(team=team, coordinator="codex",
                               posts=[dict(speaker="User", name="Você", text="Conferir o cadastro.")]),
            )

        first["sessions"]["3"] = room(TITLE)
        first["sessions"]["3"]["team_chat"].update(
            draft=DRAFT,
            mailbox=dict(entries=[{
                "from": 4, "from_name": "Entrega da versão", "to": 3, "to_name": TITLE,
                "text": "Revisão disponível para conferência.", "unread": True,
            }]),
        )
        first["sessions"]["4"] = room("Entrega da versão")
        first["sessions"]["4"]["team_chat"]["run"] = dict(
            name=team["name"], goal="Conferir requisitos de entrega.", parent=4, share=False,
            steps=[dict(role=step["role"], state=status, after=step["after"], executor="Codex CLI")
                   for step, status in zip(team["steps"], ["Done", "AwaitingApproval"], strict=True)],
            plan=team["steps"],
        )
        outside = room(TITLE)
        outside["team_chat"]["board"] = dict(
            last_id=1,
            cards=[dict(id=1, title="Conferir os campos do portal", details="Revisar a tela.",
                        member=0, status="Todo")],
        )
        state["projects"].append(dict(dir=str(other), sessions={"5": outside},
                                      dock=[{"Tabs": {"ids": [5], "selected": 0}}, 5]))
        state["next"] = 6
        if self.options.finish:
            # Archived parents can still have unfinished workers.
            first["sessions"]["1"]["finished"] = True
            portal = state["projects"][1]["sessions"]
            portal["5"]["finished"] = True
            for worker in (6, 7):
                portal[str(worker)] = deepcopy(first["sessions"]["2"])
                portal[str(worker)].update(parent_task=5, finished=worker == 7, name=f"Agente {worker}")
            receipt = dict(role="Triagem", state="Done", after=[], task=6)
            outside["team_chat"].update(
                draft="Rascunho da sala",
                run=dict(name=team["name"], goal="Conferir entrega", parent=5, share=False, steps=[receipt]),
                history=[dict(parent=5, name=team["name"], goal="Verificar", kind="Round",
                              constraints="", criteria="", steps=[dict(receipt, task=7)])],
            )
            state["next"] = 8
        self.cfg.write_text(json.dumps(state, ensure_ascii=False), encoding="utf8")

    def check_destination(self, project, task, tab):
        y = {"conversa": 188, "quadro": 224, "fluxo": 260, "mensagens": 404}[tab]
        def reached():
            state = self.read()
            if state["current"] != project or state["projects"][project]["dock"][1] != task:
                return False
            active = (216, 232, 233) if self.options.light else (39, 68, 71)
            pixel = ImageGrab.grab(bbox=(196, y, 197, y + 1), xdisplay=self.display)
            return pixel.getpixel((0, 0))[:3] == active

        wait(reached, 5)

    def unread(self):
        room = self.read()["projects"][0]["sessions"]["3"]["team_chat"]
        assert room["draft"] == DRAFT
        return room["mailbox"]["entries"][0].get("unread", False)


def validate(gui):
    gui.key("ctrl+alt+e")
    gui.capture("inicio")
    gui.click(144, 595)
    gui.capture("geral")
    assert gui.unread()
    gui.click(383, 135)
    gui.type("#5")
    gui.capture("filtro")
    gui.click(766, 257)
    gui.capture("quadro")
    gui.check_destination(1, 5, "quadro")
    assert gui.unread()

    if not gui.options.light:
        def awaiting_review():
            return gui.read()["projects"][1]["sessions"]["5"]["team_chat"].get("pending")

        gui.click(321, 372)  # Preparar rodada a partir do cartão, sem liberação.
        wait(awaiting_review)
        gui.click(144, 631)
        gui.capture("plano")
        gui.click(625, 292)  # Finalização bloqueada enquanto o plano aguarda revisão.
        assert awaiting_review() and not gui.primary((310, 420, 553, 665))
        gui.click(605, 257)
        gui.capture("revisao")
        start = wait(lambda: gui.primary((245, 440, 401, 845)), 5)
        assert awaiting_review() and not gui.turns()
        gui.click(422, start[1])  # Descartar plano.
        wait(lambda: not awaiting_review())
        assert gui.unread() and not gui.turns()

    gui.click(144, 631)
    gui.capture("retorno")
    gui.click(742, 138)
    gui.click(193, 183)
    gui.capture("atencao")
    gui.click(700, 257)
    gui.capture("etapa")
    gui.check_destination(0, 4, "fluxo")
    assert gui.unread()

    gui.click(144, 631)
    gui.click(513, 181)
    gui.capture("nao-lidas")
    gui.click(831, 257)
    gui.capture("mensagens")
    gui.check_destination(0, 3, "mensagens")
    wait(lambda: not gui.unread(), 5)
    gui.click(144, 631)
    gui.capture("sem-mensagens")
    gui.click(58, 181)
    gui.click(363, 139)
    gui.type("bugnaldo")
    gui.click(596, 257)
    gui.capture("fluxo-original")
    gui.check_destination(0, 1, "conversa")
    gui.click(296, 229)
    gui.capture("anteriores")
    gui.click(389, 229)
    gui.capture("recentes")
    gui.click(144, 595)
    gui.click(740, 137)
    gui.width, gui.height = 720, 680
    gui.x("windowsize", gui.window, gui.width, gui.height)
    gui.capture("compacto")
    gui.key("Escape")
    gui.capture("voltar")
    assert not gui.turns()
    state = gui.read()
    assert state["next"] == 6 and not gui.unread()
    assert len(state["projects"][0]["sessions"]["2"]["chat"]["messages"]) == 38
    assert state["projects"][0]["team_run"]["parent"] == 1
    assert state["projects"][1]["sessions"]["5"]["team_chat"]["board"]["cards"][0]["status"] == "Todo"
    print("OK | visão geral, homônimos, acesso direto a quadro, etapa, mensagens e fluxo sem disparar turnos")


def validate_finish(gui):
    def select(task):
        gui.click(360, 135)
        gui.key("ctrl+a")
        gui.type(f"#{task}")

    def sessions(project):
        return gui.read()["projects"][project]["sessions"]

    def confirm():
        gui.click(*wait(lambda: gui.primary((310, 420, 553, 665)), 4))

    gui.key("ctrl+alt+e")
    gui.click(144, 595)
    gui.capture("equipes")
    select(5)
    gui.click(625, 292)  # Ações de sala ocupam duas linhas.
    gui.capture("confirmar-sala")
    gui.key("Escape")
    assert not sessions(1)["6"].get("finished")
    gui.click(625, 292)
    confirm()
    wait(lambda: sessions(1)["6"].get("finished"))
    assert gui.read()["current"] == 0 and not sessions(0)["2"].get("finished")
    assert sessions(1)["5"]["finished_team"] == [5, 6]
    gui.capture("sala-finalizada")
    select(1)
    gui.click(625, 292)
    gui.capture("confirmar-fluxo")
    confirm()
    wait(lambda: sessions(0)["2"].get("finished"))
    assert gui.unread() and not gui.turns()
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.capture("historico")
    gui.click(144, 595)
    gui.click(976, 182)  # Finalizadas, depois do filtro Em aberto.
    gui.capture("finalizadas")
    assert sessions(0)["1"]["finished_team"] == [1, 2]
    assert sessions(1)["5"]["finished_team"] == [5, 6]
    select(5)
    gui.click(1000, 257)  # Reabrir equipe cabe na primeira linha.
    wait(lambda: not sessions(1)["5"].get("finished"))
    assert not sessions(1)["6"]["finished"] and sessions(1)["7"]["finished"]
    assert sessions(1)["5"]["team_chat"]["draft"] == "Rascunho da sala"
    assert sessions(1)["5"]["team_chat"]["board"]["cards"][0]["status"] == "Todo"
    assert sessions(0)["2"]["finished"] and gui.unread()
    select(1)
    gui.click(600, 257)
    gui.click(69, 151)  # O cabeçalho de reabertura fica no Resumo.
    gui.capture("reabrir-fluxo")
    gui.click(813, 112)  # Reabrir pelo cabeçalho do fluxo.
    wait(lambda: not sessions(0)["1"].get("finished"))
    assert not sessions(0)["2"]["finished"]
    assert len(sessions(0)["2"]["chat"]["messages"]) == 38
    assert gui.read()["next"] == 8 and not gui.turns()
    print("OK | finalizar, cancelar e reabrir sala e fluxo após reinício sem misturar projetos")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--light", action="store_true")
    parser.add_argument("--finish", action="store_true")
    parser.set_defaults(project=True, parallel=False, verdict=None)
    options = parser.parse_args()
    options.binary = options.binary.resolve(strict=True)
    options.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-overview-") as home:
        with OverviewChat(Path(home), options) as gui:
            try:
                if options.finish:
                    validate_finish(gui)
                else:
                    validate(gui)
            except Exception:
                gui.capture("falha")
                raise


if __name__ == "__main__":
    main()
