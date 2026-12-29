#!/usr/bin/python3
"""Ensaio X11 da fila com receitas locais e um Claude de terminal simulado."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from PIL import ImageGrab
from validate_chat import wait
from validate_navigation import ROOT, click, key, x


def fixture(bins, name, program):
    script = bins / name
    script.write_text("#!/usr/bin/python3\n" + program)
    script.chmod(0o700)


def project(base, name, title, stage):
    folder = base / name
    (folder / "tests").mkdir(parents=True)
    recipe = dict(name=title, folder="tests", command=f"npm test {stage}", kind="Validation")
    return dict(
        dir=str(folder), sessions={}, recipes=[recipe], dock=[{"Tabs": {"ids": [], "selected": 0}}, None]
    )


def validate(base, binary, out, scenario, light):
    config, bins = base / "config", base / "bin"
    config.mkdir()
    bins.mkdir()
    parallel = scenario == "parallel"
    # Local sentinels gate the tests, so timing alone cannot make them pass.
    fixture(
        bins,
        "npm",
        r"""
from pathlib import Path
import os, sys, time

base = Path(__file__).resolve().parents[1]
assert sys.argv[1] == "test"
stage = sys.argv[2]
assert stage in ("oficina", "loja", "painel", "cancelado", "retomado")
projects = {"oficina": "Oficina", "loja": "Loja", "painel": "Painel"}
if stage in projects:
    assert Path.cwd() == base / projects[stage] / "tests"

def record(event):
    with (base / "events").open("a") as log:
        print(stage, event, file=log)

record("inicio")
assert stage != "cancelado"
busy = base / ("busy" if not (base / "parallel").exists() else "busy-" + stage)
busy.mkdir()
deadline = time.monotonic() + 90
release = base / ("release-" + stage)
if (base / "parallel").exists():
    # Put a distinct, resident load in a child process of each validation.
    worker = os.fork()
    if worker == 0:
        size, seconds = (36, .05) if stage == "oficina" else (18, .02)
        memory = bytearray(size * 1024 * 1024)
        for page in range(0, len(memory), 4096):
            memory[page] = 1
        (base / ("worker-" + stage)).write_text(str(os.getpid()))
        while not release.exists() and time.monotonic() < deadline:
            burn = time.process_time() + seconds
            while time.process_time() < burn:
                pass
            time.sleep(.1)
        os._exit(0 if release.exists() else 1)
    _, status = os.waitpid(worker, 0)
    assert status == 0
else:
    while not release.exists():
        assert time.monotonic() < deadline
        time.sleep(.04)
busy.rmdir()
record("fim")
""",
    )
    fixture(
        bins,
        "claude",
        r"""
from pathlib import Path
import os, subprocess, sys, time

if "--help" in sys.argv:
    print("--input-format stream-json --output-format stream-json --permission-prompts host")
elif "--version" in sys.argv:
    print("fixture 0.0.1")
else:
    base = Path(__file__).resolve().parents[1]
    assert Path(os.environ["CLODAGY_VALIDATION_BIN"]).parent == base / "config"
    (base / "claude-start").write_text(str(os.getpid()))
    status = subprocess.run(["npm", "test", "cancelado"]).returncode
    (base / "cancel-status").write_text(str(status))
    deadline = time.monotonic() + 90
    while not (base / "continue").exists():
        assert time.monotonic() < deadline
        time.sleep(.04)
    subprocess.run(["npm", "test", "retomado"], check=True)
    (base / "claude-finished").touch()
