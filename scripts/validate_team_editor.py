#!/usr/bin/python3
"""Exercise the visual team editor in Xvfb with a disposable profile and simulated Codex."""
import argparse
from collections import defaultdict
from dataclasses import dataclass
from itertools import groupby
import json
import os
from pathlib import Path
import sys
import tempfile
import time

from PIL import ImageGrab

from validate_navigation import project
from validate_team_chat import ROOT, TeamChat, fixture, wait
from validate_team_correction import role


TEAM = "Validação da oficina"
GOAL = "Conferir um cadastro local."
ROLES = ("Triagem", "Conferência", "Entrega")
CONNECTED = [[], [0], [1]]
DISCONNECTED = [[], [0], []]
EDITED = [[], [0], [1, 0]]


def reply(prompt):
    member = role(prompt)
    if member == ROLES[0]:
        release = Path(os.environ["HOME"]) / "release-triage"
        wait(release.exists, seconds=30)
    if member not in ROLES:
        raise AssertionError(f"Papel não simulado: {member}")
    return f"Resultado local da etapa {member}."


class EditorChat(TeamChat):
    width = 1140
    height = 900
    canvas_bounds = (28, 305, 770, 715)

    def seed_workspace(self):
        steps = [
            dict(role=member, agent="codex", instruction=f"Execute a etapa {member}.", after=deps)
            for member, deps in zip(ROLES, CONNECTED)
        ]
        self.cfg.write_text(json.dumps(dict(
            version=3, current=0, next=2, light=self.options.light, selected_agent="codex",
            projects=[project(self.home, "Oficina", 1, "Conferir cadastro")],
            teams=[dict(name=TEAM, pipeline_goal=GOAL, steps=steps)],
        ), ensure_ascii=False), encoding="utf-8")
        simulated = self.bins / "codex"
        simulated.unlink()
        simulated.symlink_to(Path(__file__).resolve())

    def drag(self, start, end):
        self.x("mousemove", *start)
        time.sleep(.14)
        self.x("mousedown", 1)
        time.sleep(.16)
        for step in range(1, 7):
            point = [round(a + (b - a) * step / 6) for a, b in zip(start, end)]
            self.x("mousemove", *point)
            time.sleep(.06)
        self.x("mouseup", 1)
        time.sleep(.25)

    def team(self):
        return self.read()["teams"][0]

    def shot(self, bounds):
        return ImageGrab.grab(bbox=bounds, xdisplay=self.display).convert("RGB")

    def accent(self):
        return (0, 108, 98) if self.options.light else (118, 225, 205)

    def toggle_editor(self):
        # The switch is the first accent label in this toolbar in both modes.
        # Skill import may also use the accent, so choose the leftmost group.
        image = self.shot((0, 124, self.width, 190))
        pixels = image.load()
        accent = self.accent()
        columns = [x for x in range(image.width)
                   if any(pixels[x, y] == accent for y in range(image.height))]
        groups = []
        for column in columns:
            if not groups or column - groups[-1][-1] > 80:
                groups.append([column])
            else:
                groups[-1].append(column)
        assert groups, "O botão Editor visual/Formulário não apareceu no topo."
        leftmost = groups[0]
        ys = [y for x in leftmost for y in range(image.height) if pixels[x, y] == accent]
        self.click((leftmost[0] + leftmost[-1]) // 2, 124 + round(sum(ys) / len(ys)))

    def fit(self):
        self.click(515, 261)  # Organização
        self.click(540, 319)  # Enquadrar o fluxo

    def zoom_out(self):
        self.click(629, 265)  # −

    def save(self):
        self.click(*wait(lambda: self.primary((30, 165, self.width - 30, 235))))

    def undo(self):
        self.key("ctrl+z")

    def redo(self):
        self.key("ctrl+shift+z")

    def remove_edge(self, source, destination):
        # The midpoint of the unobstructed curve is the midpoint of its ports,
        # with the arrow ending just before the destination card.
        x, y = source.output
        self.click((x + destination.left - 5) // 2, (y + destination.center[1]) // 2)

    def error_visible(self):
        color = (132, 44, 47) if self.options.light else (233, 158, 158)
        image = self.shot((28, 212, 1100, 853))
        return any(rgb == color and count > 4 for count, rgb in image.getcolors(65536))

    def cards(self):
        left, top = self.canvas_bounds[:2]
        image = self.shot(self.canvas_bounds)
        pixels = image.load()
        fills = {(217, 242, 236), (245, 249, 251), (233, 240, 243),
                 (232, 241, 253), (249, 250, 252)} \
            if self.options.light else {
                (21, 56, 52), (21, 31, 40), (33, 45, 56), (30, 43, 61), (29, 32, 38),
            }
        rows = defaultdict(list)
        for y in range(image.height):
            start = 0
            for color, run in groupby(pixels[x, y] for x in range(image.width)):
                end = start + sum(1 for _ in run)
                if color in fills and 75 <= end - start <= 195:
                    rows[start, end].append(y)
                start = end

        candidates = []
        for (start, end), ys in rows.items():
            if len(ys) < 5 or not 30 <= ys[-1] - ys[0] <= 77:
                continue
            candidates.append((end - start, Card(left + start, top + ys[0], left + end, top + ys[-1])))
        # The widest uninterrupted row gives the sides of the rounded card.
        cards = []
        for _, candidate in sorted(candidates, key=lambda item: item[0], reverse=True):
            x, y = candidate.center
            if all(abs(x - a) > 20 or abs(y - b) > 20 for a, b in (card.center for card in cards)):
                cards.append(candidate)
        if len(cards) == 3:
            return sorted(cards, key=lambda card: card.center[0])

    def verify_saved(self, deps, positions):
        def matches():
            team = self.team()
            if team.get("diagram") == positions and [s["after"] for s in team["steps"]] == deps:
                return team
            return None

        try:
            team = wait(matches, seconds=5)
        except AssertionError as error:
            raise AssertionError(
                f"Dependências esperadas {deps}, posições {positions}. Gravado: {self.team()}"
            ) from error
        assert team["name"] == TEAM and team["pipeline_goal"] == GOAL, team
        assert [(s["role"], s["agent"]) for s in team["steps"]] == [(member, "codex") for member in ROLES]

    def capture_compact(self):
        width, height = self.width, self.height
        try:
            self.width, self.height = 850, 640
            self.x("windowsize", self.window, self.width, self.height)
            time.sleep(.4)
            self.capture("07-editor-compacto")
        finally:
            self.width, self.height = width, height
            self.x("windowsize", self.window, width, height)
            time.sleep(.4)

    def primary(self, bounds=(80, 250, 515, 890)):
        left, top = bounds[:2]
        image = self.shot(bounds)
        pixels = image.load()
        accent = self.accent()
        for y in range(0, image.height - 16, 2):
            for x in range(0, image.width - 40, 4):
                if pixels[x, y] == accent and all(
                    pixels[x + dx, y + dy] == accent
                    for dx in range(0, 41, 4) for dy in (0, 4)
                ):
                    return left + x + 20, top + y + 14
        return None

    def states(self):
        run = self.read()["projects"][0].get("team_run")
        return [step["state"] for step in run["steps"]] if run else []

    def sent_roles(self):
        return [role(turn["params"]["input"][0]["text"]) for turn in self.turns()]


@dataclass(frozen=True)
class Card:
    left: int
    top: int
    right: int
    bottom: int

    @property
    def center(self):
        return (self.left + self.right) // 2, (self.top + self.bottom) // 2

    @property
    def output(self):
        return self.right + 1, self.center[1]


def relative_centers(cards):
    x0, y0 = cards[0].center
    return [(x - x0, y - y0) for x, y in (card.center for card in cards)]


def assert_positions(previous, current):
    expected = relative_centers(previous)
    actual = relative_centers(current)
    assert all(abs(x - u) <= 3 and abs(y - v) <= 3
               for (x, y), (u, v) in zip(expected, actual)), (expected, actual)


def validate(gui):
    gui.key("ctrl+alt+e")
    gui.click(290, 76)  # Biblioteca
    assert not gui.team().get("diagram"), gui.team()
    gui.toggle_editor()
    initial = wait(gui.cards)
    gui.capture("01-diagrama-original")
    gui.zoom_out()
    assert relative_centers(wait(gui.cards))[-1][0] < relative_centers(initial)[-1][0] - 20
    gui.fit()
    assert_positions(initial, wait(gui.cards))

    start = initial[1].center
    gui.drag(start, (start[0] + 22, start[1] + 57))
    moved = wait(gui.cards)
    assert moved[1].center[1] > start[1] + 25, (initial, moved)
    gui.save()
    positions = wait(lambda: gui.team().get("diagram"))
    assert len(positions) == 3 and all(len(pair) == 2 for pair in positions), positions
    gui.verify_saved(CONNECTED, positions)
    gui.capture("02-posicao-editada")

    gui.remove_edge(moved[1], moved[2])
    gui.save()
    gui.verify_saved(DISCONNECTED, positions)
    gui.capture("03-dependencia-removida")

    gui.undo()
    gui.save()
    gui.verify_saved(CONNECTED, positions)
    gui.redo()
    gui.save()
    gui.verify_saved(DISCONNECTED, positions)

    moved = wait(gui.cards)
    gui.drag(moved[1].output, moved[2].center)
    gui.save()
    gui.verify_saved(CONNECTED, positions)
    gui.capture("04-dependencia-reconectada")

    assert not gui.error_visible(), "O editor já exibia um erro antes da tentativa de ciclo."
    gui.click(*moved[2].output)
    gui.click(*moved[0].center)
    wait(gui.error_visible, seconds=3)
    gui.capture("05-ciclo-recusado")
    gui.save()
    gui.verify_saved(CONNECTED, positions)

    gui.toggle_editor()
    wait(lambda: gui.primary((930, 165, gui.width - 30, 235)))
    assert gui.cards() is None, "O formulário clássico continuou exibindo o diagrama."
    gui.toggle_editor()
    current = wait(gui.cards)
    assert_positions(moved, current)
    gui.click(*current[0].output)
    gui.click(*current[2].center)
    gui.save()
    gui.verify_saved(EDITED, positions)

    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    gui.click(290, 76)  # Biblioteca
    gui.toggle_editor()
    gui.fit()
    reopened = wait(gui.cards)
    assert_positions(moved, reopened)
    gui.verify_saved(EDITED, positions)
    gui.capture("06-posicao-apos-reiniciar")
    gui.capture_compact()
    print("OK. Arraste, remoção e reconexão, desfazer/refazer, recusa de ciclo e posições reabertas.", flush=True)

    gui.toggle_editor()
    run_saved_flow(gui)


def run_saved_flow(gui):
    prepare = wait(gui.primary)
    gui.click(*prepare)
    start = wait(gui.primary)
    assert start != prepare, "A revisão do fluxo salvo não abriu."
    gui.click(*start)
    wait(lambda: gui.states() == ["Running", "Waiting", "Waiting"] and gui.sent_roles() == [ROLES[0]])
    gui.capture("08-fluxo-salvo-executando")
    assert gui.sent_roles() == [ROLES[0]], gui.sent_roles()
    (gui.home / "release-triage").touch()
    wait(lambda: gui.states() == ["Done", "Done", "Done"], seconds=20)
    assert gui.sent_roles() == list(ROLES), gui.sent_roles()
    run = gui.read()["projects"][0]["team_run"]
    assert run["goal"] == GOAL and [step["after"] for step in run["plan"]] == EDITED, run
    print("OK. O fluxo salvo respeitou as dependências com a CLI simulada.", flush=True)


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
    themes = ("dark", "light") if options.theme == "both" else (options.theme,)
    for theme in themes:
        options.light = theme == "light"
        with tempfile.TemporaryDirectory(prefix=f"clodagy-team-editor-{theme}-") as folder:
            with EditorChat(Path(folder), options) as gui:
                try:
                    validate(gui)
                except Exception:
                    gui.capture("falha-editor")
                    raise


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fixture(reply=reply)
    else:
        main()
