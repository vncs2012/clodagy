#!/usr/bin/python3
"""Local stand-in for curl in the isolated Telegram GUI test build. Never opens a socket."""
import json
import os
from pathlib import Path
import sys

token = "10001:ClodagyTeste_1234567890ABC"
assert Path("fake-telegram").is_dir()
assert all(token not in item for item in [*sys.argv, *os.environ.values()])
assert sys.argv[1] == "--disable" and sys.argv[-2:] == ["--config", "-"]
config = dict(line.strip().split(" = ", 1) for line in sys.stdin)
url = json.loads(config["url"])
assert url.startswith(f"https://api.telegram.org/bot{token}/")
method = url.rsplit("/", 1)[1]
data = json.loads(json.loads(config["data-raw"]))
fake = Path("fake-telegram")
events = fake / "events.jsonl"


def message(update, sender, text):
    return dict(update_id=update, message=dict(message_id=update * 2, date=1797336010,
                chat=dict(type="private", id=sender), text=text,
                **{"from": dict(id=sender, is_bot=False)}))


code = 200
if method == "getMe":
    result = dict(is_bot=True, id=10001, username="clodagy_teste_bot")
elif method == "getUpdates":
    assert "allowed_updates" not in data
    start = (fake / "pair").read_text(encoding="utf-8")
    responses = [
        message(1, 212, "/start errado"),
        message(2, 1500, "/start " + start),
        message(3, 212, "Texto de outra pessoa"),
        message(4, 1500, "@todos Mudança de horário para quinta-feira."),
    ]
    result = [row for row in responses if row["update_id"] >= data.get("offset", 0)]
elif method == "sendMessage":
    assert data["chat_id"] == 1500
    assert data["text"] == 'Envio "confirmado".\nAtenção ao prazo.'
    assert data["link_preview_options"]["is_disabled"]
    if not (fake / "once").exists():
        (fake / "once").touch()
        code = 429
        result = None
    else:
        result = dict(chat=dict(id=1500, type="private"), message_id=14)
else:
    raise AssertionError("Unexpected call")
with events.open("a", encoding="utf-8") as stream:
    stream.write(json.dumps(dict(op=method, offset=data.get("offset"), status=code)) + "\n")
response = dict(ok=True, result=result) if code == 200 else dict(ok=False, description="ERRO_PRIVADO", error_code=code)
print(json.dumps(response))
print(code, end="")