""",
    )
    projects = [
        project(base, "Oficina", "Testar cadastro", "oficina"),
        project(base, "Loja", "Testar carrinho", "loja"),
    ]
    if parallel:
        (base / "parallel").touch()
        projects.append(project(base, "Painel", "Testar relatório", "painel"))
    cfg = config / "workspace.json"
    cfg.write_text(
        json.dumps(
            dict(version=3, current=0, next=1, projects=projects, light=light, selected_agent="claude")
        )
    )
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
        HOME=str(base),
        PATH=str(bins),
        LANG="C.UTF-8",
        XDG_CONFIG_HOME=str(config),
        CLODAGY_CONFIG_DIR=str(config),
    )
    app = None
    window = None
    capacity = config / "claude-validation.capacity"

    def launch():
        nonlocal app, window
        app = subprocess.Popen([binary, "--barra-do-sistema", base / "Oficina"], env=env, cwd=base)
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
        x("windowmove", window, 0, 0, "windowsize", window, 1130, 740, "windowfocus", window)
        time.sleep(1.4)

    def stop():
        if app is not None and app.poll() is None:
            app.terminate()
            app.wait(timeout=6)

    def workspace():
        return json.loads(cfg.read_text())

    def events():
        path = base / "events"
        return path.read_text().splitlines() if path.exists() else []

    def queue_header():
        # Compare with this session's empty card, independent of installed fonts.
        return ImageGrab.grab(bbox=(96, 109, 505, 258), xdisplay=env["DISPLAY"]).tobytes()

    def capture(view, width=1130, height=740):
        if out:
            x("mousemove", 1, height - 1)
            time.sleep(0.25)
            theme = "-claro" if light else ""
            ImageGrab.grab(bbox=(0, 0, width, height), xdisplay=env["DISPLAY"]).save(
                out / f"fila-{view}{theme}.png"
            )

    def run_recipe(index):
        key("ctrl+alt+l")
        if not parallel:
            capture(f"receita-{index}")
        click(790, 558)
        wait(
            lambda: any(
                task["agent"] == "clodagy:recipe"
                for task in workspace()["projects"][index]["sessions"].values()
            )
        )

    def check_events(*expected):
        actual = events()
        assert actual == list(expected), actual

    def set_capacity(value, expected=None):
        saved = value if expected is None else expected
        click(263, 129)
        key("ctrl+a")
        x("type", value)
        key("Return")
        click(323, 131)
        wait(lambda: capacity.is_file() and capacity.read_text().strip() == str(saved))

    def select_project(index):
        click(105, 383 + index * 35)
        wait(lambda: workspace()["current"] == index)

    def release(stage):
        (base / f"release-{stage}").touch()

    def scroll(direction, x_pos, y_pos):
        x("mousemove", x_pos, y_pos, "click", "--repeat", 8, direction)
        time.sleep(.45)

    def serial_scenario():
        click(106, 187)
        time.sleep(.45)
        empty = queue_header()
        key("ctrl+alt+b")
        run_recipe(0)
        wait(lambda: events() == ["oficina inicio"])
        click(105, 418)
        wait(lambda: workspace()["current"] == 1)
        key("ctrl+alt+t")
        wait(lambda: (base / "claude-start").exists())
        time.sleep(0.65)
        key("ctrl+alt+u")
        time.sleep(0.45)
        capture("claude")
        assert queue_header() != empty
        click(255, 533)  # Cancelar somente o npm interceptado no Claude.
        status = base / "cancel-status"
        wait(lambda: status.is_file() and status.read_text() == "126")
        assert events() == ["oficina inicio"]
        key("Escape")
        run_recipe(1)
        click(106, 187)
        time.sleep(0.45)
        capture("receitas")
        assert events() == ["oficina inicio"]
        click(146, 344)  # Abrir a tarefa que ocupa a vaga.
        wait(lambda: workspace()["current"] == 0)
        click(106, 187)
        release("oficina")
        wait(lambda: "loja inicio" in events())
        (base / "continue").touch()  # O mesmo agente ainda pode iniciar outra validação.
        time.sleep(0.55)
        capture("liberacao")
        assert events() == ["oficina inicio", "oficina fim", "loja inicio"]
        release("loja")
        wait(lambda: "retomado inicio" in events())
        release("retomado")
        wait(lambda: (base / "claude-finished").exists())
        assert events() == [
            "oficina inicio",
            "oficina fim",
            "loja inicio",
            "loja fim",
            "retomado inicio",
            "retomado fim",
        ]
        wait(lambda: queue_header() == empty)
        capture("vazia")
        print(
            "OK. Duas receitas em projetos distintos, cancelamento sem encerrar o Claude e liberação sequencial."
        )

    def parallel_scenario():
        key("ctrl+alt+u")
        assert not capacity.exists()
        capture("capacidade-padrao")
        set_capacity(9, expected=8)
        set_capacity(0, expected=1)
        set_capacity(2)
        x("mousemove", 1, 739)
        time.sleep(.45)
        configured = queue_header()
        key("Escape")
        key("ctrl+alt+b")
        run_recipe(0)
        wait(lambda: (base / "worker-oficina").is_file())
        select_project(1)
        run_recipe(1)
        wait(lambda: (base / "worker-loja").is_file())
        select_project(2)
        run_recipe(2)
        key("ctrl+alt+u")
        time.sleep(1.3)
        check_events("oficina inicio", "loja inicio")
        capture("paralelas")
        if out:
            x("windowsize", window, 500, 430)
            time.sleep(.4)
            geometry = x("getwindowgeometry", "--shell", window).splitlines()
            assert "WIDTH=500" in geometry and "HEIGHT=430" in geometry, geometry
            capture("paralelas-500", 500, 430)
            scroll(5, 440, 380)
            capture("espera-500", 500, 430)
            scroll(4, 440, 380)
            x("windowsize", window, 1130, 740)
            time.sleep(.45)

        key("Escape")
        key("ctrl+alt+t")
        wait(lambda: (base / "claude-start").exists())
        time.sleep(.65)
        key("ctrl+alt+u")
        capture("duas-esperas")
        scroll(5, 800, 600)
        capture("cancelar-espera")
        click(255, 600)  # Cancelar a espera da ferramenta do Claude.
        status = base / "cancel-status"
        wait(lambda: status.is_file() and status.read_text() == "126")
        os.kill(int((base / "claude-start").read_text()), 0)
        check_events("oficina inicio", "loja inicio")

        scroll(4, 800, 600)
        set_capacity(1)
        capture("capacidade-reduzida")
        check_events("oficina inicio", "loja inicio")
        release("oficina")
        wait(lambda: "oficina fim" in events())
        time.sleep(.65)
        check_events("oficina inicio", "loja inicio", "oficina fim")
        capture("espera-com-uma-vaga")

        set_capacity(2)
        wait(lambda: (base / "worker-painel").is_file())
        check_events("oficina inicio", "loja inicio", "oficina fim", "painel inicio")
        capture("espera-liberada")
        (base / "continue").touch()
        time.sleep(.55)
        assert "retomado inicio" not in events()
        release("loja")
        wait(lambda: "retomado inicio" in events())
        release("retomado")
        wait(lambda: (base / "claude-finished").exists())
        release("painel")
        wait(lambda: "painel fim" in events())
        completed = (
            "oficina inicio", "loja inicio", "oficina fim", "painel inicio",
            "loja fim", "retomado inicio", "retomado fim", "painel fim",
        )
        check_events(*completed)

        stop()
        launch()
        key("ctrl+alt+u")
        x("mousemove", 1, 739)
        wait(lambda: queue_header() == configured)
        capture("capacidade-restaurada")
        assert capacity.read_text().strip() == "2"
        check_events(*completed)
        print("OK. Duas validações simultâneas, cancelamento de espera, redução, aumento e reinício.")

    try:
        launch()
        check_events()
        if parallel:
            parallel_scenario()
        else:
            serial_scenario()
    except Exception:
        capture(f"falha-{scenario}")
        raise
    finally:
        stop()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, help="Capturas da fila para revisão visual.")
    parser.add_argument("--scenario", choices=("both", "serial", "parallel"), default="both")
    parser.add_argument("--light", action="store_true", help="Usa o tema claro.")
    args = parser.parse_args()
    if args.out:
        args.out.mkdir(parents=True, exist_ok=True)
    scenarios = ("serial", "parallel") if args.scenario == "both" else (args.scenario,)
    for scenario in scenarios:
        with tempfile.TemporaryDirectory(prefix="clodagy-queue-") as directory:
            validate(Path(directory), args.binary.resolve(strict=True), args.out, scenario, args.light)
