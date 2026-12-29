#!/usr/bin/python3
"""Check per-person invitations with a saved project flow and a separate room."""
import argparse
import http.client
import json
import os
import select
from pathlib import Path
import shutil
import secrets
import socket
import subprocess
import tempfile
from urllib.parse import urlsplit

from validate_team_chat import ROOT, wait
from validate_team_workspace import ProjectFlow


class Collaboration(ProjectFlow):
    def seed_workspace(self):
        super().seed_workspace()
        stub = self.bins / "tailscale"
        stub.write_text("#!/bin/sh\nexit 1\n")
        stub.chmod(0o700)
        self.access_key = secrets.token_hex(16)
        if not self.options.manual:
            self.fixed_link()
        data = self.read()
        self.seed_room(data)

    def fixed_link(self):
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            self.port = sock.getsockname()[1]
        self.origin = f"http://127.0.0.1:{self.port}"
        link = self.config / "remote-link.json"
        link.write_text(json.dumps(dict(authority=f"desktop.example.ts.net:{self.port}",
                                        key=self.access_key, port=self.port)))
        link.chmod(0o600)

    def seed_room(self, data):
        data["projects"][0]["sessions"]["3"] = dict(
            name="Sala de atendimento", agent="codex", tool="Codex CLI",
            chat=dict(agent="codex", caption="Codex CLI", messages=[]),
            team_chat=dict(team=data["teams"][1], coordinator="codex", draft="Conteúdo privado"))
        data["next"] = 4
        self.cfg.write_text(json.dumps(data, ensure_ascii=False), encoding="utf8")

    def clipboard(self):
        url = subprocess.check_output([shutil.which("xclip"), "-selection", "clipboard", "-o"],
                                      env=self.env,
                                      timeout=4, text=True)
        if self.options.manual and not hasattr(self, "origin"):
            assert urlsplit(url).hostname == "127.0.0.1"
            self.port = urlsplit(url).port
            self.origin = f"http://127.0.0.1:{self.port}"
        assert url.startswith(self.origin + "/sala#") and self.access_key not in url
        return url

    def invite(self, name, write=False, room=False):
        dy = 13 if room else 0
        self.click(380, 414 + dy)
        self.type(name)
        if write:
            self.click(465, 483 + dy)
        self.click(*wait(lambda: self.primary((252, 420, 520, 570)), 3))
        return self.clipboard()

    def api(self, link, payload=None, status=200, route="/sala/api", origin=None):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=8)
        try:
            token = link.split("#")[-1]
            conn.request("POST", route, json.dumps(payload or dict(op="read")),
                         {"Content-Type": "application/json", "Origin": origin or self.origin,
                          "Authorization": "Bearer " + token})
            result = conn.getresponse()
            assert result.status == status, (route, result.status, status)
            assert result.getheader("cache-control") == "no-store"
            data = json.load(result)
            for private in (self.access_key, token, str(self.home), "Levantar os requisitos", "Conferi o cadastro",
                            "Conteúdo privado", "SKILL.md"):
                assert private not in json.dumps(data, ensure_ascii=False)
            return data
        finally:
            conn.close()


