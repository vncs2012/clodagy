"""Validação X11 de uma build release real. Requer display de testes, xdotool e Pillow."""

import argparse
import hashlib
from itertools import groupby
import json
import os
import platform
import shlex
import shutil
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path

from PIL import ImageGrab
from linux_metrics import children, measure
from validate_chat import dialog_button_position

ROOT = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
parser.add_argument("--out", type=Path, required=True)
parser.add_argument("--light", action="store_true", help="Executa o ensaio de terminais e cadastro no tema claro.")
parser.add_argument(
    "--codex",
    type=Path,
    help="Executável Codex já instalado; exercita apenas o menu inicial.",
)
parser.add_argument(
    "--claude",
    type=Path,
    help="Claude Code instalado; valida o menu em paralelo ao Codex.",
)
parser.add_argument(
    "--layout-only",
    action="store_true",
    help="Executa o ensaio adicional de arraste de abas, renomeação e tema.",
)
parser.add_argument(
    "--profiles-only",
    action="store_true",
    help="Verifica perfis de execução locais em um HOME temporário.",
)
args = parser.parse_args()
args.binary = args.binary.resolve()
args.out.mkdir(exist_ok=True, parents=True)
assert os.environ.get("DISPLAY"), "Execute em um display X11 de testes."
xd = shutil.which("xdotool")
assert xd, "xdotool necessário"



def wait(f, timeout=10):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = f()
        if value:
            return value
        time.sleep(0.05)
    raise AssertionError("O evento esperado não ocorreu a tempo: " + str(f))


def exists(pid):
    return Path(f"/proc/{pid}").exists()


