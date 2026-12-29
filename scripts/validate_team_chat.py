#!/usr/bin/python3
"""Exercise Chat de Equipe in Xvfb using a disposable workspace and simulated Codex."""
import argparse
import json
import os
from pathlib import Path
import select
import shutil
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
PLAN = "Verifique o cadastro e revise a entrega."
QUESTION = "Pergunta-33"
INVALID = "Invalido-99"
TASK = "Auditar o cadastro"
PLANNING_PREFIX = "Você coordena o Chat de Equipe"
SUMMARY_PREFIX = "Responda ao usuário em texto corrido com base nos retornos abaixo"
IMPLEMENTATION = "Implementação"
REVIEW = "Revisão"
IMPLEMENTED = "Conferi os campos e atualizei o arquivo cadastro.txt."
REVIEWED = "Revisei o cadastro. Os campos obrigatórios estão preenchidos."
SUMMARIZED = "Cadastro atualizado e aprovado na revisão independente."
QA = "QA"
DELIVERY = "Entrega"
CONSTRAINTS = "Altere somente o arquivo cadastro.txt."
CRITERIA = "O cadastro precisa conter os campos obrigatórios."
VERDICT_GOAL = "Conferir o cadastro e validar os campos."
MANUAL_EVIDENCE = "Leitura manual confirmou os campos obrigatorios."
VERDICT_EVIDENCE = {
    "pass": "Os campos obrigatórios foram conferidos no cadastro.",
    "fail": "O campo e-mail está ausente no cadastro.",
    "changed": "Os campos foram conferidos antes da modificação do cadastro.",
}
INITIAL_CODE = "cadastro inicial\n"
IMPLEMENTED_CODE = "cadastro conferido\n"
CHANGED_CODE = "cadastro alterado durante o QA\n"
DELEGATION_ROLES = ("Triagem", "Verificação", "Pesquisa")
DELEGATION_GOAL = "Conferir o prazo do cadastro."
DELEGATION_SECOND_TASK = "Confirme a regra de vencimento."
DELEGATION_THIRD_TASK = "Identifique a fonte do prazo."
DELEGATION_SECOND_REPLY = "Verificação confirma o vencimento pela regra 52."
DELEGATION_THIRD_REPLY = "Pesquisa encontrou o prazo na fonte 37."
DELEGATION_FINAL_REPLY = "Triagem concluiu o cadastro com o prazo validado."
DELEGATION_INSTRUCTIONS = "Consulta entre papéis do Chat de equipe"
DELEGATION_REQUEST = "Tarefa recebida como consulta"
DELEGATION_RETURN = "Retorno da consulta"
CHAT_TAB = 286
FLOW_TAB = 365
ACTIVITY_TAB = 442


def git(folder, *args, env=None):
    return subprocess.run(["git", *args], cwd=folder, env=env, capture_output=True,
                          check=True, text=True, timeout=15).stdout.strip()


def code_snapshot(folder, env=None):
    return dict(head=git(folder, "rev-parse", "HEAD", env=env),
                contents=(folder / "cadastro.txt").read_text(encoding="utf-8"))


def fixture(reply=None, usage=None, efforts=("medium",)):
    if "--version" in sys.argv:
        print("codex 0.0.1")
        return
    if "--help" in sys.argv:
        print("app-server  Interface de teste")
        return
    if "app-server" not in sys.argv[1:]:
        raise SystemExit("A fixture Codex só implementa app-server, --help e --version.")

    def send(**frame):
        print(json.dumps({"jsonrpc": "2.0", **frame}, ensure_ascii=False), flush=True)

    home = Path(os.environ["HOME"])
    scenario_file = home / "verdict-scenario"
    verdict = scenario_file.read_text(encoding="utf-8") if scenario_file.exists() else None
    delegation_file = home / "delegation-scenario"
    delegation = delegation_file.read_text(encoding="utf-8") if delegation_file.exists() else None
    thread = f"thread-{os.getpid()}"
    sequence = 0
    for line in sys.stdin:
        frame = json.loads(line)
        method, request_id = frame.get("method"), frame.get("id")
        params = frame.get("params", {})
        if method == "initialize":
            send(id=request_id, result={"protocolVersion": 1})
        elif method == "skills/list":
            send(id=request_id, result={"data": []})
        elif method == "model/list":
            send(id=request_id, result={"data": [{
                "id": "fixture", "model": "fixture", "displayName": "Modelo simulado",
                "defaultReasoningEffort": "medium",
                "supportedReasoningEfforts": [{"reasoningEffort": v} for v in efforts],
            }], "nextCursor": None})
        elif method in {"thread/start", "thread/resume"}:
            thread = params.get("threadId", thread)
            send(id=request_id, result={"thread": {"id": thread}, "model": "fixture",
                                        "reasoningEffort": "medium"})
        elif method == "turn/start":
            sequence += 1
            turn = f"turn-{os.getpid()}-{sequence}"
            turn_record = {"cwd": os.getcwd(), "params": params}
            if verdict:
                turn_record["code"] = code_snapshot(Path.cwd())
            if delegation:
                turn_record["thread"] = thread
            with (home / "turns.jsonl").open("a", encoding="utf-8") as log:
                log.write(json.dumps(turn_record, ensure_ascii=False) + "\n")
            send(id=request_id, result={"turn": {"id": turn, "status": "inProgress"}})
            send(method="turn/started", params={"threadId": thread, "turn": {"id": turn,
                                                                              "status": "inProgress"}})
            text = "\n".join(item["text"] for item in params["input"] if item.get("type") == "text")
            if delegation:
                answer = delegation_answer(text, home, delegation)
            elif reply:
                answer = reply(text)
            else:
                answer = fixture_answer(text, home, thread, turn, send, verdict)
            result = {"id": turn, "status": "completed"}
            if answer is None:
                result.update(status="failed", error={"message": "Tempo esgotado aguardando liberar."})
            else:
                send(method="item/completed", params={"threadId": thread, "turnId": turn, "item": {
                    "id": f"{turn}-message", "type": "agentMessage", "text": answer,
                }})
            if delegation:
                # Codex reports the cumulative total of the current conversation.
                usage = {"inputTokens": 80 * sequence, "outputTokens": 20 * sequence}
            if usage:
                send(method="thread/tokenUsage/updated", params={
                    "threadId": thread, "turnId": turn, "tokenUsage": {"total": usage},
                })
            send(method="turn/completed", params={"threadId": thread, "turn": result})
        elif request_id is not None:
            send(id=request_id, error={"code": -32601, "message": f"Método não simulado: {method}"})


