#!/usr/bin/python3
"""Exercise the local scheduler in an isolated X11 environment with simulated Codex."""
import argparse
import json
import os
from pathlib import Path
import sys
import tempfile
import time

from PIL import ImageGrab

from validate_navigation import project
from validate_team_chat import ROOT, TeamChat, fixture, wait


GOAL = "Conferir os cadastros da semana"
PROMPT = "Conferir relatorio de hoje"
ANSWER = "Validação local concluída."


class ScheduleChat(TeamChat):
    def seed_workspace(self):
        folder = project(self.home, "Oficina", 1, "Conferir cadastro")
        other = project(self.home, "Loja", 2, "Acompanhar vendas")
        team = dict(name="Conferência de qualidade", steps=[
            dict(role="Análise", agent="codex", instruction="Verifique o cadastro.", after=[]),
            dict(role="Revisão", agent="codex", instruction="Confira os campos.", after=[0]),
        ])
        now = int(time.time())
        schedules = [
            dict(id=1, name="Revisão de cadastros", target={"Team": dict(template=team, goal=GOAL)},
                 project=folder["dir"], permission="Automatic", next_at=now+self.options.delay,
                 recurrence={"Interval": dict(minutes=1 if self.options.test is recurring else 30)}),
            dict(id=2, name="Resumo diário", target={"Task": dict(agent="codex", prompt=PROMPT)},
                 project=None, permission="Confirm", next_at=now-300,
                 recurrence={"Daily": dict(hour=9, minute=0)}),
        ]
        self.cfg.write_text(json.dumps(dict(version=3, current=1, next=3, selected_agent="codex",
                                            projects=[folder, other], light=self.options.light, teams=[team],
                                            schedules=schedules), ensure_ascii=False), encoding="utf-8")
        simulated = self.bins / "codex"
        simulated.unlink()
        simulated.symlink_to(Path(__file__).resolve())

    def panel(self):
        self.key("ctrl+alt+1")
        self.click(355, 133)

    def wait_modal(self, y):
        # Wait until the centered dialog has its final height before typing.
        color = (34, 77, 126) if self.options.light else (169, 205, 251)
        def ready():
            edge = ImageGrab.grab((304, y, 305, y+1), xdisplay=self.display)
            return edge.getpixel((0, 0)) == color
        wait(ready)
        time.sleep(.15)

    def items(self):
        return self.read().get("schedules", [])


def reply(prompt):
    home = Path(os.environ["HOME"])
    state = json.loads((home / "config/workspace.json").read_text(encoding="utf-8"))
    schedule = state["schedules"][0 if GOAL in prompt else 1]
    assert schedule["history"][0]["status"] in ("Preparando execução", "Em execução")
    assert schedule["next_at"] > int(time.time())
    if (home / "pausar-resposta").exists():
        wait((home / "liberar-resposta").exists, seconds=40)
    return ANSWER


def completed(gui, index):
    history = gui.items()[index].get("history")
    return history and history[0]["status"] == "Concluída"


def fixture_process(turn):
    thread = turn["params"]["threadId"]
    assert thread.startswith("thread-"), thread
    return Path("/proc") / str(int(thread.removeprefix("thread-")))


def wait_released(turns):
    processes = [fixture_process(turn) for turn in turns]
    try:
        wait(lambda: not any(process.exists() for process in processes))
    except AssertionError as error:
        live = [process.name for process in processes if process.exists()]
        raise AssertionError(f"CLIs simuladas ainda vivas: {live}") from error


def saved_chat(gui, task, turn):
    [chat] = [project["sessions"][str(task)]["chat"] for project in gui.read()["projects"]
              if str(task) in project["sessions"]]
    assert chat["outcome"] == "Completed"
    assert chat["native_session"] == turn["params"]["threadId"]
    assert chat["messages"][-1]["text"] == ANSWER
    return chat


