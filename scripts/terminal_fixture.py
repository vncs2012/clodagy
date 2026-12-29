"""Programa local usado somente pela validação do PTY, com eventos em um projeto temporário."""

import json
import os
import signal
import subprocess
import sys
import termios
import time
import tty
from pathlib import Path

log = Path(f"terminal-{os.getpid()}.jsonl")


def event(kind, value):
    with log.open("a") as stream:
        stream.write(json.dumps([kind, value]) + "\n")


def write(text):
    sys.stdout.buffer.write(text.encode())
    sys.stdout.buffer.flush()


def dimensions(*_):
    size = os.get_terminal_size()
    event("size", [size.columns, size.lines])


signal.signal(signal.SIGWINCH, dimensions)
signal.signal(signal.SIGINT, lambda *_: event("interrupt", True))
old = termios.tcgetattr(0)
try:
    tty.setcbreak(0)
    # Observe Enter (CR) and Ctrl+J/Shift+Enter (LF) as distinct PTY inputs.
    attributes = termios.tcgetattr(0)
    attributes[0] &= ~termios.ICRNL
    termios.tcsetattr(0, termios.TCSANOW, attributes)
    dimensions()
    event("cwd", os.getcwd())
    event("argv", sys.argv[1:])
    write(
        "\x1b[?1049h\x1b[?2004h\x1b[2J\x1b[H\x1b[32mConfirmação · sessão local\x1b[0m\r\nContinuar? [s/n]\r\n"
    )
    while True:
        data = os.read(0, 65536)
        if not data:
            break
        event("input", data.hex())
        if data == b"q":
            break
        if data == b"s":
            write("Confirmado\r\n")
        if data == b"m":
            write("\x1b[?1000h\x1b[?1006h")
        if data == b"l":
            write("\x1b[?1006l\x1b[?1000l\x1b[?1049l\x1b[2J\x1b[HSELECIONAR\r\n")
        if data == b"d":
            code = "import signal,time; signal.signal(signal.SIGTERM,signal.SIG_IGN); time.sleep(300)"
            child = subprocess.Popen(
                [sys.executable, "-c", code], start_new_session=True
            )
            event("descendant", child.pid)
        if data == b"v":
            write("\x1b[?1049l")
            block = (
                "saída sequencial 0123456789 abcdefghijklmnopqrstuvwxyz\r\n" * 128
            ).encode()
            event("load-start", len(block) * 2048)
            for i in range(2048):
                sys.stdout.buffer.write(block)
                if i % 8 == 0:
                    sys.stdout.buffer.flush()
                    time.sleep(0.012)
            sys.stdout.buffer.flush()
            write("FIM DA SAÍDA\r\n")
            event("load-end", True)
finally:
    write("\x1b[?1006l\x1b[?1000l\x1b[?2004l\x1b[?1049l")
    termios.tcsetattr(0, termios.TCSANOW, old)