def fixture_answer(text, home, thread, turn, send, verdict):
    if text.startswith(PLANNING_PREFIX):
        _, _, request = text.rpartition("\n\nMensagem do usuário em JSON\n")
        if INVALID in request:
            return '{"steps": [}'
        if QUESTION in request:
            return json.dumps({"answer": "Resposta direta"}, ensure_ascii=False)
        return json.dumps({"steps": [{"member": 1, "task": TASK}, {"member": 2, "after": [1]}]},
                          ensure_ascii=False)
    if text.startswith(SUMMARY_PREFIX):
        return SUMMARIZED
    if verdict:
        return verdict_answer(text, verdict)

    implementation = f"Função na equipe\n{IMPLEMENTATION}\n" in text
    change = {"threadId": thread, "turnId": turn, "item": {
        "id": f"{turn}-file", "type": "fileChange", "status": "inProgress",
        "changes": [{"path": "cadastro.txt", "kind": {"type": "add"}, "diff": "+cadastro conferido\n"}],
    }}
    send(method="item/started", params=change)
    if implementation and TASK in text:
        try:
            wait(lambda: (home / "liberar").exists(), seconds=85)
        except AssertionError:
            return None
    change["item"]["status"] = "completed"
    send(method="item/completed", params=change)
    if "Função na equipe\nTestes\n" in text:
        return "Os testes de cadastro passaram."
    if "Função na equipe\nEntrega\n" in text:
        return "Cadastro pronto para entrega."
    return IMPLEMENTED if implementation else REVIEWED


def verdict_answer(text, scenario):
    _, _, member = text.partition("\nFunção na equipe\n")
    role = member.split("\n", 1)[0]
    if role == IMPLEMENTATION:
        Path("cadastro.txt").write_text(IMPLEMENTED_CODE, encoding="utf-8")
        return IMPLEMENTED
    if role == DELIVERY:
        return "Cadastro pronto para entrega."
    if role != QA:
        raise AssertionError(f"Papel não simulado: {role}")
    if scenario in ("pending", "manual"):
        return "O cadastro foi lido, mas falta evidência para emitir um parecer."
    if scenario == "changed":
        Path("cadastro.txt").write_text(CHANGED_CODE, encoding="utf-8")
    return json.dumps(dict(approved=scenario != "fail", evidence=VERDICT_EVIDENCE[scenario]),
                      ensure_ascii=False, separators=(",", ":"))


def delegation_answer(text, home, scenario):
    def ask(member, task):
        return json.dumps({"clodagy_delegate": {"member": member, "task": task}}, ensure_ascii=False)

    if DELEGATION_RETURN in text:
        if DELEGATION_SECOND_REPLY in text:
            return DELEGATION_FINAL_REPLY
        if DELEGATION_THIRD_REPLY in text:
            return DELEGATION_SECOND_REPLY
        raise AssertionError(f"Retorno de consulta não simulado: {text}")
    if DELEGATION_REQUEST in text and DELEGATION_THIRD_TASK in text:
        if scenario == "cycle":
            return ask(2, "Devolva a consulta à Verificação.")
        try:
            wait(lambda: (home / "liberar").exists(), seconds=45)
        except AssertionError:
            return None
        return DELEGATION_THIRD_REPLY
    if DELEGATION_REQUEST in text and DELEGATION_SECOND_TASK in text:
        return ask(3, DELEGATION_THIRD_TASK)
    if f"Função na equipe\n{DELEGATION_ROLES[0]}\n" in text and DELEGATION_GOAL in text:
        return ask(2, DELEGATION_SECOND_TASK)
    raise AssertionError(f"Turno de delegação não simulado: {text}")


def wait(condition, seconds=12):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if result := condition():
            return result
        time.sleep(.08)
    raise AssertionError(f"Tempo esgotado em {condition}")


