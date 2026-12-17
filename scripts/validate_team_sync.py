#!/usr/bin/python3
"""Rehearse Git file transfer with two temporary repositories and an offline SSH stand-in."""
import argparse
import json
import os
from pathlib import Path
import shlex
import sys
import tempfile

from validate_team_chat import ROOT, fixture, git, wait
from validate_team_machines import Machines, GOAL, HOST


def ssh_fixture():
    args = sys.argv[1:]
    assert args[-3:-1] == ["--", HOST]
    assert "BatchMode=yes" in args and "StrictHostKeyChecking=yes" in args
    script = args[-1]
    assert GOAL not in script and "texto local" not in script
    assert str(Path.home()) in script
    with (Path.home() / "ssh.jsonl").open("a") as log:
        log.write(json.dumps(shlex.split(script)) + "\n")
    os.execl("/bin/sh", "sh", "-c", script)


def agent(text):
    d = Path.cwd()
    assert d.parent == Path.home() and d.name.startswith(".clodagy-")
    if GOAL in text:
        assert (d / "cadastro.txt").read_text() == "texto local\n"
        assert (d / "registrado.txt").read_text() == "novo local\n"
        assert not (d / "privado.txt").exists() and not (d / ".env").exists()
        (d / "cadastro.txt").write_text("texto do agente\n")
        (d / "resultado.txt").write_text("resultado da etapa\n")
        git(d, "add", "--", "resultado.txt")
        (d / "privado.txt").write_text("apenas na máquina de teste\n")
        return "Conferi o cadastro e preparei o resultado."
    assert (d / "cadastro.txt").read_text() == "texto do agente\n"
    return "A cópia da etapa continua aqui."


class Sync(Machines):
    def seed_workspace(self):
        super().seed_workspace()
        self.env["GIT_CONFIG_NOSYSTEM"] = "1"
        for tool in ("ssh", "codex"):
            path = self.bins / tool
            path.unlink()
            path.symlink_to(Path(__file__).resolve())
        self.project = self.home / "Projeto"
        self.file = self.project / "cadastro.txt"
        self.file.write_text("base\n")
        (self.project / ".gitignore").write_text(".env\n")
        git(self.project, "init", "-q", env=self.env)
        git(self.project, "add", ".", env=self.env)
        git(self.project, "-c", "user.name=Teste", "-c", "user.email=teste@example.test",
            "commit", "-qm", "Base", env=self.env)
        if self.options.scenario != "missing":
            git(self.remote, "init", "-q", env=self.env)
            git(self.remote, "fetch", "-q", str(self.project), "HEAD", env=self.env)
            git(self.remote, "checkout", "-q", "--detach", "FETCH_HEAD", env=self.env)
            (self.remote / "cadastro.txt").write_text("edição remota anterior\n")
        self.file.write_text("texto local\n")
        (self.project / "registrado.txt").write_text("novo local\n")
        git(self.project, "add", "registrado.txt", env=self.env)
        (self.project / "privado.txt").write_text("não rastreado\n")
        (self.project / ".env").write_text("ignorado\n")
        self.index = git(self.project, "write-tree", env=self.env)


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
    gui.click(449, 263)
    gui.click(332, 335)
    gui.capture("sala-destino")
    gui.click(600, 263)
    gui.capture("sala-previa")
    assert not gui.calls() and not gui.turns()
    gui.click(270, 640)
    gui.x("mousemove", 690, 763, "click", "--repeat", 8, 5)
    gui.capture("sala-confirmada")
    gui.click(*wait(lambda: gui.primary((242, 440, 460, 862)), 4))
    wait(lambda: gui.states() == ["Done"], 9)
    assert not gui.room()["run"]["steps"][0].get("auto_checkpoint")
    assert len(gui.turns()) == 1 and Path(gui.turns()[0]["cwd"]).name.startswith(".clodagy-")
    assert gui.file.read_text() == "texto local\n"
    gui.click(686, 75)
    gui.capture("sala-arquivos")
    gui.click(351, 276)
    gui.click(310, 506)
    wait(lambda: gui.primary((195, 485, 440, 818)), 6)
    gui.capture("sala-revisao")
    gui.key("Escape")
    assert gui.file.read_text() == "texto local\n" and not (gui.project / "resultado.txt").exists()
    print("OK | cópia Git em sala, sem checkpoint na pasta local")


