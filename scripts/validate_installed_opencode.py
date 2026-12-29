#!/usr/bin/python3
"""Run the installed OpenCode ACP client against a loopback-only test provider."""

import argparse
import hashlib
import json
import os
from pathlib import Path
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


API_KEY = "clodagy-opencode-test-only"
PROMPT = "OPENCODE-LOCAL-21"
ANSWER = "OPENCODE-LOCAL-OK"


def text_content(value):
    if isinstance(value, str):
        return value
    if isinstance(value, list):
        return "\n".join(
            item.get("text", "") for item in value if isinstance(item, dict)
        )
    return ""


class LocalProvider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def observe(self, method, body=b""):
        text = body.decode(errors="ignore")
        entry = {
            "method": method,
            "path": self.path,
            "authorization_valid": self.headers.get("Authorization") == f"Bearer {API_KEY}",
            "prompt_present": PROMPT in text,
        }
        with self.server.lock:
            self.server.observed.append(entry)

    def send_json(self, payload):
        body = json.dumps(payload).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        self.observe("GET")
        if self.path.split("?", 1)[0] != "/v1/models":
            self.server.errors.append({"path": self.path, "reason": "unknown GET"})
            self.send_error(404)
            return
        self.send_json({"object": "list", "data": [{"id": "test", "object": "model"}]})

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        self.observe("POST", body)
        self.server.first.set()
        if self.path.split("?", 1)[0] != "/v1/chat/completions":
            self.server.errors.append({"path": self.path, "reason": "unknown POST"})
            self.send_error(404)
            return
        try:
            request = json.loads(body)
        except json.JSONDecodeError:
            self.send_error(400, "invalid JSON")
            return
        if self.headers.get("Authorization") != f"Bearer {API_KEY}":
            self.server.errors.append({"path": self.path, "reason": "bad local key"})
            self.send_error(401, "local test key missing")
            return
        messages = request.get("messages", [])
        user_text = "\n".join(
            text_content(message.get("content"))
            for message in messages
            if message.get("role") == "user"
        )
        if PROMPT not in user_text or "FOREIGN-PROJECT-SECRET" in body.decode(errors="ignore"):
            self.server.errors.append({"path": self.path, "reason": "unexpected prompt"})
            self.send_error(400, "unexpected prompt content")
            return
        record = {
            "path": self.path,
            "model": request.get("model"),
            "prompt_present": PROMPT in user_text,
            "stream": bool(request.get("stream")),
            "authorization_valid": True,
            "body_sha256": hashlib.sha256(body).hexdigest(),
            "roles": [message.get("role") for message in messages],
            "tool_count": len(request.get("tools", [])),
        }
        with self.server.lock:
            self.server.requests.append(record)
        model = request.get("model", "test")
        if request.get("stream"):
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Cache-Control", "no-cache")
            self.end_headers()
            chunks = [
                {"role": "assistant"},
                {"content": ANSWER},
            ]
            for delta in chunks:
                chunk = {
                    "id": "chatcmpl-clodagy-local",
                    "object": "chat.completion.chunk",
                    "created": int(time.time()),
                    "model": model,
                    "choices": [{"index": 0, "delta": delta, "finish_reason": None}],
                }
                self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
                self.wfile.flush()
            final = {
                "id": "chatcmpl-clodagy-local",
                "object": "chat.completion.chunk",
                "created": int(time.time()),
                "model": model,
                "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
            }
            self.wfile.write(f"data: {json.dumps(final)}\n\ndata: [DONE]\n\n".encode())
            self.wfile.flush()
            return
        self.send_json(
            {
                "id": "chatcmpl-clodagy-local",
                "object": "chat.completion",
                "created": int(time.time()),
                "model": model,
                "choices": [
                    {
                        "index": 0,
                        "message": {"role": "assistant", "content": ANSWER},
                        "finish_reason": "stop",
                    }
                ],
                "usage": {"prompt_tokens": 10, "completion_tokens": 4, "total_tokens": 14},
            }
        )


def project_state(base, config):
    task = project(base, "Oficina", 1, "Validar OpenCode local")
    meta = task["sessions"]["1"]
    meta.update(agent="opencode", tool="OpenCode")
    meta["chat"].update(agent="opencode", caption="OpenCode")
    (config / "workspace.json").write_text(
        json.dumps(
            dict(version=3, current=0, next=2, projects=[task], selected_agent="opencode")
        )
    )
    return base / "Oficina"


