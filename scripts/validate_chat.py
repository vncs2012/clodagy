#!/usr/bin/python3
"""Teste gráfico local. Execute em um display X11 de testes com xdotool."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time


def fixture(protocol):
    """Os executáveis de teste existem apenas no PATH temporário."""
    if "--help" in sys.argv:
        print({"codex":"app-server  chat de teste\nresume  retomada de teste","agy":"acp  chat de teste"}.get(protocol,
              "--input-format stream-json --output-format stream-json --permission-prompts host"))
        return
    if "--version" in sys.argv:
        print("fixture 0.0.1")
        return

    if protocol == "codex" and sys.argv[1:] == ["resume"]:
        Path("retomada.txt").write_text(os.getcwd())
        return

    def send(**frame):
        print(json.dumps({"jsonrpc": "2.0", **frame}), flush=True)

    thread = "s"
    for line in sys.stdin:
        frame = json.loads(line)
        with open("eventos.jsonl", "a") as log:
            log.write(json.dumps([protocol, os.getpid(), frame]) + "\n")
        if protocol in ("claude-empresa", "claude-reserva"):
            def claude(**event):
                print(json.dumps(event), flush=True)
            if frame["type"] == "control_request":
                assert frame["request"]["subtype"] == "initialize"
                assert "--print" in sys.argv and "--permission-prompts" in sys.argv
                assert sys.argv[sys.argv.index("--permission-prompt-tool")+1] == "stdio"
                claude(type="control_response",response={"request_id":frame["request_id"],"subtype":"success","response":{}})
            elif frame["type"] == "user":
                if protocol == "claude-reserva":
                    assert "--resume" not in sys.argv and "--continue" not in sys.argv
                    text = "Retomada pelo segundo perfil Claude"
                    claude(type="assistant", message={"content": [{"type": "text", "text": text}]})
                    claude(type="result", subtype="success", is_error=False, result=text)
                elif frame["message"]["content"].startswith("Proponha uma única subtarefa"):
                    claude(type="assistant",message={"content":[{"type":"text","text":"Conferir o arquivo indicado e responder PROPOSTA-17."}]})
                    claude(type="result",subtype="success",is_error=False,result="Conferir o arquivo indicado e responder PROPOSTA-17.")
                elif frame["message"]["content"] == "limite":
                    claude(type="assistant",error="rate_limit",message={"content":[{"type":"text","text":"Limite do teste."}]})
                else:
                    claude(type="control_request",request_id="op",request={"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"pwd"}})
            elif frame["type"] == "control_response":
                assert frame["response"]["response"]["behavior"] == "deny"
                claude(type="assistant",message={"content":[{"type":"thinking","thinking":"privado"},{"type":"text","text":"Etapa do Claude registrada"}]})
                claude(type="result",subtype="success",is_error=False,result="Etapa do Claude registrada")
            continue
        method = frame.get("method")
        ident = frame.get("id")
        if method == "initialize":
            send(id=ident, result={"protocolVersion": 1})
        elif method == "model/list":
            send(id=ident, result={"data":[{"id":"registro","model":"modelo-local","displayName":"Modelo de teste","defaultReasoningEffort":"medium","supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"high"}]}],"nextCursor":None})
        elif method == "thread/start":
            if os.environ.get("CLODAGY_TEST_DELEGATION_MODELS"):
                thread = f"s-{os.getpid()}"
            send(id=ident, result={"thread": {"id": thread}, "model":"padrao-local","reasoningEffort":"medium"})
        elif method == "session/new":
            send(id=ident, result={"sessionId": "s"})
        elif method == "turn/start":
            send(id=ident, result={"turn": {"id": "t", "status": "inProgress"}})
            text = frame["params"]["input"][0]["text"]
            if text == "Conferir o arquivo indicado e responder PROPOSTA-17.":
                send(method="item/completed",params={"threadId":"s","item":{"type":"agentMessage","text":"RESULTADO-CODEX-17"}})
                send(method="turn/completed",params={"threadId":"s","turn":{"status":"completed"}})
            elif text.startswith("testar modelo"):
                if text == "testar modelo rascunho da Loja":
                    time.sleep(1)  # Permitir que o teste abra Pendências antes da conclusão.
                send(method="item/completed",params={"threadId":thread,"item":{"type":"agentMessage","text":frame["params"].get("model","sem escolha")}})
                send(method="turn/completed",params={"threadId":thread,"turn":{"status":"completed"}})
            elif "examinar lote" in text or "falhar lote" in text:
                if "examinar lote A" in text:
                    send(method="item/completed", params={"threadId":"s","item":{"id":"worker-start",
                         "type":"subAgentActivity","kind":"started","agentThreadId":"worker","agentPath":"/root/leitor"}})
                send(method="item/completed", params={"threadId":"s","item":{"type":"agentMessage","text":"Leitura parcial preservada."}})
                if "falhar lote" in text:
                    send(method="turn/completed",params={"threadId":"s","turn":{"status":"failed","error":{"message":"Arquivo do lote indisponível."}}})
            elif "Etapa do Claude registrada" in text:
                send(method="item/completed",params={"threadId":"s","item":{"type":"agentMessage","text":"Retomada pelo Codex"}})
                send(method="turn/completed",params={"threadId":"s","turn":{"status":"completed"}})
            elif frame["params"]["input"][0]["text"] == "limite":
                error = {"message": "Limite do teste", "codexErrorInfo": "usageLimitExceeded"}
                send(method="turn/completed", params={"threadId": "s", "turn": {"status": "failed", "error": error}})
            else:
                send(id=41, method="item/commandExecution/requestApproval",
                     params={"command": "pwd", "cwd": os.getcwd(), "threadId": "s", "turnId": "t"})
        elif ident == 41:
            assert frame["result"]["decision"] == "decline"
            send(method="item/completed", params={"threadId": "s", "item": {"type": "agentMessage", "text": "Decisão recebida"}})
            send(method="turn/completed", params={"threadId": "s", "turn": {"status": "completed"}})
        elif method == "session/prompt":
            for text in ["Contexto ", "recebido"]:
                update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}
                send(method="session/update", params={"sessionId": "s", "update": update})
            send(id=ident, result={"stopReason": "end_turn"})


def wait(condition, seconds=10):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if value := condition():
            return value
        time.sleep(0.08)
    raise AssertionError(f"Tempo esgotado em {condition}")


def dialog_button_position(*, destructive=False, display=None, bottom=560):
    """Find the filled confirmation button in a centered test dialog."""
    from PIL import ImageGrab

    left, top, right = (315, 245, 815)
    pixels = ImageGrab.grab(bbox=(left, top, right, bottom), xdisplay=display).convert("RGB").load()
    for y in range(0, bottom - top - 6):
        run = 0
        for x in range(right - left):
            r, g, b = pixels[x, y]
            # Require a solid patch of the action's hue across seven rows.
            # The light and dark themes reverse brightness, but preserve hue.
            filled = r - max(g, b) > 12 if destructive else b - r > 45 and b > g > r
            hit = filled and pixels[x, y + 6] == (r, g, b)
            run = run + 1 if hit else 0
            if run >= 24:
                return (left + x - run // 2, top + y + 3)
    return None


def validate(base, binary, out, claude_source=False, experience=False, models=False, new_task=False, delegation=False, task_list=False, screenshot=None, delegation_models=False):
    work = base / "Oficina"
    config = base / "config"
    bins = base / "bin"
    for folder in (work, config, bins):
        folder.mkdir()
    if delegation:
        programs = ("codex", "claude", "claude-empresa", "agy")
    elif claude_source:
        programs = ("codex", "claude", "claude-empresa", "claude-reserva")
    elif new_task:
        programs = ("codex", "claude", "claude-empresa")
    else:
        programs = ("codex", "agy")
    for name in programs:
        (bins / name).symlink_to(Path(__file__).resolve())
    env = {k: os.environ[k] for k in ("DISPLAY", "XAUTHORITY", "LD_LIBRARY_PATH", "XDG_RUNTIME_DIR",
                                        "LIBGL_ALWAYS_SOFTWARE", "LP_NUM_THREADS",
                                        "CLODAGY_AI_MEMORY") if k in os.environ}
    env.update(HOME=str(base), XDG_CONFIG_HOME=str(config), CLODAGY_CONFIG_DIR=str(config),
               PATH=f"{bins}:/usr/bin:/bin", LANG="C.UTF-8")
    if delegation_models:
        env["CLODAGY_TEST_DELEGATION_MODELS"] = "1"
    cfg = config / "workspace.json"
    selected="profile:exec:claude:claude-empresa" if claude_source or delegation else "codex"
    cfg.write_text(json.dumps({"selected_agent":selected}))
    if experience:
        sessions = {str(i): {"name": title, "agent":"codex", "tool":"Codex CLI",
                     "chat":{"agent":"codex", "caption":"Codex CLI","messages":[]}}
                    for i,title in [(1,"Lote A"), (2,"Lote B")]}
        for n in range(144):
            sessions["2"]["chat"]["messages"].append({"author":"Codex CLI" if n%2 else "Você",
                "text":f"Registro {n}\n\n" + ("- Conferido\n"*4 if n%2 else "Examinar o relatório.")})
        cfg.write_text(json.dumps({"version":3,"next":3,"selected_agent":"codex","projects":[{
            "dir":str(work),"sessions":sessions,"dock":[{"Tabs":{"ids":[1,2],"selected":0}},1]}]}))
    xd = shutil.which("xdotool")
    assert xd and os.environ.get("DISPLAY"), "Execute com Xvfb e xdotool."

    def x(*args):
        return subprocess.check_output([xd, *map(str, args)], timeout=8).decode().strip()

    def start():
        proc = subprocess.Popen([binary, "--barra-do-sistema", work], env=env)
        win = x("search", "--sync", "--onlyvisible", "--pid", proc.pid).splitlines()[0]
        x("windowmove", win, 0, 0, "windowsize", win, 1130, 740, "windowfocus", win)
        time.sleep(1.2)
        return proc

    def click(a, b):
        x("mousemove", a, b)
        time.sleep(0.18)
        x("click",1)
        time.sleep(0.16)

    def click_confirmation(*, destructive=False, bottom=560):
        click(*wait(lambda: dialog_button_position(destructive=destructive, bottom=bottom)))

    def key(k):
        x("key", "--clearmodifiers", k)

    def history():
        return json.loads(cfg.read_text())["projects"][0]["sessions"].get("1", {}).get("chat", {})

    def logs():
        log = work / "eventos.jsonl"
        return [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []

    proc = start()
    try:
        if task_list:
            def tasks():
                return json.loads(cfg.read_text())["projects"][0]["sessions"]

            def active_task():
                tabs = json.loads(cfg.read_text())["projects"][0]["dock"][0]["Tabs"]
                return tabs["ids"][tabs["selected"]]

            def submit(text):
                click(430, 627)
                x("type", text)
                key("ctrl+Return")

            def context_action(row_y):
                x("mousemove", 128, row_y, "click", 3)
                time.sleep(.25)
                click(181, row_y + 14)

            for i, title in enumerate(("Planejar entrega", "Conferir os testes", "Revisar o cadastro"), 1):
                click(126, 70)
                x("type", title)
                key("Return")
                wait(lambda: tasks().get(str(i), {}).get("name") == title)
            submit("testar modelo escolhido")
            wait(lambda: tasks()["3"]["chat"].get("outcome") == "Completed")
            assert not tasks()["3"]["finished"]
            frames = logs()
            context_action(270)
            wait(lambda: tasks()["3"]["finished"])
            assert logs() == frames
            click(118, 270)
            submit("examinar lote A")
            wait(lambda: tasks()["2"]["chat"]["messages"])
            assert tasks()["2"]["chat"].get("outcome") is None
            x("mousemove", 500, 450)
            time.sleep(.5)
            if screenshot:
                from PIL import ImageGrab
                ImageGrab.grab(bbox=(0, 48, 248, 460)).save(screenshot)
            # A consulta encontra a tarefa finalizada mesmo com a seção recolhida.
            click(118, 385)  # Recolher Finalizadas.
            assert active_task() == 2
            frames = logs()
            click(875, 24)  # Busca global.
            x("type", "Oficina Revisar")
            key("Return")
            wait(lambda: active_task() == 3)
            assert tasks()["3"]["finished"]
            # Reabrir desmarca a tarefa e preserva a sessão da CLI.
            # A seleção via busca já expande a seção da tarefa ativa.
            time.sleep(.25)
            context_action(422)
            wait(lambda: not tasks()["3"]["finished"])
            assert logs() == frames
            context_action(341)
            wait(lambda: tasks()["3"]["finished"])
            submit("testar modelo novamente")
            wait(lambda: len(tasks()["3"]["chat"]["messages"]) == 4)
            assert not tasks()["3"]["finished"]
            context_action(341)
            wait(lambda: tasks()["3"]["finished"])
            key("ctrl+alt+q")
            time.sleep(.3)
            click_confirmation(destructive=True)
            proc.wait(timeout=6)
            before = logs()
            proc = start()
            assert tasks()["3"]["finished"] and not tasks()["2"]["finished"] and logs() == before
            print("OK: finalização manual, busca, reabertura, novo envio e restauração sem iniciar processos.")
            return

        if delegation_models:
            def tasks():
                return json.loads(cfg.read_text())["projects"][0]["sessions"]

            def turns():
                return [(pid, frame["params"]) for _, pid, frame in logs() if frame.get("method") == "turn/start"]

            click(126, 70)
            wait(lambda: (dialog_button_position() or (0, 0))[1] > 520)
            key("Return")
            wait(lambda: history().get("agent") == "codex")
            click(422, 624)
            x("type", "testar modelo principal")
            key("ctrl+Return")
            wait(lambda: history().get("outcome") == "Completed")
            parent_turn = turns()[0]

            click(1031, 209)  # Delegar.
            time.sleep(.5)
            click(500, 409)
            x("type", "testar modelo delegado")
            click(535, 468)  # CLI executora.
            click(425, 506)  # Codex CLI · Mesmo perfil.
            click(451, 507)  # Consultar CLI.
            wait(lambda: any(frame.get("method") == "model/list" for _, _, frame in logs()))
            assert turns() == [parent_turn] and set(tasks()) == {"1"}
            lookup = next(pid for _, pid, frame in logs() if frame.get("method") == "model/list")
            assert any(pid == lookup and frame.get("method") == "thread/start"
                       and frame["params"]["ephemeral"] for _, pid, frame in logs())
            time.sleep(.35)
            click(530, 517)  # Modelo.
            click(420, 598)  # Modelo de teste.
            click(532, 561)  # Esforço de raciocínio.
            click(406, 677)  # Alto.
            if screenshot:
                from PIL import ImageGrab
                x("mousemove", 830, 630)
                time.sleep(.2)
                ImageGrab.grab(bbox=(0, 0, 1130, 740)).save(screenshot)
            click_confirmation(bottom=700)
            wait(lambda: tasks().get("2", {}).get("chat", {}).get("outcome") == "Completed")
            child = tasks()["2"]
            h = child["chat"]
            assert child["parent_task"] == 1 and h["agent"] == history()["agent"] == "codex"
            assert h["native_session"] != history()["native_session"]
            assert h["model"]["id"] == "modelo-local" and h["effort"] == "high"
            assert history().get("model") is None and history().get("effort") is None
            assert [m["text"] for m in h["messages"]] == ["testar modelo delegado", "modelo-local"]
            assert not any(frame.get("method") == "thread/resume" for _, _, frame in logs())
            child_pid, first = turns()[1]
            assert child_pid != parent_turn[0]
            assert first["threadId"] == h["native_session"]
            assert first["input"][0]["text"] == "testar modelo delegado"
            assert first["model"] == "modelo-local" and first["effort"] == "high"
            assert len(turns()) == 2
            print("OK: mesmo perfil Codex, consulta sem envio, sessão independente, modelo e esforço no primeiro turno e no histórico.")
            return

        if delegation:
            def tabs():
                return json.loads(cfg.read_text())["projects"][0]["sessions"]

            click(126,70)
            wait(lambda: (dialog_button_position() or (0, 0))[1] > 520)
            key("Return")
            wait(lambda: history().get("agent") == selected)
            click(1040,209)  # Delegar
            time.sleep(.5)  # A consulta Git assíncrona ajusta o tamanho do diálogo.
            click(560,305)  # Pedir proposta ao principal
            click(512,420)
            x("type","objetivo-privado-da-principal")
            click(735,573)
            assert not logs()
            click_confirmation()  # Confirmação de pasta do Claude.
            wait(lambda: history().get("outcome") == "Completed")
            assert set(tabs()) == {"1"}
            assert {a for a,_,_ in logs()} == {"claude-empresa"}
            click(982,230)  # Revisar proposta.
            time.sleep(.5)
            click(535,470)
            click(424,578)  # Codex
            assert len(tabs()) == 1 and {a for a,_,_ in logs()} == {"claude-empresa"}
            click_confirmation(bottom=700)  # Aprovação explícita.
            wait(lambda: tabs().get("2",{}).get("chat",{}).get("outcome") == "Completed")
            msg=tabs()["2"]["chat"]["messages"]
            assert msg[0]["text"] == "Conferir o arquivo indicado e responder PROPOSTA-17."
            assert msg[-1]["text"] == "RESULTADO-CODEX-17"
            click(1031,245)  # Delegação escrita pelo usuário.
            time.sleep(.5)
            click(500,410)
            x("type","manual-AGY-29")
            click(535,493)  # A pasta compartilhada agora lista a tarefa do Codex.
            click(424,639)  # Antigravity
            click_confirmation(bottom=700)
            wait(lambda: tabs().get("3",{}).get("chat",{}).get("outcome") == "Completed")
            assert tabs()["3"]["chat"]["messages"][0]["text"] == "manual-AGY-29"
            assert all(tabs()[i]["parent_task"] == 1 for i in ("2","3"))
            assert history()["agent"] == selected
            frames=logs()
            prompts=[f["params"]["input"][0]["text"] for a,_,f in frames if a=="codex" and f.get("method")=="turn/start"]
            assert prompts == [msg[0]["text"]]
            acp=next(f["params"]["prompt"][0]["text"] for a,_,f in frames if a=="agy" and f.get("method")=="session/prompt")
            assert acp == "manual-AGY-29"
            for method in ("thread/start","session/new"):
                assert next(f["params"]["cwd"] for _,_,f in frames if f.get("method")==method) == str(work)
            # Mesma tarefa principal, agora com uma base Git e mudanças locais.
            def git(*args):
                return subprocess.check_output(
                    ["git", "-c", "core.hooksPath=/dev/null", "-c", "user.name=Fixture",
                     "-c", "user.email=test@example.com", *args],
                    cwd=work, env=env, text=True,
                ).strip()

            git("init", "-b", "principal")
            app = work / "app.txt"
            app.write_text("base")
            git("add", "app.txt")
            git("commit", "-m", "Base")
            base_sha = git("rev-parse", "HEAD")
            app.write_text("principal")
            click(1031, 245)
            time.sleep(.8)
            click(400, 324)  # Branch e pasta próprias
            time.sleep(.5)
            click(500, 390)
            x("type", "isolada-AGY")
            click(535, 473)
            click(424, 618)
            assert len(tabs()) == 3
            click_confirmation(bottom=700)
            wait(lambda: tabs().get("4", {}).get("chat", {}).get("outcome") == "Completed")
            child = tabs()["4"]
            tree = child["worktree"]
            isolated = Path(tree["dir"])
            assert child["parent_task"] == 1 and tree["base_commit"] == base_sha
            assert isolated != work and (isolated / "app.txt").read_text() == "base"
            assert app.read_text() == "principal" and git("branch", "--show-current") == "principal"
            assert git("-C", isolated, "branch", "--show-current") == tree["branch"]
            events = (isolated / "eventos.jsonl").read_text().splitlines()
            requests = [json.loads(line)[2] for line in events]
            cwd = next(f["params"]["cwd"] for f in requests if f.get("method") == "session/new")
            assert Path(cwd).samefile(isolated), (cwd, isolated)
            assert next(f["params"]["prompt"][0]["text"] for f in requests if f.get("method") == "session/prompt") == "isolada-AGY"
            click(440,624)
            x("type","rascunho-do-principal")
            click(510,71)
            click(545,180)  # Incluir a resposta no rascunho da principal.
            assert logs()==frames
            key("ctrl+Return")
            wait(lambda: len(history()["messages"])>2)
            assert history()["messages"][2]["text"].startswith("rascunho-do-principal")
            assert "RESULTADO-CODEX-17" in history()["messages"][2]["text"]
            assert "manual-AGY-29" not in history()["messages"][2]["text"]
            key("ctrl+alt+q")
            time.sleep(.3)
            click_confirmation(destructive=True)
            proc.wait(timeout=6)
            before=logs()
            proc=start()
            assert all(tabs()[i]["parent_task"] == 1 for i in ("2","3"))
            assert logs()==before
            assert tabs()["4"]["worktree"] == tree and tabs()["4"]["parent_task"] == 1
            assert (isolated / "eventos.jsonl").read_text().splitlines() == events
            print("OK: proposta do Claude → Codex, instrução manual → agy, aprovação, pasta, isolamento, devolução e restauração.")
            return

        if new_task:
            # Janela de 1130 × 740; o caso de retomada usa o mínimo de 500 × 430.
            def open_form():
                click(125, 70)
                time.sleep(.15)

            def sessions():
                return json.loads(cfg.read_text())["projects"][0]["sessions"]

            def select_empresa():
                click(402, 368)
                click(403, 408)
                click(654, 368)
                click(650, 443)

            open_form()
            x("type", "Descartar este nome")
            select_empresa()
            key("Escape")
            time.sleep(.25)
            assert not sessions() and json.loads(cfg.read_text())["selected_agent"] == "codex"

            open_form()
            x("type", "Revisar o cadastro")
            click(743, 218)  # Escolher pasta
            key("Escape")  # Volta ao formulário sem perder o nome.
            time.sleep(.3)
            select_empresa()
            click(735, 552)
            wait(lambda: len(sessions()) == 1)
            chat = sessions()["1"]
            assert chat["name"] == "Revisar o cadastro"
            assert chat["chat"]["agent"] == "profile:exec:claude:claude-empresa"
            assert not chat["chat"]["messages"] and not logs()

            open_form()
            x("type", "Segunda tarefa")
            key("Return")
            wait(lambda: len(sessions()) == 2)
            assert sessions()["2"]["name"] == "Segunda tarefa"

            open_form()
            click(401, 368)
            click(401, 443)  # Codex
            click(650, 449)  # Terminal
            win = x("search", "--onlyvisible", "--pid", proc.pid).splitlines()[0]
            x("windowsize", win, 500, 430)
            time.sleep(.4)
            click(120, 294)  # Seletor oficial da CLI
            click(401, 395)  # Confirmar no rodapé da janela compacta
            receipt = work / "retomada.txt"
            wait(lambda: receipt.exists() and len(sessions()) == 3)
            assert receipt.read_text() == str(work)
            assert sessions()["3"]["name"] == "Tarefa 3" and not sessions()["3"].get("chat")
            x("windowsize", win, 1130, 740)
            time.sleep(.4)
            destination = base / "Loja"
            destination.mkdir()
            open_form()
            x("type", "Tarefa na loja")
            click(743, 218)
            time.sleep(.3)
            key("ctrl+a")
            x("type", str(destination))
            key("Return")  # Confirma apenas a pasta.
            time.sleep(.5)
            assert len(json.loads(cfg.read_text())["projects"]) == 1 and len(sessions()) == 3
            key("Return")
            wait(lambda: len(json.loads(cfg.read_text())["projects"]) == 2)
            project = json.loads(cfg.read_text())["projects"][1]
            assert project["dir"] == str(destination)
            assert project["sessions"]["4"]["name"] == "Tarefa na loja"
            assert len(sessions()) == 3 and not logs()
            print("OK: escolha de pasta, cancelamento, perfil nomeado, criação pelo teclado e retomada no terminal a 500 × 430.")
            return

        if not experience:
            # Iniciar com o perfil selecionado, independentemente do número de perfis no lançador.
            click(120, 80)  # Nova tarefa
            # O botão só desce até o rodapé completo após a detecção das CLIs.
            wait(lambda: (dialog_button_position() or (0, 0))[1] > 520)
            key("Return")
            wait(lambda: history().get("agent") == selected)
            assert not logs()

        if models:
            click(693, 666)
            wait(lambda: any(f.get("method")=="model/list" for _,_,f in logs()))
            time.sleep(.4)
            x("type", "sem-correspondencia")
            key("Return")
            assert history().get("model") is None
            key("ctrl+a")
            x("type", "modelo-local")
            key("Return")
            wait(lambda: (history().get("model") or {}).get("id")=="modelo-local")
            assert not history()["messages"] and not any(f.get("method")=="turn/start" for _,_,f in logs())
            click(795, 666)
            wait(lambda: sum(f.get("method")=="model/list" for _,_,f in logs())==2)
            time.sleep(.4)
            click(811, 613)  # Última marca da barra.
            wait(lambda: history().get("effort")=="high")
            key("Left")
            wait(lambda: history().get("effort")=="low")
            click(807, 570)  # Restaurar esforço automático.
            wait(lambda: history().get("effort") is None)
            x("mousemove", 573, 613, "mousedown", 1)
            x("mousemove", 695, 613)
            wait(lambda: history().get("effort")=="low")
            x("mousemove", 812, 613, "mouseup", 1)
            wait(lambda: history().get("effort")=="high")
            click(689, 581)  # Abrir a busca pelo nome do modelo dentro do cartão.
            wait(lambda: sum(f.get("method")=="model/list" for _,_,f in logs())==3)
            time.sleep(.3)
            x("type", "modelo-local")
            key("Return")
            wait(lambda: sum(f.get("method")=="model/list" for _,_,f in logs())==4)
            time.sleep(.3)
            key("Home")  # O foco voltou para a barra.
            wait(lambda: history().get("effort") is None)
            key("End")
            wait(lambda: history().get("effort")=="high")
            key("Escape")
            assert not any(f.get("method")=="turn/start" for _,_,f in logs())
            key("ctrl+alt+q")
            proc.wait(timeout=6)
            proc=start()
            assert history()["model"]["name"]=="Modelo de teste" and history()["effort"]=="high"
            def submit(text):
                click(415, 629)
                x("type", text)
                key("ctrl+Return")
            submit("testar modelo escolhido")
            wait(lambda: history().get("outcome")=="Completed")
            assert history()["messages"][-1]["text"]=="modelo-local"
            click(693, 666)
            wait(lambda: sum(f.get("method")=="model/list" for _,_,f in logs())==5)
            time.sleep(.4)
            key("Up")  # Do modelo escolhido para Padrão do perfil.
            key("Return")
            wait(lambda: history().get("model") is None)
            submit("testar modelo padrao")
            wait(lambda: history()["messages"][-1]["text"]=="padrao-local")
            turns = [(pid,f["params"]["model"]) for _,pid,f in logs() if f.get("method")=="turn/start"]
            assert [f["params"].get("effort") for _,_,f in logs() if f.get("method")=="turn/start"]==["high","medium"]
            assert [model for _,model in turns] == ["modelo-local","padrao-local"] and turns[0][0]==turns[1][0]
            click(693, 666)
            wait(lambda: sum(f.get("method")=="model/list" for _,_,f in logs())==6)
            time.sleep(.4)
            x("type", "modelo-local")
            key("Return")
            wait(lambda: (history().get("model") or {}).get("id")=="modelo-local")
            # With a history, selecting another profile first opens a review.
            # Even a saved model must stay on the original session if cancelled.
            before, original = logs(), history()
            click(394, 665)
            click(400, 616)
            wait(lambda: dialog_button_position(bottom=700))
            assert history() == original and logs() == before
            key("Escape")
            time.sleep(.3)
            assert history() == original and logs() == before
            assert not any(a == "agy" for a, _, _ in logs())
            print("OK: modelo persistido, retorno ao padrão e revisão cancelada sem troca de perfil ou envio.")
            return
        if experience:
            def chat(which):
                return json.loads(cfg.read_text())["projects"][0]["sessions"][str(which)]["chat"]
            def send(text):
                click(410,627)
                x("type",text)
                key("ctrl+Return")
            send("examinar lote A")
            wait(lambda: len(logs()) and any(f.get("method")=="turn/start" for _,_,f in logs()))
            pid_a=logs()[0][1]
            click(410,627)
            x("type","rascunho A")
            key("ctrl+alt+n")  # Alternar para B sem depender da ordem dos grupos por estado.
            if out:
                from linux_metrics import measure
                report = []
                measure(report, "Histórico de 144 mensagens com paginação, outra tarefa aberta em CLI de teste", proc.pid, 1)
                x("mousemove", 250, 695)
                time.sleep(1.5)
                measure(report, "Mesmo histórico depois da navegação, sem interação", proc.pid, 1)
                out.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
            send("falhar lote B")
            wait(lambda: chat(2).get("outcome")=="Failed")
            assert chat(2)["messages"][-1]["text"]=="Leitura parcial preservada."
            assert Path(f"/proc/{pid_a}").exists()
            assert chat(1).get("outcome") is None
            key("ctrl+alt+n")  # Voltar a A.
            click(852,660)
            time.sleep(.35)
            key("Escape")
            assert Path(f"/proc/{pid_a}").exists()
            click(852,660)
            time.sleep(.35)
            click_confirmation(destructive=True)
            wait(lambda: chat(1).get("outcome")=="Interrupted")
            wait(lambda: not Path(f"/proc/{pid_a}").exists())
            assert chat(1)["messages"][-1]["text"]=="Leitura parcial preservada."
            assert chat(2).get("outcome")=="Failed"
            # Sending the untouched draft proves that navigation and interruption preserved it.
            click(410,627)
            key("ctrl+Return")
            wait(lambda: chat(1)["messages"][-1]["text"]=="rascunho A")
            print("OK: duas tarefas, histórico longo, rascunho, falha parcial e interrupção isolada.")
            return
        def transfer_messages():
            from PIL import ImageGrab

            # A altura da área de revisão muda durante a abertura do diálogo.
            # A margem esquerda contínua permite localizar o início e o rodapé.
            def bounds(min_height=330):
                image = ImageGrab.grab(bbox=(280, 0, 281, 740)).convert("RGB")
                column = [image.getpixel((0, y)) for y in range(740)]
                start = next((y for y in range(370, 0, -1) if column[y] != column[370]), 0)
                end = next((y for y in range(370, 740) if column[y] != column[370]), 740)
                if end - start > min_height and start > 0:
                    return start, end

            def footer(min_height=330):
                _, end = wait(lambda: bounds(min_height))
                click(785, end - 36)

            x("mousemove", 430, 350)
            time.sleep(.5)
            before = logs()
            footer()  # Revisar envio
            assert history()["agent"] == selected and logs() == before
            if screenshot:
                x("mousemove", 5, 710)
                time.sleep(.35)
                ImageGrab.grab(bbox=(0, 0, 1130, 740)).save(screenshot)
            footer(180)  # Enviar e trocar

        if claude_source:
            click(410, 628)
            x("type", "objetivo compartilhado")
            key("ctrl+Return")
            time.sleep(0.3)
            assert not logs(), "A CLI iniciou antes da confirmação da pasta."
            click_confirmation()
            wait(lambda: any(f.get("type") == "user" for _, _, f in logs()))
            time.sleep(0.3)
            click(465, 562)
            wait(lambda: any(m["text"] == "Etapa do Claude registrada" for m in history()["messages"]))
            if out:
                sample_idle(proc.pid, logs()[0][1], out, "Chat em repouso com CLI de teste no protocolo Claude Code")
            click(410, 628)
            x("type","limite")
            key("ctrl+Return")
            wait(lambda: history().get("limited_family") == "claude")
            assert {a for a,_,_ in logs()} == {"claude-empresa"}
            click(351, 456)  # Continuar com o perfil claude-reserva após o aviso de limite.
            transfer_messages()
            wait(lambda: any(m["text"] == "Retomada pelo segundo perfil Claude" for m in history()["messages"]))
            frames=logs()
            prompts=[f["message"]["content"] for a,_,f in frames if a=="claude-reserva" and f.get("type")=="user"]
            assert len(prompts) == 1
            assert "Tarefa:" in prompts[0] and f"Pasta: {work}" in prompts[0]
            assert "objetivo compartilhado" in prompts[0]
            assert "Último retorno\nEtapa do Claude registrada" in prompts[0]
            assert "privado" not in prompts[0] and "Limite do teste" not in prompts[0]
            assert len({pid for a,pid,_ in frames if a=="claude-empresa"})==1
            assert history()["agent"] == "profile:exec:claude:claude-reserva"
            assert not history().get("limited_family")
            assert history()["messages"][0]["text"] == "objetivo compartilhado"
            handoff = next(m for m in history()["messages"] if m.get("handoff"))
            assert "Etapa do Claude registrada" not in handoff["text"]
            assert len(json.loads(cfg.read_text())["projects"][0]["sessions"])==1
            print("OK: dois perfis Claude, pasta, recusa no chat e troca manual após limite na mesma tarefa.")
            return
        click(410, 628)
        x("type", "teste local")
        key("ctrl+Return")
        wait(lambda: any(f.get("method") == "turn/start" for _, _, f in logs()))
        time.sleep(0.3)
        assert not any(f.get("id") == 41 for _, _, f in logs())
        click(465, 562)
        wait(lambda: any(m["text"] == "Decisão recebida" for m in history()["messages"]))
        before, original = logs(), history()
        click(394, 665)  # Perfil de execução em uma conversa sem aviso de limite.
        click(400, 616)  # Antigravity CLI.
        wait(lambda: dialog_button_position(bottom=700))
        assert logs() == before and history() == original
        key("Escape")
        time.sleep(.3)
        assert logs() == before and history() == original
        click(410, 628)
        x("type", "limite")
        key("ctrl+Return")
        wait(lambda: history().get("limited_family") == "codex")
        assert all(a == "codex" for a, _, _ in logs())
        before = logs()
        key("ctrl+alt+g")
        time.sleep(.5)
        key("Escape")
        time.sleep(.3)
        assert history()["agent"] == selected and logs() == before
        key("ctrl+alt+g")
        transfer_messages()
        wait(lambda: any(m["text"] == "Contexto recebido" for m in history()["messages"]))
        frames = logs()
        codex = {pid for a, pid, _ in frames if a == "codex"}
        assert len(codex) == 1
        acp = [(pid, f) for a, pid, f in frames if a == "agy"]
        prompts = [f["params"]["prompt"][0]["text"] for _, f in acp if f.get("method") == "session/prompt"]
        assert len(prompts) == 1
        assert "Tarefa:" in prompts[0] and f"Pasta: {work}" in prompts[0]
        assert "teste local" in prompts[0] and "Último retorno\nDecisão recebida" in prompts[0]
        assert next(f for _, f in acp if f.get("method") == "session/new")["params"]["cwd"] == str(work)
        assert len(json.loads(cfg.read_text())["projects"][0]["sessions"]) == 1
        expected = history()
        if out:
            sample_idle(proc.pid, acp[0][0], out)
        key("ctrl+alt+q")
        time.sleep(0.3)
        click_confirmation(destructive=True)
        proc.wait(timeout=6)
        assert all(not Path(f"/proc/{pid}").exists() for _, pid, _ in frames)
        proc = start()
        assert history() == expected and logs() == frames
        click(410, 628)
        x("type", "continuar a tarefa depois de reabrir")
        key("ctrl+Return")
        wait(lambda: len([f for a, _, f in logs() if a == "agy" and f.get("method") == "session/prompt"]) == 2)
        recovered = [f["params"]["prompt"][0]["text"] for a, _, f in logs()
                     if a == "agy" and f.get("method") == "session/prompt"][-1]
        assert "Contexto aprovado na transferência" in recovered
        assert "Último retorno\nDecisão recebida" in recovered and "continuar a tarefa depois de reabrir" in recovered
        assert history()["messages"][0]["text"] == "teste local"
        print("OK: troca entre CLIs na mesma tarefa e reconexão com o contexto aprovado.")
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=6)


def sample_idle(gui, cli, out, scenario="Conversa em repouso com servidor ACP de teste"):
    def sample(pid):
        root = Path(f"/proc/{pid}")
        mem = next(x.split()[1] for x in (root/"smaps_rollup").read_text().splitlines() if x.startswith("Pss:"))
        stat = (root/"stat").read_text().rsplit(")", 1)[1].split()
        return int(mem) / 1024, int(stat[11]) + int(stat[12])
    supervisor = int(next(x.split()[1] for x in Path(f"/proc/{cli}/status").read_text().splitlines() if x.startswith("PPid:")))
    pids = [gui, supervisor, cli]
    time.sleep(0.6)
    start = time.monotonic()
    samples = [[sample(pid) for pid in pids]]
    for _ in range(12):
        time.sleep(0.2)
        samples.append([sample(pid) for pid in pids])
    sec = time.monotonic() - start
    row = {"scenario":scenario, "seconds":round(sec,2), "sessions":1}
    for name, group in [("app", [0,1]), ("cli", [2]), ("total", [0,1,2])]:
        row[name+"_pss_mib"] = round(max(sum(s[i][0] for i in group) for s in samples),2)
        diff = sum(samples[-1][i][1] - samples[0][i][1] for i in group)
        row[name+"_cpu_pct"] = round(diff * 100 / os.sysconf("SC_CLK_TCK") / sec,2)
    out.write_text(json.dumps(row, ensure_ascii=False, indent=2)+"\n")


if __name__ == "__main__":
    name = Path(sys.argv[0]).name
    if name in ("codex", "agy", "claude", "claude-empresa", "claude-reserva"):
        fixture(name)
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("--binary", type=Path, default=Path("target/release/clodagy"))
        parser.add_argument("--measure", type=Path)
        parser.add_argument("--claude", action="store_true", help="Exercita a troca manual entre dois perfis Claude simulados.")
        parser.add_argument("--models", action="store_true", help="Valida seleção, persistência e retorno ao modelo padrão.")
        parser.add_argument("--experience", action="store_true",help="Duas tarefas na mesma pasta com falha, rascunho e interrupção.")
        parser.add_argument("--new-task", action="store_true", help="Valida o formulário Nova tarefa em duas dimensões.")
        parser.add_argument("--delegation", action="store_true", help="Valida subtarefas entre CLIs e a revisão de propostas.")
        parser.add_argument("--delegation-models", action="store_true", help="Valida modelo e esforço de uma subtarefa no mesmo perfil Codex.")
        parser.add_argument("--task-list", action="store_true", help="Valida a organização manual das tarefas na barra lateral.")
        parser.add_argument("--screenshot", type=Path, help="Grava a interface do ensaio selecionado quando há suporte a captura.")
        args = parser.parse_args()
        with tempfile.TemporaryDirectory(prefix="clodagy-chat-") as tmp:
            validate(Path(tmp), args.binary.resolve(), args.measure, args.claude, args.experience, args.models, args.new_task, args.delegation, args.task_list, args.screenshot, args.delegation_models)
