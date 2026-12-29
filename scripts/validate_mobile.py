#!/usr/bin/python3
"""Exercise the embedded mobile UI in Chromium against a disposable Clodagy desktop."""
import argparse
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time

from validate_team_chat import PLANNING_PREFIX, ROOT, TeamChat, validate as validate_team, wait


BOARD_SECRET = "Descrição do cartão exclusiva do computador"
BOARD_TITLE = "Conferir cadastro em"


class Mobile(TeamChat):
    def seed_workspace(self):
        # Never publish the fixture, even if the host has a configured Tailscale.
        stub = self.bins / "tailscale"
        stub.write_text("#!/bin/sh\nexit 1\n")
        stub.chmod(0o700)
        self.env["CLODAGY_AI_MEMORY"] = str(self.home / "disabled")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            self.port = sock.getsockname()[1]
        self.origin = f"http://127.0.0.1:{self.port}"
        self.access_key = secrets.token_hex(16)
        link = self.config / "remote-link.json"
        link.write_text(json.dumps(dict(authority=f"desktop.example.ts.net:{self.port}",
                                        key=self.access_key, port=self.port)))
        link.chmod(0o600)
        if self.options.delegation:
            return super().seed_workspace()
        folder = self.home / "Oficina"
        folder.mkdir()
        now = int(time.time())
        goal = "Validar o formulário de cadastro antes da entrega."
        names = ["Implementação", "Revisão", "Testes", "Entrega"]
        responses = ["Ajustei a validação dos campos obrigatórios.",
                     "Conferi o formulário. O e-mail agora é obrigatório.",
                     "Os 12 testes de cadastro passaram.",
                     "Cadastro revisado e pronto para a entrega."]
        steps = [dict(role=role, agent="codex", instruction=role, after=after)
                 for role, after in zip(names, [[], [0], [0], [1, 2]])]
        team = dict(name="Entrega local", steps=steps)
        receipts = [dict(role=s["role"], after=s["after"], task=i, state="Done",
                         executor="Codex CLI · Médio") for i, s in enumerate(steps, 1)]
        card_title = f"{BOARD_TITLE} {folder}"
        run = dict(name=team["name"], goal=f"{card_title}\n\n{BOARD_SECRET}", share=False,
                   parent=10, steps=receipts, info=dict(card_title=card_title, kind="Round", location=""))
        room_team = dict(team, steps=[*steps[:3], dict(steps[3], role=f"Entrega em {folder}")])
        board = dict(cards=[
            dict(id=1, title=card_title, details=BOARD_SECRET, member=3, status="Done", last_task=4),
            dict(id=2, title="Revalidar formulário", details="", member=1, status="Doing", last_task=None),
            dict(id=3, title="Consultar homologação", details="", member=None, status="Blocked", last_task=None),
            dict(id=4, title="Preparar publicação", details="", member=2, status="Todo", last_task=None),
        ])
        posts = [dict(speaker="User", name="Você", text=goal, time=now-240),
                 dict(speaker="Coordinator", name="Coordenador", time=now-220,
                      text="Vou dividir a revisão e os testes entre dois agentes.")]
        sessions = {}
        for i, (name, answer) in enumerate(zip(names + ["Revisar relatório", "Atualizar documentação"],
                                               responses + ["Aguardando revisão.", "Falha no comando."]), 1):
            text = name + (" do cadastro" if i <= 4 else "")
            if i <= 4:
                posts.append(dict(speaker="Member", name=name, task=i, state="Done",
                                  text=answer, time=now-200+i*35))
            sessions[str(i)] = dict(name=text, agent="codex", tool="Codex CLI", needs_review=i == 5,
                                    chat=dict(agent="codex", caption="Codex CLI",
                                              outcome="Failed" if i == 6 else "Completed",
                                              messages=[dict(author="Você", text=text, sent_at=now-240),
                                                        dict(author="Codex CLI", text=answer, sent_at=now-60)]))
        sessions["10"] = dict(name=team["name"], agent="codex", tool="Codex CLI",
                              chat=dict(agent="codex", caption="Codex CLI", messages=[]),
                              team_chat=dict(team=room_team, coordinator="codex", run=run,
                                             posts=posts, board=board, draft="Rascunho do computador"))
        project = dict(dir=str(folder), sessions=sessions,
                       dock=[{"Tabs": {"ids": [int(i) for i in sessions], "selected": 0}}, 1])
        self.cfg.write_text(json.dumps(dict(version=3, current=0, next=11, selected_agent="codex",
                                            projects=[project], teams=[team])), encoding="utf-8")

    def post(self, payload, status=200, origin=None, key=None):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=8)
        try:
            conn.request("POST", "/api", json.dumps(payload),
                         {"Content-Type": "application/json", "Origin": origin or self.origin,
                          "Authorization": "Bearer " + (key or self.access_key)})
            result = conn.getresponse()
            assert result.status == status, (result.status, result.read()[:128])
            assert result.getheader("cache-control") == "no-store"
            return json.load(result)
        finally:
            conn.close()

    def release_fixture(self):
        # The desktop fixture holds the third conversation open for inspection.
        def current_chain():
            run = self.room().get("run")
            if run and len(run["steps"][0].get("consultations", [])) == 2:
                return run

        run = wait(current_chain)
        self.team = "room:" + str(run["parent"])
        self.callers = [link["caller"] for link in run["steps"][0]["consultations"]]
        for task in self.callers:
            state = self.post(dict(op="snapshot", task=task, teams=True, team=self.team))
            assert state["activeAgents"] == 1
            step = state["team"]["steps"][0]
            assert step["activity"].startswith("Apoio de Pesquisa") and step["state"] == "running", step
            assert step["taskId"] == run["steps"][0]["task"]
            reason = state["detail"]["inputBlocked"]
            assert "retorno do apoio" in reason, reason
            time.sleep(.3)  # The mobile API spaces write attempts by at least 250 ms.
            rejected = self.post(dict(op="send", task=task, text="Teste durante a consulta"), 409)
            assert rejected["error"] == reason
        assert len(self.turns()) == 3
        super().release_fixture()

    def validate(self):
        if self.options.delegation:
            validate_team(self)
            for task in self.callers:
                state = self.post(dict(op="snapshot", task=task, teams=True, team=self.team))
                assert state["detail"]["inputBlocked"] is None
                assert state["team"]["steps"][0]["taskId"] == self.callers[0]
            return
        legacy = dict(op="snapshot")
        self.post(legacy, 401, key="invalid")
        self.post(legacy, 401, origin="https://other.invalid")
        data = self.post(legacy)
        assert len(data["tasks"]) == 7 and "system" not in data and "teams" not in data, data.keys()
        summary = self.post(dict(op="snapshot", teams=True))
        assert "team" not in summary and "board" not in summary["teams"][0]
        assert summary["teams"][0]["goal"] is None
        assert BOARD_TITLE not in json.dumps(summary, ensure_ascii=False)
        data = self.post(dict(op="snapshot", teams=True, monitor=True, team="room:10"))
        assert data["system"]["memory"]["totalMiB"] > 0
        assert data["teams"][0]["progress"] == {"completed": 4, "total": 4}
        assert {"steps", "messages", "history", "board"}.isdisjoint(data["teams"][0])
        assert "history" not in data["team"]
        assert len(data["team"]["steps"]) == 4 and data["team"]["steps"][3]["dependsOn"] == [1, 2]
        assert data["team"]["goal"] == f"{BOARD_TITLE} [pasta de trabalho]"
        assert data["team"]["board"] == [
            dict(id=1, title=f"{BOARD_TITLE} [pasta de trabalho]", owner="Entrega em [pasta de trabalho]",
                 state="done", running=False),
            dict(id=2, title="Revalidar formulário", owner="Revisão", state="doing", running=False),
            dict(id=3, title="Consultar homologação", owner=None, state="blocked", running=False),
            dict(id=4, title="Preparar publicação", owner="Testes", state="todo", running=False),
        ]
        encoded = json.dumps(data, ensure_ascii=False)
        for private in [BOARD_SECRET, "Rascunho do computador", str(self.home), self.access_key]:
            assert private not in encoded
        subprocess.run(["node", str(ROOT / "scripts" / "validate_mobile.cjs")], check=True, timeout=120,
                       env={**os.environ, "CLODAGY_TEST_URL": self.origin + "/#" + self.access_key,
                            "CLODAGY_TEST_OUT": str(self.options.out or "")})
        turns = self.turns()
        assert len(turns) == 3, "Rodada iniciada sem autorização"
        for index, turn in enumerate(turns):
            text = "\n".join(i["text"] for i in turn["params"]["input"] if i["type"] == "text")
            assert text.startswith(PLANNING_PREFIX) and "Rascunho do computador" not in text
            cwd = Path(turn["cwd"])
            assert self.home in cwd.parents
            assert (cwd == self.home / "Oficina") == (index == 2), "Projeto incorreto para a sala"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--delegation", action="store_const", const="chain",
                        help="Validar a etapa ativa e o bloqueio de envio pela API móvel durante uma consulta")
    parser.set_defaults(verdict=None, parallel=False, light=False, project=False)
    options = parser.parse_args()
    options.binary = options.binary.resolve(strict=True)
    if options.out:
        options.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-mobile-") as home:
        with Mobile(Path(home), options) as gui:
            gui.validate()
    if options.delegation:
        print("API móvel OK. Apoio identificado, envios suspensos e conversas liberadas no final.")
    else:
        print("Mobile 2.0 OK. CLI simulada e nenhuma etapa liberada pelo telefone.")


if __name__ == "__main__":
    main()