class TeamChat:
    """Isolated X server, fixture HOME and helpers for one desktop validation."""

    width = 1140
    height = 900
    screen = "1280x1024x24"

    def __init__(self, home, options):
        self.home = home
        self.options = options
        self.config = home / "config"
        self.bins = home / "bin"
        self.cfg = self.config / "workspace.json"
        self.turn_log = home / "turns.jsonl"
        self.app = self.server = None
        self.window = None
        self.display = None
        self.xdotool = None
        for folder in (self.config, self.bins, home / "runtime", home / "cache", home / "data"):
            folder.mkdir(mode=0o700)
        (self.bins / "codex").symlink_to(Path(__file__).resolve())
        self.env = {k: os.environ[k] for k in ("LD_LIBRARY_PATH", "LP_NUM_THREADS") if k in os.environ}
        self.env.update(HOME=str(home), PATH=f"{self.bins}:/usr/bin:/bin", LANG="C.UTF-8",
                        XDG_SESSION_TYPE="x11", XDG_RUNTIME_DIR=str(home / "runtime"),
                        XDG_CACHE_HOME=str(home / "cache"), XDG_DATA_HOME=str(home / "data"),
                        XDG_CONFIG_HOME=str(self.config), CLODAGY_CONFIG_DIR=str(self.config),
                        PYTHONDONTWRITEBYTECODE="1", LIBGL_ALWAYS_SOFTWARE="1")
        self.seed_workspace()

    def seed_workspace(self):
        team = dict(name="Oficina", steps=[
            dict(role=IMPLEMENTATION, agent="codex", instruction="Confira o cadastro solicitado.", after=[]),
            dict(role=REVIEW, agent="codex", instruction="Revise a entrega de forma independente.", after=[0],
                 requires_approval=True, omit_dependency_results=True),
        ])
        if self.options.parallel:
            team["steps"].extend([
                dict(role="Testes", agent="codex", instruction="Teste os campos obrigatórios.", after=[0]),
                dict(role="Entrega", agent="codex", instruction="Resuma a entrega.", after=[1, 2]),
            ])
        if self.options.verdict:
            team.update(constraints=CONSTRAINTS, criteria=CRITERIA, steps=[
                team["steps"][0],
                dict(role=QA, agent="codex", instruction="Confira os campos obrigatórios.",
                     after=[0], requires_verdict=True),
                dict(role=DELIVERY, agent="codex", instruction="Resuma a entrega.", after=[1]),
            ])
            (self.home / "verdict-scenario").write_text(self.options.verdict, encoding="utf-8")
        if delegation := getattr(self.options, "delegation", None):
            team["steps"] = [dict(role=role, agent="codex", instruction=f"Exerça o papel {role}.", after=[])
                             for role in DELEGATION_ROLES]
            (self.home / "delegation-scenario").write_text(delegation, encoding="utf-8")
        projects = []
        if self.options.project:
            path = self.home / "Projeto"
            path.mkdir()
            if self.options.verdict:
                self.seed_candidate(path)
            session = dict(name="Conversa anterior", agent="codex", tool="Codex CLI",
                           chat=dict(agent="codex", caption="Codex CLI", messages=[]))
            projects.append(dict(dir=str(path), sessions={"1": session},
                                 dock=[{"Tabs": {"ids": [1], "selected": 0}}, 1]))
        recipe = getattr(self.options, "recipe", None)
        if recipe:
            command = {"ok": "test -s cadastro.txt", "fail": "exit 7",
                       "changed": "echo alterado >> cadastro.txt"}[recipe]
            projects[0]["recipes"] = [dict(name="Cadastro local", command=command,
                                            folder=".", kind="Validation")]
        limits = {"concurrent": 1, "tokens": 200 if delegation == "budget" else 0} if delegation else {}
        self.cfg.write_text(json.dumps(dict(version=3, current=0, projects=projects,
                                            team_limits=limits,
                                            next=2 if projects else 1, light=self.options.light,
                                            selected_agent="codex", teams=[team]), ensure_ascii=False),
                            encoding="utf-8")

    def seed_candidate(self, path):
        self.env["GIT_CONFIG_NOSYSTEM"] = "1"
        (path / "cadastro.txt").write_text(INITIAL_CODE, encoding="utf-8")
        git(path, "init", "--quiet", env=self.env)
        git(path, "config", "--local", "user.name", "Clodagy fixture", env=self.env)
        git(path, "config", "--local", "user.email", "fixture@example.test", env=self.env)
        git(path, "add", "--", "cadastro.txt", env=self.env)
        git(path, "commit", "--quiet", "-m", "Cadastro inicial", env=self.env)

    def __enter__(self):
        xvfb, self.xdotool = shutil.which("Xvfb"), shutil.which("xdotool")
        if not (xvfb and self.xdotool):
            raise SystemExit("Instale Xvfb e xdotool para executar a validação gráfica.")
        read_fd, write_fd = os.pipe()
        try:
            self.server = subprocess.Popen([
                xvfb, "-displayfd", str(write_fd), "-screen", "0", self.screen,
                "-nolisten", "tcp",
            ], pass_fds=(write_fd,), stdout=subprocess.DEVNULL)
            if not select.select([read_fd], [], [], 10)[0]:
                raise TimeoutError("O Xvfb não anunciou um display.")
            number = os.read(read_fd, 32).decode().strip()
            if not number.isdigit():
                raise RuntimeError(f"Display inválido: {number!r}")
            self.display = self.env["DISPLAY"] = f":{number}"
            self.start()
            return self
        except BaseException:
            self.__exit__()
            raise
        finally:
            os.close(read_fd)
            os.close(write_fd)

    def __exit__(self, *_):
        self.stop()
        stop_process(self.server)
        self.server = None

    def start(self):
        with (self.home / "application.log").open("ab") as log:
            self.app = subprocess.Popen([self.options.binary], cwd=self.home, env=self.env,
                                        stdout=log, stderr=subprocess.STDOUT)
        self.window = self.x("search", "--sync", "--onlyvisible", "--pid", self.app.pid).splitlines()[0]
        self.x("windowmove", self.window, 0, 0, "windowsize", self.window, self.width, self.height,
               "windowfocus", self.window)
        time.sleep(1.2)

    def stop(self):
        stop_process(self.app)
        self.app = self.window = None

    def x(self, *args):
        return subprocess.check_output([self.xdotool, *map(str, args)], env=self.env,
                                       timeout=12, text=True).strip()

    def click(self, x, y):
        self.x("mousemove", x, y)
        time.sleep(.12)
        self.x("click", 1)
        time.sleep(.22)

    def key(self, combo):
        self.x("key", "--clearmodifiers", combo)
        time.sleep(.20)

    def type(self, text):
        self.x("type", "--clearmodifiers", "--", text)

    def capture(self, name):
        if self.options.out is not None:
            from PIL import ImageGrab

            self.x("mousemove", 1, self.height - 1)
            time.sleep(.25)
            theme = "claro" if self.options.light else "escuro"
            ImageGrab.grab(bbox=(0, 0, self.width, self.height), xdisplay=self.display).save(
                self.options.out / f"{name}-{theme}.png")

    def unchecked_support(self, header_y, start_y, expected):
        from PIL import ImageGrab

        fill = (233, 240, 243) if self.options.light else (28, 41, 52)
        top = header_y + 20
        shot = ImageGrab.grab(bbox=(270, top, 278, start_y - 20), xdisplay=self.display).convert("RGB")
        rows = [y for y in range(shot.height) if all(shot.getpixel((x, y)) == fill
                                                   for x in range(shot.width))]
        first_rows = [y for y in rows if y - 1 not in rows and y + 6 in rows]
        assert len(first_rows) == expected, f"Esperava {expected} opções de apoio: {first_rows}"
        return [top + y + 5 for y in first_rows]

    def team_tab(self, x):
        # Keep the old call coordinates as semantic aliases while tabs live in
        # the fixed room rail. Summary, chat, board, flow, activity, history,
        # people and messages retain a stable vertical order there.
        index = (
            1 if x < 325 else
            3 if x < 410 else
            4 if x < 490 else
            5 if x < 575 else
            2 if x < 650 else
            6 if x < 750 else
            7
        )
        self.click(70, 152 + index * 36)

    def read(self):
        return json.loads(self.cfg.read_text(encoding="utf-8"))

    def turns(self):
        if not self.turn_log.exists():
            return []
        data = self.turn_log.read_text(encoding="utf-8")
        return [json.loads(line) for line in data.split("\n")[:-1]]

    def room(self):
        return next((task["team_chat"] for project in self.read().get("projects", [])
                     for task in project.get("sessions", {}).values() if task.get("team_chat")), {})

    def steps(self):
        return (self.room().get("run") or {}).get("steps", [])

    def states(self):
        return [step["state"] for step in self.steps()]

    def task_outcome(self, task_id):
        return next((task.get("chat", {}).get("outcome") for project in self.read()["projects"]
                     if (task := project.get("sessions", {}).get(str(task_id)))), None)

    def release_fixture(self):
        (self.home / "liberar").touch()


