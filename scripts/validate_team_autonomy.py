#!/usr/bin/python3
"""Exercise supervised board batches in Xvfb with a disposable simulated Codex."""
import argparse
from copy import deepcopy
import json
import os
from pathlib import Path
import sys
import tempfile
import time

from PIL import ImageGrab

from validate_team_board import BOARD_CONTEXT, RESEARCH, TRIAGE, BoardChat
from validate_team_chat import DELEGATION_INSTRUCTIONS, ROOT, wait


APPROVAL = "Liberação"
APPROVAL_CARD = "Solicitar liberação 12"
BLOCKED = "Registro bloqueado 24"
FIRST = "Conferir protocolo 71"
SECOND = "Pesquisa de origem 82"
THIRD = "Conferir etiqueta 93"
EXTRA = "Conferir recibo 54"
CARDS = (APPROVAL_CARD, BLOCKED, FIRST, SECOND, THIRD, EXTRA)
DEFAULT_BATCH = (FIRST, SECOND, THIRD)
DETAILS = {
    title: f"Confira somente o identificador final {title[-2:]}."
    for title in CARDS
}
EXPECTED_ROLES = {FIRST: TRIAGE, SECOND: RESEARCH, THIRD: TRIAGE}
OLD_CONTEXT = "Marcador privado da conversa anterior 6509"
OLD_THREAD = "fixture-conversa-anterior"
DRAFT = "Rascunho privado da sala 4703"
TOKENS = {"inputTokens": 81, "outputTokens": 19, "totalTokens": 100}
SCENARIOS = ("standard", "stop", "budget", "failure", "restart", "unmetered", "selection",
             "waiting", "narrow", "filtered")
CONFIRM_QUIT = (104, 42, 39)
BATCH_RESULTS = {
    "standard": (3, 300, "Lote concluído."),
    "stop": (1, 100, "Parada solicitada."),
    "budget": (1, 100, "O consumo do lote atingiu o limite de 100 tokens."),
    "budget-unpriced": (2, 200, "O consumo do lote atingiu o limite de 200 tokens."),
    "budget-partial": (1, 0, "A medição parcial de tokens impede avançar com o limite ativo."),
    "failure": (0, 100, "não foi concluído."),
    "unmetered": (3, 0, "Lote concluído."),
    "selection": (1, 100, "Lote concluído."),
    "filtered": (1, 100, "Lote concluído."),
}


def reply_for(title):
    return f"Identificador {title[-2:]} conferido pela fixture."


