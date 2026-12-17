#!/usr/bin/python3
"""Valida Equipes e o painel móvel em perfis descartáveis, com serviços simulados."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def scenarios():
    for suite, variants in {
        "overview": ["", "--light", "--finish"],
        "subagents": ["", "--light", "--live"],
        "workspace": ["", "--clipboard", "--form"],
        "continuation": ["", "--claude", "--reports", "--reports --claude",
                         "--editor", "--editor --claude", "--room", "--room --claude",
                         "--orchestrator", "--orchestrator --claude"],
        "messages": [""],
        "chat": ["", "--project", "--parallel", "--parallel --light",
                 "--delegation chain --light --project"],
        "machines": ["", "--mixed", "--claude", "--failure", "--room", "--register"],
        "sharing": ["", "--manual"],
        "mobile": [""],
        "mobile_options": [""],
        "mobile_advanced": [""],
    }.items():
        for variant in variants:
            yield ("team_" + suite, *variant.split())
    yield ("mobile",)
    for suite, flag, variants in [
        ("chat", "--verdict", "pass fail changed manual pending"),
        ("chat", "--recipe", "ok fail changed"),
        ("chat", "--delegation", "chain cycle unauthorized budget restart disabled"),
        ("autonomy", "--scenario", "standard stop budget failure restart unmetered selection waiting narrow"),
        ("board", "--scenario", "standard interrupted support"),
        ("sync", "--scenario", "standard conflict stale room missing"),
    ]:
        for value in variants.split():
            yield ("team_" + suite, flag, value)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, required=True, help="Pasta para os relatórios e capturas")
    parser.add_argument("--jobs", type=int, default=2, choices=range(1, 9))
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    args.out.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="suite-", dir=args.out.resolve()))
    print(out, flush=True)

    def digest():
        with binary.open("rb") as stream:
            return hashlib.file_digest(stream, "sha256").hexdigest()

    def run(case):
        suite, *flags = case
        name = "-".join(word.removeprefix("--") for word in case)
        script = ROOT / "scripts" / f"validate_{suite}.py"
        with (out / f"{name}.log").open("wb") as log:
            result = subprocess.run(
                [sys.executable, "-B", script, "--binary", binary, "--out", out / name, *flags],
                cwd=ROOT, stdout=log, stderr=subprocess.STDOUT,
                env={"LP_NUM_THREADS": "2", **os.environ},
            )
        print("OK" if result.returncode == 0 else "FALHOU", name, flush=True)
        return name, result.returncode

    before = digest()
    with ThreadPoolExecutor(max_workers=args.jobs) as workers:
        results = dict(workers.map(run, scenarios()))
    summary = dict(sha256=before, unchanged=before == digest(), results=results)
    (out / "resumo.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    failed = sum(code != 0 for code in results.values())
    print(f"{len(results) - failed}/{len(results)} cenários passaram.")
    if failed or not summary["unchanged"]:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