def stop_process(process):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=6)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=3)


def validate_verdict(gui, primary, prompt):
    from PIL import ImageGrab

    scenario = gui.options.verdict
    # A recém-criada sala já coloca o foco no compositor.
    gui.type(f"@todos {VERDICT_GOAL}")
    gui.key("ctrl+Return")
    wait(lambda: gui.room().get("pending"))
    assert not gui.turns()
    recipe = getattr(gui.options, "recipe", None)
    if recipe:
        gui.click(418, 388)  # Selecione QA antes de expandir o formulário.
        gui.click(350, 228)  # Regras e evidências
        gui.click(612, 571)
        gui.click(578, 644)  # Cadastro local
        gui.capture(f"receita-{recipe}")
        gui.click(350, 228)
        gui.x("mousemove", 824, 600, "click", "--repeat", 6, 5)
        time.sleep(.7)
        assert not gui.turns()
    gui.click(*wait(primary))
    expected = {
        "pass": ["Done", "Done", "Done"],
        "fail": ["Done", "Rejected", "Blocked"],
        "pending": ["Done", "AwaitingVerdict", "Waiting"],
        "manual": ["Done", "AwaitingVerdict", "Waiting"],
        "changed": ["Done", "Blocked", "Blocked"],
    }[scenario]
    if recipe in ("fail", "changed"):
        expected = ["Done", "Blocked", "Blocked"]
    try:
        wait(lambda: gui.states() == expected, seconds=25)
    except AssertionError as error:
        raise AssertionError(f"Estados esperados: {expected}; gravados: {gui.steps()}") from error

    def qa_node():
        if gui.options.light:
            fills = {(217, 242, 236), (244, 246, 249)}
        else:
            fills = {(21, 56, 52), (32, 35, 42)}
        # A cadeia tem um nó por coluna. Procure a área preenchida no
        # lado direito do nó central, sem depender da altura do cabeçalho.
        left = 735
        top = 270
        shot = ImageGrab.grab(bbox=(left, top, left + 25, 460),
                              xdisplay=gui.display).convert("RGB")
        pixels = shot.load()
        for y in range(shot.height - 8):
            if all(pixels[x, y + dy] in fills for x in range(0, shot.width, 4) for dy in (0, 8)):
                return left, top + y + 18
        return None

    def open_qa_flow():
        gui.team_tab(FLOW_TAB)
        gui.click(*wait(qa_node))

    def evidence_input():
        # O fundo do TextEdit é diferente do fundo do card.
        fill = (224, 227, 231) if gui.options.light else (15, 16, 19)
        left = 933
        top = 450
        shot = ImageGrab.grab(bbox=(left, top, left + 130, gui.height - 35),
                              xdisplay=gui.display).convert("RGB")
        pixels = shot.load()
        for y in range(shot.height - 16):
            if all(pixels[x, y + dy] == fill for x in range(0, shot.width, 8) for dy in (0, 8, 16)):
                return left + 90, top + y + 14
        return None

    if scenario == "manual":
        _, waiting_qa, delivery = gui.steps()
        assert waiting_qa.get("verdict") is None and waiting_qa["candidate"]
        assert not delivery["task"] and len(gui.turns()) == 2
        open_qa_flow()
        gui.capture("fluxo-parecer-manual-aguardando")
        gui.click(*wait(evidence_input))
        gui.type(MANUAL_EVIDENCE)
        approval = wait(lambda: primary(675))
        gui.capture("fluxo-parecer-manual-evidencia")
        gui.click(*approval)
        expected = ["Done", "Done", "Done"]
        wait(lambda: gui.states() == expected, seconds=25)
        assert gui.steps()[1]["candidate"] == waiting_qa["candidate"]

    steps = gui.steps()
    qa = steps[1]
    assert qa["requires_verdict"] and not qa.get("requires_approval")
    assert qa["task"] and gui.task_outcome(qa["task"]) == "Completed", qa
    if recipe:
        receipt = qa["validation"]
        assert qa["validation_recipe"] == gui.read()["projects"][0]["recipes"][0]
        assert receipt["code"] == (7 if recipe == "fail" else 0), receipt
        assert receipt["elapsed_ms"] is not None and receipt["task"]
        assert all(receipt[key] == qa["candidate"][key] for key in ("head", "fingerprint"))
        if recipe == "changed":
            assert "versão do código mudou" in qa["error"]
    else:
        assert not qa.get("validation")
    delivered = expected[-1] == "Done"
    assert bool(steps[2]["task"]) == delivered, steps[2]
    if scenario == "pending":
        assert qa.get("verdict") is None
    else:
        evidence = MANUAL_EVIDENCE if scenario == "manual" else VERDICT_EVIDENCE[scenario]
        assert qa["verdict"] == dict(approved=scenario != "fail", evidence=evidence,
                                     manual=scenario == "manual")
    if scenario == "changed":
        assert "versão do código mudou" in qa["error"]

    turns = gui.turns()
    roles = [IMPLEMENTATION, QA] + ([DELIVERY] if delivered else [])
    assert len(turns) == len(roles), turns
    for role, turn in zip(roles, turns):
        message = prompt(turn)
        assert f"\nFunção na equipe\n{role}\n" in message, message
        assert f"Regras e restrições\n{CONSTRAINTS}" in message, message
        assert f"Critérios de aceite\n{CRITERIA}" in message, message
        assert VERDICT_GOAL in message, message
        assert ('"approved":true' in message and '"evidence":' in message) == (role == QA), message
    project = gui.home / "Projeto"
    assert {Path(turn["cwd"]) for turn in turns} == {project}
    snapshot = turns[1]["code"]
    assert turns[0]["code"] == dict(head=snapshot["head"], contents=INITIAL_CODE)
    assert snapshot["contents"] == IMPLEMENTED_CODE
    assert qa["candidate"]["head"] == snapshot["head"] and qa["candidate"]["fingerprint"], qa
    contents = CHANGED_CODE if scenario == "changed" else IMPLEMENTED_CODE
    if recipe == "changed":
        contents += "alterado\n"
    assert code_snapshot(project, env=gui.env) == dict(head=snapshot["head"], contents=contents)
    if delivered:
        assert turns[2]["code"] == snapshot, turns[2]

    def capture_flow(name):
        if gui.options.out is None:
            return
        open_qa_flow()
        gui.capture(name)

    case = f"receita-{recipe}" if recipe else f"parecer-{scenario}"
    capture_flow(f"fluxo-{case}")
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    restored = ["Done", "Interrupted", "Interrupted"] if scenario == "pending" else expected
    wait(lambda: gui.states() == restored)
    reloaded = gui.steps()
    assert reloaded[1]["candidate"] == qa["candidate"]
    assert reloaded[1].get("verdict") == qa.get("verdict")
    assert gui.turns() == turns
    assert gui.room()["team"]["constraints"] == CONSTRAINTS
    assert gui.room()["team"]["criteria"] == CRITERIA
    if scenario == "pending":
        assert any("Rodada interrompida" in post["text"] for post in gui.room()["posts"])
        assert gui.task_outcome(qa["task"]) == "Completed"
    assert reloaded[1].get("validation") == qa.get("validation")
    capture_flow(f"fluxo-{case}-restaurado")
    print(f"OK | @todos, {case}, recibo persistido | {len(turns)} turnos")