def fixture():
    if "--version" in sys.argv:
        print("codex 0.0.1")
        return
    if "--help" in sys.argv:
        print("app-server  Interface de teste")
        return
    if "app-server" not in sys.argv[1:]:
        raise SystemExit("A fixture Codex só implementa app-server, --help e --version.")

    def send(**frame):
        print(json.dumps({"jsonrpc": "2.0", **frame}, ensure_ascii=False), flush=True)

    home = Path(os.environ["HOME"])
    scenario = (home / "scenario").read_text(encoding="utf-8")
    thread = f"fixture-thread-{os.getpid()}"
    opened_by = None
    sequence = 0
    for line in sys.stdin:
        frame = json.loads(line)
        method, request_id = frame.get("method"), frame.get("id")
        params = frame.get("params", {})
        if method == "initialize":
            send(id=request_id, result={"protocolVersion": 1})
        elif method == "account/read" and scenario != "budget-unpriced":
            send(id=request_id, result={"account": {"type": "chatgpt"}})
        elif method == "skills/list":
            send(id=request_id, result={"data": []})
        elif method == "model/list":
            send(id=request_id, result={"data": [{
                "id": "fixture", "model": "fixture", "displayName": "Modelo simulado",
                "defaultReasoningEffort": "medium",
                "supportedReasoningEfforts": [{"reasoningEffort": "medium"}],
            }], "nextCursor": None})
        elif method in {"thread/start", "thread/resume"}:
            opened_by = method
            if method == "thread/resume":
                thread = params["threadId"]
            send(id=request_id, result={"thread": {"id": thread}, "model": "fixture",
                                        "reasoningEffort": "medium"})
        elif method == "turn/start":
            sequence += 1
            turn_id = f"turn-{os.getpid()}-{sequence}"
            prompt = "\n".join(item["text"] for item in params["input"] if item["type"] == "text")
            goal = prompt.partition("\nObjetivo comum\n")[2]
            title = goal.split("\n", 1)[0]
            record = dict(thread=thread, opened_by=opened_by, prompt=prompt, cwd=os.getcwd(),
                          title=title)
            with (home / "turns.jsonl").open("a", encoding="utf-8") as log:
                log.write(json.dumps(record, ensure_ascii=False) + "\n")

            running = {"id": turn_id, "status": "inProgress"}
            send(id=request_id, result={"turn": running})
            send(method="turn/started", params={"threadId": thread, "turn": running})
            result = {"id": turn_id, "status": "completed"}
            if title not in DEFAULT_BATCH:
                result.update(status="failed", error={"message": "Cartão inesperado na fixture."})
            else:
                wait(lambda: (home / f"release-{title[-2:]}").exists(), seconds=55)
                if scenario == "failure" and title == FIRST:
                    result.update(status="failed", error={"message": "Falha simulada no protocolo 71."})
                else:
                    send(method="item/completed", params={"threadId": thread, "turnId": turn_id,
                                                         "item": {
                        "id": f"{turn_id}-message", "type": "agentMessage", "text": reply_for(title),
                    }})
            if scenario not in ("budget-partial", "unmetered"):
                send(method="thread/tokenUsage/updated", params={
                    "threadId": thread, "turnId": turn_id,
                    "tokenUsage": {"total": TOKENS, "last": TOKENS},
                })
            send(method="turn/completed", params={"threadId": thread, "turn": result})
        elif request_id is not None:
            send(id=request_id, error={"code": -32601, "message": f"Método não simulado: {method}"})


