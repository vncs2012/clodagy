#!/usr/bin/python3
"""Conversa de QA com duas execuções salvas e dados exclusivamente sintéticos."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

from PIL import ImageGrab

from validate_team_chat import fixture, wait
from validate_team_continuation import SESSION
from validate_team_workspace import ProjectFlow, ROOT


REPORT = """## Validação do cadastro

Conferi o formulário no **ambiente de teste**. As evidências estão em `src/cadastro.rs:42`.

| ID | Estado | Evidência |
|---|---|---|
| C12 | PASSOU | O cadastro com declaração existente retornou `200`. A tela exibiu o nome do produto, a unidade e o responsável. O formulário continuou utilizável sem erros de JavaScript. |
| C13 | PASSOU | Selecionei um produto sem declaração. O aviso apareceu antes de salvar e a tela manteve o restante dos dados preenchidos. Repeti a operação em outra sessão e obtive o mesmo resultado. |
| C14 | NÃO COMPROVADO | Não salvei o formulário no banco compartilhado. Os campos de identificação, data inicial e data final continuam disponíveis. Falta conferir a persistência com uma base descartável. |
| C15 | PASSOU | Repeti a consulta em três lotes. Em cada lote o formulário distinguiu os produtos com e sem declaração, mostrou o alerta esperado e preservou a seleção de unidade. |
| C16 | NÃO COMPROVADO | Não emiti documentos. Para confirmar o resultado final, falta reabrir o lote em uma cópia de teste com dados descartáveis. |

### Próximos passos

- Revisar os critérios C14 e C16.
- Repetir o teste em uma base isolada.
"""


class AgentChat(ProjectFlow):
    def select_chat(self):
        self.key("ctrl+alt+e")
        self.x("mousemove", 1, 880)
        active = (193, 204, 218) if self.options.light else (34, 47, 66)
        wait(
            lambda: ImageGrab.grab(
                bbox=(255, 174, 256, 175), xdisplay=self.display
            ).getpixel((0, 0))[:3]
            == active
        )

    def seed_workspace(self):
        super().seed_workspace()
        workspace = self.read()
        workspace["light"] = self.options.light
        history = workspace["projects"][0]["sessions"]["2"]["chat"]
        if self.options.live:
            history["native_session"] = SESSION
            (self.bins / "codex").unlink()
            (self.bins / "codex").symlink_to(Path(__file__).resolve())
        history["subagent_results"] = [
            dict(
                name=name,
                anchor=1,
                outcome="Completed",
                summary=text,
                details=dict(
                    source="claude",
                    role="bugnaldo-qa",
                    instruction="Verifique os critérios de aceite da tela de cadastro.",
                ),
            )
            for name, text in [
                (
                    "Primeira conferência",
                    "## Resultado anterior\n\nAguardando a nova rodada.",
                ),
                ("QA de tela", REPORT),
            ]
        ]
        self.cfg.write_text(json.dumps(workspace), encoding="utf-8")


def validate(gui):
    gui.select_chat()
    gui.capture("principal")
    gui.click(105, 398)
    gui.capture("agente")
    xclip = [shutil.which("xclip"), "-selection", "clipboard", "-out"]

    def copied():
        return subprocess.check_output(xclip, env=gui.env, timeout=5).decode()

    def screen():
        return ImageGrab.grab(bbox=(260, 335, 832, 841), xdisplay=gui.display).tobytes()

    gui.click(402, 387)
    assert copied() == REPORT
    before = screen()
    gui.click(359, 408)
    gui.capture("recolhida")
    assert screen() != before
    gui.click(402, 387)
    assert copied() == REPORT
    gui.click(359, 408)
    gui.x("mousemove", 690, 618, "click", "--repeat", 10, 5)
    time.sleep(0.5)
    gui.capture("final")
    assert screen() != before
    gui.click(504, 281)
    gui.capture("seletor")
    gui.click(385, 345)
    gui.capture("anterior")
    gui.click(467, 386)
    assert copied().startswith("## Resultado anterior")
    gui.click(504, 281)
    gui.click(381, 314)
    gui.capture("retorno")
    gui.x("mousemove", 690, 618, "click", "--repeat", 12, 4)
    time.sleep(0.4)
    gui.click(402, 387)
    assert copied() == REPORT
    gui.click(1065, 76)
    gui.capture("ampla")
    gui.click(440, 233)
    gui.capture("grupo")
    gui.click(375, 768)
    gui.type("Rascunho sem envio")
    gui.key("ctrl+a")
    gui.key("ctrl+c")
    assert copied() == "Rascunho sem envio"
    assert not gui.turns()
    assert len(gui.read()["projects"][0]["sessions"]) == 2
    print(
        "OK | QA, cópia integral, recolher, expandir, rolagem, seleção e volta ao grupo sem envio"
    )


def respond(_prompt):
    def emit(method, **params):
        print(json.dumps(dict(jsonrpc="2.0", method=method, params=params)), flush=True)

    home = Path.home()
    child = "qa-atual"
    emit(
        "thread/started",
        thread=dict(
            id=child,
            agentNickname="QA ao vivo",
            agentRole="bugnaldo-qa",
            source=dict(subAgent=dict(thread_spawn=dict(parent_thread_id=SESSION))),
            status=dict(type="active"),
        ),
    )
    emit("turn/started", threadId=child, turn=dict(id="turno-qa", status="inProgress"))
    emit(
        "item/completed",
        threadId=child,
        item=dict(
            id="pedido",
            type="userMessage",
            content=[dict(type="text", text="Confira a configuração dos cadastros.")],
        ),
    )
    emit(
        "item/agentMessage/delta",
        threadId=child,
        turnId="turno-qa",
        itemId="resposta",
        delta=REPORT,
    )
    (home / "streaming").touch()
    wait((home / "release").exists, 30)
    emit(
        "item/completed",
        threadId=child,
        item=dict(id="resposta", type="agentMessage", text=REPORT),
    )
    emit("turn/completed", threadId=child, turn=dict(id="turno-qa", status="completed"))
    return "Conferência recebida."


def validate_live(gui):
    gui.select_chat()
    gui.click(375, 768)
    gui.type("Verifique a tela")
    gui.key("ctrl+Return")
    wait((gui.home / "streaming").exists)
    gui.click(105, 398)
    gui.capture("ao-vivo")
    gui.x("mousemove", 690, 618, "click", "--repeat", 12, 4)
    time.sleep(0.4)
    gui.capture("ao-vivo-inicio")
    gui.click(497, 421)
    copied = subprocess.check_output(
        [shutil.which("xclip"), "-selection", "clipboard", "-out"],
        env=gui.env,
        timeout=5,
    ).decode()
    assert copied.strip() == REPORT.strip()
    (gui.home / "release").touch()

    def finished():
        history = gui.read()["projects"][0]["sessions"]["2"]["chat"]
        return (
            history.get("outcome") == "Completed"
            and len(history["subagent_results"]) == 3
        )

    wait(finished)
    gui.capture("concluida")
    assert len(gui.turns()) == 1
    print("OK | transmissão nativa, resultado final e histórico na mesma conversa")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--light", action="store_true")
    parser.add_argument("--live", action="store_true")
    parser.set_defaults(project=True, parallel=False, verdict=None)
    options = parser.parse_args()
    options.binary = options.binary.resolve(strict=True)
    options.out.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-agents-") as home:
        with AgentChat(Path(home), options) as gui:
            try:
                if options.live:
                    validate_live(gui)
                else:
                    validate(gui)
            except Exception:
                gui.capture("falha")
                raise


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fixture(reply=respond)
    else:
        main()