def validate_delegation(gui, primary, prompt):
    scenario = gui.options.delegation

    def posts():
        return gui.room()["posts"]

    def sessions():
        return next(project["sessions"] for project in gui.read()["projects"]
                    if any(task.get("team_chat") for task in project["sessions"].values()))

    gui.type(f"@1 {DELEGATION_GOAL}")
    gui.key("ctrl+Return")
    wait(lambda: gui.room().get("pending"))
    assert not gui.turns()
    gui.capture("delegacao-previa")
    _, start_y = wait(primary)
    if scenario == "disabled":
        gui.click(*wait(primary))
        wait(lambda: gui.states() == ["Done"])
        assert len(gui.turns()) == 1 and DELEGATION_INSTRUCTIONS not in prompt(gui.turns()[0])
        assert not gui.steps()[0].get("consultations")
        print("OK | apoio desativado, pedido tratado como texto | 1 turno")
        return
    support_y = start_y - 57
    gui.click(300, support_y)
    gui.x("mousemove", 1, gui.height - 1)
    _, expanded_start_y = wait(primary)
    assert expanded_start_y > start_y, "A seção de apoio não abriu na prévia."
    gui.capture("delegacao-opcoes")
    for index, y in enumerate(gui.unchecked_support(support_y, expanded_start_y, 2)):
        if scenario != "unauthorized" or index == 1:
            gui.click(274, y)
    gui.capture("delegacao-autorizada")
    gui.click(300, support_y)
    assert not gui.turns()
    gui.click(*wait(primary))
    if scenario in ("unauthorized", "budget"):
        wait(lambda: gui.states() == ["Interrupted"], seconds=25)
        reason, count = (("não foi autorizado", 1) if scenario == "unauthorized"
                         else ("limite de tokens", 2))
        assert reason in gui.steps()[0]["error"], gui.steps()
        assert len(gui.turns()) == count, gui.turns()
        assert len(gui.steps()[0].get("consultations", [])) == count - 1
        gui.capture(f"delegacao-{scenario}")
        print(f"OK | delegação {scenario}, {reason} | {count} turnos")
        return
    wait(lambda: len(gui.turns()) >= 3, seconds=25)
    if scenario == "restart":
        wait(lambda: len(gui.steps()[0].get("consultations", [])) == 2)
        gui.stop()
        gui.start()
        gui.key("ctrl+alt+e")
        wait(lambda: gui.states() == ["Interrupted"])
        assert len(gui.turns()) == 3, gui.turns()
        print("OK | consulta interrompida ao reabrir, sem reenvio | 3 turnos")
        return
    if scenario == "chain":
        assert not gui.room().get("pending"), gui.room()
        assert len(gui.turns()) == 3 and len(gui.steps()) == 1, gui.steps()
        gui.capture("delegacao-em-consulta")
        gui.release_fixture()
        wait(lambda: gui.states() == ["Done"] and any(
            post["text"] == "Etapa concluída." for post in posts()
        ), seconds=25)
    else:
        wait(lambda: any("Rodada encerrada" in post["text"] for post in posts()), seconds=25)
        assert gui.states() == ["Interrupted"], gui.steps()
        reason = gui.steps()[0]["error"].lower()
        assert "ciclo" in reason or "já participou" in reason, gui.steps()

    turns = gui.turns()
    assert len(turns) == (5 if scenario == "chain" else 3), turns
    root, second, third, *returns = turns
    assert len({turn["thread"] for turn in (root, second, third)}) == 3, turns
    assert len({turn["cwd"] for turn in turns}) == 1 and gui.home in Path(root["cwd"]).parents, turns
    first_prompt = prompt(root)
    assert f"Função na equipe\n{DELEGATION_ROLES[0]}\n" in first_prompt, first_prompt
    assert all(hint in first_prompt for hint in (DELEGATION_GOAL, DELEGATION_INSTRUCTIONS)), first_prompt
    def offered_members(message):
        return json.loads(message.split("Papéis disponíveis para consulta\n", 1)[1].splitlines()[0])

    assert offered_members(first_prompt) == [dict(member=i, role=role)
                                             for i, role in enumerate(DELEGATION_ROLES[1:], start=2)]
    for turn, role, task in zip((second, third), DELEGATION_ROLES[1:],
                                (DELEGATION_SECOND_TASK, DELEGATION_THIRD_TASK)):
        message = prompt(turn)
        assert DELEGATION_REQUEST in message and task in message and DELEGATION_GOAL in message, message
        assert f"Função na equipe\n{role}\n" in message, message
    assert offered_members(prompt(second)) == [dict(member=3, role=DELEGATION_ROLES[2])]
    assert DELEGATION_INSTRUCTIONS not in prompt(third), prompt(third)
    if returns:
        assert [turn["thread"] for turn in returns] == [second["thread"], root["thread"]], turns
        for turn, reply in zip(returns, (DELEGATION_THIRD_REPLY, DELEGATION_SECOND_REPLY)):
            message = prompt(turn)
            assert DELEGATION_RETURN in message and reply in message, message

    completed_room = gui.room()
    assert not completed_room.get("pending") and len(completed_room["run"]["steps"]) == 1
    assert len([post for post in posts() if post["text"].startswith("Rodada iniciada")]) == 1, posts()
    saved_sessions = sessions()
    member_chats = {task["chat"]["native_session"]: (int(task_id), task) for task_id, task in saved_sessions.items()
                    if task.get("parent_task") and task.get("chat", {}).get("native_session")}
    assert set(member_chats) == {turn["thread"] for turn in (root, second, third)}, member_chats
    root_id, root_child = member_chats[root["thread"]]
    second_id, second_child = member_chats[second["thread"]]
    third_id, third_child = member_chats[third["thread"]]
    run = completed_room["run"]
    assert [root_child["parent_task"], second_child["parent_task"], third_child["parent_task"]] == [
        run["parent"], root_id, second_id
    ]
    assert run["steps"][0]["task"] == (root_id if scenario == "chain" else third_id)
    links = run["steps"][0]["consultations"]
    assert [(c["caller"], c["task"], c["role"]) for c in links] == [
        (root_id, second_id, DELEGATION_ROLES[1]), (second_id, third_id, DELEGATION_ROLES[2])
    ]
    usage = run["steps"][0]["usage"]["tokens"]
    assert usage["input"] + usage["output"] == 100 * len(turns), usage
    if scenario == "chain":
        reply_positions = []
        for turn, role, reply in zip((third, second, root), reversed(DELEGATION_ROLES),
                                     (DELEGATION_THIRD_REPLY, DELEGATION_SECOND_REPLY,
                                      DELEGATION_FINAL_REPLY)):
            task_id, task = member_chats[turn["thread"]]
            matching = [i for i, post in enumerate(completed_room["posts"])
                        if post.get("task") == task_id and reply in post["text"]]
            assert len(matching) == 1 and completed_room["posts"][matching[0]]["name"] == role, posts()
            reply_positions.append(matching[0])
            assert any(reply in message["text"] for message in task["chat"]["messages"]), task
        assert reply_positions == sorted(reply_positions), posts()

    gui.capture(f"delegacao-{scenario}")
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    wait(gui.room)
    assert gui.room() == completed_room, gui.room()
    for task_id, saved in member_chats.values():
        assert saved["chat"]["messages"] == sessions()[str(task_id)]["chat"]["messages"]
    assert gui.turns() == turns, gui.turns()
    print(f"OK | delegação {scenario}, revisão única, conversas preservadas | {len(turns)} turnos")