class AutonomyChat(BoardChat):
    def seed_workspace(self):
        super().seed_workspace()
        workspace = self.read()
        team = workspace["teams"][0]
        team["steps"].append(dict(role=APPROVAL, agent="codex", instruction="Confirme a liberação.",
                                  after=[], requires_approval=True))
        project = workspace["projects"][0]
        prior = project["sessions"]["1"]
        prior.update(parent_task=2, finished=True)
        prior["chat"].update(native_session=OLD_THREAD, outcome="Completed", opening=OLD_CONTEXT,
                             messages=[dict(author="CLI", text=OLD_CONTEXT)])
        member = {APPROVAL_CARD: 2, BLOCKED: 1, FIRST: 0, THIRD: 0, EXTRA: 1}
        cards = [
            dict(id=index, title=title, details=DETAILS[title], member=member.get(title),
                 status="Blocked" if title == BLOCKED else "Todo", last_task=None)
            for index, title in enumerate(CARDS, start=1)
        ]
        project["sessions"]["2"] = dict(
            name="Sala de validação", agent="codex", tool="Codex CLI",
            chat=dict(agent="codex", caption="Codex CLI", messages=[]), team_chat=dict(
                team=team, coordinator="codex", draft=DRAFT,
                board=dict(cards=cards, last_id=len(cards), active=None, mode="Manual"),
                posts=[dict(speaker="Notice", name="Equipe", text=OLD_CONTEXT, time=None)],
            ),
        )
        project["dock"] = [{"Tabs": {"ids": [2], "selected": 0}}, 2]
        workspace["next"] = 3
        if self.options.scenario == "budget":
            workspace["team_limits"] = {"tokens": TOKENS["totalTokens"]}
        if self.options.scenario == "budget-unpriced":
            workspace["team_limits"] = {"tokens": 2 * TOKENS["totalTokens"]}
        if self.options.scenario == "selection":
            workspace["team_limits"] = {"rounds": 2}
        if self.options.scenario == "waiting":
            workspace["team_limits"] = {"concurrent": 1, "rounds": 1}
            other = deepcopy(project["sessions"]["2"])
            other["name"] = "Segunda sala"
            other["team_chat"]["board"]["cards"] = [
                card for card in other["team_chat"]["board"]["cards"] if card["title"] == SECOND
            ]
            project["sessions"]["3"] = other
            workspace["next"] = 4
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")
        (self.home / "scenario").write_text(self.options.scenario, encoding="utf-8")
        simulated = self.bins / "codex"
        simulated.unlink()
        simulated.symlink_to(Path(__file__).resolve())

    def primary(self, box):
        left, top, right, bottom = box
        image = ImageGrab.grab(bbox=box, xdisplay=self.display).convert("RGB")
        pixels = image.load()
        accent = (0, 108, 98) if self.options.light else (118, 225, 205)
        for y in range(0, bottom - top - 13, 2):
            for x in range(0, right - left - 40, 4):
                if pixels[x, y] == accent and all(
                    pixels[x + dx, y + dy] == accent
                    for dx in range(0, 41, 4) for dy in (0, 3)
                ):
                    return left + x + 20, top + y + 12
        return None

    def open_room(self):
        self.key("ctrl+alt+e")
        assert [step["role"] for step in self.room()["team"]["steps"]] == [
            TRIAGE, RESEARCH, APPROVAL,
        ]

    def open_board(self):
        super().open_board()
        wait(self.new_card_action)

    def start_batch_action(self):
        point = self.primary((285, 365, 905, 835))
        # The pixel scan returns near the left edge of the accent fill. Keep
        # clicks in the center after the compact footer moved with the modal.
        return (point[0] + 20, point[1] + 4) if point else None

    def select_room(self, name):
        sessions = self.read()["projects"][0]["sessions"]
        ordered = [
            session["name"]
            for task, session in sorted(sessions.items(), key=lambda item: int(item[0]), reverse=True)
            if session.get("team_chat") and not session.get("finished")
        ]
        assert name in ordered, (name, ordered)
        index = ordered.index(name)
        # The room entries are listed below the team rail's fixed controls,
        # newest first. Each two-line row is 36 pixels including spacing.
        self.click(100, 681 + index * 36)

    def open_preview(self):
        x, y = wait(self.new_card_action)
        self.click(x + 410, y)  # Autonomia, após Importar issues e Lote com validação.

        def stable_action():
            first = self.start_batch_action()
            if first is None:
                return None
            time.sleep(.25)
            second = self.start_batch_action()
            return second if second == first else None

        # The dialog can move after egui's first sizing pass. Confirm the
        # action at the same screen position across two settled frames.
        wait(stable_action, seconds=8)
        # Recheck the footer after moving the cursor away from the board.
        # The modal can finish centering while a busy X server catches up.
        self.x("mousemove", 1, self.height - 1)
        return wait(stable_action, seconds=8)

    def close_preview(self):
        self.key("Escape")
        wait(self.new_card_action)
        assert self.start_batch_action() is None

    def set_token_cap(self, cap):
        self.click(459, 343)
        self.key("ctrl+a")
        self.type(str(cap))

    def stop_after_card(self):
        self.click(*wait(lambda: self.filled_action((261, 248, 450, 420), self.button_fill(), 80)))

    def close_result(self):
        box = (261, 240, 410, 375)
        self.click(*wait(lambda: self.filled_action(box, self.button_fill(), 80)))
        self.x("mousemove", 1, self.height - 1)
        wait(lambda: self.filled_action(box, self.button_fill(), 80) is None)

    def override_selection(self):
        self.click(269, 478)  # Desmarque o primeiro cartão pré-selecionado.
        self.click(663, 633)  # Abra os papéis do cartão Pesquisa de origem.
        self.capture("selection-03-papeis")
        self.click(427, 660)  # Selecione Triagem.

    def release(self, title):
        (self.home / f"release-{title[-2:]}").touch()

    def quit(self):
        self.key("ctrl+alt+q")
        quit_action = wait(lambda: self.app.poll() is not None
                           or self.filled_action((580, 430, 800, 625), CONFIRM_QUIT, 40))
        if quit_action is not True:
            self.click(*quit_action)
        assert self.app.wait(timeout=10) == 0
        self.app = self.window = None

    def filled_action(self, box, color, min_width):
        left, top, _, _ = box
        image = ImageGrab.grab(bbox=box, xdisplay=self.display).convert("RGB")
        pixels = image.load()
        for y in range(0, image.height - 15, 2):
            for x in range(0, image.width - min_width, 4):
                if all(pixels[x + dx, y + dy] == color
                       for dx in range(0, min_width, 4) for dy in (0, 3)):
                    return left + x + 20, top + y + 12
        return None

    def button_fill(self):
        return (233, 240, 243) if self.options.light else (28, 41, 52)


