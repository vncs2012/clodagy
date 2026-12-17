#!/usr/bin/python3
"""Validação em Xvfb dos limites de equipes e retomada explícita após cota."""
import argparse
import json
import os
from pathlib import Path
import sys
import tempfile
import time

from validate_team_chat import ROOT, TeamChat, wait
from validate_team_correction import role
from validate_team_resume import ResumeChat


def fixture():
    if "--version" in sys.argv:
        print("codex 0.0.1")
        return
    if "--help" in sys.argv:
        print("app-server  CLI simulada")
        return
    home = Path(os.environ["HOME"])
    scenario = (home / "scenario").read_text()
    thread = f"thread-{os.getpid()}"
    turn = "turn-1"

    def send(**payload):
        print(json.dumps({"jsonrpc": "2.0", **payload}), flush=True)

    def event(method, **params):
        send(method=method, params=dict(threadId=thread, turnId=turn, **params))

    for line in sys.stdin:
        frame = json.loads(line)
        key, method = frame.get("id"), frame.get("method")
        if method == "initialize":
            send(id=key, result={"protocolVersion": 1})
        elif method == "account/rateLimits/read":
            assert "released" in (home / "release").read_text()
            (home / "read").touch()
            send(id=key, result=dict(rateLimits=dict(limitId="codex", primary=dict(usedPercent=11))))
        elif method == "thread/start":
            send(id=key, result=dict(thread=dict(id=thread), model="local"))
        elif method == "turn/start":
            record = dict(cwd=os.getcwd(), params=frame["params"])
            with (home / "turns.jsonl").open("a") as log:
                log.write(json.dumps(record) + "\n")
            send(id=key, result=dict(turn=dict(id=turn, status="inProgress")))
            event("turn/started", turn=dict(id=turn, status="inProgress"))
            limit = not (home / "release").exists()
            if limit and scenario in ("low", "restart"):
                event("account/rateLimits/updated", rateLimits=dict(
                    limitId="codex", primary=dict(usedPercent=95, resetsAt=int(time.time()) + 3600)))
            event("thread/tokenUsage/updated", tokenUsage=dict(total=dict(
                inputTokens=120, cachedInputTokens=20, outputTokens=10)))
            if limit and scenario == "exhausted":
                event("turn/completed", turn=dict(
                    id=turn, status="failed", error=dict(
                        message="Cota de teste", codexErrorInfo="usageLimitExceeded")))
            else:
                event("item/completed", item=dict(id="msg", type="agentMessage", text="Cadastro verificado."))
                event("turn/completed", turn=dict(id=turn, status="completed"))
        elif key is not None:
            send(id=key, result={"data": []})


class Quota(ResumeChat):
    def seed_workspace(self):
        TeamChat.seed_workspace(self)
        self.seed_candidate(self.home / "Projeto")
        workspace = self.read()
        workspace["teams"][0]["steps"] = [
            dict(role=title, agent="codex", after=deps, instruction="Confira o cadastro.")
            for title, deps in [("Cadastro", []), ("Revisão", [0])]
        ]
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False))
        cli = self.bins / "codex"
        cli.unlink()
        cli.symlink_to(Path(__file__).resolve())
        (self.home / "scenario").write_text(self.options.scenario)

    def offer(self):
        self.start_full_round()
        self.type("@todos Validar cadastro")
        self.key("ctrl+Return")
        wait(lambda: self.room().get("pending"))

    def roles(self):
        return [role(prompt) for prompt in self.prompts()]


def validate(gui):
    case = gui.options.scenario
    gui.offer()
    gui.click(429, 272)
    gui.click(312, 268)
    gui.key("ctrl+a")
    gui.type("2")
    gui.key("Return")
    gui.capture(f"{case}-01-limites")
    gui.click(315, 701)
    wait(lambda: gui.read().get("team_limits", {}).get("concurrent") == 2)
    assert not gui.turns()
    gui.click_button("start-full")
    low = case != "exhausted"
    gui.wait_states(["Done", "Interrupted"] if low else ["Interrupted", "Blocked"])
    previous = gui.run()
    paused = previous["steps"][int(low)]
    assert paused["pause"] == ("LowQuota" if low else "Quota"), paused
    assert "95,0%" not in gui.cfg.read_text() and "usedPercent" not in gui.cfg.read_text()
    assert not previous["steps"][1]["task"]
    if case == "restart":
        gui.stop()
        gui.start()
        gui.key("ctrl+alt+e")
        gui.wait_states(["Done", "Interrupted"])
        assert gui.read()["team_limits"]["concurrent"] == 2
    gui.open_flow()
    gui.capture(f"{case}-02-pausa")
    # The running profile was observed without issuing any meter requests.
    assert gui.roles() == ["Cadastro"] and not (gui.home / "read").exists()
    gui.click(*wait(gui.resume_action))
    time.sleep(.65)
    assert not gui.confirmation()
    gui.capture(f"{case}-03-bloqueio")
    if case == "restart":
        # Readings are volatile, but a paused step still requires explicit consent.
        (gui.home / "release").write_text("released")
        gui.click(46, 145)
        gui.capture(f"{case}-04-liberacao")
    else:
        check_quota(gui, case, low)
    confirm = wait(gui.confirmation)
    assert gui.run() == previous and gui.roles() == ["Cadastro"]
    gui.capture(f"{case}-06-revisao")
    assert (gui.home / "read").exists() == (case != "restart")
    gui.click(*confirm)
    gui.wait_states(["Done"] if low else ["Done", "Done"])
    assert gui.roles() == (["Cadastro", "Revisão"] if low else ["Cadastro", "Cadastro", "Revisão"])
    info = gui.run()["info"]
    assert previous["info"]["reuse"] == []
    assert [(item["role"], item["tokens"]) for item in info["reuse"]] == (
        [("Cadastro", 130)] if low else []
    )
    budget = info["budget"]
    assert (budget["rounds"], budget["retries"], budget["tokens"]) == (2, 0, 130), budget
    assert gui.room()["history"][-1]["steps"] == previous["steps"]
    gui.capture(f"{case}-07-retomada")


def check_quota(gui, case, low):
    # Open consumption on the resume screen. A fresh reading is not an authorization.
    gui.click(342, 92)
    gui.capture(f"{case}-04-cota")
    (gui.home / "release").write_text("released")
    gui.click(773 if low else 514, 656)
    wait((gui.home / "read").exists, seconds=5)
    gui.capture(f"{case}-05-renovada")
    gui.key("Escape")


def main():
    if Path(sys.argv[0]).name == "codex":
        fixture()
        return
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--scenario", choices=["low", "exhausted", "restart"])
    options = parser.parse_args()
    options.project = True
    options.light = options.parallel = False
    options.verdict = None
    options.binary = options.binary.resolve()
    if options.out:
        options.out.mkdir(exist_ok=True, parents=True)
    for scenario in [options.scenario] if options.scenario else ["low", "exhausted", "restart"]:
        options.scenario = scenario
        with tempfile.TemporaryDirectory(prefix="clodagy-cota-") as folder:
            with Quota(Path(folder), options) as gui:
                try:
                    validate(gui)
                except Exception:
                    gui.capture(f"{scenario}-falha")
                    raise
                print(f"OK | {scenario}", flush=True)


if __name__ == "__main__":
    main()