def validate(gui):
    gui.panel()
    gui.capture("01-lista")
    assert not gui.turns(), "A abertura autorizou indevidamente uma ocorrência."
    first = gui.items()[0]["next_at"]
    gui.click(226, 345)
    gui.wait_modal(650)
    gui.capture("02-autorizar")
    assert not gui.turns()
    gui.click(370, 653)
    gui.click(130, 491)
    gui.wait_modal(575)
    gui.capture("03-pendente")
    assert not gui.turns()
    gui.click(352, 583)
    wait(lambda: completed(gui, 1))
    assert len(gui.turns()) == 1
    [solo_turn] = gui.turns()
    solo = gui.items()[1]["history"][0]["task"]
    wait_released([solo_turn])
    solo_history = saved_chat(gui, solo, solo_turn)
    assert solo_history["messages"][0]["text"] == PROMPT
    assert Path(gui.turns()[0]["cwd"]).is_relative_to(gui.config)
    assert gui.items()[1]["next_at"] > int(time.time())
    assert gui.read()["current"] == 1
    assert gui.read()["projects"][1]["dock"][1] == 2
    gui.click(240, 184)
    gui.wait_modal(750)
    gui.click(380, 205)
    gui.type("Revisar vendas")
    gui.click(434, 452)
    gui.type("Resumir as vendas por produto")
    gui.click(367, 560)
    gui.click(353, 634)
    gui.capture("04-criar")
    gui.click(355, 734)
    gui.wait_modal(575)
    gui.capture("05-revisar")
    gui.click(364, 570)
    wait(lambda: len(gui.items()) == 3)
    added = gui.items()[2]
    assert added["recurrence"] == {"Interval": {"minutes": 60}}
    assert added["project"] == str(gui.home/"Loja")
    assert added["permission"] == "Confirm"
    gui.capture("06-gravado")
    assert int(time.time()) < first, "O teste excedeu o horário previsto antes da autorização."
    assert len(gui.turns()) == 1
    # A compositor can withhold frames. The authorized work must still run.
    gui.x("windowunmap", gui.window)
    wait(lambda: completed(gui, 0), seconds=gui.options.delay + 15)
    gui.x("windowmap", gui.window)
    gui.x("windowfocus", gui.window)
    time.sleep(.4)
    assert len(gui.turns()) == 3
    assert gui.items()[0]["next_at"] > first
    assert gui.read()["current"] == 1
    parent = gui.items()[0]["history"][0]["task"]
    room = gui.read()["projects"][0]["sessions"][str(parent)]["team_chat"]
    assert [s["state"] for s in room["run"]["steps"]] == ["Done", "Done"]
    team_turns = gui.turns()[1:]
    wait_released(team_turns)
    team_members = [step["task"] for step in room["run"]["steps"]]
    team_histories = [saved_chat(gui, task, turn)
                      for task, turn in zip(team_members, team_turns, strict=True)]
    for request in team_turns:
        assert request["cwd"] == str(gui.home/"Oficina")
        assert GOAL in request["params"]["input"][0]["text"]
    gui.click(100, 385)
    gui.capture("07-concluido")
    gui.click(130, 413)
    gui.capture("08-conversa")
    wait(lambda: gui.read()["current"] == 0)
    gui.stop()
    cfg = gui.read()
    cfg["schedules"][0]["next_at"] = int(time.time())-6000
    gui.cfg.write_text(json.dumps(cfg, ensure_ascii=False), encoding="utf-8")
    gui.start()
    gui.panel()
    gui.capture("09-reaberto")
    assert len(gui.turns()) == 3, "Uma autorização antiga foi reutilizada."
    assert saved_chat(gui, solo, solo_turn) == solo_history
    assert [saved_chat(gui, task, turn)
            for task, turn in zip(team_members, team_turns, strict=True)] == team_histories
    gui.click(315, 345)
    wait(lambda: gui.items()[0]["next_at"] > int(time.time()))
    assert gui.items()[0]["history"][0]["status"] == "Ignorada por você"
    assert len(gui.turns()) == 3
    gui.click(415, 345)
    wait(lambda: gui.items()[0]["paused"])
    gui.click(270, 345)
    wait(lambda: not gui.items()[0]["paused"])
    assert len(gui.turns()) == 3
    gui.capture("10-retomada")
    print("OK. Disparos em segundo plano liberaram as CLIs e preservaram o histórico e a sessão nativa. "
          "Criação, revisão, reinício e pausa conferidos.")


def protections(gui):
    gui.panel()
    gui.click(226, 345)
    gui.wait_modal(650)
    gui.click(370, 653)
    folder = gui.home / "Oficina"
    folder.rename(gui.home / "Original")
    folder.mkdir()
    wait(lambda: gui.items()[0].get("history"), seconds=gui.options.delay + 10)
    def refused():
        return gui.items()[0]["history"][0]["status"].startswith("Não iniciada")
    wait(refused)
    assert not gui.turns()
    assert gui.items()[0]["history"][0].get("task") is None
    gui.capture("11-pasta-alterada")
    # Move past the extra history row and force a save error in this disposable profile.
    gui.click(123, 530)
    blocked = gui.config / "workspace.tmp"
    blocked.mkdir()
    gui.click(354, 583)
    time.sleep(1.2)
    gui.capture("12-sem-gravacao")
    assert not gui.turns()
    blocked.rmdir()
    gui.click(413, 350)
    wait(lambda: gui.items()[0]["paused"])
    assert gui.items()[1]["history"][0]["status"].startswith("Não iniciada")
    assert "salvar" in gui.items()[1]["history"][0]["status"]
    assert not gui.turns()
    print("OK. Pasta substituída e falha de gravação bloquearam os disparos.")