def validate(gui):
    gui.key("ctrl+alt+e")
    gui.selected(0)
    gui.click(730, 115)
    gui.type(GOAL)
    gui.click(*wait(lambda: gui.primary((90, 305, 252, 365))))
    gui.click(285, 232)
    gui.click(161, 306)
    gui.capture("destino")
    gui.click(498, 232)
    gui.capture("previa")
    assert not gui.calls() and not gui.turns()
    gui.click(111, 598)
    if gui.options.scenario == "stale":
        gui.file.write_text("edição posterior à prévia\n")
    gui.x("mousemove", 562, 771, "click", "--repeat", 6, 5)
    gui.capture("confirmado")
    gui.click(*wait(lambda: gui.primary((86, 510, 234, 872)), 4))
    wait(lambda: gui.run()["goal"] == GOAL and gui.run()["steps"][0]["state"] in ("Done", "Failed", "Blocked"), 9)
    gui.capture("execucao")
    step = gui.run()["steps"][0]
    if gui.options.scenario in ("missing", "stale"):
        assert not gui.turns() and step["state"] == "Failed"
        assert len(gui.calls()) == (0 if gui.options.scenario == "stale" else 1)
        print("OK | envio bloqueado", gui.options.scenario)
        return
    assert step["state"] == "Done" and len(gui.turns()) == 1
    assert gui.file.read_text() == "texto local\n"
    assert (gui.remote / "cadastro.txt").read_text() == "edição remota anterior\n"
    copy = Path(gui.turns()[0]["cwd"])
    assert copy.name.startswith(".clodagy-") and copy.parent == gui.home
    assert (copy / "resultado.txt").exists()
    gui.click(286, 185)
    gui.capture("retorno")
    gui.click(420, 819)
    gui.capture("consulta")
    gui.click(309, 506)
    button = gui.stable_button(lambda: gui.primary((195, 485, 440, 818)))
    gui.capture("mudancas")
    assert gui.file.read_text() == "texto local\n"
    assert not (gui.project / "resultado.txt").exists()
    if gui.options.scenario == "conflict":
        gui.file.write_text("edição feita depois da consulta\n")
    else:
        (copy / "resultado.txt").write_text("alteração remota posterior à prévia\n")
    gui.click(*button)
    if gui.options.scenario == "conflict":
        wait(lambda: not gui.primary((195, 485, 440, 818)))
        gui.capture("conflito")
        assert gui.file.read_text() == "edição feita depois da consulta\n"
        assert not (gui.project / "resultado.txt").exists()
        print("OK | conflito preserva arquivos e bloqueia o patch inteiro")
        return
    wait(lambda: gui.file.read_text() == "texto do agente\n", 6)
    assert (gui.project / "resultado.txt").read_text() == "resultado da etapa\n"
    assert (gui.project / "privado.txt").read_text() == "não rastreado\n"
    assert (gui.remote / "cadastro.txt").read_text() == "edição remota anterior\n"
    assert gui.index == git(gui.project, "write-tree", env=gui.env)
    gui.capture("aplicado")
    gui.key("Escape")
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.selected(0)
    gui.click(393, 766)
    gui.type("Continuar na mesma copia")
    gui.key("ctrl+Return")
    wait(lambda: len(gui.turns()) == 2, 8)
    assert Path(gui.turns()[1]["cwd"]) == copy
    assert gui.turns()[0]["params"]["threadId"] == gui.turns()[1]["params"]["threadId"]
    assert (copy / "resultado.txt").read_text() == "alteração remota posterior à prévia\n"
    assert len(list(gui.home.glob(".clodagy-*"))) == 1
    gui.capture("continuacao")
    print("OK | envio, cópia isolada, retorno revisado, índice preservado e continuação")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--scenario", choices=("standard", "missing", "stale", "conflict", "room"), default="standard")
    ns = parser.parse_args()
    ns.binary = ns.binary.resolve(strict=True)
    ns.project = True
    ns.light = ns.parallel = ns.mixed = ns.claude = ns.room = ns.register = False
    ns.room = ns.scenario == "room"
    ns.verdict = None
    if ns.out:
        ns.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-sync-") as home:
        with Sync(Path(home), ns) as gui:
            try:
                if ns.room:
                    validate_room(gui)
                else:
                    validate(gui)
            except Exception:
                gui.capture("falha")
                print(gui.run(), gui.calls(), gui.turns())
                raise


if __name__ == "__main__":
    tool = Path(sys.argv[0]).name
    if tool == "ssh":
        ssh_fixture()
    elif tool == "codex":
        fixture(reply=agent)
    else:
        main()
