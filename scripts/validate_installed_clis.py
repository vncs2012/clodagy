#!/usr/bin/python3
"""Real Codex and Claude processes, with deterministic HTTP responses on loopback.

Requires Xvfb, xdotool, Pillow and both CLIs on PATH. Uses a Linux network
namespace with only loopback (requires unshare and ip if not already isolated).
The first response waits for the second request as proof of overlap, and is
released only after the second answer reaches its own project.
"""

import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from PIL import ImageGrab
from validate_chat import dialog_button_position, wait
from validate_navigation import ROOT, click, key, project, x


CODEX_KEY = "codex-local-test-only"
CLAUDE_KEY = "claude-local-test-only"


def codex_events(model):
    response = dict(
        id="resp_oficina",
        object="response",
        model=model,
        status="in_progress",
        created_at=int(time.time()),
        output=[],
    )
    item = dict(
        id="msg_oficina",
        type="message",
        role="assistant",
        content=[],
        status="in_progress",
    )
    yield "response.created", dict(response=response)
    yield "response.output_item.added", dict(output_index=0, item=item)
    yield (
        "response.output_text.delta",
        dict(item_id=item["id"], output_index=0, content_index=0, delta="OFICINA-OK"),
    )
    item.update(
        status="completed",
        content=[dict(type="output_text", text="OFICINA-OK", annotations=[])],
    )
    yield "response.output_item.done", dict(output_index=0, item=item)
    response.update(
        output=[item],
        status="completed",
        usage=dict(input_tokens=20, output_tokens=5, total_tokens=25),
    )
    yield "response.completed", dict(response=response)


def claude_events(model):
    message = dict(
        id="msg_loja",
        type="message",
        role="assistant",
        content=[],
        model=model,
        stop_reason=None,
        stop_sequence=None,
        usage=dict(input_tokens=30, output_tokens=0),
    )
    yield "message_start", dict(message=message)
    yield "content_block_start", dict(index=0, content_block=dict(type="text", text=""))
    yield (
        "content_block_delta",
        dict(index=0, delta=dict(type="text_delta", text="LOJA-OK")),
    )
    yield "content_block_stop", dict(index=0)
    yield (
        "message_delta",
        dict(
            delta=dict(stop_reason="end_turn", stop_sequence=None),
            usage=dict(output_tokens=4),
        ),
    )
    yield "message_stop", {}


class LocalProvider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reject(self, status, reason):
        print(f"Provedor de teste: HTTP {status}, {reason}", flush=True)
        self.send_error(status)

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        if self.headers.get("Content-Encoding") == "zstd":
            body = subprocess.check_output(["zstd", "-dq"], input=body, timeout=3)
        endpoint = self.path.split("?")[0]
        if endpoint == "/v1/responses":
            agent, messages = "Codex", "input"
            expected, foreign = "OFICINA-21", "LOJA-42"
            credential = self.headers.get("Authorization") == f"Bearer {CODEX_KEY}"
        elif endpoint == "/v1/messages":
            agent, messages = "Claude", "messages"
            expected, foreign = "LOJA-42", "OFICINA-21"
            credential = self.headers.get("x-api-key") == CLAUDE_KEY
        else:
            self.reject(404, "rota não prevista")
            return
        if not credential:
            self.reject(401, f"{agent} não usou a credencial fictícia")
            return

        request = json.loads(body)
        user_content = [
            msg.get("content") for msg in request[messages] if msg.get("role") == "user"
        ]
        if expected not in json.dumps(user_content) or foreign.encode() in body:
            self.reject(400, f"{agent} recebeu uma mensagem fora do projeto esperado")
            return
        with self.server.request_lock:
            self.server.requests.append(agent)
            expected_order = ["Codex"] if agent == "Codex" else ["Codex", "Claude"]
            if self.server.requests != expected_order:
                self.reject(409, f"requisição de {agent} duplicada ou fora de ordem")
                return
        if agent == "Codex":
            self.server.first.set()
            if not self.server.release.wait(40):
                self.reject(408, "resposta do Codex bloqueada")
                return
            stream = codex_events(request["model"])
        else:
            if not self.server.first.is_set() or self.server.release.is_set():
                self.reject(409, "turnos das duas CLIs sem sobreposição")
                return
            self.server.second.set()
            if not self.server.answer_claude.wait(20):
                self.reject(408, "resposta do Claude bloqueada")
                return
            stream = claude_events(request["model"])
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for i, (name, fields) in enumerate(stream):
            if name.startswith("response."):
                fields["sequence_number"] = i
            data = json.dumps(dict(type=name, **fields))
            self.wfile.write(f"event: {name}\ndata: {data}\n\n".encode())
            self.wfile.flush()


