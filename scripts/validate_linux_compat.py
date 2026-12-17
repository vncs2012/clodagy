#!/usr/bin/python3
"""Exercise the real GUI with an extracted Ubuntu 22.04 library tree, without installing it."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from PIL import ImageGrab
from validate_navigation import ROOT, key, project, x


def run(root, binary, out):
    lib = root / "lib/x86_64-linux-gnu"
    usr = root / "usr/lib/x86_64-linux-gnu"
    loader = lib / "ld-linux-x86-64.so.2"
    assert "2.35" in subprocess.check_output([loader, "--version"], text=True).splitlines()[0]
    with tempfile.TemporaryDirectory(prefix="clodagy-compat-") as d:
        base = Path(d)
        task = project(base, "Oficina", 1, "Conferir o ambiente")
        (base / "workspace.json").write_text(json.dumps(
            dict(version=3, next=2, projects=[task], selected_agent="codex")))
        env = {k: os.environ[k] for k in ("DISPLAY", "XAUTHORITY", "XDG_RUNTIME_DIR") if k in os.environ}
        env.update(HOME=d, CLODAGY_CONFIG_DIR=d, XDG_CONFIG_HOME=d, PATH=d, LANG="C.UTF-8",
                   LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="4", XKB_CONFIG_ROOT=str(root / "usr/share/X11/xkb"),
                   XCOMPOSEFILE=str(root / "usr/share/X11/locale/en_US.UTF-8/Compose"),
                   LIBGL_DRIVERS_PATH=str(usr / "dri"),
                   __EGL_VENDOR_LIBRARY_FILENAMES=str(root / "usr/share/glvnd/egl_vendor.d/50_mesa.json"))
        app = subprocess.Popen([loader, "--library-path", f"{lib}:{usr}", binary], cwd=d, env=env)
        try:
            for _ in range(100):
                assert app.poll() is None, "Falha ao carregar o aplicativo"
                result = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(app.pid)],
                                        text=True, capture_output=True)
                if result.stdout.strip():
                    break
                time.sleep(.1)
            window = result.stdout.splitlines()[0]
            x("windowmove", window, 0, 0, "windowsize", window, 1140, 820, "windowfocus", window)
            time.sleep(1)
            def screen():
                return ImageGrab.grab(bbox=(0, 0, 1140, 820), xdisplay=env["DISPLAY"])
            before = screen()
            key("ctrl+alt+e")
            time.sleep(.8)
            after = screen()
            assert before.crop((0,100,1000,700)).tobytes() != after.crop((0,100,1000,700)).tobytes()
            mappings = Path(f"/proc/{app.pid}/maps").read_text()
            for library in (lib / "libc.so.6", lib / "libm.so.6", usr / "libX11.so.6"):
                assert str(library.resolve()) in mappings, library
            if out:
                out.mkdir(parents=True, exist_ok=True)
                after.save(out / "jammy.png")
            key("Escape")
            key("ctrl+alt+q")
            assert app.wait(timeout=8) == 0
            print("OK. glibc 2.35 e X11 do Ubuntu 22.04. Janela, atalhos, troca de tela e saída.")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=6)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    run(args.root.resolve(), args.binary.resolve(), args.out)
