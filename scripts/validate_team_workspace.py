#!/usr/bin/python3
"""Check the workspace against a saved skill execution without running an agent."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

from PIL import ImageGrab

from validate_team_board import BoardChat
from validate_team_chat import ROOT, TeamChat, wait
from validate_team_import import fixture as create_skill


class ProjectFlow(TeamChat):
    primary = BoardChat.primary
    new_card_action = BoardChat.new_card_action
    new_card_action = BoardChat.new_card_action

    def selected(self, index):
        from PIL import ImageGrab

        self.x("mousemove", 1, 880)
        y = 152 + index * 36

        def active():
            shot = ImageGrab.grab(
                bbox=(205, y - 15, 221, y + 16), xdisplay=self.display
            ).convert("RGB")
            return any(shot.getpixel((0, row)) != shot.getpixel((15, row))
                       for row in range(shot.height))

        wait(active, 3)

    def seed_workspace(self):
        super().seed_workspace()
        data = self.read()
        project = data["projects"][0]
        skill = self.home / ".agents" / "skills" / "seu-bugnaldo"
        create_skill(skill, None)
        entry = str(skill / "SKILL.md")
        role = "Orquestração pela skill"
        title = "seu-bugnaldo · Fluxo completo"
        step = dict(role=role, instruction="Siga o roteiro da equipe.", agent="codex", after=[], skill_entry=entry)
        team = dict(name=title, steps=[step], skill_path=entry, pipeline_goal="{{objetivo}}")
        data["teams"] = [team, *data["teams"]]
        if getattr(self.options, "clipboard", False):
            project["sessions"]["1"].update(
                name="Corrigir erro de cadastro", draft="Rascunho de Tarefas",
                team_chat=dict(team=team, coordinator="codex"),
            )
            self.cfg.write_text(json.dumps(data, ensure_ascii=False), encoding="utf8")
            return
        goal = "Levantar os requisitos da tarefa de exemplo."
        answer = "Conferi o cadastro e documentei os critérios de encerramento."
        messages = [dict(author="Você", text=goal), dict(author="Codex CLI", text=answer)]
        titles = ["Consultar referências", "Analisar a tarefa", "Conferir condição de encerramento"]
        stages = [dict(title=title, detail="Conferir os critérios registrados.") for title in titles]
        route = dict(title="Análise de uma tarefa", references=[], finish="Concluir a análise.",
                     ordered=True, stages=stages)
        progress = dict(entry=entry, routes=[route], last=[0, 2],
                        reports=[[[0, i], "Done"] for i in range(len(titles))])
        project["sessions"]["2"] = dict(name=role, agent="codex", tool="Codex CLI", parent_task=1,
                                        chat=dict(agent="codex", caption="Codex CLI", messages=messages,
                                                  outcome="Completed", skill_progress=progress))
        data["next"] = 3
        receipt = dict(role=role, after=[], state="Done", task=2, executor="Codex CLI")
        project["team_run"] = dict(name=title, parent=1, goal=goal, share=False, steps=[receipt], plan=[step])
        project["team_history"] = [dict(parent=1, name=title, goal="Revisar o cadastro anterior.",
                                        constraints="", criteria="", kind="Round", steps=[receipt])]
        self.cfg.write_text(json.dumps(data, ensure_ascii=False), encoding="utf8")
        self.env["CLODAGY_AI_MEMORY"] = str(self.home / "disabled")


def validate(gui):
    gui.key("ctrl+alt+e")
    gui.selected(0)
    gui.capture("execucao")
    assert not gui.room()
    for name, x, i in [("fluxo", 364, 3), ("atividade", 445, 4), ("historico", 524, 5)]:
        gui.team_tab(x)
        gui.selected(i)
        gui.capture(name)
    gui.team_tab(686)
    gui.selected(6)
    gui.capture("pessoas")
    gui.team_tab(286)
    gui.click(776, 82)  # Ações da sala, com a navegação na lateral.
    gui.key("Escape")
    gui.selected(1)  # Esc fecha só o menu e preserva a conversa.
    gui.click(776, 82)
    gui.capture("menu-sala")
    gui.click(805, 379)  # + Nova execução
    assert not gui.primary((90, 305, 252, 365))
    gui.type("Novo objetivo independente")
    wait(lambda: gui.primary((90, 305, 252, 365)))
    gui.capture("novo-pedido")
    gui.key("Escape")
    gui.selected(1)  # Volta à Conversa que acionou Nova execução.
    assert not gui.room() and not gui.turns()
    gui.team_tab(610)  # Quadro e autonomia pela lateral.
    gui.selected(2)
    gui.capture("quadros-projeto")
    gui.click(*wait(lambda: gui.primary((240, 155, 510, 360))))
    gui.click(*wait(lambda: gui.primary((80, 510, 275, 870))))
    room = wait(gui.room)
    assert room["team"]["name"] == "seu-bugnaldo · Fluxo completo", room
    gui.selected(2)
    gui.click(*wait(gui.new_card_action))
    gui.click(515, 316)
    gui.type("Revisar cadastro")
    gui.click(520, 390)
    gui.type("Validar o nome.")
    gui.click(*wait(lambda: gui.primary((320, 610, 480, 675))))
    cards = wait(lambda: gui.room().get("board", {}).get("cards"))
    assert len(cards) == 1 and cards[0]["member"] == 0 and cards[0]["status"] == "Todo", cards
    gui.capture("quadro")
    gui.click(310, 311)  # Preparar rodada no cartão.
    wait(lambda: gui.room().get("pending"))
    assert not gui.room()["board"].get("active")
    assert not gui.turns() and not gui.room().get("run")
    start = wait(lambda: gui.primary((245, 465, 400, 805)))
    gui.capture("revisao")
    gui.click(420, start[1])  # Descartar plano.
    wait(lambda: not gui.room().get("pending"))
    assert gui.room()["board"]["cards"] == cards
    gui.team_tab(364)  # Fluxo original na lateral.
    gui.selected(3)
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.selected(0)
    project = gui.read()["projects"][0]
    run = project["team_run"]
    assert run["parent"] == 1 and run["steps"][0]["task"] == 2
    assert run["steps"][0]["state"] == "Done" and run["goal"] == "Levantar os requisitos da tarefa de exemplo."
    assert project["team_history"][0]["goal"] == "Revisar o cadastro anterior."
    assert project["sessions"]["2"]["chat"]["messages"][-1]["text"].startswith("Conferi o cadastro")
    assert len(project["sessions"]) == 3 and gui.room()["board"]["cards"] == cards
    assert not gui.turns()
    gui.width, gui.height = 750, 710
    gui.x("windowsize", gui.window, gui.width, gui.height)
    gui.capture("compacto")
    print("OK | fluxo salvo, abas e biblioteca, novo pedido, quadro, descarte e reabertura | 0 turnos")


def clipboard_tools(gui):
    """Use the temporary Xvfb session's clipboard, never the desktop's."""
    xclip = [shutil.which("xclip"), "-selection", "clipboard"]

    def copy(value, mime="UTF8_STRING"):
        subprocess.run([*xclip, "-in", "-target", mime], input=value.encode(), env=gui.env,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=4, check=True)

    def pasted():
        return subprocess.check_output([*xclip, "-out"], env=gui.env, timeout=4).decode()

    return copy, pasted


def validate_form(gui):
    copy, pasted = clipboard_tools(gui)
    before = gui.read()
    gui.key("ctrl+alt+e")
    gui.selected(0)
    gui.click(290, 76)  # Biblioteca do fluxo da skill
    gui.capture("formulario")
    gui.click(401, 271)  # Nome da equipe
    assert pasted() == before["teams"][0]["name"]
    gui.click(350, 404)  # Função
    assert pasted() == before["teams"][0]["steps"][0]["role"]
    gui.click(365, 605)  # Instrução
    instruction = pasted()
    assert instruction == before["teams"][0]["steps"][0]["instruction"]
    first = "Conferir a situação do cadastro.\nSubstituir"
    copy(first)
    gui.click(605, 736)  # Colar no objetivo, sem foco anterior
    gui.key("shift+Home")
    gui.key("ctrl+c")
    assert pasted() == "Substituir", pasted()
    gui.click(539, 736)
    assert pasted() == "Substituir", pasted()
    copy("Validar os campos obrigatórios.")
    gui.click(605, 736)
    second = first.replace("Substituir", "Validar os campos obrigatórios.")
    gui.capture("objetivo")
    gui.click(539, 736)
    assert pasted() == second
    gui.click(328, 783)  # Mover o cursor não deve exigir dois Ctrl+Z.
    gui.key("ctrl+z")
    gui.key("ctrl+a")
    gui.x("mousemove", 309, 764, "click", 3)
    gui.capture("menu-objetivo")
    gui.click(345, 781)
    assert pasted() == first, pasted()
    copy(second)
    gui.x("mousemove", 309, 764, "click", 3)
    gui.click(345, 806)
    copy("conferir a colagem")
    gui.key("ctrl+a")
    gui.key("ctrl+c")
    assert pasted() == second, pasted()
    copy('<a href="https://example.org/pedido?a=1&amp;b=2">Pedido</a>', "text/html")
    gui.key("ctrl+v")
    gui.click(539, 736)
    assert pasted() == "https://example.org/pedido?a=1&b=2", pasted()
    gui.click(355, 763)
    gui.key("ctrl+a")
    copy(second)
    gui.key("ctrl+v")
    gui.click(539, 736)
    assert pasted() == second
    gui.click(365, 605)
    assert pasted() == instruction
    gui.click(320, 816)
    wait(lambda: gui.primary((80, 325, 222, 520)))
    gui.capture("revisar")
    assert not gui.turns()
    assert gui.read()["teams"] == before["teams"]
    assert gui.read()["projects"][0]["team_run"] == before["projects"][0]["team_run"]
    print("OK | formulário, botões, seleção, menu, desfazer, link, revisão sem iniciar a equipe")


def validate_clipboard(gui):
    copy, pasted = clipboard_tools(gui)

    def draft_is(expected):
        wait(lambda: gui.room().get("draft") == expected, 4)
        assert gui.read()["projects"][0]["sessions"]["1"]["draft"] == "Rascunho de Tarefas"
        assert not gui.room().get("pending") and not gui.turns()

    gui.key("ctrl+alt+e")
    gui.selected(0)
    gui.click(312, 826)
    gui.click(355, 790)  # @Orquestração pela skill
    prefix = "@Orquestração pela skill "
    copy("Verificar o formulário.\nSubstituir")
    gui.key("ctrl+v")
    first = prefix + "Verificar o formulário.\nSubstituir"
    draft_is(first)
    gui.key("shift+Home")
    gui.key("ctrl+c")
    assert pasted() == "Substituir"
    copy("Conferir a validação.")
    gui.click(565, 827)  # Colar ao lado de Revisar rodada.
    second = first.replace("Substituir", "Conferir a validação.")
    draft_is(second)
    gui.capture("rascunho")
    gui.key("ctrl+z")
    draft_is(first)
    gui.key("ctrl+a")
    gui.x("mousemove", 461, 778, "click", 3)
    gui.capture("menu")
    gui.click(495, 795)
    assert pasted() == first
    copy(second)
    gui.x("mousemove", 461, 778, "click", 3)
    gui.click(486, 820)
    draft_is(second)
    gui.key("ctrl+a")
    copy('<a href="https://example.org/pedido?a=1&amp;b=2">Pedido</a>', "text/html")
    gui.key("ctrl+v")
    draft_is("https://example.org/pedido?a=1&b=2")
    gui.key("ctrl+a")
    copy(second)
    gui.key("ctrl+v")
    draft_is(second)
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.selected(0)
    draft_is(second)
    gui.click(372, 773)
    gui.key("ctrl+Return")
    wait(lambda: gui.room().get("pending"))
    assert gui.room()["posts"][-1]["text"] == second
    assert not gui.turns()
    print("OK | menção, seleção, atalhos, botão, menu, desfazer, link e reabertura | 0 turnos")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--clipboard", action="store_true", help="Validar o primeiro pedido de uma sala com xclip")
    parser.add_argument("--form", action="store_true", help="Validar copiar e colar no editor de equipes")
    ns = parser.parse_args()
    ns.binary = ns.binary.resolve(strict=True)
    ns.project = True
    ns.light = ns.parallel = False
    ns.verdict = None
    if ns.out:
        ns.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-workspace-") as home:
        with ProjectFlow(Path(home), ns) as gui:
            try:
                if ns.form:
                    validate_form(gui)
                elif ns.clipboard:
                    validate_clipboard(gui)
                else:
                    validate(gui)
            except Exception:
                gui.capture("falha")
                raise


if __name__ == "__main__":
    main()
