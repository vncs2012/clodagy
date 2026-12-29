#!/usr/bin/python3
"""Valida o Mosaico do Clodagy em Xvfb com projetos e tarefas sintéticos."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import statistics
import tempfile
import time

from PIL import ImageGrab

from linux_metrics import clock, counters
from validate_team_chat import ROOT, TeamChat, wait


NAMES = {
    1: "Validar cadastro",
    2: "Revisar eventos",
    3: "Conferir pagamentos",
    4: "Simular boletos",
    5: "Auditar recebiveis",
    6: "Testar relatorio",
}
FOLDERS = ("Cadastro", "Financeiro", "Operacoes")
CARD_FILL = (21, 31, 40)
WIDE_PROBES = (558, 1096)
LAYOUT_BUTTONS = {"two": (69, 178), "four": (150, 178)}


class Mosaic(TeamChat):
    width = 1140
    height = 900

    def seed_workspace(self):
        projects = []
        for index, folder in enumerate(FOLDERS):
            directory = self.home / folder
            directory.mkdir()
            ids = [2 * index + 1, 2 * index + 2]
            sessions = {}
            for task in ids:
                name = NAMES[task]
                outcome = {2: "Interrupted", 3: "Failed"}.get(task, "Completed")
                sessions[str(task)] = dict(
                    agent="codex",
                    tool="Codex CLI",
                    name=name,
                    needs_review=task == 1,
                    finished=task == 6,
                    chat=dict(
                        agent="codex",
                        caption="Codex CLI",
                        outcome=outcome,
                        messages=[
                            dict(author="Você", text=f"{name} com os dados de teste."),
                            dict(
                                author="Codex CLI",
                                text=f"Resultado sintético de {name.lower()}.",
                            ),
                        ],
                    ),
                )
            projects.append(
                dict(
                    dir=str(directory),
                    sessions=sessions,
                    dock=[{"Tabs": {"ids": [ids[0]], "selected": 0}}, ids[0]],
                )
            )
        # Start with a workspace without the mosaic field, like earlier releases.
        self.cfg.write_text(
            json.dumps(
                dict(
                    version=3,
                    projects=projects,
                    current=0,
                    next=7,
                    selected_agent="codex",
                ),
                ensure_ascii=False,
            ),
            encoding="utf-8",
        )

    def tab(self):
        self.click(249, 130)

    def canvas(self):
        return ImageGrab.grab(
            bbox=(0, 0, self.width, self.height), xdisplay=self.display
        ).convert("RGB")

    def mosaic(self):
        return self.read().get(
            "dashboard_mosaic", {"layout": "two", "slots": [None] * 4}
        )

    def pins(self, layout, slots):
        try:
            wait(lambda: self.mosaic() == {"layout": layout, "slots": slots}, seconds=4)
        except AssertionError as error:
            raise AssertionError(
                f"Esperado {layout} {slots}, gravado {self.mosaic()}"
            ) from error

    def action(self, slot, action):
        row, col = divmod(slot, 2)
        def current_bands():
            found = card_bands(self.canvas(), WIDE_PROBES[col])
            return found if len(found) > row else None

        bands = wait(current_bands, seconds=4)
        top, bottom = bands[row]
        x, y = {
            "pin": (95, top + 65),
            "open": (94, bottom - 27),
            "replace": (184, bottom - 27),
            "unpin": (262, bottom - 27),
        }[action]
        self.click(x + 538 * col, y)

    def choose(self, slot, query, replace=False, evidence=None):
        self.action(slot, "replace" if replace else "pin")
        self.type(query)
        if evidence:
            self.capture(evidence)
        self.key("Tab")  # Search field to project filter.
        self.key("Tab")  # Project filter to the filtered result.
        self.key("Return")


def card_bands(image, x):
    """Find runs of the card surface along an inset vertical probe."""
    start = None
    bands = []
    for y in range(145, image.height):
        if image.getpixel((x, y)) != CARD_FILL:
            if start is not None and y - start >= 70:
                bands.append((start, y))
            start = None
        elif start is None:
            start = y
    if start is not None and image.height - start >= 70:
        bands.append((start, image.height))
    return bands


def measure_idle(gui, seconds=4):
    samples = []
    started = time.monotonic()
    while True:
        pss, _, ticks = counters(gui.app.pid)
        samples.append((time.monotonic(), pss, ticks))
        if samples[-1][0] - started >= seconds:
            break
        time.sleep(0.25)
    elapsed = samples[-1][0] - samples[0][0]
    ticks = samples[-1][2] - samples[0][2]
    return dict(
        duration_s=round(elapsed, 3),
        app_cpu_pct=round(100 * ticks / clock / elapsed, 2),
        app_cpu_ticks=ticks,
        peak_app_pss_mib=round(max(sample[1] for sample in samples), 2),
        samples=len(samples),
    )


def measure_switches(gui, transitions=14):
    latencies = []
    x_probe = WIDE_PROBES[1]
    for i in range(transitions):
        layout = "two" if i % 2 == 0 else "four"
        expected = 1 if layout == "two" else 2
        gui.x("mousemove", *LAYOUT_BUTTONS[layout])
        time.sleep(0.06)
        start = time.monotonic()
        gui.x("mousedown", 1, "mouseup", 1)
        while True:
            if len(card_bands(gui.canvas(), x_probe)) == expected:
                break
            if time.monotonic() - start >= 3:
                raise AssertionError(f"Quatro/dois cartões não renderizaram: {layout}")
        latencies.append(round(1000 * (time.monotonic() - start), 2))
    ordered = sorted(latencies)
    return dict(
        samples=latencies,
        p50_ms=round(statistics.median(ordered), 2),
        p95_ms=ordered[math.ceil(0.95 * len(ordered)) - 1],
        max_ms=ordered[-1],
        method="Clique X11 até a primeira captura cujo layout tem o número esperado de linhas",
    )


def validate(gui):
    gui.key("ctrl+alt+1")
    gui.tab()
    assert all(len(card_bands(gui.canvas(), x)) == 1 for x in WIDE_PROBES)
    assert "dashboard_mosaic" not in gui.read()
    gui.action(0, "pin")
    gui.type("cadastro validar")
    # xdotool can finish typing before the filtered row is painted. Probe its
    # blank right edge, away from the text and the project menu.
    def result_fill():
        colors = gui.canvas().crop((730, 469, 780, 480)).getcolors(maxcolors=1)
        return colors[0][1] if colors else None

    wait(lambda: result_fill() == (28, 41, 52), seconds=4)
    gui.click(592, 434)
    gui.capture("01-seletor-de-projetos")
    gui.click(397, 542)  # Financeiro has no match for this Cadastro query.
    wait(lambda: result_fill() == CARD_FILL, seconds=4)
    gui.capture("01-filtro-sem-resultados")
    gui.key("Escape")
    assert "dashboard_mosaic" not in gui.read()
    gui.choose(0, "cadastro validar", evidence="01-busca")
    gui.pins("two", [1, None, None, None])
    gui.choose(1, "financeiro pagamentos")
    gui.pins("two", [1, 3, None, None])
    gui.capture("02-duas-tarefas")

    gui.click(*LAYOUT_BUTTONS["four"])
    gui.pins("four", [1, 3, None, None])
    gui.choose(2, "operacoes relatorio")
    gui.pins("four", [1, 3, 6, None])
    gui.choose(3, "cadastro eventos")
    gui.pins("four", [1, 3, 6, 2])
    gui.choose(1, "financeiro boletos", replace=True)
    gui.pins("four", [1, 4, 6, 2])
    gui.action(0, "unpin")
    gui.pins("four", [None, 4, 6, 2])
    gui.choose(0, "financeiro pagamentos")
    gui.pins("four", [3, 4, 6, 2])
    gui.capture("03-quatro-tarefas")
    assert all(len(card_bands(gui.canvas(), x)) == 2 for x in WIDE_PROBES)

    gui.click(*LAYOUT_BUTTONS["two"])
    gui.pins("two", [3, 4, 6, 2])
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+1")
    gui.tab()
    gui.pins("two", [3, 4, 6, 2])
    assert all(len(card_bands(gui.canvas(), x)) == 1 for x in WIDE_PROBES)
    two = measure_idle(gui)

    gui.click(*LAYOUT_BUTTONS["four"])
    gui.pins("four", [3, 4, 6, 2])
    four = measure_idle(gui)
    latencies = measure_switches(gui)
    gui.action(1, "open")
    wait(
        lambda: gui.read()["current"] == 1 and gui.read()["projects"][1]["dock"][1] == 4
    )
    gui.capture("04-tarefa-aberta")
    assert not gui.turns()

    gui.key("ctrl+alt+1")
    gui.width, gui.height = 700, 1000
    gui.x("windowsize", gui.window, gui.width, gui.height)
    time.sleep(0.35)
    gui.capture("05-coluna-unica")
    assert len(card_bands(gui.canvas(), gui.width - 44)) == 4
    gui.x("mousemove", gui.width - 64, gui.height - 140, "click", "--repeat", 5, 5)
    time.sleep(0.45)
    top, bottom = card_bands(gui.canvas(), gui.width - 44)[-1]
    assert bottom - top >= 195 and bottom < gui.height - 25
    gui.capture("06-coluna-rolada")

    gui.width, gui.height = 1130, 740
    gui.x("windowsize", gui.window, gui.width, gui.height)
    time.sleep(0.35)
    gui.capture("07-largo-baixo")
    assert len(card_bands(gui.canvas(), gui.width - 44)) == 2
    gui.click(78, 130)
    time.sleep(0.35)
    gui.capture("08-visao-geral-largo-baixo")
    assert gui.canvas().size == (gui.width, gui.height)
    gui.click(185, 130)
    time.sleep(0.35)
    gui.capture("09-relatorios-largo-baixo")
    assert gui.canvas().size == (gui.width, gui.height)

    gui.width, gui.height = 500, 430
    gui.x("windowsize", gui.window, gui.width, gui.height)
    time.sleep(0.35)
    gui.click(78, 118)
    time.sleep(0.35)
    gui.capture("10-visao-geral-compacto")
    assert gui.canvas().size == (gui.width, gui.height)
    gui.click(165, 118)
    time.sleep(0.35)
    gui.capture("11-relatorios-compacto")
    assert gui.canvas().size == (gui.width, gui.height)

    gui.click(260, 118)
    time.sleep(0.35)
    gui.capture("12-compacto")
    visible = card_bands(gui.canvas(), gui.width - 44)
    assert visible, "Nenhum cartão do mosaico ficou acessível a 500×430."
    gui.x("mousemove", gui.width // 2, gui.height - 80, "click", "--repeat", 2, 5)
    time.sleep(0.35)
    gui.capture("13-compacto-rolado")
    assert card_bands(gui.canvas(), gui.width - 44), "A lista não rolou a 500×430."
    gui.click(380, 118)
    time.sleep(0.35)
    gui.capture("14-agendamentos-compacto")
    assert gui.canvas().size == (gui.width, gui.height)
    return dict(
        fixture=dict(projects=len(FOLDERS), tasks=len(NAMES), agent_turns=0),
        graphics="Xvfb 1280x1024, LIBGL_ALWAYS_SOFTWARE=1",
        idle_two=two,
        idle_four=four,
        layout_latency=latencies,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, required=True)
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.out.mkdir(parents=True, exist_ok=True)
    options.light = False
    with options.binary.open("rb") as binary:
        binary_sha256 = hashlib.file_digest(binary, "sha256").hexdigest()
    with tempfile.TemporaryDirectory(prefix="clodagy-mosaico-") as directory:
        with Mosaic(Path(directory), options) as gui:
            try:
                report = validate(gui)
            except Exception:
                gui.capture("falha")
                raise
            report["binary_sha256"] = binary_sha256
            (options.out / "medicoes.json").write_text(
                json.dumps(
                    report,
                    indent=2,
                    ensure_ascii=False,
                )
                + "\n",
                encoding="utf-8",
            )
            print(json.dumps(report, indent=2, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    main()
