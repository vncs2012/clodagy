#!/usr/bin/python3
"""Valida a Central de diagnóstico em Xvfb com CLIs e tmux simulados."""
import argparse
from contextlib import closing, contextmanager
import ctypes as C
import json
import os
from pathlib import Path
import select
import shutil
import socket
import subprocess
import tempfile
import time

from validate_chat import wait


ROOT = Path(__file__).resolve().parents[1]
PRIVATE = "marcador-pessoal-qa"
LIVE_KEY = "a" * 32
ENDED_KEY = "b" * 32


def clipboard(display):
    """Read the X11 CLIPBOARD selection without requiring xclip."""
    x = C.CDLL("libX11.so.6")
    window = atom = C.c_ulong
    pointer = C.c_void_p
    bindings = {
        "XOpenDisplay": ([C.c_char_p], pointer),
        "XCloseDisplay": ([pointer], C.c_int),
        "XDefaultRootWindow": ([pointer], window),
        "XCreateSimpleWindow": ([pointer, window, C.c_int, C.c_int,
                               C.c_uint, C.c_uint, C.c_uint, C.c_ulong, C.c_ulong], window),
        "XInternAtom": ([pointer, C.c_char_p, C.c_int], atom),
        "XConvertSelection": ([pointer, atom, atom, atom, window, C.c_ulong], C.c_int),
        "XFlush": ([pointer], C.c_int),
        "XCheckTypedWindowEvent": ([pointer, window, C.c_int, pointer], C.c_int),
        "XGetWindowProperty": ([pointer, window, atom, C.c_long, C.c_long, C.c_int,
                                atom, C.POINTER(atom), C.POINTER(C.c_int), C.POINTER(C.c_ulong),
                                C.POINTER(C.c_ulong), C.POINTER(pointer)], C.c_int),
        "XFree": ([pointer], C.c_int),
    }
    for name, (args, result) in bindings.items():
        method = getattr(x, name)
        method.argtypes, method.restype = args, result
    connection = x.XOpenDisplay(display.encode())
    assert connection, f"Display indisponível: {display}"
    try:
        receiver = x.XCreateSimpleWindow(connection, x.XDefaultRootWindow(connection),
                                         0, 0, 1, 1, 0, 0, 0)
        field, text, selection = (x.XInternAtom(connection, name, 0) for name in
                                  (b"CLODAGY_TEST_CLIPBOARD", b"UTF8_STRING", b"CLIPBOARD"))
        x.XConvertSelection(connection, selection, text, field, receiver, 0)
        x.XFlush(connection)
        event = (C.c_long * 24)()
        wait(lambda: x.XCheckTypedWindowEvent(connection, receiver, 31, event), seconds=3)
        actual, bits, count, left, data = atom(), C.c_int(), C.c_ulong(), C.c_ulong(), pointer()
        result = x.XGetWindowProperty(connection, receiver, field, 0, 16384, 1, 0,
                                      C.byref(actual), C.byref(bits), C.byref(count),
                                      C.byref(left), C.byref(data))
        try:
            assert result == 0 and left.value == 0
            return C.string_at(data, count.value).decode() if count.value else ""
        finally:
            if data:
                x.XFree(data)
    finally:
        x.XCloseDisplay(connection)


@contextmanager
def process(*args, **kwargs):
    child = subprocess.Popen(*args, **kwargs)
    try:
        yield child
    finally:
        if child.poll() is None:
            child.terminate()
        try:
            child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait(timeout=5)


@contextmanager
def display_server(xvfb):
    reader, writer = os.pipe()
    try:
        command = [xvfb, "-displayfd", str(writer), "-screen", "0", "1280x1024x24",
                   "-nolisten", "tcp"]
        with tempfile.TemporaryFile() as log, process(command, pass_fds=(writer,), stderr=log):
            if not select.select([reader], [], [], 10)[0]:
                log.seek(0)
                error = log.read(600).decode(errors="replace").strip()
                raise RuntimeError(f"O Xvfb não anunciou um display. {error}")
            number = os.read(reader, 32).decode().strip()
            assert number.isdigit(), number
            yield f":{number}"
    finally:
        os.close(reader)
        os.close(writer)