def validate(gui):
    from PIL import ImageGrab

    def primary(left=240):
        color = (0, 108, 98) if gui.options.light else (118, 225, 205)
        shot = ImageGrab.grab(bbox=(left, 450, left + 210, 870), xdisplay=gui.display).convert("RGB")
        pixels = shot.load()
        for y in range(0, shot.height - 16, 2):
            for x in range(0, shot.width - 40, 4):
                if pixels[x, y] == color and all(
                    pixels[x + n, y + dy] == color for n in range(0, 41, 4) for dy in (0, 3)
                ):
                    return left + 20 + x, 464 + y
        return None

    def send(text):
        time.sleep(.4)
        gui.click(392, 779)
        gui.key("ctrl+a")
        gui.type(text)
        gui.key("ctrl+Return")

    def has_post(text):
        return any(text in p["text"] for p in gui.room().get("posts", []))

    def prompt(turn):
        return "\n".join(i["text"] for i in turn["params"]["input"] if i["type"] == "text")

    gui.key("ctrl+alt+e")
    gui.capture("equipes")
    gui.click(395, 120)
    if not gui.options.verdict:
        gui.click(154, 317)
        gui.type("Cadastro")
    gui.capture("criar")
    gui.click(*wait(lambda: primary(85)))
    wait(gui.room)
    assert not gui.turns()
    gui.capture("conversa")
    if gui.options.delegation:
        validate_delegation(gui, primary, prompt)
        return
    if gui.options.verdict:
        validate_verdict(gui, primary, prompt)
        return
    if gui.options.parallel:
        send("@todos Conferir o cadastro e validar os campos.")
        wait(lambda: gui.room().get("pending"))
        gui.capture("todos")
        assert not gui.turns()
        gui.click(*wait(primary))
        wait(lambda: gui.states() == ["Done", "AwaitingApproval", "Done", "Waiting"])
        gui.capture("equipe")
        gui.team_tab(FLOW_TAB)
        time.sleep(.4)
        gui.capture("dependencias")
        assert len(gui.turns()) == 2
        gui.click(*wait(lambda: primary(675)))
        wait(lambda: gui.states() == ["Done"] * 4)
        gui.team_tab(CHAT_TAB)
        wait(lambda: has_post("Rodada concluída."))
        gui.capture("entrega")
        assert [prompt(t).split("\nFunção na equipe\n")[1].split("\n")[0] for t in gui.turns()] == [
            IMPLEMENTATION, "Testes", REVIEW, "Entrega"
        ]
        print("OK | @todos, dois ramos, revisão liberada manualmente e entrega final | 4 turnos")
        return

    send(PLAN)
    wait(lambda: len(gui.turns()) == 1 and gui.room().get("pending"))
    assert not gui.states()
    start = wait(primary)
    gui.click(256, start[1] - 83)  # Síntese, logo acima da continuidade por papel.
    gui.capture("plano")
    gui.click(*wait(primary))
    wait(lambda: gui.states() == ["Running", "Waiting"] and len(gui.turns()) == 2)
    gui.team_tab(ACTIVITY_TAB)
    gui.capture("atividade")
    gui.team_tab(FLOW_TAB)
    gui.capture("fluxo")
    gui.release_fixture()
    wait(lambda: gui.states() == ["Done", "AwaitingApproval"])
    gui.capture("liberacao")
    gui.click(904, 79)
    gui.capture("decisoes")
    assert gui.states() == ["Done", "AwaitingApproval"]
    gui.team_tab(FLOW_TAB)
    assert len(gui.turns()) == 2
    release = wait(lambda: primary(675))
    gui.click(850, release[1] - 86)
    gui.type("Auditoria-9")
    gui.click(*release)
    wait(lambda: gui.states() == ["Done", "Done"])
    gui.team_tab(CHAT_TAB)
    wait(lambda: has_post(SUMMARIZED))
    gui.capture("resultado")
    turns = gui.turns()
    assert len(turns) == 4
    assert not gui.room().get("persistent") and not gui.room().get("agents")
    plan, first, second, summary = map(prompt, turns)
    assert plan.startswith(PLANNING_PREFIX) and PLAN in plan
    assert TASK in first and "Auditoria-9" in second and IMPLEMENTED not in second, (first, second)
    assert summary.startswith(SUMMARY_PREFIX) and IMPLEMENTED in summary and REVIEWED in summary
    folders = {Path(t["cwd"]) for t in turns}
    assert len(folders) == 1 and gui.home in next(iter(folders)).parents, folders
    if gui.options.project:
        assert folders == {gui.home / "Projeto"}
        assert gui.read()["projects"][0]["sessions"]["1"]["name"] == "Conversa anterior"
    else:
        assert gui.read()["projects"][0].get("standalone")
    send(QUESTION)
    wait(lambda: has_post("Resposta direta"))
    send(INVALID)
    wait(lambda: has_post("JSON inválido"))
    assert len(gui.turns()) == 6
    send("@1 Ajuste o texto")
    wait(lambda: gui.room().get("pending"))
    assert len(gui.turns()) == 6
    gui.click(*wait(primary))
    wait(lambda: gui.states() == ["Done"] and has_post("Etapa concluída."))
    assert len(gui.turns()) == 7 and "Ajuste o texto" in prompt(gui.turns()[-1])
    send("@todos Verificar cadastro")
    wait(lambda: gui.room().get("pending"))
    x, y = wait(primary)
    gui.click(x + 151, y)
    wait(lambda: has_post("Plano descartado"))
    assert gui.room()["draft"] == "@todos Verificar cadastro"
    send("@2 Revisar novamente")
    wait(lambda: gui.room().get("pending"))
    gui.click(*wait(primary))
    wait(lambda: gui.states() == ["AwaitingApproval"])
    gui.stop()
    gui.start()
    gui.key("ctrl+alt+e")
    wait(lambda: has_post("Rodada interrompida"))
    assert not gui.room().get("pending") and gui.states() == ["Interrupted"]
    assert len(gui.turns()) == 7 and has_post(SUMMARIZED)
    gui.capture("retomada")
    print("OK | planejamento, atividade, liberação, revisão independente, síntese, pergunta, "
          "plano inválido, menções, descarte e reinício | 7 turnos")