def run(binary, cli, root, provider, out):
    home, config, bins, runtime, cache, data, temp = (
        root / name
        for name in ("home", "config", "bin", "runtime", "cache", "data", "tmp")
    )
    for path in (home, config, bins, runtime, cache, data, temp):
        path.mkdir(mode=0o700)
    provider_url = f"http://127.0.0.1:{provider.server_port}"
    project_dir = project_state(root, config)
    (bins / "opencode").symlink_to(cli.resolve(strict=True))
    opencode_config = {
        "$schema": "https://opencode.ai/config.json",
        "model": "clodagy-local/test",
        "provider": {
            "clodagy-local": {
                "name": "Clodagy loopback fixture",
                "npm": "@ai-sdk/openai-compatible",
                "options": {"apiKey": API_KEY, "baseURL": f"{provider_url}/v1"},
                "models": {
                    "test": {
                        "name": "Local test model",
                        "limit": {"context": 4096, "output": 1024},
                    }
                },
            }
        },
    }
    (project_dir / "opencode.json").write_text(
        json.dumps(opencode_config, indent=2), encoding="utf-8"
    )
    env = {
        key: os.environ[key]
        for key in (
            "DISPLAY",
            "XAUTHORITY",
            "LD_LIBRARY_PATH",
            "LIBGL_ALWAYS_SOFTWARE",
            "LP_NUM_THREADS",
        )
        if key in os.environ
    }
    env.update(
        HOME=str(home),
        LANG="C.UTF-8",
        PATH=f"{bins}:/usr/bin:/bin",
        XDG_CONFIG_HOME=str(config),
        XDG_CACHE_HOME=str(cache),
        XDG_DATA_HOME=str(data),
        XDG_STATE_HOME=str(home / ".local/state"),
        XDG_RUNTIME_DIR=str(runtime),
        TMPDIR=str(temp),
        CLODAGY_CONFIG_DIR=str(config),
        OPENCODE_CONFIG=str(project_dir / "opencode.json"),
        OPENCODE_DISABLE_AUTOUPDATE="1",
        OPENCODE_DISABLE_TELEMETRY="1",
        DO_NOT_TRACK="1",
        OPENCODE_LOG_LEVEL="DEBUG",
        HTTP_PROXY="http://127.0.0.1:1",
        HTTPS_PROXY="http://127.0.0.1:1",
        NO_PROXY="127.0.0.1,localhost",
    )
    version = subprocess.check_output(
        [str(cli), "--version"], env=env, cwd=project_dir, timeout=10, text=True
    ).strip()
    if version != "1.19.6":
        raise AssertionError(f"Unexpected OpenCode version: {version}")
    resolved = json.loads(
        subprocess.check_output(
            [str(cli), "debug", "config"], env=env, cwd=project_dir, timeout=10, text=True
        )
    )
    assert resolved["model"] == "clodagy-local/test", resolved
    assert "test" in resolved["provider"]["clodagy-local"]["models"], resolved
    app_log = root / "application.log"
    app_log_file = app_log.open("wb")
    app = subprocess.Popen(
        [binary, project_dir], env=env, cwd=root, stdout=app_log_file, stderr=subprocess.STDOUT
    )
    config_path = config / "workspace.json"

    def chat():
        return json.loads(config_path.read_text())["projects"][0]["sessions"]["1"]["chat"]

    def capture(name):
        if out:
            time.sleep(0.3)
            ImageGrab.grab(bbox=(0, 0, 1130, 740), xdisplay=env["DISPLAY"]).save(
                out / f"{name}.png"
            )

    try:
        window = x("search", "--sync", "--onlyvisible", "--pid", app.pid).splitlines()[0]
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
        time.sleep(2.0)
        click(420, 625)
        x("type", PROMPT)
        key("ctrl+Return")
        if not provider.first.wait(20):
            raise AssertionError(f"OpenCode did not call the local provider: {provider.observed}")
        capture("requested")
        wait(lambda: chat().get("outcome") == "Completed", 20)
        messages = [message["text"] for message in chat()["messages"]]
        assert messages == [PROMPT, ANSWER], messages
        with provider.lock:
            requests = list(provider.requests)
            assert 1 <= len(requests) <= 4, requests
            assert all(
                request["path"] == "/v1/chat/completions"
                and request["prompt_present"]
                and request["authorization_valid"]
                for request in requests
            ), requests
            assert any(request["tool_count"] > 0 for request in requests), requests
            assert not provider.errors, provider.errors
        capture("completed")
        if out:
            (out / "result.json").write_text(
                json.dumps(
                    {
                        "opencode_version": version,
                        "network_interfaces": [name for _, name in socket.if_nameindex()],
                        "provider_requests": requests,
                        "messages": messages,
                    },
                    indent=2,
                )
                + "\n",
                encoding="utf-8",
            )
        print(
            f"OK. OpenCode {version}, ACP real, {len(requests)} local requests, completed response, no remote provider.",
            flush=True,
        )
    except Exception:
        capture("failed")
        app_log_file.flush()
        if out:
            (out / "application.log").write_text(
                app_log.read_text(encoding="utf-8", errors="replace"), encoding="utf-8"
            )
            (out / "provider-debug.json").write_text(
                json.dumps(
                    {
                        "observed": provider.observed,
                        "requests": provider.requests,
                        "errors": provider.errors,
                        "messages": [message["text"] for message in chat()["messages"]],
                    },
                    indent=2,
                )
                + "\n",
                encoding="utf-8",
            )
        raise
    finally:
        if app.poll() is None:
            try:
                key("ctrl+alt+q")
                click(*wait(lambda: dialog_button_position(destructive=True), 3))
                app.wait(timeout=10)
            except Exception:
                app.terminate()
                try:
                    app.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait(timeout=5)
        app_log_file.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    if args.out:
        args.out.mkdir(parents=True, exist_ok=True)
    if {name for _, name in socket.if_nameindex()} != {"lo"}:
        return_code = subprocess.call(
            [
                "unshare",
                "--map-current-user",
                "--keep-caps",
                "--net",
                "sh",
                "-c",
                'ip link set dev lo up && exec "$@"',
                "sh",
                sys.executable,
                "-B",
                str(Path(__file__).resolve()),
                *sys.argv[1:],
            ]
        )
        raise SystemExit(return_code)
    with tempfile.TemporaryDirectory(prefix="clodagy-opencode-", dir="/tmp") as temp:
        with ThreadingHTTPServer(("127.0.0.1", 0), LocalProvider) as provider:
            provider.requests = []
            provider.observed = []
            provider.errors = []
            provider.lock = threading.Lock()
            provider.first = threading.Event()
            threading.Thread(target=provider.serve_forever, daemon=True).start()
            try:
                run(
                    args.binary.resolve(strict=True),
                    args.cli.resolve(strict=True),
                    Path(temp).absolute(),
                    provider,
                    args.out,
                )
            finally:
                provider.shutdown()


if __name__ == "__main__":
    main()
