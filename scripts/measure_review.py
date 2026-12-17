#!/usr/bin/python3
"""Mede a troca entre dois diffs da mesma pasta em duas compilações do Clodagy."""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

from PIL import ImageGrab

from validate_navigation import ROOT, click, project, x


def measure(base, binary, layout):
    cfg, bins = base / "config", base / "bin"
    cfg.mkdir()
    bins.mkdir()
    (bins / "codex").symlink_to(ROOT / "scripts/validate_chat.py")
    case = project(base, "Oficina", 1, "Validar cadastro")
    work = base / "Oficina"
    (cfg / "workspace.json").write_text(json.dumps(dict(version=3, projects=[case], next=2)))
    env = {
        k: os.environ[k]
        for k in (
            "DISPLAY",
            "XAUTHORITY",
            "LD_LIBRARY_PATH",
            "XDG_RUNTIME_DIR",
            "LIBGL_ALWAYS_SOFTWARE",
            "LP_NUM_THREADS",
        )
        if k in os.environ
    }
    env.update(
        PATH=f"{bins}:/usr/bin:/bin",
        HOME=str(base),
        LANG="C.UTF-8",
        CLODAGY_CONFIG_DIR=str(cfg),
        XDG_CONFIG_HOME=str(cfg),
    )

    def git(*args):
        subprocess.run(
            ["git", "-c", "user.name=Teste", "-c", "user.email=teste@example.invalid", *args],
            cwd=work,
            env=env,
            check=True,
        )

    git("init", "-qb", "cadastro")
    (work / "cadastro.ts").write_text("function validar(email: string) {\n  return email;\n}\n")
    git("add", ".")
    git("commit", "-qm", "Base")
    (work / "cadastro.ts").write_text("function validar(email: string) {\n  return email.trim();\n}\n")
    (work / "cadastro.test.ts").write_text("validar(' teste ');\n")
    display = env["DISPLAY"]

    def patch():
        # Exclude controls, selection highlight, pointer and the clock.
        image = ImageGrab.grab(bbox=(809, 497, 1098, 643), xdisplay=display)
        return hashlib.sha1(image.tobytes()).digest()

    app = subprocess.Popen([binary, work], env=env, cwd=base)
    try:
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", window, 0, 0, "windowsize", window, 1130, 740, "windowfocus", window)
        time.sleep(1.8)
        click(918, 72)
        time.sleep(1)
        row = (320, 363) if layout == "p0" else (350, 400)
        click(853, row[0])
        time.sleep(0.45)
        first = patch()
        click(853, row[1])
        time.sleep(0.45)
        expected = [first, patch()]
        assert expected[0] != expected[1], f"Os dois diffs precisam ser distinguíveis em {layout}."
        samples = []
        for i in range(24):
            side = i % 2
            x("mousemove", 853, row[side])
            time.sleep(0.045)
            started = time.perf_counter()
            x("mousedown", 1, "mouseup", 1)
            while patch() != expected[side]:
                if time.perf_counter() - started > 2.5:
                    raise RuntimeError("O diff esperado não apareceu.")
                time.sleep(0.002)
            if i >= 4:
                samples.append(round((time.perf_counter() - started) * 1000, 2))
            time.sleep(0.1)
        return samples
    finally:
        app.terminate()
        app.wait(timeout=6)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--p0", type=Path, required=True, help="Release anterior à revisão por turno")
    parser.add_argument("--p1", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    # Repeat both builds in reverse order. Each has identical data and warm-up.
    samples = {"p0": [], "p1": []}
    for layout in ("p0", "p1", "p1", "p0"):
        with tempfile.TemporaryDirectory(prefix="clodagy-revisao-") as tmp:
            samples[layout].extend(
                measure(Path(tmp), getattr(args, layout).resolve(strict=True), layout)
            )
    result = {
        key: dict(
            amostras_ms=value,
            p50_ms=round(statistics.median(value), 2),
            p95_ms=sorted(value)[math.ceil(0.95 * len(value)) - 1],
        )
        for key, value in samples.items()
    }
    args.out.write_text(json.dumps(result, indent=2) + "\n")
    for key, row in result.items():
        print(f"{key}. P50 {row['p50_ms']} ms e P95 {row['p95_ms']} ms")