def exercise(binary, root, server, out):
    home, config, bins, runtime, temp = (
        root / name for name in ("home", "config", "bin", "runtime", "tmp")
    )
    for path in (home, config, bins, runtime, temp):
        path.mkdir(mode=0o700)
    for name in ("tailscale", "ssh", "ssh-add"):
        command = bins / name
        command.write_text("#!/bin/sh\nexit 127\n")
        command.chmod(0o700)
    url = f"http://127.0.0.1:{server.server_port}"
    env = {
        k: os.environ[k]
        for k in (
            "DISPLAY",
            "XAUTHORITY",
            "LD_LIBRARY_PATH",
            "LIBGL_ALWAYS_SOFTWARE",
            "LP_NUM_THREADS",
        )
        if k in os.environ
    }
    env.update(
        HOME=str(home),
        LANG="C.UTF-8",
        PATH=f"{bins}:/usr/bin:/bin",
        XDG_CONFIG_HOME=str(config),
        XDG_CACHE_HOME=str(home / ".cache"),
        XDG_DATA_HOME=str(home / ".local/share"),
        XDG_STATE_HOME=str(home / ".local/state"),
        XDG_RUNTIME_DIR=str(runtime),
        TMPDIR=str(temp),
        GIT_CONFIG_NOSYSTEM="1",
        CLODAGY_CONFIG_DIR=str(config),
        CODEX_HOME=str(home / ".codex"),
        CLODAGY_TEST_CODEX_KEY=CODEX_KEY,
        CLAUDE_CONFIG_DIR=str(home / ".claude"),
        ANTHROPIC_BASE_URL=url,
        ANTHROPIC_API_KEY=CLAUDE_KEY,
        CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
        DISABLE_AUTOUPDATER="1",
        DISABLE_TELEMETRY="1",
        HTTPS_PROXY="http://127.0.0.1:1",
        HTTP_PROXY="http://127.0.0.1:1",
        NO_PROXY="127.0.0.1,localhost",
    )
    codex = home / ".codex"
    codex.mkdir()
    (codex / "config.toml").write_text(f"""model = "gpt-5"
model_provider = "clodagy_local"
check_for_update_on_startup = false
[model_providers.clodagy_local]
name = "Clodagy local"
base_url = "{url}/v1"
env_key = "CLODAGY_TEST_CODEX_KEY"
wire_api = "responses"
request_max_retries = 0
stream_max_retries = 0
[analytics]
enabled = false
""")
    versions = {}
    for name in ("codex", "claude"):
        exe = shutil.which(name)
        if not exe:
            raise RuntimeError(f"CLI local ausente — {name}")
        (bins / name).symlink_to(Path(exe).resolve(strict=True))
        versions[name] = subprocess.check_output(
            [exe, "--version"], env=env, cwd=home, timeout=8, text=True
        ).strip()
    print("Executáveis locais:", versions, flush=True)
    projects = [
        project(root, "Oficina", 1, "Conferir cadastro"),
        project(root, "Loja", 2, "Revisar carrinho"),
    ]
    m = projects[1]["sessions"]["2"]
    m.update(agent="claude", tool="Claude Code")
    m["chat"].update(agent="claude", caption="Claude Code")
    cfg = config / "workspace.json"
    cfg.write_text(
        json.dumps(
            dict(
                version=3, current=0, next=3, projects=projects, selected_agent="codex"
            )
        )
    )
    app = subprocess.Popen([binary, root / "Oficina"], env=env, cwd=root)

    def chat(i):
        return json.loads(cfg.read_text())["projects"][i - 1]["sessions"][str(i)][
            "chat"
        ]

    def messages(i):
        return [m["text"] for m in chat(i)["messages"]]

    def send(text):
        click(420, 625)
        x("type", text)
        key("ctrl+Return")

    def capture(name):
        if out:
            time.sleep(0.35)
            ImageGrab.grab(bbox=(0, 0, 1130, 740), xdisplay=env["DISPLAY"]).save(
                out / name
            )

    try:
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[
            0
        ]
        x(
            "windowmove",
            window,
            0,
            0,
            "windowsize",
            window,
            1130,
            740,
            "windowfocus",
            window,
        )
        time.sleep(2.6)
        send("OFICINA-21")
        assert server.first.wait(15), "Codex não enviou a solicitação ao servidor local"
        key("ctrl+alt+k")
        x("type", "Revisar carrinho")
        key("Return")
        wait(lambda: json.loads(cfg.read_text())["current"] == 1)
        send("LOJA-42")
        click(*wait(lambda: dialog_button_position(display=env["DISPLAY"]), 5))
        assert server.second.wait(
            15
        ), "Claude não enviou a solicitação ao servidor local"
        key("ctrl+alt+1")
        capture("clis-simultaneas.png")
        server.answer_claude.set()
        wait(lambda: chat(2).get("outcome") == "Completed", 10)
        assert messages(2) == ["LOJA-42", "LOJA-OK"], messages(2)
        assert messages(1) == ["OFICINA-21"] and chat(1).get("outcome") != "Completed"
        capture("clis-em-andamento.png")
        server.release.set()
        wait(lambda: chat(1).get("outcome") == "Completed", 10)
        assert messages(1) == ["OFICINA-21", "OFICINA-OK"], messages(1)
        assert messages(2) == ["LOJA-42", "LOJA-OK"], messages(2)
        with server.request_lock:
            assert server.requests == ["Codex", "Claude"], server.requests
        capture("clis-concluidas.png")
        print(
            "OK. Codex e Claude instalados, turnos simultâneos, conclusão inversa,"
            " mensagens isoladas, respostas HTTP locais.",
            versions,
            flush=True,
        )
    except Exception:
        capture("falha-clis.png")
        for i in (1, 2):
            print(i, chat(i).get("outcome"), chat(i).get("status"))
        raise
    finally:
        server.answer_claude.set()
        server.release.set()
        app.terminate()
        app.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    if {name for _, name in socket.if_nameindex()} != {"lo"}:
        sys.exit(subprocess.call([
            "unshare", "--map-current-user", "--keep-caps", "--net", "sh", "-c",
            'ip link set dev lo up && exec "$@"', "sh",
            sys.executable, "-B", str(Path(__file__).resolve()), *sys.argv[1:],
        ]))
    if args.out:
        args.out.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-cli-", dir="/tmp") as temp:
        with ThreadingHTTPServer(("127.0.0.1", 0), LocalProvider) as provider:
            provider.requests = []
            provider.request_lock = threading.Lock()
            provider.first = threading.Event()
            provider.second = threading.Event()
            provider.answer_claude = threading.Event()
            provider.release = threading.Event()
            threading.Thread(target=provider.serve_forever, daemon=True).start()
            try:
                exercise(
                    args.binary.resolve(), Path(temp).absolute(), provider, args.out
                )
            finally:
                provider.shutdown()
