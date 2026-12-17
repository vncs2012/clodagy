#!/usr/bin/python3
"""Exercise advanced mobile team reviews with an isolated desktop and fake Codex."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from validate_team_chat import ROOT, TeamChat, fixture, stop_process, wait
from validate_team_mobile import RemoteFixture


SKILL = "seu-bugnaldo"
NATIVE_TEMPLATE = "seu-bugnaldo · Fluxo completo"
NATIVE_ROLE = "Orquestração pela skill"
NATIVE_GOAL = "Conferir os critérios do cadastro de exemplo."
NATIVE_ROOM = "Revisão do cadastro com skill"
MODEL_TEMPLATE = "Equipe com modelo explícito"
MODEL_ROLE = "Conferência de cadastro"
MODEL_GOAL = "Revisar os campos obrigatórios do formulário."
MODEL_ROOM = "Revisão com modelo explícito"
DISCARD_ROOM = "Segunda sala com skill"
ROUTE = "Analisar cadastro"
STAGES = ["Conferir requisitos", "Registrar a conferência"]
PRIVATE_MARKER = "INSTRUCAO_LOCAL_227"
REFERENCE = "references/roteiro-interno.md"
RESULT = "O cadastro de exemplo está de acordo com os critérios."


def simulated_reply(text):
    if NATIVE_GOAL in text:
        assert "Execução da skill local seu-bugnaldo" in text, text
        assert all(stage in text for stage in STAGES), text
    else:
        assert MODEL_GOAL in text and MODEL_ROLE in text, text
    return RESULT


class AdvancedFixture(RemoteFixture, TeamChat):
    def seed_workspace(self):
        super().seed_workspace()
        fake = self.bins / "codex"
        fake.unlink()
        fake.symlink_to(Path(__file__).resolve())
        folder = self.home / ".agents" / "skills" / SKILL
        guide = folder / REFERENCE
        guide.parent.mkdir(parents=True)
        guide.write_text(f"1. **{STAGES[0]}**. Leia os critérios.\n"
                         f"2. **{STAGES[1]}**. Descreva o resultado.\n", encoding="utf-8")
        self.entry = folder / "SKILL.md"
        self.entry.write_text(f"""---
name: {SKILL}
description: Skill sintética para validar cadastro.
---
# Revisão de cadastro

{PRIVATE_MARKER}: inspecione internamente o registro original.

| Pedido | Consultar antes de executar | Encerrar quando |
| --- | --- | --- |
| {ROUTE} | [Roteiro local]({REFERENCE}) | O resultado estiver registrado. |
""", encoding="utf-8")
        workspace = self.read()
        workspace["teams"] = [
            dict(name=NATIVE_TEMPLATE, skill_path=str(self.entry), pipeline_goal="{{objetivo}}", steps=[
                dict(role=NATIVE_ROLE, instruction="Siga o fluxo local para conferir o cadastro.",
                     agent="codex", skill_entry=str(self.entry), after=[])]),
            dict(name=MODEL_TEMPLATE, steps=[dict(
                role=MODEL_ROLE, instruction="Confira os campos obrigatórios.", agent="codex",
                model=dict(id="fixture", name="Modelo simulado"), effort="xhigh", after=[])]),
        ]
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")

    def mutate_skill(self):
        assert not self.turns(), "A CLI recebeu a rodada antes da aprovação."
        # Alter the SKILL.md bytes while keeping every route and stage title intact.
        document = self.entry.read_text(encoding="utf-8")
        replacement = self.entry.with_suffix(".new")
        replacement.write_text(document.replace("registro original", "registro atualizado"), encoding="utf-8")
        replacement.replace(self.entry)
        (self.home / "skill-alterada").touch()

    def browser_validate(self):
        spec = {"skill": SKILL, "nativeTemplate": NATIVE_TEMPLATE, "nativeRole": NATIVE_ROLE,
                "nativeGoal": NATIVE_GOAL, "nativeRoom": NATIVE_ROOM, "discardRoom": DISCARD_ROOM,
                "modelTemplate": MODEL_TEMPLATE, "modelRole": MODEL_ROLE, "modelGoal": MODEL_GOAL,
                "modelRoom": MODEL_ROOM, "routes": [dict(title=ROUTE, stages=STAGES)],
                "private": [str(self.home), PRIVATE_MARKER, REFERENCE], "result": RESULT}
        env = dict(self.env, PATH=os.environ["PATH"], CLODAGY_TEST_URL=self.origin + "/#" + self.access_key,
                   CLODAGY_TEST_HOME=str(self.home), CLODAGY_TEST_OUT=str(self.options.out or ""),
                   CLODAGY_TEST_SPEC=json.dumps(spec, ensure_ascii=False),
                   PLAYWRIGHT_BROWSERS_PATH=os.environ.get("PLAYWRIGHT_BROWSERS_PATH",
                                                          str(Path.home() / ".cache/ms-playwright")))
        if "NODE_PATH" in os.environ:
            env["NODE_PATH"] = os.environ["NODE_PATH"]
        proc = subprocess.Popen(["node", str(ROOT / "scripts" / "validate_team_mobile_advanced.cjs")], env=env)
        try:
            for filename, callback in [
                ("enable-team-control", lambda: self.set_team_control(True, "preferencias-controle-ativado")),
                ("alterar-skill", self.mutate_skill),
            ]:
                def requested():
                    if proc.poll() is not None:
                        raise RuntimeError(f"Chromium encerrou antes de {filename}: código {proc.returncode}")
                    return (self.home / filename).is_file()

                wait(requested, seconds=35)
                callback()
            assert proc.wait(timeout=60) == 0, "A validação em Chromium falhou."
        finally:
            stop_process(proc)

    def validate(self):
        self.browser_validate()

        def rooms():
            data = {task["name"]: task["team_chat"] for project in self.read()["projects"]
                    for task in project["sessions"].values() if task.get("team_chat")}
            if len(data) == 3 and not data[DISCARD_ROOM].get("pending") and all(
                (run := data[name].get("run")) and run["steps"][0]["state"] == "Done"
                for name in (NATIVE_ROOM, MODEL_ROOM)
            ):
                return data

        saved = wait(rooms)
        assert set(saved) == {NATIVE_ROOM, DISCARD_ROOM, MODEL_ROOM}, saved.keys()
        assert not saved[DISCARD_ROOM].get("pending") and not saved[DISCARD_ROOM].get("run")
        for name in (NATIVE_ROOM, MODEL_ROOM):
            step, = saved[name]["run"]["steps"]
            assert step["state"] == "Done" and step["task"], step
        native, model = self.turns()  # No turn for reviewing, returning, staling or discarding.
        for turn, goal in ((native, NATIVE_GOAL), (model, MODEL_GOAL)):
            prompt = "\n".join(item["text"] for item in turn["params"]["input"] if item["type"] == "text")
            assert goal in prompt, prompt
            assert Path(turn["cwd"]) == self.home / "Projeto", turn
        assert any(str(self.entry) in item.get("text", "") for item in native["params"]["input"]), native
        assert model["params"]["model"] == "fixture" and model["params"]["effort"] == "xhigh", model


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
    with tempfile.TemporaryDirectory(prefix="clodagy-team-mobile-advanced-") as folder:
        with AdvancedFixture(Path(folder), args) as gui:
            try:
                gui.validate()
            except Exception:
                gui.capture("falha-computador")
                raise
    print("OK | aprovação de skill nativa e modelo explícito pelo celular | 2 turnos simulados", flush=True)


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fixture(reply=simulated_reply, efforts=("medium", "xhigh"))
    else:
        main()
