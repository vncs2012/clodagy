#!/usr/bin/python3
"""Comparação local com duas CLIs simuladas, git e X11. Não usa contas ou rede."""

import argparse
import fcntl
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time

OBJECTIVE = "Revisar cadastro"


def cli(name):
    if "--version" in sys.argv:
        print("fixture 1.0")
        return
    if "--help" in sys.argv:
        print("app-server resume" if name == "codex" else "acp")
        return

    def send(**fields):
        print(json.dumps({"jsonrpc": "2.0", **fields}), flush=True)

    for line in sys.stdin:
        frame = json.loads(line)
        method = frame.get("method")
        rid = frame.get("id")
        if method == "initialize":
            send(id=rid, result={"protocolVersion": 1})
        elif method == "thread/start":
            send(id=rid, result={"thread": {"id": "fixture"}})
        elif method == "session/new":
            send(id=rid, result={"sessionId": "fixture"})
        elif method in ("turn/start", "session/prompt"):
            key = "input" if method == "turn/start" else "prompt"
            text = frame["params"][key][0]["text"]
            assert text == OBJECTIVE
            assert Path("app.txt").read_text() == "base\n"
            Path("app.txt").write_text(f"{name}\n")
            Path("notas.md").write_text(f"Revisão independente de {name}\n")
            with (Path(os.environ["HOME"]) / "invocations").open("a") as f:
                f.write(json.dumps([name, os.getcwd(), text]) + "\n")
            if method == "turn/start":
                send(id=rid, result={"turn": {"id": "t", "status": "inProgress"}})
                send(
                    method="item/completed",
                    params={
                        "threadId": "fixture",
                        "item": {
                            "type": "agentMessage",
                            "text": "Cadastro revisado pelo Codex.",
                        },
                    },
                )
                send(
                    method="turn/completed",
                    params={"threadId": "fixture", "turn": {"status": "completed"}},
                )
            else:
                send(
                    method="session/update",
                    params={
                        "sessionId": "fixture",
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": {
                                "type": "text",
                                "text": "Revisado pelo Antigravity.",
                            },
                        },
                    },
                )
                send(id=rid, result={"stopReason": "end_turn"})


def wait(fn, timeout=18):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            if result := fn():
                return result
        except (KeyError, IndexError, FileNotFoundError, json.JSONDecodeError):
            pass
        time.sleep(0.08)
    raise AssertionError(f"Tempo esgotado: {fn}")