def browsers(gui, reader, writer):
    script = Path(__file__).with_suffix(".cjs")
    env = dict(os.environ, TEST_READER=reader, TEST_WRITER=writer, TEST_OUT=str(gui.options.out or ""))
    with subprocess.Popen(["node", script], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as node:
        def checkpoint(expected):
            assert select.select([node.stdout], [], [], 20)[0], expected
            assert node.stdout.readline().strip() == expected, expected

        try:
            checkpoint("commented")
            gui.capture("pessoas")
            gui.click(273, 750)  # Grant Ana a comment permission while both pages are open.
            gui.click(273, 858)  # Revoke only Bruno's write permission.
            node.stdin.write("changed\n")
            node.stdin.flush()
            checkpoint("permissions")
            gui.api(writer, dict(op="comment", text="fora do escopo"), 409)
            gui.capture("permissoes")
            gui.click(440, 781)
            node.stdin.write("revoked\n")
            node.stdin.flush()
            checkpoint("revoked")
            assert node.wait(timeout=8) == 0
        finally:
            if node.poll() is None:
                node.terminate()


def validate(gui):
    gui.key("ctrl+alt+e")
    gui.selected(0)
    gui.capture("inicial")
    gui.team_tab(686)
    if gui.options.manual:
        gui.capture("ativar")
        gui.click(*wait(lambda: gui.primary((252, 340, 580, 570)), 4))
    reader = gui.invite("Ana Silva")
    writer = gui.invite("Bruno", True)
    assert reader != writer
    gui.api(reader, dict(op="snapshot"), 401, "/api")
    gui.api(gui.access_key, status=401)
    gui.api(reader, status=401, origin="https://other.invalid")
    gui.api(reader, dict(op="comment", text="Não deve entrar"), 409)
    for payload in [dict(op="read", task=3), dict(op="comment", text="oi", name="Outro"),
                    dict(op="team_send", text="oi"), dict(op="team_decide"), dict(op="create")]:
        gui.api(writer, payload, 400)
    assert gui.api(reader)["comments"] == []
    gui.click(790, 449)
    subprocess.run([shutil.which("xclip"), "-selection", "clipboard"], env=gui.env, check=True,
                   input="Podemos revisar os critérios de aceite antes de seguir?", text=True)
    gui.key("ctrl+v")
    gui.key("ctrl+Return")
    wait(lambda: gui.api(writer)["comments"], 4)
    browsers(gui, reader, writer)
    gui.api(reader, status=401)
    flow = gui.api(writer)
    assert [m["author"] for m in flow["comments"]] == ["Responsável", "Bruno", "Ana Silva"]
    assert not flow["guest"]["comment"]
    gui.click(77, 645)  # Abrir a conversa de equipe separada no painel lateral.
    gui.team_tab(686)
    room = gui.invite("Ana Silva", True, True)
    data = gui.api(room)
    assert data["title"] == "Sala de atendimento" and not data["comments"] and len(data["steps"]) == 2
    gui.api(room, dict(op="comment", text="Somente nesta sala"))
    assert gui.api(writer)["comments"] == flow["comments"]
    gui.capture("sala")
    wait(lambda: gui.read()["projects"][0]["sessions"]["3"]["team_chat"].get("discussion"))
    gui.stop()
    gui.start()
    if gui.options.manual:
        assert not (gui.config / "remote-link.json").exists()
        with socket.socket() as sock:
            assert sock.connect_ex(("127.0.0.1", gui.port)) != 0
    else:
        gui.api(room, status=401)
        gui.api(writer, status=401)
    gui.key("ctrl+alt+e")
    gui.team_tab(686)
    gui.capture("reabertura")
    gui.width, gui.height = 750, 710
    gui.x("windowsize", gui.window, gui.width, gui.height)
    gui.capture("compacto")
    saved = gui.read()["projects"][0]
    assert saved["team_run"]["info"]["discussion"] == flow["comments"]
    chat = saved["sessions"]["3"]["team_chat"]
    assert not chat.get("posts") and chat["draft"] == "Conteúdo privado"
    assert len(chat["discussion"]) == 1 and chat["discussion"][0]["text"] == "Somente nesta sala"
    assert all(link.split("#")[1] not in gui.cfg.read_text() for link in (reader, writer, room))
    assert len(saved["sessions"]) == 3 and not gui.turns()
    print("OK | dois navegadores, permissões ao vivo, revogação, isolamento, persistência e 0 turnos")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--manual", action="store_true", help="Activate the panel from Pessoas")
    ns = parser.parse_args()
    ns.binary = ns.binary.resolve(strict=True)
    ns.project = True
    ns.light = ns.parallel = False
    ns.verdict = None
    if ns.out:
        ns.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-collaboration-") as home:
        with Collaboration(Path(home), ns) as gui:
            try:
                validate(gui)
            except Exception:
                gui.capture("falha")
                raise


if __name__ == "__main__":
    main()