def fixture(base, pid, light):
    config, bins, project = base / "config", base / "bin", base / f"Oficina-{PRIVATE}"
    second_project = base / f"Retomada-{PRIVATE}"
    for folder in (config, bins, project, second_project):
        folder.mkdir()

    def executable(name, body, permissions=0o755):
        path = bins / name
        path.write_text("#!/bin/sh\n" + body)
        path.chmod(permissions)
        return path

    forbidden = base / "execucao-indevida"
    probe = base / "consultas-codex"
    unexpected = f'echo "$*" >> "{forbidden}"\nexit 20\n'
    executable("codex", f"""case "$1" in
--version) echo version >> "{probe}"; echo 'codex-cli 1.2.3 {PRIVATE}'; exit 0;;
--help) echo help >> "{probe}"; echo '  app-server'; exit 0;;
esac
{unexpected}""")
    for command in ("claude", "agy", "opencode"):
        # Override the entire built-in catalog, including possible system-wide launchers.
        executable(command, f'case "$1" in --version) exit 2;; esac\n{unexpected}')
    executable("tmux", f'''case "$*" in *list-panes*) echo '{pid} 0'; exit 0;; esac
{unexpected}''')
    executable("codex-laboratorio", unexpected)
    manual = executable(f"cli-{PRIVATE}", unexpected)

    def conversation(name, **chat):
        return dict(name=name, agent="codex", tool="Codex CLI",
                    chat=dict(agent="codex", caption="Codex CLI",
                              messages=[dict(author=PRIVATE, text=PRIVATE)], **chat))

    sessions = {
        "1": conversation(f"Retomar cadastro {PRIVATE}", status=PRIVATE,
                          native_session=f"nativa-{PRIVATE}"),
        "2": conversation("Conversa concluída", outcome="Completed"),
        "3": conversation("Conversa com falha", outcome="Failed", status=PRIVATE),
        "4": dict(name="Terminal ativo NUVEM", agent="local-7", tool=PRIVATE, persistent={"4": LIVE_KEY}),
        "5": dict(name="Terminal encerrado", agent="local-7", tool=PRIVATE, persistent={"5": ENDED_KEY}),
        "6": conversation("Conversa sem execução"),
    }
    sessions["1"]["turn_pending"] = True
    interrupted = dict(dir=str(second_project), sessions={"1": sessions.pop("1")},
                       dock=[{"Tabs": {"ids": [1], "selected": 0}}, 1])
    spec = dict(dir=str(project), sessions=sessions, dock=[{"Tabs": {"ids": [6], "selected": 0}}, 6])
    manual_entry = dict(id="local-7", name=f"Ferramenta {PRIVATE}", exe=str(manual),
                        args=[f"token-{PRIVATE}"])
    cfg = config / "workspace.json"
    cfg.write_text(json.dumps(dict(version=3, current=0, next=8, projects=[spec, interrupted],
                                   light=light, selected_agent="codex", manual=[manual_entry])))
    tmux = config / "tmux-terminals"
    tmux.mkdir(mode=0o700)
    return cfg, bins, manual, probe, forbidden, tmux / LIVE_KEY