def assert_running(gui, titles, baseline_cards):
    current = titles[-1]

    def running_card():
        room = gui.room()
        return room if room["board"]["active"] == baseline_cards[current]["id"] else None

    wait(running_card, seconds=20)
    wait(lambda: len(gui.turns()) >= len(titles), seconds=20)
    assert [turn["title"] for turn in gui.turns()] == list(titles), gui.turns()
    cards = gui.cards()
    assert cards[current]["status"] == "Doing", cards[current]
    assert [card["title"] for card in cards.values() if card["status"] == "Doing"] == [current]
    assert all(cards[title]["status"] == "Done" for title in titles[:-1]), cards
    assert all(cards[title] == baseline_cards[title] for title in CARDS if title not in titles), cards
    time.sleep(.5)
    assert [turn["title"] for turn in gui.turns()] == list(titles), gui.turns()


def assert_finished(gui, titles, baseline, status="Done"):
    baseline_cards, baseline_sessions = baseline

    def finished():
        room = gui.room()
        return not room["board"]["active"] and gui.cards()[titles[-1]]["status"] == status

    wait(finished, seconds=20)
    assert all(gui.cards()[title]["status"] == "Done" for title in titles[:-1]), gui.cards()
    assert all(gui.cards()[title] == baseline_cards[title] for title in CARDS if title not in titles)
    turns = gui.turns()
    assert [turn["title"] for turn in turns] == list(titles), turns
    assert len({turn["thread"] for turn in turns}) == len(turns), turns
    tasks = {str(gui.cards()[title]["last_task"]) for title in titles}
    assert len(tasks) == len(titles) and set(gui.sessions()) - set(baseline_sessions) == tasks, tasks
    assert gui.sessions()["1"]["chat"]["native_session"] == OLD_THREAD
    assert gui.sessions()["1"]["chat"]["opening"] == OLD_CONTEXT
    for turn in turns:
        title, prompt = turn["title"], turn["prompt"]
        assert turn["opened_by"] == "thread/start" and turn["thread"] != OLD_THREAD, turn
        assert Path(turn["cwd"]) == gui.home / "Projeto", turn
        role = TRIAGE if gui.options.scenario == "selection" else EXPECTED_ROLES[title]
        assert f"\nFunção na equipe\n{role}\n" in prompt, prompt
        assert title in prompt and DETAILS[title] in prompt, prompt
        forbidden = (BOARD_CONTEXT, DELEGATION_INSTRUCTIONS, OLD_CONTEXT, DRAFT)
        assert all(text not in prompt for text in forbidden), prompt
        assert all(other not in prompt and reply_for(other) not in prompt
                   for other in CARDS if other != title), prompt
        task = gui.cards()[title]["last_task"]
        chat = gui.sessions()[str(task)]["chat"]
        assert chat["native_session"] == turn["thread"], chat
        assert gui.sessions()[str(task)]["parent_task"] == 2
        if gui.cards()[title]["status"] == "Done":
            assert chat["outcome"] == "Completed", chat
            assert reply_for(title) in [message["text"] for message in chat["messages"]], chat
    assert gui.room()["draft"] == DRAFT
    if SECOND in titles:
        expected_member = 0 if gui.options.scenario == "selection" else 1
        assert gui.cards()[SECOND]["member"] == expected_member, gui.cards()[SECOND]
    return turns


def assert_result(gui):
    scenario = gui.options.scenario
    completed, tokens, message = BATCH_RESULTS[scenario]
    total = 1 if scenario in ("selection", "filtered") else len(DEFAULT_BATCH)
    prefix = f"Autonomia · {completed} de {total} concluídos · {tokens} tokens"

    def result_notice():
        return next((post["text"] for post in gui.room()["posts"]
                     if post["text"].startswith(prefix)), None)

    notice = wait(result_notice)
    assert message in notice, notice
    assert ("medição parcial" in notice) == (scenario in ("budget-partial", "unmetered")), notice


