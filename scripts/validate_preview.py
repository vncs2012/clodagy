#!/usr/bin/python3
"""Valida o preview com Chrome/Chromium instalado, um site de loopback e uma CLI de teste."""

import argparse
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time

from PIL import ImageGrab
from linux_metrics import measure
from validate_chat import wait
from validate_navigation import ROOT, click, key, project, x


def validate(base, binary, out, measure_hidden=False, light=False):
    requested = threading.Event()
    visits = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.end_headers()
            self.wfile.write(b"""<body style="background:#f6f8fa;color:#1f2937;font:18px sans-serif;padding:28px">
<h1>Cadastro</h1><p>Ambiente de teste local</p>
<label>Email <input placeholder="nome@exemplo.local"></label><p><button>Salvar cadastro</button></p>""")
            if measure_hidden:
                self.wfile.write(b"""<div id="counter"></div><script>
let n=0; setInterval(()=>document.getElementById('counter').textContent=++n, 50)
</script>""")
            if self.path == "/":
                visits.append(self.path)
                requested.set()

        def log_message(self, *_):
            pass

    with HTTPServer(("127.0.0.1", 0), Handler) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        work = base / "Oficina"
        config = base / "configuracao-em-caminho-propositalmente-longo-para-verificar-o-socket"
        bins = base / "bin"
        config.mkdir()
        bins.mkdir()
        (bins / "codex").symlink_to(ROOT / "scripts/validate_chat.py")
        case = project(base, "Oficina", 1, "Validar cadastro")
        case["sessions"]["1"]["preview_url"] = f"http://127.0.0.1:{server.server_port}/"
        (config / "workspace.json").write_text(
            json.dumps(dict(version=3, next=2, light=light, selected_agent="codex", projects=[case]))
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
            PATH=f"{bins}:/usr/bin:/bin",
            HOME=str(base),
            XDG_CONFIG_HOME=str(config),
            CLODAGY_CONFIG_DIR=str(config),
            LANG="C.UTF-8",
        )
        app = subprocess.Popen([binary, work], env=env, cwd=base)

        def page_at(left, top):
            # Sample the web page's own distinctive background, separately from the toolkit.
            img = ImageGrab.grab(bbox=(left, top, left + 5, top + 5), xdisplay=env["DISPLAY"])
            return all(
                target - 3 <= lo <= hi <= target + 3
                for (lo, hi), target in zip(img.convert("RGB").getextrema(), (246, 248, 250))
            )

        def snap(name, w, h):
            if out:
                x("mousemove", 2, 420)
                time.sleep(0.25)
                ImageGrab.grab(bbox=(0, 0, w, h), xdisplay=env["DISPLAY"]).save(
                    out / f"preview-{name}.png"
                )

        def sent():
            log = work / "eventos.jsonl"
            if log.exists():
                return [
                    frame["params"]["input"][0]["text"]
                    for _, _, frame in map(json.loads, log.read_text().splitlines())
                    if frame.get("method") == "turn/start"
                ]
            return []

        try:
            window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
            x("windowmove", window, 0, 0, "windowsize", window, 1440, 860, "windowfocus", window)
            time.sleep(1.5)
            click(550, 751)
            draft = "Conferir campo de email"
            x("type", draft)
            click(1140, 72)
            assert requested.wait(12), "O navegador não carregou a página local."
            wait(lambda: page_at(1330, 610))
            assert not page_at(500, 610), "A conversa deveria continuar visível à esquerda."
            snap("largo", 1440, 860)
            assert not sent()
            report = []
            if measure_hidden:
                measure(report, "Visível", app.pid, 0, 2.5)
            key("ctrl+alt+i")
            wait(lambda: not page_at(1330, 610))
            time.sleep(.5)
            if measure_hidden:
                measure(report, "Oculto", app.pid, 0, 3)
            key("Escape")
            wait(lambda: page_at(1330, 610))
            assert visits == ["/"], "O retorno ao preview recarregou a página."
            if measure_hidden:
                measure(report, "Visível novamente", app.pid, 0, 2.5)
                if out:
                    (out / "preview.json").write_text(json.dumps(report, ensure_ascii=False, indent=2))
            x("windowsize", window, 700, 620)
            wait(lambda: page_at(640, 510))
            snap("estreito", 700, 620)
            click(57, 70)
            x("windowsize", window, 1440, 860)
            time.sleep(0.5)
            click(528, 744)
            key("ctrl+Return")
            wait(lambda: sent() == [draft])
            print(
                "OK. Página local no Chrome/Chromium, preview responsivo, rascunho preservado e envio único."
            )
        finally:
            app.terminate()
            app.wait(timeout=6)
            server.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--measure-hidden", action="store_true")
    parser.add_argument("--light", action="store_true", help="Executa no tema claro.")
    args = parser.parse_args()
    if args.out:
        args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-preview-") as tmp:
        validate(Path(tmp), args.binary.resolve(strict=True), args.out, args.measure_hidden, args.light)
