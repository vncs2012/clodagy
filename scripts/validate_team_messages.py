#!/usr/bin/python3
"""Validate messages between Clodagy rooms in Xvfb with a simulated Codex."""
import argparse
import http.client
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from urllib.parse import urlsplit

from validate_team_board import BoardChat
from validate_team_chat import ROOT, TeamChat, fixture, wait


SOURCE, DESTINATION, OUTSIDE = 1, 2, 3
NAMES = {SOURCE: "Atendimento", DESTINATION: "Atendimento", OUTSIDE: "Outro projeto"}
POSTS = {room: f"Registro da conversa {room}." for room in NAMES}
COMMENTS = {room: f"Comentário do convidado {room}." for room in NAMES}
GUEST_COMMENT = "A pessoa convidada confirmou a reunião."
DRAFT = "Rascunho da conversa: decisão às 14h."
OUTGOING = "@todos Atenção à atualização em São Luís.\nConfiram o relatório de amanhã."
REPLY = "@todos Recebido. Revisão concluída em João Pessoa."
# Exclui Nova conversa de equipe, acima do formulário de envio.
SEND_AREA = (245, 390, 560, 535)


def simulated_codex():
    if "app-server" in sys.argv[1:]:
        with (Path(os.environ["HOME"]) / "cli-starts.jsonl").open("a", encoding="utf-8") as log:
            log.write(json.dumps(sys.argv[1:]) + "\n")
    fixture(reply=lambda _: "Turno inesperado durante a validação de mensagens.")


class MessagesChat(TeamChat):
    primary = BoardChat.primary

    def seed_workspace(self):
        super().seed_workspace()
        workspace = self.read()
        project = workspace["projects"][0]
        other = self.home / "Projeto externo"
        other.mkdir()
        team = workspace["teams"][0]

        def session(room):
            return dict(name=NAMES[room], agent="codex", tool="Codex CLI",
                        chat=dict(agent="codex", caption="Codex CLI", messages=[]),
                        team_chat=dict(team=team, coordinator="codex",
                                       posts=[dict(speaker="User", name="Você", text=POSTS[room])],
                                       discussion=[dict(author="Ana", owner=False, text=COMMENTS[room])]))

        project.update(sessions={str(room): session(room) for room in (SOURCE, DESTINATION)},
                       dock=[{"Tabs": {"ids": [SOURCE, DESTINATION], "selected": 0}}, SOURCE])
        workspace["projects"].append(dict(dir=str(other), sessions={str(OUTSIDE): session(OUTSIDE)},
                                          dock=[{"Tabs": {"ids": [OUTSIDE], "selected": 0}}, OUTSIDE]))
        workspace["next"] = OUTSIDE + 1
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")
        codex = self.bins / "codex"
        codex.unlink()
        codex.symlink_to(Path(__file__).resolve())
        tailscale = self.bins / "tailscale"
        tailscale.write_text("#!/bin/sh\nexit 1\n", encoding="utf-8")
        tailscale.chmod(0o700)

    def paste(self, content):
        clipboard = shutil.which("xclip")
        if not clipboard:
            raise SystemExit("Instale xclip para validar o texto com acentos e quebras de linha.")
        subprocess.run([clipboard, "-selection", "clipboard"], env=self.env, text=True,
                       input=content, check=True, timeout=4)
        self.key("ctrl+v")

    def team_rooms(self):
        return {int(room): record["team_chat"] for project in self.read()["projects"]
                for room, record in project["sessions"].items() if record.get("team_chat")}

    def entries(self, room):
        return self.team_rooms()[room].get("mailbox", {}).get("entries", [])

    def cli_starts(self):
        log = self.home / "cli-starts.jsonl"
        return log.read_text(encoding="utf-8").splitlines() if log.exists() else []

    def clipboard(self):
        return subprocess.check_output([shutil.which("xclip"), "-selection", "clipboard", "-o"],
                                       env=self.env, timeout=4, text=True)

    def open_room(self, room):
        self.click(90, {SOURCE: 717, DESTINATION: 681, OUTSIDE: 777}[room])
        project = 1 if room == OUTSIDE else 0

        def active():
            workspace = self.read()
            return workspace["current"] == project and workspace["projects"][project]["dock"][1] == room

        wait(active)

    def guest_request(self, **payload):
        conn = http.client.HTTPConnection("127.0.0.1", self.guest.port, timeout=6)
        try:
            conn.request("POST", "/sala/api", json.dumps(payload), {
                "Content-Type": "application/json",
                "Origin": f"http://{self.guest.netloc}",
                "Authorization": "Bearer " + self.guest.fragment,
            })
            response = conn.getresponse()
            assert response.status == 200, response.status
            return json.load(response)
        finally:
            conn.close()

    def invite_guest(self):
        self.click(72, 368)  # Pessoas
        self.click(*wait(lambda: self.primary((260, 338, 580, 580))))  # Ativar acesso remoto
        self.capture("acesso")
        self.click(330, 427)
        self.type("Bruna")
        self.click(457, 496)  # Pode comentar
        self.click(*wait(lambda: self.primary((260, 515, 458, 563)), seconds=4))
        self.guest = urlsplit(self.clipboard())
        assert (self.guest.scheme, self.guest.hostname, self.guest.path) == ("http", "127.0.0.1", "/sala")
        assert self.guest.fragment and self.guest.port
        snapshot = self.guest_request(op="comment", text=GUEST_COMMENT)
        assert snapshot["guest"]["name"] == "Bruna" and snapshot["guest"]["comment"]
        assert [m["text"] for m in snapshot["comments"]] == [COMMENTS[SOURCE], GUEST_COMMENT]
        wait(lambda: len(self.team_rooms()[SOURCE]["discussion"]) == 2)
        self.capture("01-comentarios-convidados")

    def messages_tab(self, room):
        self.click(72, 404)  # Mensagens na lateral da sala.

    def set_message(self, message):
        self.click(410, 369)
        self.key("ctrl+a")
        self.paste(message)

    def send_message(self):
        self.click(*wait(lambda: self.primary(SEND_AREA), seconds=4))


