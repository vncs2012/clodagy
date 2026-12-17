#!/usr/bin/python3
"""Conta substituições do workspace por clique e confirma a volta à aba e ao rascunho."""

import argparse
import json
import os
from pathlib import Path
import tempfile
import time

from PIL import ImageGrab

from linux_metrics import clock, counters
from measure_stability import WINDOW, fixture, isolated_app, save_report
from validate_chat import wait
from validate_navigation import ROOT, click, x


CLICKS = 12
DRAFT = "retomar depois da reabertura"


def generation(path):
    stat = path.stat()
    return stat.st_ino, stat.st_mtime_ns


def written(pid):
    lines = Path(f"/proc/{pid}/io").read_text().splitlines()
    return int(next(line.split()[1] for line in lines if line.startswith("wchar:")))


def title():
    return ImageGrab.grab(
        bbox=(262, 96, 470, 124), xdisplay=os.environ["DISPLAY"]
    ).tobytes()


def measure(base, binary):
    work, config, runtime = fixture(base)
    path = config / "workspace.json"

    def ready(app, initial):
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[
            0
        ]
        x(
            "windowmove",
            window,
            0,
            0,
            "windowsize",
            window,
            *WINDOW,
            "windowfocus",
            window,
        )
        wait(lambda: generation(path) != initial)
        time.sleep(1)

    def project():
        return json.loads(path.read_bytes())["projects"][0]

    initial = generation(path)
    with isolated_app(base, binary, work, config, runtime) as app:
        ready(app, initial)
        if project()["dock"] != [{"Tabs": {"ids": [1, 2], "selected": 0}}, 1]:
            raise AssertionError("A primeira aba deve estar ativa na abertura.")
        first = title()
        previous = generation(path)
        before = written(app.pid)
        ticks = counters(app.pid)[2]
        changes = 0
        for _ in range(CLICKS):
            click(990, 470)  # Espaço vazio abaixo do cartão de resultados.
            current = generation(path)
            changes += current != previous
            previous = current
        time.sleep(0.6)
        changes += generation(path) != previous
        result = dict(
            clicks=CLICKS,
            replacements_observed=changes,
            workspace_bytes=path.stat().st_size,
            process_wchar_delta=written(app.pid) - before,
            process_cpu_ms=round(1000 * (counters(app.pid)[2] - ticks) / clock),
        )
        if title() != first:
            raise AssertionError("Os cliques de controle mudaram de tarefa.")

        click(480, 72)
        second = [{"Tabs": {"ids": [1, 2], "selected": 1}}, 2]
        wait(lambda: project()["dock"] == second)
        selected = title()
        if first == selected:
            raise AssertionError("A seleção não alterou o título visível.")
        click(380, 622)
        x("type", "--delay", 8, DRAFT)
        wait(lambda: project()["sessions"]["2"].get("draft") == DRAFT)

    # Terminar o processo sem um salvamento de saída comprova a persistência em uso.
    initial = generation(path)
    with isolated_app(base, binary, work, config, runtime) as app:
        ready(app, initial)
        restored = project()
        if restored["dock"] != second or title() != selected:
            raise AssertionError("A aba selecionada não foi restaurada.")
        if restored["sessions"]["2"].get("draft") != DRAFT:
            raise AssertionError("O rascunho não foi mantido na segunda tarefa.")
        result.update(tab_restored=True, draft_restored=True)

    # A multi-frame drag is the case a before/after comparison at release misses.
    data = json.loads(path.read_bytes())
    split = dict(
        right=True,
        fraction=0.5,
        a={"Tabs": {"ids": [1], "selected": 0}},
        b={"Tabs": {"ids": [2], "selected": 0}},
    )
    data["projects"][0]["dock"] = [{"Split": split}, 1]
    path.write_text(json.dumps(data), encoding="utf-8")
    initial = generation(path)
    with isolated_app(base, binary, work, config, runtime) as app:
        ready(app, initial)
        click(940, 410)
        wait(lambda: project()["dock"][1] == 2)
        x("mousemove", 689, 410)
        time.sleep(0.18)
        x("mousedown", 1)
        try:
            for position in (700, 719, 738, 747, 768):
                time.sleep(0.15)
                x("mousemove", position, 410)
            time.sleep(0.15)
        finally:
            x("mouseup", 1)
        wait(lambda: project()["dock"][0]["Split"]["fraction"] > 0.56)
        moved = project()["dock"]
    initial = generation(path)
    with isolated_app(base, binary, work, config, runtime) as app:
        ready(app, initial)
        if project()["dock"] != moved or moved[1] != 2:
            raise AssertionError("O foco ou a divisória mudou ao reabrir.")
        result.update(divider_restored=True, focus_restored=True)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument(
        "--baseline",
        action="store_true",
        help="Permite medir versões anteriores que gravam a cada clique.",
    )
    args = parser.parse_args()
    if "DISPLAY" not in os.environ:
        parser.error("Execute com xvfb-run em um display isolado de testes.")
    with tempfile.TemporaryDirectory(prefix="clodagy-saves-") as directory:
        result = measure(Path(directory), args.binary.resolve(strict=True))
    save_report(args.out, result)
    print(json.dumps(result, ensure_ascii=False))
    if result["replacements_observed"] and not args.baseline:
        raise AssertionError("Os cliques sem alterações gravaram a área de trabalho.")


if __name__ == "__main__":
    main()