def validate(root, binary, captures, evidence=False):
    from PIL import ImageGrab
    from validate_navigation import project as test_project

    work, cfg, tools = (root / name for name in ("Oficina", "config", "bin"))
    for folder in (work, cfg, tools):
        folder.mkdir()
    for name in ("codex", "agy"):
        (tools / name).symlink_to(Path(__file__).resolve())
    # Give the test explicit control of the instant a real worktree becomes ready.
    gate = root / "pausar-git"
    wrapper = tools / "git"
    wrapper.write_text("""#!/bin/sh
case " $* " in
    *" worktree add "*)
        if [ -f "$HOME/pausar-git" ]; then
            touch "$HOME/git-em-espera"
            while [ -f "$HOME/pausar-git" ]; do sleep 0.05; done
        fi ;;
esac
exec /usr/bin/git "$@"
""")
    wrapper.chmod(0o700)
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
        HOME=str(root),
        PATH=f"{tools}:/usr/bin:/bin",
        CLODAGY_CONFIG_DIR=str(cfg),
        LANG="C.UTF-8",
    )

    def git(*args, cwd=work):
        return subprocess.check_output(
            [
                "git",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.com",
                *args,
            ],
            cwd=cwd,
            env=env,
            text=True,
        ).strip()

    git("init", "-b", "principal")
    (work / "app.txt").write_text("base\n")
    test_recipe = 'printf \'%s\\n\' "$PWD" >> "$HOME/validou"\ngrep -q codex app.txt\n'
    if evidence:
        (work / "sinal.txt").write_text("antes\n")
        test_recipe = """printf '%s\\n' "$PWD" >> "$HOME/validou"
grep -q codex app.txt || exit 1
cat sinal.txt > "$HOME/sinal-observado"
touch "$HOME/receita-iniciada"
while [ -f "$HOME/bloquear-receita" ]; do sleep .05; done
"""
    (work / "teste.sh").write_text(test_recipe)
    git("add", ".")
    git("commit", "-m", "Base")
    oid = git("rev-parse", "HEAD")
    (work / "app.txt").write_text("rascunho principal\n")
    state = cfg / "workspace.json"
    state.write_text(
        json.dumps(
            {
                "selected_agent": "codex",
                "projects": [
                    {
                        "dir": str(work),
                        "sessions": {},
                        "dock": [{"Tabs": {"ids": [], "selected": 0}}, 1],
                        "recipes": [
                            {
                                "name": "Cadastro",
                                "folder": "",
                                "command": "sh teste.sh",
                                "kind": "Validation",
                            }
                        ],
                    },
                    test_project(root, "Loja", 20, "Pausa local"),
                ],
                "next": 21,
            }
        )
    )
    xd = shutil.which("xdotool")

    def x(*args):
        return subprocess.check_output(
            [xd, *map(str, args)], timeout=12, text=True
        ).strip()

    def start():
        proc = subprocess.Popen([binary, "--barra-do-sistema", work], env=env)
        win = x("search", "--sync", "--onlyvisible", "--pid", proc.pid).splitlines()[0]
        x("windowmove", win, 0, 0, "windowsize", win, 1280, 800, "windowfocus", win)
        time.sleep(2)
        return proc, win

    def click(xpos, ypos):
        x("mousemove", xpos, ypos)
        time.sleep(0.15)
        x("click", 1)
        time.sleep(0.25)

    def b_primary():
        # The error explanation can wrap to another line. Locate the filled
        # action in B rather than guessing the height of the localized message.
        pixels = ImageGrab.grab(bbox=(645, 245, 1248, 510)).convert("RGB").load()
        for yy in range(250):
            run = 0
            for xx in range(590):
                r, g, b = pixels[xx, yy]
                hit = g - r > 65 and g > b > r and pixels[xx, yy + 6] == (r, g, b)
                run = run + 1 if hit else 0
                if run >= 28:
                    return 645 + xx - 14, 245 + yy + 3
        return None

    def key(k):
        x("key", "--clearmodifiers", k)
        time.sleep(0.3)

    def snap(tag):
        if captures:
            captures.mkdir(exist_ok=True, parents=True)
            geom = x("getwindowgeometry", "--shell", win)
            size = dict(line.split("=", 1) for line in geom.splitlines() if "=" in line)
            ImageGrab.grab(bbox=(0, 0, int(size["WIDTH"]), int(size["HEIGHT"]))).save(
                captures / f"{tag}.png"
            )

    def project():
        return json.loads(state.read_text())["projects"][0]

    def record():
        return project()["comparisons"][-1]

    def messages():
        log = root / "invocations"
        return (
            [json.loads(line) for line in log.read_text().splitlines()]
            if log.exists()
            else []
        )

    def validations():
        return [a.get("validation") or {} for a in record()["attempts"]]

    def codes():
        return [validation.get("code") for validation in validations()]

    proc, win = start()
    frozen = False
    try:
        key("ctrl+alt+m")
        time.sleep(0.7)
        snap("comparar-criar")
        click(260, 240)  # Objetivo comum no formulário centralizado.
        x("type", "--clearmodifiers", "--delay", 30, OBJECTIVE)
        gate.touch()
        click(212, 615)  # Criar e iniciar A.
        wait(lambda: (root / "git-em-espera").exists())
        key("ctrl+alt+k")
        x("type", "Pausa local")
        key("Return")
        wait(lambda: json.loads(state.read_text()).get("current") == 1)
        assert not messages()
        gate.unlink()

        def completed(i):
            task = record()["attempts"][i]["task"]
            return (
                project()["sessions"][str(task)]["chat"].get("outcome") == "Completed"
            )

        wait(lambda: len(messages()) == 1 and completed(0))
        r = record()
        assert r["base"] == oid and r["objective"] == OBJECTIVE
        assert r["attempts"][1]["tree"] is None and r["attempts"][1]["task"] is None
        assert json.loads(state.read_text())["current"] == 1
        key("ctrl+alt+k")
        x("type", OBJECTIVE)
        key("Return")
        wait(lambda: json.loads(state.read_text()).get("current", 0) == 0)
        key("ctrl+alt+m")
        (work / "posterior.txt").write_text("apenas na principal\n")
        git("add", "posterior.txt")
        git("commit", "-m", "Avanço após A")
        click(696, 274)
        snap("comparar-confirmar")
        click(844, 336)
        assert len(messages()) == 1 and record()["attempts"][1]["tree"] is None
        click(696, 274)
        # Lose access to the source just while B is preparing its worktree.
        offline = root / "projeto-temporariamente-indisponivel"
        work.rename(offline)
        try:
            click(731, 334)
            wait(lambda: record()["attempts"][1]["issue"])
            assert record()["attempts"][1]["tree"] is None and len(messages()) == 1
            snap("comparar-falha-parcial")
        finally:
            offline.rename(work)
        click(*wait(b_primary))
        click(*wait(b_primary))
        wait(lambda: len(messages()) == 2 and completed(1))
        dirs = []
        for i, (profile, cwd, text) in enumerate(messages()):
            assert profile == ("codex", "agy")[i] and text == OBJECTIVE
            d = Path(cwd)
            r = record()["attempts"][i]
            assert d.samefile(r["tree"]["dir"]), (d, r)
            assert git("rev-parse", "HEAD", cwd=d) == oid, (
                d,
                git("rev-parse", "HEAD", cwd=d),
                oid,
            )
            assert git("branch", "--show-current", cwd=d) == r["tree"]["branch"]
            assert (d / "app.txt").read_text() == f"{profile}\n" and not (
                d / "posterior.txt"
            ).exists()
            dirs.append(d)
        assert dirs[0] != dirs[1] and git("rev-parse", "HEAD") != oid
        assert (work / "app.txt").read_text() == "rascunho principal\n"
        if evidence:
            identity = record()["id"]
            paths = [cfg / "comparison-evidence" / f"{identity}-{side}.json" for side in (0, 1)]
            gate = root / "bloquear-receita"
            gate.touch()

            def reports():
                return [json.loads(path.read_text()) for path in paths]

            def commands():
                log = root / "validou"
                return log.read_text().splitlines() if log.exists() else []

            def terminal_reports():
                results = reports()
                if [r["code"] for r in results] == [0, 1]:
                    return results

            try:
                with (cfg / "claude-validation.lock").open("a+") as occupied:
                    fcntl.flock(occupied, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    click(94, 630)
                    pending = wait(reports)
                    wait(lambda: [check.get("task") for check in validations()] == [
                        report["task"] for report in pending
                    ])
                    tickets = [report["ticket"] for report in pending]
                    assert all(
                        report["queued_at"] is not None
                        and report["started_at"] is None
                        and report["wait_ms"] is None
                        and report["checkout"] is None
                        and report["code"] is None
                        for report in pending
                    ), pending
                    (dirs[0] / "sinal.txt").write_text("editado na fila\n")
                    time.sleep(.45)
                    assert reports() == pending and not commands()
                    snap("evidence-aguardando")

                wait(lambda: (root / "receita-iniciada").exists())
                assert (root / "sinal-observado").read_text() == "editado na fila\n"
                wait(lambda: validations()[0].get("started_at", 0) > 0)
                snap("evidence-em-execucao")
                proc.send_signal(signal.SIGSTOP)
                frozen = True
                status = Path(f"/proc/{proc.pid}/status")
                wait(lambda: "State:\tT" in status.read_text())
            finally:
                gate.unlink(missing_ok=True)

            observed = wait(terminal_reports)
            assert [r["ticket"] for r in observed] == tickets
            assert codes()[0] is None
            assert all(
                report["checkout"]["head"] == oid
                and report["checkout"]["fingerprint"]
                and report["started_at"] >= report["queued_at"]
                and report["wait_ms"] >= 350
                and report["run_ms"] is not None
                and report["error"] is None
                for report in observed
            ), observed
            before = commands()
            assert sorted(before) == sorted(str(directory) for directory in dirs)
            proc.kill()
            proc.wait(timeout=8)
            frozen = False

            proc, win = start()
            key("ctrl+alt+m")
            wait(lambda: codes() == [0, 1])
            assert commands() == before and reports() == observed
            a_validation = record()["attempts"][0]["validation"]
            assert a_validation["fingerprint"] == observed[0]["checkout"]["fingerprint"]
            snap("evidence-recuperada")

            click(93, 490)  # Repetir apenas A, sem modificar sua worktree.
            wait(lambda: reports()[0]["ticket"] != tickets[0] and reports()[0]["code"] == 0)
            repeated = reports()
            assert repeated[0]["checkout"] == observed[0]["checkout"]
            assert repeated[1] == observed[1] and commands() == before + [str(dirs[0])]
            wait(lambda: validations()[0].get("ticket") == repeated[0]["ticket"] and codes()[0] == 0)
            snap("evidence-revalidacao-a")
            print("OK. Carimbo após obter vaga e resultados recuperados sem reexecutar os testes.")
            return

        click(94, 630)

        wait(lambda: codes() == [0, 1])
        assert {
            Path(s).resolve() for s in (root / "validou").read_text().splitlines()
        } == {d.resolve() for d in dirs}
        assert all(
            a["validation"]["head"] == oid and a["validation"]["elapsed_ms"] is not None
            for a in record()["attempts"]
        )
        click(202, 340)
        wait(lambda: record()["selected"] == 0)
        snap("comparar-amplo")
        x("mousemove", 620, 680, "click", "--repeat", 10, 5)
        time.sleep(0.35)
        snap("comparar-diffs")

        def selected_label():
            x("mousemove", 601, 691)
            time.sleep(0.2)
            return ImageGrab.grab(bbox=(38, 614, 155, 630)).tobytes()

        original = selected_label()
        click(260, 625)
        click(75, 695)
        assert selected_label() != original
        snap("comparar-arquivo-novo")
        # The shorter untracked-file preview moves the selector by one row.
        click(260, 646)
        click(75, 682)
        x("mousemove", 620, 680, "click", "--repeat", 6, 5)
        assert selected_label() == original
        x("mousemove", 620, 680, "click", "--repeat", 10, 4)
        time.sleep(0.35)
        click(66, 340)
        key("ctrl+alt+m")
        x("windowsize", win, 500, 430)
        time.sleep(0.7)
        snap("comparar-compacto")
        click(160, 190)
        snap("comparar-compacto-b")
        x("windowsize", win, 1280, 800)
        # All asserted evidence has reached disk. Reopen after process termination,
        # which also exercises recovery without a graceful shutdown or implicit restart.
        proc.terminate()
        proc.wait(timeout=8)
        old = record()
        saved = json.loads(state.read_text())
        saved.update(light=True, follow_system_theme=False)
        state.write_text(json.dumps(saved))
        proc, win = start()
        key("ctrl+alt+m")
        time.sleep(0.7)
        assert record() == old and codes() == [0, 1] and len(messages()) == 2
        assert len((root / "validou").read_text().splitlines()) == 2
        snap("comparar-claro")
        (dirs[1] / "app.txt").write_text("agora codex passa\n")
        click(700, 522)
        time.sleep(0.5)
        assert (
            codes() == [0, 1] and len((root / "validou").read_text().splitlines()) == 2
        )
        snap("comparar-mudou")
        click(693, 490)
        wait(lambda: codes() == [0, 0])
        assert record()["attempts"][0]["validation"] == old["attempts"][0]["validation"]
        assert (
            record()["attempts"][1]["validation"]["fingerprint"]
            != old["attempts"][1]["validation"]["fingerprint"]
        )
        assert (
            len(messages()) == 2
            and len((root / "validou").read_text().splitlines()) == 3
        )
        print(
            "OK · consentimento, commit fixo, pastas isoladas, códigos 0/1, escolha preservada e reabertura."
        )
    except Exception:
        if evidence and proc.poll() is None:
            snap("evidence-falha")
        raise
    finally:
        if proc.poll() is None:
            if frozen:
                proc.kill()
            else:
                proc.terminate()
            proc.wait(timeout=8)


if __name__ == "__main__":
    if Path(sys.argv[0]).name in ("codex", "agy"):
        cli(Path(sys.argv[0]).name)
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument(
            "--binary", type=Path, default=Path("target/release/clodagy")
        )
        parser.add_argument("--screenshots", type=Path)
        parser.add_argument("--evidence", action="store_true", help="Verifica o carimbo e a recuperação da validação.")
        args = parser.parse_args()
        with tempfile.TemporaryDirectory(prefix="clodagy-comparar-") as tmp:
            validate(Path(tmp), args.binary.resolve(), args.screenshots, args.evidence)