def assert_entry(entry, source, destination, text, unread):
    assert (entry["from"], entry["from_name"]) == (source, NAMES[source]), entry
    assert (entry["to"], entry["to_name"]) == (destination, NAMES[destination]), entry
    assert entry["text"] == text and entry.get("unread", False) == unread, entry
    assert isinstance(entry["time"], int), entry


def assert_isolation(gui):
    rooms = gui.team_rooms()
    assert set(rooms) == set(NAMES), rooms.keys()
    assert rooms[SOURCE]["draft"] == DRAFT
    for room, state in rooms.items():
        assert [post["text"] for post in state["posts"]] == [POSTS[room]], state["posts"]
        comments = [COMMENTS[room], GUEST_COMMENT] if room == SOURCE else [COMMENTS[room]]
        assert [comment["text"] for comment in state["discussion"]] == comments, state["discussion"]
        assert not state.get("pending") and not state.get("run") and not state.get("agents"), state
    projects = gui.read()["projects"]
    assert [set(project["sessions"]) for project in projects] == [{"1", "2"}, {"3"}]
    assert all(not session["chat"]["messages"] for project in projects for session in project["sessions"].values())
    assert not gui.turns() and not gui.cli_starts(), (gui.turns(), gui.cli_starts())


def validate(gui):
    gui.key("ctrl+alt+e")
    gui.click(70, 187)  # Conversa
    gui.click(393, 775)
    gui.paste(DRAFT)
    wait(lambda: gui.team_rooms()[SOURCE].get("draft") == DRAFT)
    gui.invite_guest()

    gui.open_room(OUTSIDE)
    gui.messages_tab(OUTSIDE)
    gui.capture("02-projeto-sem-destino")
    assert not gui.primary(SEND_AREA), "Sala de outro projeto apresentou ação de envio"
    assert all(not gui.entries(room) for room in NAMES)

    gui.open_room(SOURCE)
    gui.messages_tab(SOURCE)
    gui.set_message("Tentativa sem destino")
    assert not gui.primary(SEND_AREA), "O botão aceitou uma mensagem sem destino"
    gui.click(396, 308)  # Sala de destino
    gui.capture("03-selecionar-sala-do-mesmo-projeto")
    gui.click(309, 353)  # Única outra sala deste projeto, também chamada Atendimento
    gui.set_message("   ")
    assert not gui.primary(SEND_AREA), "O botão aceitou uma mensagem em branco"
    assert all(not gui.entries(room) for room in NAMES)
    gui.set_message(OUTGOING)
    gui.send_message()

    sent = wait(lambda: gui.entries(SOURCE))
    received = gui.entries(DESTINATION)
    assert len(sent) == len(received) == 1
    assert_entry(sent[0], SOURCE, DESTINATION, OUTGOING, False)
    assert_entry(received[0], SOURCE, DESTINATION, OUTGOING, True)
    assert not gui.entries(OUTSIDE)
    gui.capture("04-envio-e-nao-lida")

    gui.open_room(DESTINATION)
    assert gui.entries(DESTINATION)[0]["unread"], "Abrir a conversa marcou a caixa como lida"
    gui.capture("05-aba-com-nao-lida")
    gui.messages_tab(DESTINATION)
    wait(lambda: not gui.entries(DESTINATION)[0].get("unread"))
    gui.capture("06-mensagem-recebida")
    gui.click(756, 350)  # Responder no histórico à direita.
    gui.paste(REPLY)
    gui.send_message()
    wait(lambda: len(gui.entries(SOURCE)) == 2)
    assert_entry(gui.entries(SOURCE)[1], DESTINATION, SOURCE, REPLY, True)
    assert_entry(gui.entries(DESTINATION)[1], DESTINATION, SOURCE, REPLY, False)
    gui.capture("07-resposta-enviada")

    snapshot = gui.guest_request(op="read")
    assert [m["text"] for m in snapshot["comments"]] == [COMMENTS[SOURCE], GUEST_COMMENT]
    assert set(snapshot) == {"title", "status", "steps", "comments", "guest"}, snapshot.keys()
    assert all(text not in json.dumps(snapshot, ensure_ascii=False) for text in (POSTS[SOURCE], DRAFT, REPLY, OUTGOING))
    assert_isolation(gui)
    persisted = {room: gui.entries(room) for room in NAMES}

    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.open_room(SOURCE)
    wait(lambda: all(gui.entries(room) == entries for room, entries in persisted.items()))
    gui.click(70, 187)  # Conversa
    gui.capture("08-conversa-e-rascunho-apos-reabrir")
    gui.click(393, 775)
    gui.key("ctrl+a")
    gui.key("ctrl+c")
    assert gui.clipboard() == DRAFT
    gui.messages_tab(SOURCE)
    wait(lambda: not gui.entries(SOURCE)[1].get("unread"))
    gui.capture("09-historico-restaurado")
    assert_isolation(gui)
    assert not gui.entries(OUTSIDE)
    print("OK | salas homônimas, escopo do projeto, resposta, não lidas, persistência, comentários isolados e 0 sessões de agente")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, help="Pasta para as capturas PNG")
    options = parser.parse_args()
    options.binary = options.binary.resolve(strict=True)
    options.project = True
    options.light = options.parallel = False
    options.verdict = None
    if options.out:
        options.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-team-messages-") as home:
        with MessagesChat(Path(home), options) as gui:
            try:
                validate(gui)
            except Exception:
                gui.capture("falha")
                raise


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        simulated_codex()
    else:
        main()