def validate(base, binary, out, light, display, xdotool):
    with process(["/bin/sleep", "150"]) as pane:
        cfg, bins, manual, probe, forbidden, live_socket = fixture(base, pane.pid, light)
        env = {key: os.environ[key] for key in ("LD_LIBRARY_PATH", "XDG_RUNTIME_DIR")
               if key in os.environ}
        env.update(DISPLAY=display, HOME=str(base), PATH=f"{bins}:/usr/bin:/bin",
                   LANG="C.UTF-8", XDG_CONFIG_HOME=str(cfg.parent), CLODAGY_CONFIG_DIR=str(cfg.parent),
                   WINIT_UNIX_BACKEND="x11", LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="2")
        theme = "claro" if light else "escuro"

        def x(*args):
            return subprocess.check_output([xdotool, *map(str, args)], env=env, timeout=12).decode().strip()

        def click(left, top):
            x("mousemove", left, top)
            time.sleep(.12)
            x("click", 1)
            time.sleep(.25)

        def capture(name, width=1140, height=900):
            if out:
                from PIL import ImageGrab
                x("mousemove", 1, height - 1)
                shot = ImageGrab.grab(bbox=(0, 0, width, height), xdisplay=display)
                shot.save(out / f"{name}-{theme}.png")
                return shot
            return None

        with closing(socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)) as sock:
            sock.bind(str(live_socket))
            sock.listen(32)
            with process([binary], cwd=base, env=env) as app:
                window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
                try:
                    x("windowmove", window, 0, 0, "windowsize", window, 1140, 900, "windowfocus", window)
                    time.sleep(1.1)
                    wait(lambda: probe.exists() and "help" in probe.read_text())
                    x("key", "ctrl+alt+1")
                    time.sleep(.3)
                    click(517, 129)  # Diagnóstico, após Agendamentos.
                    capture("clis")
                    click(250, 242)  # Copiar relatório.
                    report = clipboard(display)
                    assert report.startswith("Diagnóstico do Clodagy\n"), report
                    for expected in ("Disponíveis: 3", "Executável inválido: 0", "Falha na verificação: 3",
                                     "Com suporte ao chat: 1", "tmux: Disponível", "Ativas: 1",
                                     "Encerradas: 2", "Interrompidas: 1", "Com falha: 1",
                                     "Sem execução: 1", "A confirmar: 0", "Terminais persistentes registrados: 2"):
                        assert expected in report, (expected, report)
                    for sensitive in (PRIVATE, str(base), LIVE_KEY, ENDED_KEY, "1.2.3"):
                        assert sensitive not in report
                    assert not forbidden.exists(), forbidden.read_text() if forbidden.exists() else ""

                    manual.chmod(0o644)
                    click(105, 242)  # Verificar novamente.
                    wait(lambda: probe.read_text().count("help") >= 2)
                    time.sleep(.5)
                    click(250, 242)
                    report = clipboard(display)
                    assert "Disponíveis: 2" in report and "Executável inválido: 1" in report, report

                    click(176, 282)  # Sessões.
                    before = capture("sessoes")
                    click(97, 663)  # Abrir a tarefa interrompida no outro projeto.
                    wait(lambda: json.loads(cfg.read_text())["current"] == 1)
                    x("key", "ctrl+alt+1")
                    time.sleep(.35)
                    click(407, 332)  # Somente persistentes.
                    after = capture("persistentes")
                    if out:
                        rows = (36, 420, 620, 705)
                        assert after.crop(rows).tobytes() != before.crop(rows).tobytes()
                    x("windowsize", window, 500, 430)
                    time.sleep(.45)
                    compact = capture("compacto", 500, 430)
                    x("mousemove", 245, 370, "click", "--repeat", 7, "--delay", 70, 5)
                    time.sleep(.35)
                    scrolled = capture("compacto-rolagem", 500, 430)
                    if out:
                        body = (15, 180, 485, 400)
                        assert scrolled.crop(body).tobytes() != compact.crop(body).tobytes()
                    assert not forbidden.exists(), forbidden.read_text() if forbidden.exists() else ""
                    print(f"OK no tema {theme}. Relatório seguro, consulta renovada e nenhum agente iniciado.")
                except Exception:
                    capture("falha")
                    raise


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, help="Diretório de capturas opcionais (requer Pillow).")
    args = parser.parse_args()
    xvfb, xdotool = shutil.which("Xvfb"), shutil.which("xdotool")
    if not (xvfb and xdotool):
        parser.error("Xvfb e xdotool são necessários no PATH.")
    binary = args.binary.resolve(strict=True)
    if args.out:
        args.out.mkdir(parents=True, exist_ok=True)
    with display_server(xvfb) as display:
        for light in (False, True):
            with tempfile.TemporaryDirectory(prefix="clodagy-diag-") as directory:
                validate(Path(directory), binary, args.out, light, display, xdotool)
