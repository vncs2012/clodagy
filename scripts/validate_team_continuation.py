#!/usr/bin/python3
"""Verify in-place replies in a saved skill flow using local Claude and Codex fixtures."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

from validate_team_chat import ROOT, fixture as codex_fixture, wait
from validate_team_workspace import ProjectFlow

SESSION = "51a28159-79c7-48d9-ba3e-6d337e4d5018"
CLAUDE = "profile:exec:claude:claude-empresa"
FIRST = "Continue do ponto anterior."
NEXT = "Explique o segundo item."
ANSWER = "## Próximos passos\n\n1. **Validar** o cadastro.\n2. Conferir o resultado em `resumo.txt`."
ORIGINAL = ("## Levantamento\n\n**Cadastro** conferido.\n\n"
            "1. Abrir a ficha.\n2. Conferir os itens pendentes.\n\n"
            "```python\nprint('Cadastro conferido')\n```\n\n"
            "### Resultado\n\n- Dados revisados.\n- Nenhum arquivo alterado.\n"
            + "\n\n".join(f"**Item {i}** · Resultado verificado na etapa de conferência."
                            for i in range(1, 24)))
DRAFT = "Rascunho separado na conversa da CLI"
LEGACY = "[[fluxo 5 1 concluida]] — Escopo confirmado no levantamento."
REPORT = ("Escopo confirmado. Vou implementar o ajuste no cadastro.\n\n"
          "[[fluxo 5 2 concluida]] (coleta já feita) [[fluxo 5 3 concluida]] (fila de uma tarefa)\n\n"
          "[[fluxo 5 4 concluida]] — Ambiente preparado e conferido.\n\n"
          "Deleguei a implementação ao responsável. A revisão começa após a entrega.\n\n"
          "[[fluxo 5 5 iniciada]] (em andamento)")
CLEAN = ("Escopo confirmado. Vou implementar o ajuste no cadastro.\n\n"
         "**Etapa 2 concluída** (coleta já feita)  \n**Etapa 3 concluída** (fila de uma tarefa)\n\n"
         "**Etapa 4 concluída** — Ambiente preparado e conferido.\n\n"
         "Deleguei a implementação ao responsável. A revisão começa após a entrega.\n\n"
         "**Etapa 5 iniciada** (em andamento)")


def answer_for(text):
    return ANSWER if text == FIRST else "O segundo item confirma se a ficha foi salva com os dados corretos."


def respond(text):
    if text == FIRST:
        if (Path.home() / "reports").exists():
            if Path(sys.argv[0]).name.startswith("claude"):
                for start in range(0, len(REPORT), 5):
                    print(json.dumps(dict(type="stream_event", session_id=SESSION, event=dict(
                        type="content_block_delta", index=0,
                        delta=dict(type="text_delta", text=REPORT[start:start+5])))), flush=True)
                (Path.home() / "preview").touch()
            wait((Path.home() / "release").exists, seconds=25)
            return REPORT
        wait((Path.home() / "release").exists, seconds=25)
    return answer_for(text)


def claude_fixture(models=None):
    if "--help" in sys.argv:
        print("--input-format stream-json --output-format stream-json --permission-prompts host")
        return
    if "--version" in sys.argv:
        print("fixture 0.0.1")
        return
    models = models or [dict(value="fixture", displayName="Modelo simulado", supportsEffort=True,
                   supportedEffortLevels=["medium", "xhigh"])]
    controls = []
    for line in sys.stdin:
        frame = json.loads(line)
        if frame["type"] == "control_request":
            controls.append(frame["request"])
            print(json.dumps(dict(type="control_response", response=dict(
                request_id=frame["request_id"], subtype="success", response=dict(models=models)))), flush=True)
        elif frame["type"] == "user":
            text = frame["message"]["content"]
            with (Path.home() / "turns.jsonl").open("a") as log:
                print(json.dumps(dict(cwd=os.getcwd(), args=sys.argv, text=text, controls=controls)), file=log)
            print(json.dumps(dict(type="system", subtype="init", session_id=SESSION)), flush=True)
            answer = respond(text)
            print(json.dumps(dict(type="assistant", session_id=SESSION,
                                  message=dict(content=[dict(type="text", text=answer)]))), flush=True)
            print(json.dumps(dict(type="result", session_id=SESSION, subtype="success",
                                  is_error=False, result=answer)), flush=True)


class Continuation(ProjectFlow):
    def seed_workspace(self):
        super().seed_workspace()
        data = self.read()
        project = data["projects"][0]
        worker = project["sessions"]["2"]
        worker["draft"] = DRAFT
        agent, caption = "codex", "Codex CLI"
        (self.bins / "codex").unlink()
        (self.bins / "codex").symlink_to(Path(__file__).resolve())
        if self.options.claude:
            agent, caption = CLAUDE, "Claude Code · claude-empresa"
            for filename in ("claude", "claude-empresa"):
                (self.bins / filename).symlink_to(Path(__file__).resolve())
        for step in (project["team_run"]["plan"][0], data["teams"][0]["steps"][0]):
            step["agent"] = agent
        worker.update(agent=agent, tool=caption)
        chat = worker["chat"]
        chat.update(agent=agent, caption=caption, native_session=SESSION)
        chat["messages"][0]["text"] = "Instrução interna de execução que não deve ser repetida."
        if self.options.reports:
            (self.home / "reports").touch()
            steps = ["Confirmar escopo", "Coletar dados", "Organizar fila", "Preparar ambiente", "Implementar"]
            routes = chat["skill_progress"]["routes"]
            routes.extend([routes[0]] * 3)
            routes.append(dict(title="Implementar ou corrigir", references=[], finish="Entrega verificada.",
                               ordered=True, stages=[dict(title=t, detail=t) for t in steps]))
        self.original = LEGACY if self.options.reports else ORIGINAL
        chat["messages"][1].update(author=caption, text=self.original)
        if self.options.room:
            project.pop("team_run")
            previous = project.pop("team_history")
            previous[0]["steps"][0]["room_member"] = 0
            chat["native_session"] = "5411865e-ecd6-4d62-84fd-f51e45108bbb"
            previous_answer = "O escopo anterior inclui apenas o cadastro de exemplo."
            chat["messages"][1]["text"] = previous_answer
            post = dict(speaker="Member", name=previous[0]["steps"][0]["role"], task=2,
                        text=previous_answer, state="Done")
            project["sessions"]["1"].update(
                name="Resolver tarefa com erros", agent=agent, tool=caption, draft=DRAFT,
                chat=dict(agent=agent, caption=caption, messages=[]),
                team_chat=dict(team=data["teams"][0], coordinator=agent, history=previous, posts=[post]),
            )
        self.cfg.write_text(json.dumps(data, ensure_ascii=False), encoding="utf8")

    def saved(self):
        return self.read()["projects"][0]["sessions"]["2"]["chat"]

    def check(self, sent):
        turns = self.turns()
        assert len(turns) == len(sent), turns
        for turn, message in zip(turns, sent):
            assert Path(turn["cwd"]) == self.home / "Projeto"
            if self.options.claude:
                args = turn["args"]
                assert Path(args[0]).name == "claude-empresa" and args[args.index("--resume") + 1] == SESSION
                assert turn["text"] == message, turn
            else:
                assert turn["params"]["threadId"] == SESSION, turn
                assert turn["params"]["input"][0]["text"] == message, turn
        chat = self.saved()
        assert chat["native_session"] == SESSION
        expected = [self.original]
        for message in sent:
            expected.extend((message, CLEAN if self.options.reports and message == FIRST else answer_for(message)))
        assert [m["text"] for m in chat["messages"][1:]] == expected
        if self.options.reports:
            progress = chat["skill_progress"]
            assert progress["last"] == [4, 4]
            assert progress["reports"][-4:] == [[[4, n], "Done"] for n in (1, 2, 3)] + [[[4, 4], "Running"]]
            assert [[4, 0], "Done"] not in progress["reports"]
        project = self.read()["projects"][0]
        assert set(project["sessions"]) == {"1", "2"} and not self.room()
        assert project["sessions"]["2"]["draft"] == DRAFT
        assert project["sessions"]["1"]["chat"]["messages"] == []
        assert project["team_run"] == self.original_run
        assert project["team_history"] == self.original_history
        self.selected(0)


def validate_orchestrator(gui):
    """A new room owns its first local skill turn and all compatible follow-ups."""
    gui.key("ctrl+alt+e")
    gui.selected(0)
    gui.click(455, 70)  # + Nova conversa a partir de um fluxo salvo
    gui.capture("configurar")
    gui.click(*wait(lambda: gui.primary((80, 510, 275, 870))))
    wait(gui.room)
    gui.selected(0)
    gui.capture("nova-conversa")

    def tasks():
        return gui.read()["projects"][0]["sessions"]

    profile = CLAUDE if gui.options.claude else "codex"
    assert gui.room()["coordinator"] == gui.room()["team"]["steps"][0]["agent"] == profile
    assert set(tasks()) == {"1", "2", "3"} and not gui.turns()
    gui.click(366, 780)
    gui.type("@todos Levante o escopo.")
    wait(lambda: gui.room().get("draft") == "@todos Levante o escopo.")
    gui.click(88, 316)  # Orquestrador na lateral, mantendo o pedido
    wait(lambda: gui.room().get("draft") == "Levante o escopo.")
    gui.capture("destino")
    session = None
    for n, request in enumerate(("Levante o escopo.", "Continue com o mesmo escopo."), 1):
        if n == 2:
            gui.stop()
            gui.start()
            gui.key("ctrl+alt+e")
            gui.selected(0)
            gui.click(355, 777)
            gui.type("@orquestrador " + request)
        gui.key("ctrl+Return")
        wait(lambda: gui.room().get("pending"))
        assert len(gui.turns()) == n - 1
        gui.capture(f"revisao-{n}")
        gui.click(*wait(lambda: gui.primary((245, 360, 440, 867)), 4))
        wait(lambda: len(gui.turns()) == n and gui.states() == ["Done"])
        gui.capture(f"resposta-{n}")
        saved = tasks()
        assert set(saved) == {"1", "2", "3"} and gui.steps()[0]["task"] == 3
        assert len(saved["2"]["chat"]["messages"]) == 2
        chat = saved["3"]["chat"]
        assert chat["agent"] == profile and len(chat["messages"]) == 2 * n
        assert chat["messages"][-2]["text"] == request
        session = session or chat["native_session"]
        assert chat["native_session"] == session
        turn = gui.turns()[-1]
        if gui.options.claude:
            assert Path(turn["args"][0]).name == "claude-empresa"
            if n == 2:
                assert turn["args"][turn["args"].index("--resume") + 1] == session
            prompt = turn["text"]
        else:
            assert turn["params"]["threadId"] == session
            prompt = turn["params"]["input"][0]["text"]
        assert request in prompt and "SKILL.md" in prompt and "@orquestrador" not in prompt
        assert ("Continue esta conversa." in prompt) == (n == 2)
    if gui.options.claude:
        gui.click(516, 148)  # Abrir orquestrador
        wait(lambda: any(tab["Tabs"]["ids"][tab["Tabs"]["selected"]] == 3
                         for tab in gui.read()["projects"][0]["dock"]
                         if isinstance(tab, dict) and tab.get("Tabs", {}).get("ids")))
        gui.capture("tarefa")
        assert set(tasks()) == {"1", "2", "3"} and len(gui.turns()) == 2
    else:
        gui.click(189, 143)  # + na lista de conversas
        gui.click(*wait(lambda: gui.primary((80, 510, 275, 870))))
        wait(lambda: "4" in tasks())
        gui.selected(0)
        gui.click(355, 777)
        gui.type("Segundo assunto.")
        gui.key("ctrl+Return")
        wait(lambda: tasks()["4"]["team_chat"].get("pending"))
        gui.click(*wait(lambda: gui.primary((245, 360, 440, 867)), 4))
        wait(lambda: len(gui.turns()) == 3 and gui.task_outcome(4) == "Completed")
        saved = tasks()
        assert set(saved) == {"1", "2", "3", "4"}
        assert saved["4"]["team_chat"]["run"]["steps"][0]["task"] == 4
        assert saved["4"]["chat"]["native_session"] != session
        assert "Levante o escopo" not in gui.turns()[-1]["params"]["input"][0]["text"]
        assert saved["3"]["chat"] == chat
        gui.capture("duas-conversas")
    print("OK | nova conversa com o orquestrador, mesma tarefa e sessão após reinício")


def validate_room(gui):
    gui.key("ctrl+alt+e")
    gui.selected(0)
    session = None
    for number, request in enumerate(("Verifique o cadastro.", "Explique esse resultado.", "Continue."), 1):
        if number == 2:
            gui.stop()
            # Simulate a 0.60.1 receipt and a separate draft in the native task.
            data = gui.read()
            tasks = data["projects"][0]["sessions"]
            tasks["1"]["team_chat"]["run"]["info"].pop("skill_profile")
            tasks["3"]["draft"] = DRAFT
            gui.cfg.write_text(json.dumps(data, ensure_ascii=False), encoding="utf8")
            gui.start()
            gui.key("ctrl+alt+e")
            gui.selected(0)
            gui.click(312, 826)
            gui.click(355, 790)  # @Orquestração pela skill
        else:
            gui.click(365, 777)
        gui.type(request)
        gui.key("ctrl+Return")
        wait(lambda: gui.room().get("pending"))
        include_legacy = number == 2 and gui.options.claude
        if include_legacy:
            gui.click(613, 570)
            gui.capture("trechos")
            gui.key("Escape")
            gui.selected(0)
            gui.click(256, 565)
        gui.capture(f"revisao-{number}")
        assert len(gui.turns()) == number - 1
        gui.click(*wait(lambda: gui.primary((245, 360, 440, 867)), 4))
        wait(lambda: len(gui.turns()) == number and gui.states() == ["Done"])
        gui.capture(f"conversa-{number}")
        room = gui.room()
        tasks = gui.read()["projects"][0]["sessions"]
        assert set(tasks) == {"1", "2", "3"} and gui.steps()[0]["task"] == 3
        assert len(room["history"]) == number and room["run"]["info"]["skill_profile"]
        assert tasks["1"]["draft"] == tasks["2"]["draft"] == DRAFT
        assert len(tasks["2"]["chat"]["messages"]) == 2
        assert len(tasks["3"]["chat"]["messages"]) == 2 * number
        if number > 1:
            assert tasks["3"]["draft"] == DRAFT
            assert "Continuação da conversa #3" in room["posts"][-3]["text"]
        session = session or tasks["3"]["chat"]["native_session"]
        assert tasks["3"]["chat"]["native_session"] == session
        turn = gui.turns()[-1]
        if gui.options.claude:
            if number == 2:
                assert turn["args"][turn["args"].index("--resume") + 1] == session
            prompt = turn["text"]
        else:
            assert turn["params"]["threadId"] == session
            prompt = turn["params"]["input"][0]["text"]
        assert request in prompt
        assert ("Continue esta conversa." in prompt) == (number > 1)
        assert ("O escopo anterior" in prompt) == include_legacy
        assert "Instrução interna de execução" not in prompt
        if number == 2:
            assert room["posts"][-4]["text"].startswith("@Orquestração pela skill ")
    if gui.options.claude:
        gui.click(516, 148)  # Abrir orquestrador

        def opened():
            dock = gui.read()["projects"][0]["dock"]
            return any(tab["Tabs"]["ids"][tab["Tabs"]["selected"]] == 3
                       for tab in dock if isinstance(tab, dict) and tab.get("Tabs", {}).get("ids"))

        wait(opened, 4)
        gui.capture("orquestrador")
        assert len(gui.turns()) == 3
    else:
        gui.click(365, 777)
        gui.type("Novo assunto.")
        gui.key("ctrl+Return")
        wait(lambda: gui.room().get("pending"))
        gui.click(256, 522)  # Desmarcar a continuação.
        gui.capture("nova")
        gui.click(*wait(lambda: gui.primary((245, 360, 440, 867)), 4))
        wait(lambda: len(gui.turns()) == 4 and gui.states() == ["Done"])
        assert gui.steps()[0]["task"] == 4
        assert gui.turns()[-1]["params"]["threadId"] != session
        assert len(gui.read()["projects"][0]["sessions"]["3"]["chat"]["messages"]) == 6
    print("OK | sala com skill, três pedidos, menção, reinício, mesma tarefa e sessão nativa")


def validate(gui):
    gui.key("ctrl+alt+e")
    gui.selected(0)
    gui.capture("antes")
    gui.click(375, 768)
    gui.type(FIRST)
    gui.key("ctrl+Return")
    if gui.options.claude:
        gui.capture("confianca")
        assert not gui.turns()
        gui.key("Escape")
        gui.selected(0)
        gui.click(*wait(lambda: gui.primary((245, 785, 470, 863))))
        gui.click(*wait(lambda: gui.primary((360, 380, 780, 660))))
    wait(gui.turns)
    if gui.options.reports and gui.options.claude:
        wait((gui.home / "preview").exists)
        assert gui.saved()["skill_progress"]["last"] == [0, 2]
    gui.capture("aguardando")
    gui.key("ctrl+Return")
    assert len(gui.turns()) == 1
    (gui.home / "release").touch()
    wait(lambda: len(gui.saved()["messages"]) == 4 and gui.saved().get("outcome") == "Completed")
    gui.capture("resposta")
    gui.check([FIRST])
    if gui.options.reports:
        gui.team_tab(364)
        gui.selected(1)
        gui.capture("fluxo")
        gui.team_tab(286)
        gui.selected(0)
    gui.click(375, 768)
    gui.type(NEXT)
    gui.click(*wait(lambda: gui.primary((245, 785, 470, 863))))
    wait(lambda: len(gui.saved()["messages"]) == 6 and gui.saved().get("outcome") == "Completed")
    gui.check([FIRST, NEXT])
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.check([FIRST, NEXT])
    gui.capture("reaberta")
    gui.click(725, 113)
    assert not gui.primary((90, 305, 252, 365))
    gui.type("Novo objetivo independente")
    wait(lambda: gui.primary((90, 305, 252, 365)))
    gui.key("Escape")
    gui.check([FIRST, NEXT])
    gui.width, gui.height = 750, 710
    gui.x("windowsize", gui.window, gui.width, gui.height)
    time.sleep(.3)
    gui.capture("compacta")
    print("OK | dois envios na mesma sessão, histórico preservado e nova execução separada")


def validate_editor(gui):
    """All clipboard owners and readers below use only TeamChat's private X server."""
    xclip = [shutil.which("xclip"), "-selection", "clipboard"]

    def copy(value, mime="UTF8_STRING"):
        subprocess.run([*xclip, "-in", "-target", mime], input=value, env=gui.env, check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=4)

    def pasted():
        return subprocess.check_output([*xclip, "-out"], env=gui.env, timeout=4).decode()

    gui.key("ctrl+alt+e")
    gui.selected(0)
    gui.click(690, 819)
    if gui.options.claude:
        gui.click(*wait(lambda: gui.primary((360, 380, 780, 660))))
    time.sleep(.45)
    gui.capture("modelos")
    gui.type("fixture")
    gui.key("Return")
    wait(lambda: gui.saved().get("model", {}).get("id") == "fixture", 4)
    gui.click(790, 819)
    time.sleep(.45)
    gui.key("End")
    wait(lambda: gui.saved().get("effort") == "xhigh", 4)
    gui.capture("esforco")
    gui.key("Escape")
    assert not gui.turns()
    gui.click(375, 768)
    gui.type("substituir")
    gui.key("ctrl+a")
    copy(FIRST.encode())
    gui.click(354, 817)
    time.sleep(.35)
    gui.key("ctrl+a")
    gui.key("ctrl+c")
    assert pasted() == FIRST
    gui.key("ctrl+Return")
    turn = wait(gui.turns)[0]
    if gui.options.claude:
        assert turn["text"] == FIRST and SESSION in turn["args"], turn
        assert any(r.get("model") == "fixture" for r in turn["controls"]), turn
        assert any(r.get("settings", {}).get("effortLevel") == "xhigh" for r in turn["controls"]), turn
    else:
        params = turn["params"]
        assert params["model"] == "fixture" and params["effort"] == "xhigh", params
        assert params["input"][0]["text"] == FIRST and params["threadId"] == SESSION, params
    copy("Verifique a imagem também.".encode())
    gui.key("ctrl+v")
    gui.key("ctrl+Return")
    assert len(gui.turns()) == 1
    gui.capture("aguardando")
    (gui.home / "release").touch()
    wait(lambda: gui.saved().get("outcome") == "Completed" and len(gui.saved()["messages"]) == 4)
    gui.click(515, 580)
    assert pasted() == ANSWER
    gui.click(375, 768)
    gui.key("ctrl+a")
    gui.key("ctrl+c")
    assert pasted() == "Verifique a imagem também."
    gui.key("Right")
    copy((ROOT / "assets/clodagy.png").read_bytes(), "image/png")
    # xclip may offer a large PNG as an incremental response to a request
    # for text. The button checks TARGETS before requesting any payload.
    gui.click(354, 817)
    removed = wait(lambda: next(gui.config.rglob("print-1.png"), None), 10)
    wait(lambda: gui.primary((245, 785, 334, 845)))
    gui.capture("remover")
    gui.click(395, 731)
    wait(lambda: not removed.exists(), 4)
    gui.click(477, 770)
    copy((ROOT / "docs/chat/equipes-unificadas/execucao.png").read_bytes(), "image/png")
    gui.key("ctrl+v")
    wait(lambda: list(gui.config.rglob("print-1.png")), 7)
    wait(lambda: gui.primary((245, 785, 334, 845)))
    time.sleep(.5)
    gui.capture("anexo")
    gui.key("ctrl+Return")
    wait(lambda: len(gui.turns()) == 2, 4)
    wait(lambda: gui.saved().get("outcome") == "Completed" and len(gui.saved()["messages"]) == 6)
    user = gui.saved()["messages"][-2]
    assert user["text"] == "Verifique a imagem também.", user
    attachment, = user["attachments"]
    assert attachment["name"] == "print-1.png" and Path(attachment["path"]).is_file()
    turn = gui.turns()[-1]
    prompt = turn["text"] if gui.options.claude else turn["params"]["input"][0]["text"]
    assert json.loads(prompt.splitlines()[-1]) == [attachment]
    gui.capture("enviada")
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.selected(0)
    chat = gui.saved()
    assert chat["model"]["id"] == "fixture" and chat["effort"] == "xhigh"
    assert chat["native_session"] == SESSION and chat["messages"][-2] == user
    project = gui.read()["projects"][0]
    assert project["sessions"]["2"]["draft"] == DRAFT and set(project["sessions"]) == {"1", "2"}
    assert project["team_run"] == gui.original_run and project["team_history"] == gui.original_history
    assert len(gui.turns()) == 2 and not gui.room()
    gui.capture("reaberta")
    gui.click(375, 768)
    copy(b'<a href="https://example.org/test?a=1&amp;b=2">Exemplo</a>', "text/html")
    gui.key("ctrl+v")
    time.sleep(.3)
    gui.key("ctrl+a")
    gui.key("ctrl+c")
    assert pasted() == "https://example.org/test?a=1&b=2"
    assert len(gui.turns()) == 2
    print("OK | texto, imagem, cópia, modelo e esforço na mesma sessão com rascunho independente")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--reports", action="store_true", help="Testar marcadores de fluxo na resposta")
    parser.add_argument("--claude", action="store_true", help="Simular o perfil claude-empresa")
    parser.add_argument("--editor", action="store_true", help="Validar colagem e seletores com xclip")
    parser.add_argument("--room", action="store_true", help="Continuar o fluxo completo pelo chat da sala")
    parser.add_argument("--orchestrator", action="store_true", help="Abrir uma nova conversa com o orquestrador")
    ns = parser.parse_args()
    ns.binary = ns.binary.resolve(strict=True)
    ns.project = True
    ns.light = ns.parallel = False
    ns.verdict = None
    if ns.out:
        ns.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-continue-") as home:
        with Continuation(Path(home), ns) as gui:
            try:
                project = gui.read()["projects"][0]
                if ns.orchestrator:
                    return validate_orchestrator(gui)
                if ns.room:
                    return validate_room(gui)
                gui.original_run = project["team_run"]
                gui.original_history = project["team_history"]
                if ns.editor:
                    validate_editor(gui)
                else:
                    validate(gui)
            except Exception:
                gui.capture("falha")
                raise


if __name__ == "__main__":
    executable = Path(sys.argv[0]).name
    if executable == "codex":
        codex_fixture(reply=respond, efforts=("medium", "xhigh"))
    elif executable in ("claude", "claude-empresa"):
        claude_fixture()
    else:
        main()
