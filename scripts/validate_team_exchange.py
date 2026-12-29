#!/usr/bin/python3
"""Valida a troca local de equipes no Xvfb, com perfil e CLI simulados."""
import argparse
import json
import os
from pathlib import Path
import tempfile

from validate_navigation import project
from validate_team_chat import ROOT, wait
from validate_team_editor import EditorChat


TEAM = "Oficina compartilhada"
GOAL = "Confira o cadastro de {{publico}}."
RULES = "Preserve o documento de origem."
CRITERIA = "Registre os campos conferidos."
DIAGRAM = [[180, 320], [700, 460]]
SOURCE_SKILL = "/home/origem/.agents/skills/cadastro/SKILL.md"
NAMED = "profile:home:codex:oficina"


def dump(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False), encoding="utf-8")


class ExchangeChat(EditorChat):
    def seed_workspace(self):
        self.project_path = self.home / "Projeto"
        workspace_project = project(self.home, self.project_path.name, 1, "Revisão de cadastro")
        # This profile hint exists only in the exported description.
        profile = self.home / ".codex-oficina"
        profile.mkdir()
        (profile / "config.toml").write_text('model = "local-profile-secret"\n', encoding="utf-8")
        self.original = dict(
            name=TEAM, pipeline_goal=GOAL, constraints=RULES, criteria=CRITERIA,
            diagram=DIAGRAM, skill_path=SOURCE_SKILL,
            steps=[
                dict(role="Preparar", agent="codex", instruction="Leia as regras.", after=[]),
                dict(role="Atestar", agent=NAMED, instruction="Confira os campos.", after=[0],
                     model=dict(id="fixture", name="Rótulo local privado"), effort="medium",
                     requires_approval=True, requires_verdict=True, omit_dependency_results=True),
            ],
        )
        dump(self.cfg, dict(
            version=3, current=0, next=2, light=self.options.light, selected_agent="codex",
            projects=[workspace_project], teams=[self.original],
        ))

    def open_exchange(self):
        self.click(656, 94)  # Mais
        self.click(685, 125)  # Compartilhar equipe

    def replace_path(self, position, path):
        self.click(*position)
        self.key("ctrl+a")
        self.type(str(path))

    def assert_no_execution(self):
        workspace = self.read()
        project_data = workspace["projects"][0]
        assert not self.turns(), "A troca disparou uma rodada da CLI simulada."
        assert project_data.get("team_run") is None and not project_data.get("team_history"), project_data
        assert list(project_data["sessions"]) == ["1"], project_data["sessions"]


def validate_export(gui):
    path = gui.home / "equipe-exportada.json"
    gui.key("ctrl+alt+e")
    gui.click(290, 76)  # Biblioteca
    gui.open_exchange()
    gui.capture("01-previsao-exportacao")
    gui.replace_path((375, 514), path)

    gui.click(145, 580)
    assert not path.exists(), "O aviso de revisão ainda deve ser confirmado."
    gui.click(97, 548)
    gui.click(*wait(lambda: gui.primary((91, 557, 475, 608))))
    content = wait(lambda: path.read_bytes() if path.is_file() else None)
    package = json.loads(content)
    assert package["format"] == "clodagy-team" and package["version"] == 1, package
    data = package["team"]
    assert data["name"] == TEAM and data["pipeline_goal"] == GOAL, data
    assert data["constraints"] == RULES and data["criteria"] == CRITERIA, data
    assert data["diagram"] == DIAGRAM, data
    assert data["steps"][1]["profile"] == {"family": "codex", "name": "oficina"}, data
    assert data["steps"][1]["model"] == "fixture" and data["steps"][1]["effort"] == "medium", data
    for private in (SOURCE_SKILL, str(gui.project_path), NAMED, "Rótulo local privado",
                    "skill_path", "local-profile-secret", "team_run", "team_history", "approved"):
        assert private.encode() not in content, (private, content)

    existing = gui.home / "equipe-existente.json"
    existing.write_bytes(b"conteudo anterior")
    gui.open_exchange()
    gui.replace_path((375, 514), existing)
    gui.click(97, 548)
    gui.click(*wait(lambda: gui.primary((91, 557, 475, 608))))
    assert existing.read_bytes() == b"conteudo anterior", "A exportação alterou um arquivo existente."
    wait(gui.error_visible)
    gui.capture("02-destino-existente")
    gui.key("Escape")
    assert len(gui.read()["teams"]) == 1
    gui.assert_no_execution()
    return path


def validate_import(gui, path):
    invalid = gui.home / "equipe-invalida.json"
    invalid.write_text('{"format":"clodagy-team","version":9000}', encoding="utf-8")
    # Reopen the workspace on a second launch without the sender's named profile.
    gui.stop()
    (gui.home / ".codex-oficina" / "config.toml").unlink()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.click(290, 76)  # Biblioteca
    gui.open_exchange()
    gui.click(269, 135)
    gui.replace_path((355, 229), invalid)
    gui.key("Return")
    wait(gui.error_visible)
    gui.capture("03-versao-incompativel")
    assert len(gui.read()["teams"]) == 1

    gui.replace_path((355, 229), path)
    gui.key("Return")
    gui.capture("04-perfil-a-mapear")
    assert len(gui.read()["teams"]) == 1
    gui.click(147, 695)
    assert len(gui.read()["teams"]) == 1, "Etapa sem perfil local permite salvar."
    gui.click(250, 598)
    gui.click(241, 633)
    gui.capture("05-perfil-mapeado")
    apply = wait(lambda: gui.primary((92, 636, 520, 716)))
    gui.click(*apply)

    teams = wait(lambda: teams if len(teams := gui.read()["teams"]) == 2 else None)
    original, copy = teams
    assert original["name"] == TEAM and original["skill_path"] == SOURCE_SKILL, original
    assert original["steps"][1]["agent"] == NAMED, original
    assert copy["name"] == f"{TEAM} (2)" and "skill_path" not in copy, copy
    assert copy["diagram"] == DIAGRAM and copy["pipeline_goal"] == GOAL, copy
    assert copy["criteria"] == CRITERIA and copy["constraints"] == RULES, copy
    assert [step["agent"] for step in copy["steps"]] == ["codex", "codex"], copy
    assert [step["after"] for step in copy["steps"]] == [[], [0]], copy
    assert copy["steps"][1]["model"]["id"] == "fixture", copy
    assert copy["steps"][1]["effort"] == "medium", copy
    assert all(copy["steps"][1][key] for key in (
        "requires_approval", "requires_verdict", "omit_dependency_results",
    )), copy
    gui.assert_no_execution()
    gui.capture("06-copia-salva")
    gui.stop()
    gui.start()
    assert gui.read()["teams"] == teams, "A cópia ou o original mudou ao reiniciar."


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, help="Pasta das capturas")
    parser.add_argument("--theme", choices=("dark", "light", "both"), default="both")
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    if not os.access(options.binary, os.X_OK):
        parser.error(f"Binário indisponível: {options.binary}")
    if options.out is not None:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    for theme in ("dark", "light") if options.theme == "both" else (options.theme,):
        options.light = theme == "light"
        with tempfile.TemporaryDirectory(prefix=f"clodagy-team-exchange-{theme}-") as folder:
            with ExchangeChat(Path(folder), options) as gui:
                try:
                    validate_import(gui, validate_export(gui))
                except Exception:
                    gui.capture("falha-troca")
                    raise
        print(f"OK ({theme}). JSON portátil, destino preservado, versão recusada, perfil mapeado e cópia reaberta sem execução.", flush=True)


if __name__ == "__main__":
    main()
