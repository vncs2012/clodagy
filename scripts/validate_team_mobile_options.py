#!/usr/bin/python3
"""Exercise a board card, answer sharing and synthesis in a mobile review."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from validate_team_board import RESEARCH, TRIAGE, BoardChat
from validate_team_chat import ROOT, SUMMARY_PREFIX, fixture, stop_process, wait
from validate_team_mobile import RemoteFixture


ROOM = "Cadastro no quadro"
CARD = "Conferir cadastro 27"
DETAILS = "Confira os campos obrigatórios no cadastro de origem."
FIRST = "A triagem encontrou os campos nome e e-mail."
SECOND = "A pesquisa confirmou os dois campos na origem."
SUMMARY = "O cadastro tem os dois campos obrigatórios conferidos."
TEAM = "room:2"


def reply(text):
    if text.startswith(SUMMARY_PREFIX):
        assert FIRST in text and SECOND in text, text
        return SUMMARY
    assert CARD in text and DETAILS in text, text
    if f"\nFunção na equipe\n{TRIAGE}\n" in text:
        return FIRST
    assert f"\nFunção na equipe\n{RESEARCH}\n" in text and FIRST in text, text
    return SECOND


class OptionsFixture(RemoteFixture, BoardChat):
    def seed_workspace(self):
        super().seed_workspace()
        workspace = self.read()
        team = workspace["teams"][0]
        team["steps"][1].update(after=[0], requires_approval=True)
        project = workspace["projects"][0]
        card = dict(id=1, title=CARD, details=DETAILS, member=1, status="Todo", last_task=None)
        project["sessions"]["2"] = dict(
            name=ROOM, agent="codex", tool="Codex CLI",
            chat=dict(agent="codex", caption="Codex CLI", messages=[]),
            team_chat=dict(team=team, coordinator="codex", board=dict(cards=[card], last_id=1)),
        )
        project["dock"] = [{"Tabs": {"ids": [2], "selected": 0}}, 2]
        workspace["next"] = 3
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")
        codex = self.bins / "codex"
        codex.unlink()
        codex.symlink_to(Path(__file__).resolve())

    def prepare_card(self):
        self.key("ctrl+alt+e")
        self.open_board()
        self.click(320, 382)  # Preparar rodada, na parte inferior do cartão.
        wait(lambda: self.room().get("pending"))
        assert self.cards()[CARD]["status"] == "Todo" and not self.turns()
        self.capture("01-cartao-preparado")

    def set_options(self):
        _, start_y = wait(self.start_action)
        self.click(256, start_y - 122)  # Compartilhar respostas.
        self.click(256, start_y - 102)  # Enviar resultados para uma síntese.
        self.capture("02-opcoes-no-computador")

        def plan_options():
            response = self.post(dict(op="snapshot", teams=True, team=TEAM))
            return next((item for item in response["team"]["actions"] if item["kind"] == "plan"
                         and item["share"] and item["summarize"]), None)

        plan = wait(plan_options, seconds=7)
        assert plan["card"] == {"title": CARD} and not self.turns(), plan
        (self.home / "opcoes-verificadas").touch()

    def browser_validate(self):
        env = dict(self.env, PATH=os.environ["PATH"], CLODAGY_TEST_URL=self.origin + "/#" + self.access_key,
                   CLODAGY_TEST_HOME=str(self.home), CLODAGY_TEST_OUT=str(self.options.out or ""),
                   CLODAGY_TEST_SPEC=json.dumps(dict(team=TEAM, room=ROOM, card=CARD, triage=TRIAGE,
                                                    research=RESEARCH, summary=SUMMARY), ensure_ascii=False),
                   PLAYWRIGHT_BROWSERS_PATH=os.environ.get("PLAYWRIGHT_BROWSERS_PATH",
                                                          str(Path.home() / ".cache/ms-playwright")))
        if "NODE_PATH" in os.environ:
            env["NODE_PATH"] = os.environ["NODE_PATH"]
        proc = subprocess.Popen(["node", str(ROOT / "scripts" / "validate_team_mobile_options.cjs")], env=env)
        try:
            def requested():
                if proc.poll() is not None:
                    raise RuntimeError(f"Chromium encerrou antes de alterar as opções: código {proc.returncode}")
                return (self.home / "alterar-opcoes").is_file()

            wait(requested, seconds=35)
            self.set_options()
            assert proc.wait(timeout=45) == 0, "A validação em Chromium falhou."
        finally:
            stop_process(proc)

    def validate(self):
        self.set_team_control(True, "preferencias-controle-ativado")
        self.prepare_card()
        self.browser_validate()

        def finished():
            room = self.room()
            if any(post["text"] == SUMMARY for post in room.get("posts", [])):
                return room

        room = wait(finished)
        run = room["run"]
        assert run["share"] and run["info"]["card_title"] == CARD
        assert [step["state"] for step in run["steps"]] == ["Done", "Done"] and run["steps"][1]["requires_approval"]
        assert any(post["text"] == f"{RESEARCH} · etapa liberada pelo celular." for post in room["posts"])
        assert self.cards()[CARD]["status"] == "Done" and not room["board"].get("active")
        assert self.cards()[CARD]["last_task"] == run["steps"][1]["task"]
        turns = self.turns()
        assert len(turns) == 3, turns
        for turn in turns:
            assert Path(turn["cwd"]) == self.home / "Projeto", turn


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, help="Pasta das capturas do computador e do celular")
    parser.set_defaults(project=True, light=False, parallel=False, verdict=None)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    if args.out:
        args.out = args.out.resolve()
        args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-team-mobile-options-") as folder:
        with OptionsFixture(Path(folder), args) as gui:
            try:
                gui.validate()
            except Exception:
                gui.capture("falha-computador")
                raise
    print("OK | cartão, compartilhamento, síntese e liberação pelo celular | 3 turnos simulados", flush=True)


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fixture(reply=reply)
    else:
        main()
