#!/usr/bin/python3
"""Exercise SSH routes without using credentials, network access or real CLIs."""
import argparse
import json
import os
from pathlib import Path
import shlex
import sys
import tempfile

from validate_chat import dialog_button_position
from validate_team_chat import ROOT, TeamChat, fixture, wait
from validate_team_workspace import ProjectFlow
from validate_team_continuation import claude_fixture, SESSION

HOST = "notebook"
GOAL = "Conferir os requisitos"


def simulated_ssh():
    home = Path.home()
    args = sys.argv[1:]
    assert args[-3:-1] == ["--", HOST]
    for flag in ("BatchMode=yes", "StrictHostKeyChecking=yes", "ForwardAgent=no", "ClearAllForwardings=yes"):
        assert flag in args
    assert GOAL not in args[-1]
    words = shlex.split(args[-1])
    assert words[:3] == ["cd", str(home / "Projeto remoto"), "&&"]
    with (home / "ssh.jsonl").open("a") as log:
        log.write(json.dumps(words) + "\n")
    if (home / "unavailable").exists():
        raise SystemExit(255)
    if "exec" in words:
        cli = words[words.index("exec") + 1:]
        assert cli == ["codex", "app-server"] or cli[:3] == ["claude", "--print", "--verbose"]
    else:
        assert words[-2:] == ["printf", "clodagy-ready"]
    # Only the isolated test bin contains the fixture CLI.
    os.environ["PATH"] = str(home / "bin")
    os.execl("/bin/sh", "sh", "-c", args[-1])