def keep_open(gui):
    (gui.home / "pausar-resposta").touch()
    gui.panel()
    gui.click(130, 491)
    gui.wait_modal(575)
    gui.click(352, 583)
    turns = wait(gui.turns)
    [turn] = turns
    task = wait(lambda: gui.items()[1]["history"][0].get("task"))
    process = fixture_process(turn)
    assert process.exists()
    gui.capture("11-aba-em-execucao")
    gui.key("ctrl+alt+k")
    gui.type("Resumo")
    time.sleep(.5)
    gui.key("Return")

    def selected():
        state = gui.read()
        return state["projects"][state["current"]]["dock"][1] == task

    wait(selected)
    gui.capture("12-aba-aberta")
    (gui.home / "liberar-resposta").touch()
    wait(lambda: completed(gui, 1))
    time.sleep(2)
    assert process.exists() and selected()
    assert len(gui.turns()) == 1
    saved_chat(gui, task, turn)
    gui.capture("13-aba-concluida")
    print("OK. A aba aberta durante a execução permaneceu selecionada e conectada após a conclusão.")


def recurring(gui):
    """Keep one application alive past the rotation of the 12 schedule receipts."""
    samples, parents = [], []
    proc = Path("/proc") / str(gui.app.pid)
    initial = gui.read()

    def sample():
        state = gui.read()
        project = state["projects"][0]
        assert state["current"] == initial["current"]
        assert project["dock"] == initial["projects"][0]["dock"]
        turns = gui.turns()
        assert len(turns) == len(parents) * 2
        live = [p.name for p in map(fixture_process, turns) if p.exists()]
        samples.append(dict(completed=len(parents), turns=len(turns), cli_alive=live,
                            fds=len(list((proc / "fd").iterdir())),
                            threads=len(list((proc / "task").iterdir()))))
        if gui.options.out:
            (gui.options.out / "sampling.json").write_text(json.dumps(samples, indent=2))
        print(samples[-1], flush=True)
        assert not live, f"CLIs ainda ativas após a rodada: {live}"

    def next_run():
        history = gui.items()[0].get("history", [])
        if history and history[0]["status"] == "Concluída" and history[0]["task"] not in parents:
            return history

    gui.panel()
    sample()
    gui.click(226, 345)
    gui.wait_modal(650)
    gui.click(370, 653)
    gui.x("windowunmap", gui.window)
    for _ in range(15):
        history = wait(next_run, seconds=80)
        parents.append(history[0]["task"])
        assert [row["task"] for row in history] == parents[-12:][::-1]
        time.sleep(4)  # Sample at the same offset into each idle period.
        sample()

    # Receipt rotation must not remove the conversations or their native session IDs.
    sessions = gui.read()["projects"][0]["sessions"]
    turns = gui.turns()
    for index, parent in enumerate(parents):
        steps = sessions[str(parent)]["team_chat"]["run"]["steps"]
        assert [step["state"] for step in steps] == ["Done", "Done"]
        for offset, step in enumerate(steps):
            saved_chat(gui, step["task"], turns[2 * index + offset])
    print("OK. 15 rodadas, 30 turnos e 12 recibos. Históricos preservados e CLIs liberadas.")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--light", action="store_true")
    mode = parser.add_mutually_exclusive_group()
    parser.set_defaults(test=validate)
    mode.add_argument("--protections", dest="test", action="store_const", const=protections)
    mode.add_argument("--keep-open", dest="test", action="store_const", const=keep_open,
                      help="Confere que uma conversa agendada aberta mantém sua conexão.")
    mode.add_argument("--recurring", dest="test", action="store_const", const=recurring,
                      help="Executa 15 rodadas a cada minuto com a janela oculta.")
    options = parser.parse_args()
    options.delay = 10 if options.test in (protections, recurring) else 24
    options.binary = options.binary.resolve()
    if options.out:
        options.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as directory:
        with ScheduleChat(Path(directory), options) as gui:
            try:
                options.test(gui)
            except Exception:
                gui.capture("falha")
                raise


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fixture(reply=reply)
    else:
        main()