def assert_no_more_work(gui, turns):
    time.sleep(.65)
    assert gui.turns() == turns, gui.turns()
    assert not gui.room()["board"]["active"], gui.room()["board"]


def validate_waiting(gui):
    def second_room():
        return gui.sessions()["3"]["team_chat"]

    original = second_room()["board"]
    gui.open_room()
    gui.select_room("Sala de validação")
    gui.open_board()
    gui.click(*gui.open_preview())
    wait(lambda: len(gui.turns()) == 1)
    assert gui.turns()[0]["title"] == FIRST
    gui.select_room("Segunda sala")
    gui.open_board()
    gui.click(*gui.open_preview())
    wait(lambda: second_room().get("run"))
    assert second_room()["run"]["steps"][0]["state"] == "Waiting"
    assert second_room()["board"] == original
    gui.capture("waiting-01-aguardando")
    gui.stop_after_card()
    wait(lambda: second_room()["run"]["steps"][0]["state"] == "Cancelled")
    gui.capture("waiting-02-cancelado")
    gui.release(FIRST)
    wait(lambda: gui.cards()[FIRST]["status"] == "Done")
    time.sleep(.6)
    assert second_room()["board"] == original
    assert len(gui.turns()) == 1 and len(gui.sessions()) == 4


def validate(gui):
    scenario = gui.options.scenario
    if scenario == "waiting":
        return validate_waiting(gui)
    baseline = gui.cards(), gui.sessions()
    assert len(baseline[0]) == len(CARDS) and set(baseline[1]) == {"1", "2"}, baseline
    gui.open_room()
    gui.open_board()
    gui.capture(f"{scenario}-01-quadro")
    if scenario == "narrow":
        gui.x("windowsize", gui.window, 1130, 740)
        gui.width, gui.height = 1130, 740
        time.sleep(.6)
        gui.capture("narrow-02-quadro-notebook")
        gui.x("windowsize", gui.window, 1140, 900)
        gui.width, gui.height = 1140, 900
        time.sleep(.4)

    if scenario == "filtered":
        def drag_title(start, end):
            gui.x("mousemove", start, 264, "sleep", .2, "mousedown", 1, "sleep", .15,
                  "mousemove", start + 20, 264, "sleep", .2, "mousemove", end, 350,
                  "sleep", .3, "mouseup", 1)
            time.sleep(.4)

        # Soltar em Sua decisão bloqueia. O arraste nunca cria uma revisão.
        drag_title(290, 785)
        wait(lambda: gui.cards()[APPROVAL_CARD]["status"] == "Blocked")
        assert not gui.turns()
        drag_title(737, 315)
        wait(lambda: gui.cards() == baseline[0])
        drag_title(290, 540)
        wait(lambda: gui.cards()[APPROVAL_CARD]["status"] == "Doing")
        assert not gui.turns() and not gui.room()["board"]["active"]
        drag_title(540, 315)
        wait(lambda: gui.cards() == baseline[0])
        gui.click(920, 136)  # Filtros
        gui.click(325, 177)
        gui.type("protocolo")
        gui.capture("filtered-01-busca")
    confirm = gui.open_preview()
    gui.capture(f"{scenario}-02-revisao")
    assert gui.cards() == baseline[0] and set(gui.sessions()) == set(baseline[1])
    assert not gui.turns() and not gui.room()["board"]["active"]
    if scenario == "narrow":
        gui.x("windowsize", gui.window, 1130, 740)
        gui.width, gui.height = 1130, 740
        time.sleep(.6)
        gui.capture("narrow-03-notebook")
        wait(gui.start_batch_action)
        gui.x("windowsize", gui.window, 500, 430)
        gui.width, gui.height = 500, 430
        time.sleep(.6)
        gui.capture("narrow-04-janela-minima")
        wait(lambda: gui.primary((260, 315, 485, 429)))
        gui.x("mousemove", 260, 220, "click", "--repeat", 12, "5")
        time.sleep(.5)
        gui.capture("narrow-05-rolagem")
        wait(lambda: gui.primary((260, 315, 485, 429)))
        gui.key("Escape")
        assert_no_more_work(gui, [])
        assert gui.cards() == baseline[0] and gui.room()["draft"] == DRAFT
        return
    if scenario == "standard":
        gui.close_preview()
        assert_no_more_work(gui, [])
        assert gui.cards() == baseline[0] and set(gui.sessions()) == set(baseline[1])
        confirm = gui.open_preview()
    if scenario == "budget-partial":
        gui.set_token_cap(500)
        gui.capture(f"{scenario}-03-teto-local")
        confirm = wait(gui.start_batch_action)
    if scenario == "selection":
        gui.override_selection()
        gui.capture(f"{scenario}-03-selecao-alterada")
        confirm = wait(gui.start_batch_action)

    gui.click(*confirm)
    first = SECOND if scenario == "selection" else FIRST
    assert_running(gui, (first,), baseline[0])
    gui.capture(f"{scenario}-04-primeiro-cartao")
    if scenario == "restart":
        gui.quit()
        gui.start()
        # Release the fixture so any erroneous restored turn is observable in the log.
        gui.release(first)
        gui.open_room()
        gui.open_board()
        turns = assert_finished(gui, (FIRST,), baseline, status="Blocked")
        assert gui.task_outcome(gui.cards()[FIRST]["last_task"]) == "Interrupted"
    else:
        if scenario == "stop":
            gui.stop_after_card()
            gui.capture(f"{scenario}-05-parada-solicitada")
            assert_running(gui, (FIRST,), baseline[0])
        gui.release(first)
        if scenario in ("standard", "unmetered", "budget-unpriced"):
            batch = DEFAULT_BATCH[:2] if scenario == "budget-unpriced" else DEFAULT_BATCH
            for index, title in enumerate(batch[1:], start=2):
                assert_running(gui, batch[:index], baseline[0])
                gui.capture(f"{scenario}-05-cartao-{index}")
                gui.release(title)
            turns = assert_finished(gui, batch, baseline)
        else:
            status = "Blocked" if scenario == "failure" else "Done"
            turns = assert_finished(gui, (first,), baseline, status=status)
            if scenario == "failure":
                assert gui.task_outcome(gui.cards()[FIRST]["last_task"]) == "Failed"
    assert_no_more_work(gui, turns)
    gui.capture(f"{scenario}-06-resultado")
    if scenario != "restart":
        assert_result(gui)
        gui.close_result()
        assert_no_more_work(gui, turns)
        assert gui.cards()[EXTRA] == baseline[0][EXTRA]
    if scenario in ("standard", "restart"):
        cards, posts = gui.cards(), gui.room()["posts"]
        if scenario == "standard":
            assert len(gui.room()["history"]) == 2, gui.room().get("history")
            gui.team_tab(518)
            gui.capture(f"{scenario}-07-historico")
        gui.quit()
        gui.start()
        gui.open_room()
        gui.open_board()
        assert_no_more_work(gui, turns)
        assert gui.cards() == cards and gui.room()["posts"] == posts
        gui.capture(f"{scenario}-08-reaberto")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, help="Pasta das capturas")
    parser.add_argument("--scenario", choices=SCENARIOS, default="standard")
    parser.add_argument("--light", action="store_true", help="Usar o tema claro")
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    if not options.binary.is_file() or not os.access(options.binary, os.X_OK):
        parser.error(f"Binário executável não encontrado em {options.binary}")
    options.project = True
    options.parallel = False
    options.verdict = None
    if options.out:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    cases = (("budget", "budget-partial", "budget-unpriced")
             if options.scenario == "budget" else (options.scenario,))
    for scenario in cases:
        options.scenario = scenario
        with tempfile.TemporaryDirectory(prefix=f"clodagy-team-autonomy-{scenario}-") as folder:
            with AutonomyChat(Path(folder), options) as gui:
                try:
                    validate(gui)
                except Exception:
                    gui.capture(f"{scenario}-falha")
                    raise
        print(f"OK | {scenario}")


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fixture()
    else:
        main()