with tempfile.TemporaryDirectory(prefix="clodagy-validation-") as tmp:
    base = Path(tmp)
    project = base / "Oficina"
    project.mkdir()
    (base / "codex").mkdir()
    config = base / "config"
    cfg = config / "clodagy/workspace.json"
    cfg.parent.mkdir(parents=True)
    bindir = base / "bin"
    bindir.mkdir()
    if args.codex:
        (bindir / "codex").symlink_to(args.codex.resolve(strict=True))
    if args.claude:
        (bindir / "claude").symlink_to(args.claude.resolve(strict=True))
    env = {
        k: v
        for k, v in os.environ.items()
        if k
        in (
            "DISPLAY",
            "XAUTHORITY",
            "LD_LIBRARY_PATH",
            "LANG",
            "XDG_RUNTIME_DIR",
            "LIBGL_ALWAYS_SOFTWARE",
            "GALLIUM_DRIVER",
            "LP_NUM_THREADS",
        )
    }
    env.update(
        DISABLE_AUTOUPDATER="1",
        HOME=tmp,
        CODEX_HOME=str(base / "codex"),
        XDG_CONFIG_HOME=str(config),
        XDG_CACHE_HOME=str(base / "cache"),
        PATH=f"{bindir}:/usr/bin:/bin",
        TERM="xterm-256color",
    )
    # Real locally installed Python and script, explicitly registered as a generic CLI.
    executable = str(Path(sys.executable).resolve())
    cfg.write_text(
        json.dumps(
            {
                "manual": [
                    {
                        "id": "fixture",
                        "name": "Terminal de teste",
                        "exe": executable,
                        "args": [
                            str(ROOT / "scripts/terminal_fixture.py"),
                            "argumento com espaços",
                            "",
                        ],
                    }
                ],
                "selected_agent": "fixture",
                "light": args.light and not args.layout_only,
            }
        )
    )

    def launch():
        global proc, wid
        proc = sp.Popen([args.binary, "--barra-do-sistema", project], env=env)
        wid = (
            sp.check_output(
                [xd, "search", "--sync", "--onlyvisible", "--pid", str(proc.pid)],
                env=env,
                timeout=12,
            )
            .splitlines()[0]
            .decode()
        )
        x(
            "windowmove",
            wid,
            "0",
            "0",
            "windowsize",
            wid,
            "1130",
            "740",
            "windowfocus",
            wid,
        )
        time.sleep(1.5)
        wait(lambda: not children(proc.pid), 20)  # discovery workers finish

    def x(*cmd):
        sp.run([xd, *map(str, cmd)], env=env, check=True, timeout=5)

    def key(k):
        x("key", "--clearmodifiers", k)
        time.sleep(0.12)

    def click(xpos, ypos):
        x("mousemove", "--window", wid, xpos, ypos, "click", 1)
        time.sleep(0.13)

    def shot(name):
        ImageGrab.grab(xdisplay=env["DISPLAY"]).crop((0, 0, 1130, 740)).save(
            args.out / (name + ".png")
        )

    def logs():
        return {int(p.stem.split("-")[1]): p for p in project.glob("terminal-*.jsonl")}

    def events(pid):
        return [
            json.loads(line)
            for line in logs()[pid].read_text().splitlines()
            if line.endswith("]")
        ]

    def inputs(pid):
        return b"".join(bytes.fromhex(v) for k, v in events(pid) if k == "input")

    def new():
        before = set(logs())
        key("ctrl+alt+t")
        pid = wait(lambda: next(iter(set(logs()) - before), None))
        time.sleep(0.25)
        return pid

    def state():
        return json.loads(cfg.read_text())

    result = {
        "kernel": platform.release(),
        "arch": platform.machine(),
        "profile": "release",
        "theme": "light" if args.light else "dark",
        "display": env["DISPLAY"],
        "dimensions": [1130, 740],
        "scenarios": [],
    }
    result.update(
        binary_sha256=hashlib.sha256(args.binary.read_bytes()).hexdigest(),
        distribution=platform.freedesktop_os_release()["PRETTY_NAME"],
        libc=platform.libc_ver(),
        software_gl=env.get("LIBGL_ALWAYS_SOFTWARE"),
        mesa_threads=env.get("LP_NUM_THREADS"),
    )

    def verify_layout():
        launch()
        first, second = new(), new()

        def current_project():
            return state()["projects"][0]

        before = current_project()["dock"][0]["Tabs"]["ids"]
        x(
            "mousemove",
            "--window",
            wid,
            385,
            70,
            "mousedown",
            1,
            "sleep",
            ".12",
            "mousemove",
            "--window",
            wid,
            337,
            70,
            "sleep",
            ".12",
            "mousemove",
            "--window",
            wid,
            271,
            70,
            "sleep",
            ".36",
            "mouseup",
            1,
        )
        wait(lambda: current_project()["dock"][0]["Tabs"]["ids"] == before[::-1])
        assert exists(first) and exists(second)
        key("ctrl+alt+r")
        time.sleep(0.2)
        key("ctrl+a")
        x("type", "Revisao local")
        key("Return")
        wait(
            lambda: any(
                m["name"] == "Revisao local"
                for m in current_project()["sessions"].values()
            )
        )
        key("ctrl+alt+p")
        shot("opcoes")
        click(261, 262)
        wait(lambda: state()["light"])
        key("ctrl+alt+q")
        click(*wait(lambda: dialog_button_position(
            destructive=True,
            display=env["DISPLAY"],
        )))
        proc.wait(timeout=6)
        launch()
        assert not children(proc.pid)
        assert state()["light"] and any(
            m["name"] == "Revisao local" for m in current_project()["sessions"].values()
        )
        print("Abas reordenadas por arraste, renomeadas e restauradas com tema claro.")

    def verify_profiles():
        # These local test programs only record argv and enter the terminal fixture.
        fixture = shlex.join([executable, str(ROOT / "scripts/terminal_fixture.py")])
        audit = base / "perfil-invocado"
        for name in ("claude", "codex", "claude-empresa"):
            dest = bindir / name
            if dest.exists():
                dest.unlink()  # Only a link inside TemporaryDirectory.
            body = "#!/bin/sh\n"
            if name == "claude-empresa":
                body += f'echo invoked >> {shlex.quote(str(audit))}\nexec {fixture} empresa "$@"\n'
            else:
                body += 'case "$1" in --version) echo "fixture 1.0"; exit;; --help) echo "--profile <CONFIG_PROFILE_V2>"; exit;; esac\n'
                body += f'exec {fixture} "${{CLAUDE_CONFIG_DIR:-principal}}" "$@"\n'
            dest.write_text(body)
            dest.chmod(0o700)
        configdir = base / ".claude-estudio"
        configdir.mkdir()
        (configdir / "settings.json").write_text("{}")
        (base / "codex" / "equipe.config.toml").write_text("")
        # Each relaunch also checks stable IDs after re-discovery.
        cases = [
            ("profile:codex:equipe", ["principal", "--profile", "equipe"]),
            ("profile:home:claude:estudio", [str(configdir)]),
            ("profile:exec:claude:claude-empresa", ["empresa"]),
        ]
        for identity, expected in cases:
            saved = state()
            saved["selected_agent"] = identity
            cfg.write_text(json.dumps(saved))
            launch()
            assert not audit.exists(), "A descoberta executou um comando de perfil."
            assert state()["selected_agent"] == identity
            pid = new()
            assert ["argv", expected] in events(pid), events(pid)
            assert ["cwd", str(project)] in events(pid)
            assert any(
                m["agent"] == identity
                for m in state()["projects"][0]["sessions"].values()
            )
            key("q")
            wait(lambda: not exists(pid))
            key("ctrl+alt+q")
            proc.wait(timeout=6)
        assert audit.read_text().splitlines() == ["invoked"]
        print(
            "OK: comando de perfil, CLAUDE_CONFIG_DIR e Codex --profile. Descoberta sem execução dos wrappers."
        )

    try:
        if args.profiles_only:
            verify_profiles()
            sys.exit(0)
        if args.layout_only:
            verify_layout()
            sys.exit(0)
        launch()
        shot("projeto")
        measure(result["scenarios"], "Sem sessões", proc.pid, 0)
        first = new()
        assert ["cwd", str(project)] in events(first)
        assert ["argv", ["argumento com espaços", ""]] in events(first)
        key("s")
        wait(lambda: b"s" in inputs(first))
        key("Down")
        wait(lambda: b"\x1b[B" in inputs(first))
        key("ctrl+c")
        wait(lambda: ["interrupt", True] in events(first))
        key("m")
        click(610, 360)
        wait(lambda: b"\x1b[<0;" in inputs(first))
        key("l")
        if shutil.which("xclip"):
            picture = ImageGrab.grab(xdisplay=env["DISPLAY"])
            bands = [
                list(ys)
                for match, ys in groupby(
                    range(60, 680),
                    lambda y: picture.getpixel((990, y))[:3] == (16, 20, 26),
                )
                if match
            ]
            top = next(ys[0] for ys in bands if len(ys) > 150)
            left = next(x for x in range(200, 800) if picture.getpixel((x, top + 40))[:3] == (16, 20, 26))
            screen = picture.convert("L")
            y = max(
                range(top + 4, top + 23),
                key=lambda y: sum(
                    screen.getpixel((x, y)) > 140 for x in range(left + 5, left + 101)
                ),
            )
            x(
                "mousemove",
                "--window",
                wid,
                left + 6,
                y,
                "mousedown",
                1,
                "sleep",
                ".12",
                "mousemove",
                "--window",
                wid,
                left + 104,
                y,
                "sleep",
                ".15",
                "mouseup",
                1,
            )
            x(
                "keydown",
                "ctrl",
                "keydown",
                "shift",
                "key",
                "c",
                "sleep",
                ".2",
                "keyup",
                "shift",
                "keyup",
                "ctrl",
            )
            copied = sp.check_output(
                [shutil.which("xclip"), "-selection", "clipboard", "-o"],
                env=env,
                timeout=4,
            )
            assert copied.strip() == b"SELECIONAR", copied
            clip = sp.Popen(
                [shutil.which("xclip"), "-selection", "clipboard", "-i", "-loops", "1"],
                env=env,
                stdin=sp.PIPE,
                stdout=sp.DEVNULL,
                stderr=sp.DEVNULL,
            )
            clip.stdin.write("ação\nsegunda linha".encode())
            clip.stdin.close()
            key("ctrl+v")
            wait(
                lambda: "\x1b[200~ação\nsegunda linha\x1b[201~".encode()
                in inputs(first)
            )
            clip.wait(timeout=4)
        measure(result["scenarios"], "Uma CLI de teste em repouso", proc.pid, 1)
        other = base / "Outro projeto"
        other.mkdir()
        key("ctrl+alt+o")
        time.sleep(0.3)
        key("ctrl+a")
        x("type", str(other))
        key("Return")
        wait(lambda: len(state()["projects"]) == 2 and state()["current"] == 1)
        assert exists(first)
        # Let the new project list receive the pointer before clicking the first row.
        x("mousemove", "--window", wid, 100, 383)
        time.sleep(0.15)
        click(100, 383)
        wait(lambda: state()["current"] == 0)
        second = new()
        key("s")
        wait(lambda: b"s" in inputs(second))
        before = inputs(first)
        key("h")
        wait(lambda: b"h" in inputs(second))
        assert inputs(first) == before
        key("ctrl+alt+h")
        wait(lambda: "Split" in str(state()["projects"][0]["dock"]))
        original = next(v for k, v in events(first) if k == "size")
        wait(
            lambda: any(
                k == "size" and v[0] < original[0] * 0.7 for k, v in events(first)
            )
        )
        x("windowsize", wid, "1000", "620")
        time.sleep(0.4)
        x("windowsize", wid, "1130", "740")
        time.sleep(0.4)
        assert exists(first) and exists(second)
        third = new()
        key("ctrl+alt+j")
        fourth = new()
        shot("paineis")
        measure(result["scenarios"], "Quatro CLIs em repouso", proc.pid, 4)
        key("v")
        wait(lambda: any(k == "load-start" for k, v in events(fourth)))
        measure(result["scenarios"], "Rajada de saída", proc.pid, 4, 2.4)
        wait(lambda: ["load-end", True] in events(fourth))
        result["output_bytes"] = next(v for k, v in events(fourth) if k == "load-start")
        for _ in range(8):
            extra = new()
            key("q")
            wait(lambda: not exists(extra))
            time.sleep(0.15)
            key("ctrl+alt+w")
        measure(
            result["scenarios"],
            "Após oito ciclos de abertura e fechamento",
            proc.pid,
            4,
        )
        key("ctrl+alt+n")
        key("d")
        descendant = wait(
            lambda: next(
                (v for p in logs() for k, v in events(p) if k == "descendant"), None
            )
        )
        time.sleep(15)
        measure(result["scenarios"], "Repouso após uso", proc.pid, 4, 4)
        key("ctrl+alt+q")
        shot("fechamento")
        # Dialog buttons are found from the visible window in a fixed 1130 × 740 layout.
        click(*wait(lambda: dialog_button_position(
            destructive=True,
            display=env["DISPLAY"],
        )))
        proc.wait(timeout=6)
        assert all(not exists(p) for p in (first, second, third, fourth, descendant))
        saved = state()
        assert len(saved["projects"][0]["sessions"]) == 4
        launch()
        assert not children(proc.pid)
        assert saved["projects"][0]["dock"] == state()["projects"][0]["dock"]
        shot("restaurado")
        measure(result["scenarios"], "Reaberto com layout salvo", proc.pid, 0)
        # Register a real executable through the same form a user fills in.
        local = bindir / "cat"
        local.symlink_to("/bin/cat")
        key("ctrl+alt+a")
        click(1009, 107)  # Cadastrar CLI no cabeçalho de Agentes locais.
        time.sleep(0.3)
        picture = ImageGrab.grab(xdisplay=env["DISPLAY"])
        bands = []
        # Two single-line inputs and a taller JSON editor. The right end of
        # each field is uniform and differs from the dialog's inset margin.
        def band(y):
            fill = picture.getpixel((730, y))
            if fill == picture.getpixel((695, y)) and fill != picture.getpixel((300, y)):
                return fill
            return None

        for field, rows in groupby(range(220, 545), band):
            ys = list(rows)
            if field and 20 <= len(ys) <= 56:
                bands.append((ys[0] + ys[-1]) // 2)
        assert len(bands) == 3, bands
        for y, value in zip(bands, ["Leitor local", str(local), '["-u"]']):
            x("mousemove", "--window", wid, 467, y)
            time.sleep(0.12)
            x("click", 1)
            time.sleep(0.12)
            x("type", "--delay", 35, "--", value)
            time.sleep(0.15)
        save_pos = wait(lambda: dialog_button_position(display=env["DISPLAY"], bottom=620))
        x("mousemove", "--window", wid, *save_pos)
        time.sleep(0.12)
        x("click", 1)
        try:
            wait(lambda: any(
                m["name"] == "Leitor local" and m["args"] == ["-u"]
                for m in state()["manual"]
            ))
        except AssertionError:
            shot("erro-cadastro")
            raise
        wait(lambda: not children(proc.pid))
        key("ctrl+alt+b")
        key("ctrl+alt+t")
        cat = wait(
            lambda: next(
                (
                    pid
                    for helper in children(proc.pid)
                    for pid in children(helper)
                    if Path(f"/proc/{pid}/exe").resolve() == Path("/bin/cat").resolve()
                ),
                None,
            )
        )
        key("ctrl+d")
        wait(lambda: not exists(cat))
        key("ctrl+alt+w")
        local.unlink()
        key("ctrl+alt+t")
        time.sleep(0.3)
        assert not children(proc.pid)
        shot("executavel-removido")
        key("ctrl+alt+w")
        if args.codex:
            key("ctrl+alt+q")
            proc.wait(timeout=5)
            saved = state()
            # Restore a stopped Codex tab, then open the other installed CLI as a new task.
            saved["current"] = 0
            saved["next"] = 2
            saved["selected_agent"] = "claude" if args.claude else "codex"
            saved["projects"] = [{
                "dir": str(project),
                "sessions": {"1": {"name": "Codex", "agent": "codex", "tool": "Codex CLI"}},
                "dock": [{"Tabs": {"ids": [1], "selected": 0}}, 1],
            }]
            cfg.write_text(json.dumps(saved))
            launch()
            click(374, 114)  # Iniciar novo processo nesta aba
            wait(lambda: any(children(p) for p in children(proc.pid)))

            def terminal_has_text(left=244, right=1100):
                picture = (
                    ImageGrab.grab(xdisplay=env["DISPLAY"])
                    .crop((left, 230, right, 505))
                    .convert("L")
                )
                return sum(picture.histogram()[115:]) > 450

            wait(terminal_has_text, 30)
            key("Down")
            time.sleep(0.4)
            shot("codex")
            measure(result["scenarios"], "Codex no menu inicial", proc.pid, 1)
            if args.claude:
                assert state()["selected_agent"] == "claude"
                key("ctrl+alt+t")
                time.sleep(1)
                key("ctrl+alt+h")
                wait(lambda: terminal_has_text(690, 1100), 30)
                shot("agentes")
                measure(
                    result["scenarios"],
                    "Codex e Claude Code nos menus iniciais",
                    proc.pid,
                    2,
                )
        (args.out / "medicoes.json").write_text(
            json.dumps(result, indent=2, ensure_ascii=False) + "\n"
        )
    except Exception:
        shot("falha")
        raise
    finally:
        if "proc" in globals() and proc.poll() is None:
            owned = children(proc.pid)
            proc.terminate()
            proc.wait(timeout=5)
            # After abrupt GUI exit, allow each subreaper to finish its own tree.
            wait(
                lambda: all(
                    not exists(pid)
                    or Path(f"/proc/{pid}/stat")
                    .read_text()
                    .rsplit(")", 1)[1]
                    .split()[0]
                    == "Z"
                    for pid in owned
                )
            )