def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, help="Pasta das capturas")
    parser.add_argument("--light", action="store_true", help="Usar o tema claro")
    scenarios = parser.add_mutually_exclusive_group()
    scenarios.add_argument("--parallel", action="store_true", help="Testar @todos e o fluxo com quatro papéis")
    scenarios.add_argument("--verdict", choices=["pass", "fail", "pending", "changed", "manual"],
                           help="Testar o parecer de QA em um projeto Git descartável")
    scenarios.add_argument("--recipe", choices=["ok", "fail", "changed"],
                           help="Executar receita local após parecer favorável do QA")
    scenarios.add_argument("--delegation", choices=["chain", "cycle", "unauthorized", "budget", "restart", "disabled"],
                           help="Testar as consultas entre papéis e os limites da rodada")
    parser.add_argument("--project", action="store_true", help="Iniciar com um projeto e um chat ativo")
    options = parser.parse_args()
    if options.recipe:
        options.verdict = "pass"
    if options.verdict:
        options.project = True
    options.binary = options.binary.resolve()
    if not options.binary.is_file() or not os.access(options.binary, os.X_OK):
        parser.error(f"Binário indisponível: {options.binary}")
    if options.out is not None:
        options.out = options.out.resolve()
        options.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-team-chat-") as folder:
        with TeamChat(Path(folder), options) as gui:
            try:
                validate(gui)
            except Exception:
                gui.capture("falha")
                raise


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fixture()
    else:
        main()
