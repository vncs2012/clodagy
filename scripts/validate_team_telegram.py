#!/usr/bin/python3
"""Telegram GUI with fake curl. Only accepts a separate offline fixture build."""
import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time

from validate_team_chat import ROOT, wait
from validate_team_messages import MessagesChat, SOURCE

TOKEN = "10001:ClodagyTeste_1234567890ABC"
OUTGOING = 'Envio "confirmado".\nAtenção ao prazo.'
INCOMING = "@todos Mudança de horário para quinta-feira."


def validate(gui):
    fake = gui.home / "fake-telegram"
    fake.mkdir()
    events = fake / "events.jsonl"

    def calls():
        return [json.loads(line) for line in events.read_text().splitlines()] if events.exists() else []

    def history():
        return gui.team_rooms()[SOURCE].get("telegram", {})

    def primary():
        gui.click(*wait(lambda: gui.primary((246, 252, 900, 845)), seconds=4))
        time.sleep(.25)

    gui.key("ctrl+alt+e")
    gui.messages_tab(SOURCE)
    gui.click(345, 218)
    gui.capture("01-conectar")
    assert not calls() and not history()
    gui.click(396, 407)
    gui.paste(TOKEN)
    primary()
    gui.capture("02-vincular")
    assert [c["op"] for c in calls()] == ["getMe"]
    gui.click(328, 340)
    link = gui.clipboard()
    pair = re.fullmatch(r"https://t[.]me/clodagy_teste_bot[?]start=([a-f0-9]{32})", link)
    assert pair, "Link de vínculo inválido"
    (fake / "pair").write_text(pair.group(1))
    primary()
    wait(lambda: history().get("link", {}).get("chat") == 1500, seconds=4)
    gui.capture("03-vinculado")
    gui.click(322, 305)
    time.sleep(.4)
    gui.capture("04-recebida")
    assert [m["text"] for m in history().get("messages", [])] == [INCOMING]
    gui.click(314, 308)
    wait(lambda: len(calls()) == 4)
    assert calls()[-1]["offset"] == 5
    gui.click(344, 500)
    gui.paste(OUTGOING)
    primary()
    gui.capture("05-confirmar")
    assert len(calls()) == 4
    primary()
    wait(lambda: len(calls()) == 5)
    assert calls()[-1]["status"] == 429
    gui.capture("06-recusada")
    assert len(history()["messages"]) == 1
    primary()
    assert len(calls()) == 5
    primary()
    wait(lambda: len(history()["messages"]) == 2)
    assert [m["text"] for m in history()["messages"]] == [INCOMING, OUTGOING]
    assert [m["outgoing"] for m in history()["messages"]] == [False, True]
    assert len(calls()) == 6
    gui.capture("07-enviada")
    gui.stop()
    for file in gui.config.rglob("*"):
        if file.is_file():
            raw = file.read_bytes()
            for forbidden in (TOKEN, pair.group(1), "Texto de outra pessoa", "ERRO_PRIVADO"):
                assert forbidden.encode() not in raw, "Dados privados gravados no perfil"
    gui.start()
    gui.key("ctrl+alt+e")
    gui.messages_tab(SOURCE)
    gui.click(345, 218)
    gui.capture("08-reaberta")
    assert len(history()["messages"]) == 2
    assert len(calls()) == 6
    gui.click(360, 364)
    gui.paste(TOKEN)
    primary()
    assert calls()[-1]["op"] == "getMe"
    gui.click(320, 313)
    wait(lambda: len(calls()) == 8)
    assert calls()[-1]["offset"] == 5
    gui.click(694, 277)  # Desconectar
    gui.capture("09-desconectada")
    assert history()["link"]["chat"] == 1500
    gui.click(709, 277)  # Desvincular
    gui.capture("10-confirmar-desvinculo")
    gui.click(343, 341)
    wait(lambda: "link" not in history(), seconds=3)
    assert len(history()["messages"]) == 2
    assert not gui.turns() and not gui.cli_starts()
    assert len(calls()) == 8
    assert all(not room["posts"][0]["text"].startswith("@todos") and len(room["posts"]) == 1
               and not room.get("pending") and not room.get("run") for room in gui.team_rooms().values())
    print("OK | Telegram simulado, vínculo, busca, revisão de envio, falha, reconexão e desvínculo")


def build_fixture(folder, stub):
    """Build a temporary source copy, changing just the location of curl."""
    for name in ("Cargo.lock", "Cargo.toml"):
        shutil.copy2(ROOT / name, folder / name)
    for name in ("src", "assets"):
        shutil.copytree(ROOT / name, folder / name)
    transport = folder / "src/telegram.rs"
    current = transport.read_text(encoding="utf-8")
    constant = 'const CURL: &str = "/usr/bin/curl";'
    assert current.count(constant) == 1
    location = json.dumps(str(stub), ensure_ascii=False)
    transport.write_text(current.replace(constant, f"const CURL: &str = {location};"), encoding="utf-8")
    target = folder / "target"
    subprocess.run(["cargo", "build", "--offline", "--locked", "--manifest-path",
                    str(folder / "Cargo.toml"), "--target-dir", str(target)], cwd=ROOT, check=True)
    return target / "debug/clodagy"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture-binary", type=Path, help="Compilação de teste já preparada")
    parser.add_argument("--out", type=Path, required=True)
    parser.set_defaults(project=True, light=False, parallel=False, verdict=None)
    args = parser.parse_args()
    stub = (ROOT / "scripts/fixtures/telegram-curl.py").resolve(strict=True)
    args.out = args.out.resolve()
    args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-telegram-build-") as build:
        args.binary = (args.fixture_binary.resolve(strict=True) if args.fixture_binary
                       else build_fixture(Path(build), stub))
        if str(stub).encode() not in args.binary.read_bytes():
            raise SystemExit("Use a compilação separada com transporte simulado.")
        run_gui(args)


def run_gui(args):
    with tempfile.TemporaryDirectory(prefix="clodagy-telegram-test-") as folder:
        with MessagesChat(Path(folder), args) as gui:
            try:
                validate(gui)
            except Exception:
                gui.capture("falha")
                raise


if __name__ == "__main__":
    main()
