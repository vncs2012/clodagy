#!/usr/bin/python3
"""Test role-scoped memory with a disposable workspace, real ai-memory and a simulated CLI."""
import argparse
from pathlib import Path
import shutil
import tempfile
import time

from validate_team_chat import ROOT, TeamChat, VERDICT_EVIDENCE, VERDICT_GOAL, wait
from validate_team_correction import CorrectionChat


class MemoryChat(CorrectionChat):
    seed_workspace = TeamChat.seed_workspace

    def scroll(self, notches):
        self.x("mousemove", 1111, 750, "click", "--repeat", abs(notches), 5 if notches > 0 else 4)
        time.sleep(.6)


def validate(gui):
    gui.start_full_round()
    gui.confirm_full_round()
    gui.wait_states(["Done"] * 3)
    previous = gui.run()
    qa = previous["steps"][1]["task"]
    chat = gui.read()["projects"][0]["sessions"][str(qa)]["chat"]
    if not gui.options.local:
        directory = gui.config / "ai-memory" / chat["memory_key"]
        wait(lambda: list(directory.rglob("conversa.md")), seconds=15)

    gui.click(392, 779)
    gui.type(f"@todos {VERDICT_GOAL}")
    gui.key("ctrl+Return")
    wait(lambda: gui.room().get("pending"))
    gui.click(gui.width // 2, 454)
    gui.click(140, 273)
    if gui.options.suggestion:
        gui.capture("sugestao-papel")
        gui.click(150, 773)
    else:
        gui.click(172, 697)
        gui.click(120, 728)
    time.sleep(1.)
    gui.capture("tarefas")
    offset = 41 if gui.options.suggestion else 0
    if gui.options.local:
        gui.click(128, 850 if gui.options.suggestion else 787)
    gui.scroll(4)
    gui.capture("memoria")
    gui.click(160, 547 if gui.options.suggestion else 476)
    gui.key("ctrl+a")
    gui.click(153, 556 + offset)
    gui.capture("selecao")
    gui.click(225, 624 + offset)
    gui.key("ctrl+a")
    gui.type("Trecho escolhido no QA. Conferir a regra 51.")
    time.sleep(.5)
    gui.click(120, 526)  # A caixa reduziu após substituir a seleção por uma linha.
    gui.capture("anexado")
    assert len(gui.turns()) == 3 and gui.run() == previous
    gui.scroll(-14)
    gui.click(140, 273)
    gui.capture("confirmacao")
    gui.click_button("start-full")
    wait(lambda: len(gui.turns()) == 6, seconds=20)
    gui.wait_states(["Done"] * 3)
    assert gui.room()["history"][0]["steps"] == previous["steps"]
    prompts = gui.prompts()[3:]
    assert ["Conferir a regra 51." in p for p in prompts] == [False, True, False]
    assert all(VERDICT_EVIDENCE["pass"] not in p for p in prompts)
    print("OK | memória por papel, trecho editado enviado só ao QA, rodada anterior preservada")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--local", action="store_true", help="Usar histórico local sem ai-memory")
    parser.add_argument("--suggestion", action="store_true", help="Abrir a sugestão de tarefa do papel")
    options = parser.parse_args()
    options.binary = options.binary.resolve()
    options.light = options.parallel = False
    options.project = True
    options.verdict = "pass"
    if options.out:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-role-memory-") as temp:
        gui = MemoryChat(Path(temp), options)
        if not options.local:
            executable = shutil.which("ai-memory")
            if not executable:
                parser.error("Instale o ai-memory ou use --local.")
            gui.env["CLODAGY_AI_MEMORY"] = executable
        else:
            gui.env["CLODAGY_AI_MEMORY"] = str(gui.home / "sem-ai-memory")
        with gui:
            try:
                validate(gui)
            except Exception:
                gui.capture("falha")
                raise


if __name__ == "__main__":
    main()