class Machines(ProjectFlow):
    def seed_workspace(self):
        if self.options.room:
            TeamChat.seed_workspace(self)
        else:
            super().seed_workspace()
        self.remote = self.home / "Projeto remoto"
        self.remote.mkdir()
        (self.remote / "SKILL.md").write_text("# Local de teste\n", encoding="utf8")
        for tool in ("ssh", "codex"):
            path = self.bins / tool
            path.unlink(missing_ok=True)
            path.symlink_to(Path(__file__).resolve())
        data = self.read()
        self.machine = dict(host=HOST, directory=str(self.remote), family="codex",
                            skill=str(self.remote / "SKILL.md"))
        project = data["projects"][0]
        if self.options.claude:
            (self.bins / "claude").symlink_to(Path(__file__).resolve())
            self.machine["family"] = "claude"
            data["teams"][0]["steps"][0]["agent"] = "claude"
            project["team_run"]["plan"][0]["agent"] = "claude"
        if self.options.mixed:
            plan = [dict(role="Pesquisa", agent="codex", instruction="Verifique os requisitos.", after=[]),
                    dict(role="Entrega", agent="codex", instruction="Apresente o resultado.", after=[0])]
            project["team_run"].update(plan=plan, steps=[
                dict(role=step["role"], after=step["after"], state="Done", executor="Codex CLI")
                for step in plan])
        project["machines"] = [] if self.options.register else [self.machine]
        self.cfg.write_text(json.dumps(data, ensure_ascii=False), encoding="utf8")

    def stable_button(self, locate):
        # An egui dialog may recenter after measuring its content. Do not click
        # coordinates from the first layout pass, even on a busy machine.
        previous = None

        def settled():
            nonlocal previous
            current = locate()
            result = current if current == previous else None
            previous = current
            return result

        return wait(settled, 6)

    def remove_button(self):
        from PIL import ImageGrab

        # The edges of the enabled "Remover" button in the dark test profile.
        row = ImageGrab.grab(bbox=(486, 282, 558, 283), xdisplay=self.display).convert("RGB")
        if all(row.getpixel((x, 0)) == (33, 36, 43) for x in (0, 71)):
            return 527, 282

    def calls(self):
        log = self.home / "ssh.jsonl"
        return [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []

    def run(self):
        return self.read()["projects"][0].get("team_run", {})


def validate_register(gui):
    gui.key("ctrl+alt+e")
    gui.click(695, 74)
    gui.capture("cadastro")
    for y, value in [(383, HOST), (402, str(gui.remote)), (511, str(gui.remote / "SKILL.md"))]:
        gui.click(455, y)
        gui.type(value)
    gui.capture("preenchido")
    gui.click(*wait(lambda: gui.primary((280, 575, 400, 666)), 3))
    wait(lambda: gui.read()["projects"][0].get("machines"), 3)
    assert gui.read()["projects"][0]["machines"] == [dict(gui.machine, executable="")]
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.click(695, 74)
    gui.capture("cadastrado")
    assert gui.read()["projects"][0]["machines"] == [dict(gui.machine, executable="")]
    assert not gui.turns() and not gui.calls()
    print("OK | cadastro pelo desktop, sem conexão automática, persistido ao reabrir")


def validate_room(gui):
    gui.key("ctrl+alt+e")
    gui.click(395, 120)
    gui.click(154, 317)
    gui.type("Cadastro")
    gui.click(*wait(lambda: gui.primary((85, 440, 295, 860))))
    wait(gui.room)
    gui.click(392, 779)
    gui.key("ctrl+a")
    gui.type("@1 " + GOAL)
    gui.key("ctrl+Return")
    wait(lambda: gui.room().get("pending"))
    gui.capture("sala")
    assert not gui.turns() and not gui.calls()
    gui.click(449, 263)
    gui.click(332, 335)
    gui.capture("sala-pendente")
    assert not gui.primary((245, 580, 462, 865))
    gui.click(271, 372)
    gui.capture("sala-aprovada")
    gui.click(*wait(lambda: gui.primary((245, 580, 462, 865)), 3))
    wait(lambda: gui.states() == ["Done"], 6)
    assert gui.room()["run"]["info"]["distributed"]
    assert len(gui.calls()) == 1 and len(gui.turns()) == 1
    assert gui.turns()[0]["cwd"] == str(gui.remote)
    assert GOAL in str(gui.turns()[0])
    gui.capture("sala-concluida")
    print("OK | sala com aprovação explícita e uma etapa SSH")


def validate(gui):
    gui.key("ctrl+alt+e")
    gui.capture("inicio")
    if not gui.options.mixed:
        gui.selected(0)
    gui.click(695, 74)
    gui.click(480 if gui.options.claude else 443, 284)
    gui.click(455, 625)
    wait(gui.calls, 3)
    gui.capture("maquinas")
    assert not gui.turns()
    gui.key("Escape")
    gui.click(730, 115)
    gui.type(GOAL)
    gui.capture("objetivo")
    gui.click(*wait(lambda: gui.primary((90, 305, 252, 365))))
    gui.capture("revisao")
    gui.click(285, 232)
    gui.capture("escolha")
    gui.click(161, 306)
    gui.capture("pendente")
    assert not gui.primary((86, 455, 234, 800))
    gui.click(115, 360 if not gui.options.mixed else 368)
    if gui.options.mixed:
        gui.click(97, 703)
    gui.capture("confirmado")
    assert not gui.turns() and len(gui.calls()) == 1
    if gui.options.failure:
        (gui.home / "unavailable").touch()
    gui.click(*wait(lambda: gui.primary((86, 455, 234, 800))))
    wait(lambda: len(gui.calls()) >= 2, 6)
    wait(lambda: gui.run()["goal"] == GOAL and gui.run()["steps"][0]["state"] in ("Done", "Failed", "Blocked"), 6)
    gui.capture("execucao")
    assert gui.run()["info"]["distributed"] and HOST in gui.run()["steps"][0]["executor"]
    if gui.options.mixed:
        wait(lambda: gui.run()["steps"][1]["state"] == "Done", 5)
        assert [turn["cwd"] for turn in gui.turns()] == [str(gui.remote), str(gui.home / "Projeto")]
        assert len(gui.calls()) == 2
        assert gui.run()["share"] and "Conferi o cadastro no notebook" in str(gui.turns()[1])
        gui.capture("mista")
        print("OK | pesquisa por SSH, entrega local e ordem de dependência")
        return
    if gui.options.failure:
        assert not gui.turns() and len(gui.calls()) == 2 and gui.run()["steps"][0]["state"] != "Done"
        assert "SSH" in gui.run()["steps"][0]["error"]
        print("OK | SSH indisponível sem reenvio local")
        return
    assert len(gui.turns()) == 1 and gui.turns()[0]["cwd"] == str(gui.remote)
    assert str(gui.remote / "SKILL.md") in str(gui.turns()[0])
    assert str(gui.home / ".agents") not in str(gui.turns()[0])
    gui.click(286, 185)
    gui.capture("conversa")
    gui.click(390, 767)
    gui.type("Resuma o resultado")
    gui.key("ctrl+Return")
    wait(lambda: len(gui.turns()) == 2, 5)
    assert gui.turns()[1]["cwd"] == str(gui.remote)
    if gui.options.claude:
        assert gui.read()["projects"][0]["sessions"]["3"]["chat"]["native_session"] == SESSION
    else:
        assert gui.turns()[1]["params"]["threadId"] == gui.turns()[0]["params"]["threadId"]
    assert len(gui.calls()) == 2
    def saved():
        return gui.read()["projects"][0]["sessions"]["3"]["chat"]
    wait(lambda: len(saved()["messages"]) == 4 and saved().get("outcome") == "Completed")
    assert saved()["machine"]["host"] == HOST and saved()["memory_paused"]
    gui.capture("continuacao")
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.selected(0)
    assert len(gui.calls()) == 2
    gui.click(390, 767)
    gui.type("Confira novamente")
    gui.key("ctrl+Return")
    wait(lambda: len(gui.turns()) == 3)
    assert gui.turns()[2]["cwd"] == str(gui.remote) and len(gui.calls()) == 3
    if gui.options.claude:
        args = gui.turns()[2]["args"]
        assert args[args.index("--resume")+1] == SESSION
    else:
        assert gui.turns()[2]["params"]["threadId"] == gui.turns()[0]["params"]["threadId"]
    wait(lambda: len(saved()["messages"]) == 6 and saved().get("outcome") == "Completed")
    assert len(gui.read()["projects"][0]["sessions"]) == 3
    gui.click(730, 115)
    gui.type("Nova rodada")
    wait(lambda: gui.primary((90, 305, 252, 365)))
    gui.key("Escape")
    assert len(gui.calls()) == 3
    if not gui.options.claude:
        gui.click(692, 75)
        gui.click(*gui.stable_button(gui.remove_button))
        confirm = gui.stable_button(
            lambda: dialog_button_position(destructive=True, display=gui.display)
        )
        gui.capture("remover")
        gui.click(*confirm)
        wait(lambda: not gui.read()["projects"][0].get("machines"))
        gui.key("Escape")
        gui.click(390, 767)
        gui.type("Destino removido")
        gui.key("ctrl+Return")
        gui.capture("bloqueado")
        assert len(gui.turns()) == len(gui.calls()) == 3 and len(saved()["messages"]) == 6
    print("OK | SSH simulado, continuação na mesma sessão antes e após reabrir")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--failure", action="store_true")
    parser.add_argument("--claude", action="store_true")
    parser.add_argument("--mixed", action="store_true")
    parser.add_argument("--room", action="store_true")
    parser.add_argument("--register", action="store_true")
    ns = parser.parse_args()
    ns.binary = ns.binary.resolve(strict=True)
    ns.project = True
    ns.light = ns.parallel = False
    ns.verdict = None
    if ns.out:
        ns.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-ssh-") as home:
        with Machines(Path(home), ns) as gui:
            try:
                if ns.register:
                    validate_register(gui)
                elif ns.room:
                    validate_room(gui)
                else:
                    validate(gui)
            except Exception:
                gui.capture("falha")
                print(gui.calls(), gui.turns(), gui.run())
                raise


if __name__ == "__main__":
    tool = Path(sys.argv[0]).name
    if tool == "ssh":
        simulated_ssh()
    elif tool == "claude":
        if "--print" in sys.argv:
            print(json.dumps(dict(type="system", subtype="init", session_id=SESSION)), flush=True)
        claude_fixture()
    elif tool == "codex":
        fixture(reply=lambda text: "Conferi o cadastro no notebook. Os requisitos foram atendidos.")
    else:
        main()
