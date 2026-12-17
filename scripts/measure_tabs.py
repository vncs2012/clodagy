#!/usr/bin/python3
"""Mede do clique até a renderização da aba no X11, sem iniciar conversas reais."""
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
from linux_metrics import counters
from validate_navigation import ROOT, x


def task(i, long_history=False):
    name = ["Login", "Carrinho"][i - 1] if i <= 2 else f"Revisar entrega {i:03}"
    if i == 1:
        prompt = "Confira se a sessão expirada volta ao login."
        reply = "A sessão expirada ainda exibe a página anterior. Sugiro testar o retorno ao login com o navegador aberto."
    else:
        prompt = "Confira se o desconto é mantido ao recarregar a página."
        reply = "O desconto foi mantido. Rodei o fluxo com dois itens no carrinho e conferi o total depois de recarregar a página."
    messages = [dict(author=author, text=text) for _ in range(12)
                for author, text in [("Você", prompt), ("Codex CLI", reply)]]
    history = dict(agent="codex", caption="Codex CLI", outcome="Completed", messages=messages)
    if long_history:
        history["messages"] = [dict(author=author, text=text) for n in range(80)
                               for author, text in [("Você", f"{prompt} ({n})"),
                                                    ("Codex CLI", f"### {name} • {n}\n\n" + (reply + "\n\n") * 28)]]
        history["subagent_results"] = [
            dict(name=f"{name} · Etapa {n}", outcome="Completed", anchor=160,
                 summary=f"**{name}**\n\n{reply}\n\n`teste-{n}`")
            for n in range(64)]
    return dict(name=name, agent="codex", tool="Codex CLI", chat=history)


def fingerprint():
    # Keep the mouse, timestamp, tab labels and composer outside the sampled area.
    image = ImageGrab.grab(bbox=(310, 130, 869, 473), xdisplay=os.environ["DISPLAY"])
    return hashlib.sha1(image.tobytes()).digest()


def click_tab():
    x("mousedown", 1, "mouseup", 1)


def measure(base, binary, count, long_history=False):
    work, config, bins = base / "Oficina", base / "config", base / "bin"
    for directory in (work, config, bins):
        directory.mkdir()
    (bins / "codex").symlink_to(ROOT / "scripts/validate_chat.py")
    sessions = {str(i): task(i, long_history) for i in range(1, count + 1)}
    state = dict(version=3, next=count + 1, selected_agent="codex",
                 projects=[dict(dir=str(work), sessions=sessions,
                                dock=[{"Tabs": {"ids": [1, 2], "selected": 0}}, 1])])
    (config / "workspace.json").write_text(json.dumps(state))
    env = {k: os.environ[k] for k in ("DISPLAY", "XAUTHORITY", "LD_LIBRARY_PATH",
           "XDG_RUNTIME_DIR", "LIBGL_ALWAYS_SOFTWARE", "LP_NUM_THREADS") if k in os.environ}
    env.update(HOME=str(base), PATH=f"{bins}:/usr/bin:/bin", LANG="C.UTF-8",
               XDG_CONFIG_HOME=str(config), CLODAGY_CONFIG_DIR=str(config))
    proc = subprocess.Popen([binary, "--barra-do-sistema", work], cwd=work, env=env)
    try:
        window = x("search", "--sync", "--onlyvisible", "--pid", proc.pid).splitlines()[0]
        x("windowmove", window, 0, 0, "windowsize", window, 1130, 740, "windowfocus", window)
        time.sleep(2.2)
        pss = counters(proc.pid)[0]
        signatures = [fingerprint()]
        x("mousemove", 365, 70)
        time.sleep(.08)
        click_tab()
        time.sleep(.65)
        signatures.append(fingerprint())
        assert signatures[0] != signatures[1], "As abas não exibiram conteúdos diferentes"
        times = []
        for step in range(44):
            index = step % 2
            x("mousemove", (286, 365)[index], 70)
            time.sleep(.08)
            assert fingerprint() == signatures[1 - index], "Conteúdo alterado antes do clique"
            start = time.perf_counter()
            click_tab()
            while fingerprint() != signatures[index]:
                if time.perf_counter() - start > 2:
                    raise TimeoutError("A renderização da aba não foi reconhecida")
                time.sleep(.002)
            if step >= 4:
                times.append(round(1000 * (time.perf_counter() - start), 2))
            time.sleep(.15)
        return dict(tarefas=count, abas_abertas=2, mensagens_por_tarefa=160 if long_history else 24,
                    resultados_por_tarefa=64 if long_history else 0,
                    pss_app_antes_mib=round(pss, 2), p50_ms=round(statistics.median(times), 2),
                    p95_ms=sorted(times)[math.ceil(len(times) * .95) - 1], amostras_ms=times)
    finally:
        if proc.poll() is None:
            proc.terminate()
        proc.wait(timeout=6)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--long-history", action="store_true")
    args = parser.parse_args()
    results = []
    for count in ((2,) if args.long_history else (2, 200)):
        with tempfile.TemporaryDirectory(prefix="clodagy-tabs-") as directory:
            row = measure(Path(directory), args.binary.resolve(strict=True), count, args.long_history)
            print(f"{count} tarefas. P50 {row['p50_ms']} ms e P95 {row['p95_ms']} ms", flush=True)
            results.append(row)
    args.out.write_text(json.dumps(results, indent=2) + "\n")
