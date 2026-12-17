#!/usr/bin/python3
"""Confere o relatório de economia com uma correção real em uma CLI simulada."""
import argparse
import csv
import io
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from validate_team_budget import LimitedCorrection, TOKENS_PER_STAGE, validate_corrections
from validate_team_chat import ROOT
from validate_team_correction import TRIAGE, QA_FAIL, TRIAGE_MARKER


def prepare(gui):
    validate_corrections(gui)
    room = gui.room()
    current = room["run"]
    [prior] = room["history"]
    assert prior["reuse"] == []
    [reuse] = current["info"]["reuse"]
    assert reuse["role"] == TRIAGE
    assert reuse["executor"] == prior["steps"][0]["executor"]
    assert reuse["tokens"] == TOKENS_PER_STAGE
    stages = [s for run in [prior, current] for s in run["steps"] if s["task"] is not None]
    assert len(stages) == len(gui.turns()) == 5
    # Also cover an older traditional flow, on a different profile with
    # an unmeasured second step. It must disappear with the 7-day filter.
    gui.stop()
    workspace = gui.read()
    legacy = dict(prior, parent=1, name="Publicação", kind="Resume",
                  started_at=int(time.time()) - 40 * 86400, steps=prior["steps"][:2])
    legacy.pop("reuse")
    for task, step in enumerate(legacy["steps"], 601):
        step.update(executor="Claude Code", task=task)
    legacy["steps"][1].pop("usage")
    workspace["projects"][0]["team_history"] = [legacy]
    workspace["next"] = 603
    gui.cfg.write_text(json.dumps(workspace, ensure_ascii=False))
    gui.start()
    gui.key("ctrl+alt+1")
    gui.click(170, 124)
    gui.capture("01-relatorios")


def export(gui, x, y):
    gui.click(x, y)
    raw = subprocess.check_output(
        [shutil.which("xclip"), "-o", "-selection", "clipboard"],
        text=True, timeout=4, env=gui.env,
    )
    assert QA_FAIL not in raw and TRIAGE_MARKER not in raw and str(gui.home) not in raw
    return list(csv.DictReader(io.StringIO(raw)))


def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.project = options.short = True
    options.light = options.parallel = False
    options.verdict = options.scenario = "pass"
    if options.out:
        options.out.mkdir(parents=True, exist_ok=True)
    return options


def verify(rows, group, filtered=False):
    assert len(rows) == (1 if filtered else 2), rows
    assert all(row["agrupamento"] == group for row in rows), rows
    by_team = {r["equipe"]: r for r in rows}
    actual = by_team["Oficina"]
    assert int(actual["etapas_iniciadas"]) == int(actual["etapas_com_medicao"]) == 5
    assert int(actual["tokens_medidos"]) == 5 * TOKENS_PER_STAGE
    assert int(actual["tokens_cache_leitura"]) == 500
    assert int(actual["tokens_entrada_sem_cache"]) == 750
    assert int(actual["tokens_saida"]) == 75
    assert int(actual["etapas_nao_repetidas"]) == 1
    assert int(actual["tokens_economia_estimada"]) == TOKENS_PER_STAGE
    if group == "agente":
        assert "Codex CLI" in actual["agente"]
    if filtered:
        assert actual["periodo"] == "Últimos 7 dias"
    else:
        legacy = by_team["Publicação"]
        assert int(legacy["etapas_iniciadas"]) == 2
        assert int(legacy["etapas_com_medicao"]) == 1
        assert int(legacy["tokens_medidos"]) == TOKENS_PER_STAGE
        assert not legacy["tokens_economia_estimada"]
        if group == "agente":
            assert "Claude Code" in legacy["agente"]


def validate(gui):
    prepare(gui)
    before = gui.turns()
    gui.click(644, 180)
    gui.capture("02-equipes")
    verify(export(gui, 1051, 383), "equipe")
    gui.click(182, 383)
    gui.capture("03-agentes")
    verify(export(gui, 1051, 383), "agente")
    gui.click(159, 182)
    gui.click(92, 218)
    gui.capture("04-semana")
    verify(export(gui, 1051, 383), "agente", filtered=True)
    gui.click(273, 383)
    gui.capture("05-papeis")
    roles = export(gui, 1051, 383)
    assert all(r["agrupamento"] == "papel" and not r["agente"] for r in roles), roles
    assert {r["papel"] for r in roles} == {TRIAGE, "Implementação", "QA"}, roles
    assert sum(int(r["tokens_medidos"]) for r in roles) == 5 * TOKENS_PER_STAGE
    [skipped] = [r for r in roles if r["tokens_economia_estimada"]]
    assert skipped["papel"] == TRIAGE and int(skipped["tokens_economia_estimada"]) == TOKENS_PER_STAGE
    gui.width, gui.height = 500, 540
    gui.x("windowsize", gui.window, gui.width, gui.height)
    time.sleep(.4)
    gui.capture("06-compacto")
    assert gui.turns() == before


def main():
    options = arguments()
    if not shutil.which("xclip"):
        raise SystemExit("Instale xclip para conferir os arquivos CSV na tela virtual.")
    with tempfile.TemporaryDirectory(prefix="clodagy-economia-") as folder:
        with LimitedCorrection(Path(folder), options) as gui:
            try:
                validate(gui)
            except Exception:
                gui.capture("falha")
                raise
    print("OK | Consumo e reaproveitamento por equipe e agente, filtros e CSV")


if __name__ == "__main__":
    main()
