#!/usr/bin/python3
"""Exercise Clodagy's SSH machine probe and a team turn against loopback only."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import select
import shutil
import socket
import subprocess
import sys
import tempfile
import threading


ROOT = Path(__file__).resolve().parents[1]
VENDOR = ROOT / "target/integracoes/ssh/vendor/python/usr/lib/python3/dist-packages"
if VENDOR.is_dir():
    sys.path.insert(0, str(VENDOR))

try:
    import paramiko
except ImportError as error:
    raise SystemExit(
        "Paramiko não está disponível. Extraia python3-paramiko em "
        "target/integracoes/ssh/vendor ou instale-o no ambiente de teste."
    ) from error

from validate_team_chat import TeamChat, fixture, wait
from validate_team_machines import HOST, Machines
from validate_team_workspace import ProjectFlow


class PublicKeyOnly(paramiko.ServerInterface):
    def __init__(self, allowed_key):
        self.allowed_key = allowed_key
        self.exec_event = threading.Event()
        self.command = None

    def get_allowed_auths(self, username):
        return "publickey"

    def check_auth_publickey(self, username, key):
        if username == "fixture" and key.asbytes() == self.allowed_key.asbytes():
            return paramiko.AUTH_SUCCESSFUL
        return paramiko.AUTH_FAILED

    def check_channel_request(self, kind, chanid):
        if kind == "session":
            return paramiko.OPEN_SUCCEEDED
        return paramiko.OPEN_FAILED_ADMINISTRATIVELY_PROHIBITED

    def check_channel_exec_request(self, channel, command):
        self.command = command.decode("utf-8", "strict")
        self.exec_event.set()
        return True


class LoopbackSSH:
    """Small SSH server used only by this test; it binds to 127.0.0.1."""

    def __init__(self, remote_home, client_key, host_key, event_log):
        self.remote_home = Path(remote_home)
        self.client_key = paramiko.RSAKey.from_private_key_file(str(client_key))
        self.host_key = paramiko.Ed25519Key.from_private_key_file(str(host_key))
        self.event_log = Path(event_log)
        self.stop_event = threading.Event()
        self.connections = []
        self.workers = []
        self.connection_lock = threading.Lock()
        self.listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.listener.bind(("127.0.0.1", 0))
        self.listener.listen(8)
        self.listener.settimeout(.25)
        self.host, self.port = self.listener.getsockname()
        self.thread = threading.Thread(target=self._accept, name="loopback-ssh", daemon=True)

    def start(self):
        self.thread.start()
        return self

    def close(self):
        self.stop_event.set()
        try:
            self.listener.close()
        except OSError:
            pass
        self.thread.join(timeout=3)
        with self.connection_lock:
            transports = list(self.connections)
            workers = list(self.workers)
        for transport in transports:
            transport.close()
        for worker in workers:
            worker.join(timeout=3)

    def _record(self, entry):
        with self.event_log.open("a", encoding="utf-8") as log:
            log.write(json.dumps(entry, ensure_ascii=False) + "\n")

    def _accept(self):
        while not self.stop_event.is_set():
            try:
                client, address = self.listener.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            worker = threading.Thread(
                target=self._serve, args=(client, address), daemon=True,
                name="loopback-ssh-session",
            )
            with self.connection_lock:
                self.workers.append(worker)
            worker.start()

    def _serve(self, client, address):
        transport = paramiko.Transport(client)
        transport.add_server_key(self.host_key)
        with self.connection_lock:
            self.connections.append(transport)
        server = PublicKeyOnly(self.client_key)
        proc = None
        try:
            transport.start_server(server=server)
            try:
                channel = transport.accept(timeout=12)
            except (socket.timeout, TimeoutError):
                return
            if channel is None:
                return
            if not server.exec_event.wait(12) or server.command is None:
                return
            command = server.command
            self._record({
                "kind": "exec",
                "peer": address[0],
                "user": "fixture",
                "command": command,
            })
            proc = subprocess.Popen(
                ["/bin/sh", "-lc", command],
                cwd=self.remote_home,
                env={
                    "HOME": str(self.remote_home),
                    "PATH": "/usr/bin:/bin",
                    "LANG": "C.UTF-8",
                    "PYTHONDONTWRITEBYTECODE": "1",
                    "CLODAGY_TEST_REMOTE": "1",
                },
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                bufsize=0,
            )
            channel.setblocking(0)
            stdin_open = True
            streams_open = {proc.stdout.fileno(), proc.stderr.fileno()}
            stream_for_fd = {proc.stdout.fileno(): proc.stdout, proc.stderr.fileno(): proc.stderr}
            while streams_open or proc.poll() is None:
                if channel.closed or not transport.is_active():
                    proc.terminate()
                    break
                if stdin_open and channel.recv_ready():
                    try:
                        data = channel.recv(32768)
                    except socket.timeout:
                        data = None
                    if data == b"":
                        stdin_open = False
                        if proc.stdin:
                            proc.stdin.close()
                    elif data and proc.stdin:
                        try:
                            proc.stdin.write(data)
                            proc.stdin.flush()
                        except BrokenPipeError:
                            stdin_open = False
                readable = list(streams_open)
                ready = select.select(readable, [], [], .03)[0] if readable else []
                for fd in ready:
                    stream = stream_for_fd[fd]
                    data = os.read(fd, 32768)
                    if not data:
                        streams_open.remove(fd)
                        continue
                    if fd == proc.stdout.fileno():
                        channel.sendall(data)
                    else:
                        channel.sendall_stderr(data)
                if proc.poll() is not None and not streams_open:
                    break
            if proc.poll() is None:
                proc.wait(timeout=5)
            status = proc.returncode if proc.returncode is not None else 255
            if status < 0:
                status = 128 + min(-status, 127)
            channel.send_exit_status(status)
            channel.shutdown_write()
            self._record({"kind": "exit", "status": status})
        except EOFError:
            return
        except (OSError, paramiko.SSHException, subprocess.TimeoutExpired) as error:
            self._record({"kind": "server-error", "error": str(error)})
            if proc is not None and proc.poll() is None:
                proc.terminate()
        finally:
            if proc is not None and proc.poll() is None:
                try:
                    proc.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    proc.kill()
            transport.close()


class LocalMachines(Machines):
    def __init__(self, home, options, ssh_server):
        self.ssh_server = ssh_server
        self.ssh_port = ssh_server.port
        self.remote_home = Path(home) / "remote-account"
        self.call_offset = 0
        super().__init__(home, options)

    def seed_workspace(self):
        if self.options.room:
            TeamChat.seed_workspace(self)
        else:
            ProjectFlow.seed_workspace(self)
        self.remote_home.mkdir(mode=0o700, exist_ok=True)
        remote_project = self.remote_home / "Projeto remoto"
        remote_project.mkdir()
        (remote_project / "SKILL.md").write_text("# Skill remota do teste\n", encoding="utf-8")
        remote_cli = self.remote_home / "bin" / "codex"
        remote_cli.parent.mkdir()
        remote_cli.symlink_to(Path(__file__).resolve())
        self.remote = remote_project
        self.remote_cli = remote_cli

        key = self.home / ".ssh" / "id_rsa"
        ssh_dir = key.parent
        ssh_dir.mkdir(mode=0o700, exist_ok=True)
        known_hosts = ssh_dir / "known_hosts"
        keyscan = subprocess.run(
            ["/usr/bin/ssh-keyscan", "-t", "ed25519", "-p", str(self.ssh_port), "127.0.0.1"],
            capture_output=True, text=True, timeout=5, check=True,
        ).stdout
        host_lines = [line for line in keyscan.splitlines() if line and not line.startswith("#")]
        if not host_lines:
            raise AssertionError("ssh-keyscan não leu a chave do servidor local.")
        scanned = host_lines[0].split()
        if scanned[1:] != [self.ssh_server.host_key.get_name(), self.ssh_server.host_key.get_base64()]:
            raise AssertionError("A host key capturada não corresponde ao servidor Paramiko temporário.")
        known_hosts.write_text(f"notebook {scanned[1]} {scanned[2]}\n", encoding="ascii")
        known_hosts.chmod(0o600)
        config = ssh_dir / "config"
        config.write_text(
            "\n".join([
                "Host notebook",
                "  HostName 127.0.0.1",
                "  HostKeyAlias notebook",
                "  User fixture",
                f"  Port {self.ssh_port}",
                f"  IdentityFile {key}",
                "  IdentitiesOnly yes",
                "  PreferredAuthentications publickey",
                f"  UserKnownHostsFile {known_hosts}",
                "  GlobalKnownHostsFile /dev/null",
                "  StrictHostKeyChecking yes",
                "  BatchMode yes",
                "  ConnectTimeout 5",
                "  LogLevel ERROR",
                "",
            ]),
            encoding="utf-8",
        )
        config.chmod(0o600)
        wrapper = self.bins / "ssh"
        wrapper.write_text(
            "#!/bin/sh\nexec /usr/bin/ssh -F \"$CLODAGY_TEST_SSH_CONFIG\" \"$@\"\n",
            encoding="utf-8",
        )
        wrapper.chmod(0o700)
        self.env["CLODAGY_TEST_SSH_CONFIG"] = str(config)

        machine = dict(
            host=HOST,
            directory=str(remote_project),
            family="codex",
            executable=str(remote_cli),
            skill=str(remote_project / "SKILL.md"),
        )
        workspace = self.read()
        workspace["projects"][0]["machines"] = [machine]
        self.machine = machine
        self.cfg.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")

    def calls(self):
        path = self.home / "ssh.jsonl"
        if not path.is_file():
            return []
        return [
            item for line in path.read_text(encoding="utf-8").splitlines()
            if (item := json.loads(line)).get("kind") == "exec"
        ][self.call_offset:]

    def turns(self):
        path = self.remote_home / "turns.jsonl"
        if not path.is_file():
            return []
        return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]


def capture_evidence(gui, output):
    output = Path(output)
    for name, source in (
        ("application.log", gui.home / "application.log"),
        ("ssh-sessions.jsonl", gui.home / "ssh.jsonl"),
        ("remote-turns.jsonl", gui.remote_home / "turns.jsonl"),
        ("known_hosts.test", gui.home / ".ssh" / "known_hosts"),
    ):
        if source.is_file():
            shutil.copyfile(source, output / name)


def validate_probe(gui):
    gui.key("ctrl+alt+e")
    if not gui.options.room:
        gui.selected(0)
    gui.click(556 if gui.options.room else 453, 74)  # Máquinas na barra atual.
    gui.capture("01-maquinas")
    gui.click(393, 181)  # Editar o destino de teste.
    gui.capture("02-destino-editado")
    gui.click(420, 727)  # Testar conexão.
    wait(gui.calls, 12)
    wait(
        lambda: [
            event.get("status")
            for line in (gui.home / "ssh.jsonl").read_text().splitlines()
            if (event := json.loads(line)).get("kind") == "exit"
        ] == [0],
        8,
    )
    gui.capture("03-probe-ssh")
    events = [json.loads(line) for line in (gui.home / "ssh.jsonl").read_text().splitlines()]
    assert [event.get("status") for event in events if event.get("kind") == "exit"] == [0], events
    [probe] = [event for event in events if event.get("kind") == "exec"]
    skill = str(gui.remote / "SKILL.md")
    assert f"test -f '{skill}'" in probe["command"], probe
    assert f"test -r '{skill}'" in probe["command"], probe
    assert str(gui.home / ".agents") not in probe["command"], probe
    assert not gui.turns()
    gui.key("Escape")


def validate_round(gui):
    gui.key("ctrl+alt+e")
    gui.click(395, 120)  # Chat de equipe na tela inicial.
    gui.click(*wait(lambda: gui.primary((30, 400, 275, 870))))
    wait(gui.room)
    gui.click(392, 779)
    gui.key("ctrl+a")
    gui.type("@1 Conferir os requisitos")
    gui.key("ctrl+Return")
    wait(lambda: gui.room().get("pending"))
    gui.capture("04-plano-pendente")
    assert not gui.turns() and not gui.calls()

    gui.click(360, 166)  # Destino da etapa na revisão.
    gui.capture("05-seletor-destino")
    gui.click(360, 238)  # notebook · Codex, segunda opção do menu.
    gui.capture("06-destino-remoto")
    gui.click(460, 295)  # Autorização explícita para o destino descartável 127.0.0.1.
    gui.capture("07-destino-autorizado")
    machine_button = wait(lambda: gui.primary((245, 710, 400, 770)), 6)
    gui.click(*machine_button)  # Iniciar rodada após revisar o destino.
    wait(lambda: len(gui.turns()) == 1, 20)
    wait(lambda: gui.states() == ["Done"], 20)
    assert gui.room()["run"]["info"]["distributed"]
    assert len(gui.calls()) == 1
    assert gui.calls()[0]["peer"] == "127.0.0.1"
    [turn] = gui.turns()
    assert turn["cwd"] == str(gui.remote), turn
    prompt = "\n".join(item.get("text", "") for item in turn["params"]["input"])
    assert "Conferir os requisitos" in prompt, turn
    assert str(gui.home / ".agents") not in str(turn), turn
    assert HOST in gui.room()["run"]["steps"][0]["executor"], gui.room()["run"]
    gui.capture("08-rodada-remota-concluida")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/integracoes/clodagy")
    parser.add_argument("--out", type=Path, default=ROOT / "target/integracoes/ssh/final")
    parser.add_argument("--probe-only", action="store_true")
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    args.project = True
    args.light = args.parallel = False
    args.verdict = None
    args.failure = args.claude = args.mixed = args.register = False
    args.room = not args.probe_only
    args.out = args.out.resolve()
    args.out.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory(prefix="clodagy-local-ssh-") as folder:
        home = Path(folder)
        key_path = home / ".ssh" / "id_rsa"
        key_path.parent.mkdir(mode=0o700)
        subprocess.run(
            ["/usr/bin/ssh-keygen", "-q", "-t", "rsa", "-b", "2048", "-N", "", "-f", str(key_path)],
            check=True, timeout=15,
        )
        host_key_path = home / "server_ed25519"
        subprocess.run(
            ["/usr/bin/ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(host_key_path)],
            check=True, timeout=15,
        )
        remote_home = home / "remote-account"
        remote_home.mkdir(mode=0o700)
        server = LoopbackSSH(remote_home, key_path, host_key_path, home / "ssh.jsonl").start()
        gui = None
        try:
            options = argparse.Namespace(**vars(args))
            with LocalMachines(home, options, server) as active_gui:
                gui = active_gui
                gui.remote_home = remote_home
                try:
                    digest = base64.b64encode(
                        hashlib.sha256(server.host_key.asbytes()).digest()
                    ).decode("ascii").rstrip("=")
                    (args.out / "host-verification.txt").write_text(
                        f"host=127.0.0.1\nport={server.port}\n"
                        f"key={server.host_key.get_name()}\n"
                        f"fingerprint=SHA256:{digest}\nknown_hosts_alias=notebook\n",
                        encoding="utf-8",
                    )
                    validate_probe(gui)
                    gui.call_offset = len(gui.calls())
                    if args.probe_only:
                        summary = "OK | SSH probe loopback autenticado por chave e host verificado"
                    else:
                        validate_round(gui)
                        calls = gui.calls()
                        turns = gui.turns()
                        assert len(calls) == 1, calls
                        assert len(turns) == 1 and turns[0]["cwd"] == str(gui.remote), turns
                        assert calls[0]["peer"] == "127.0.0.1"
                        summary = (
                            "OK | SSH loopback por chave e known_hosts verificado; "
                            "probe e 1 turno remoto confirmados"
                        )
                    (args.out / "resultado.log").write_text(summary + "\n", encoding="utf-8")
                    (args.out / "falha-ssh-escuro.png").unlink(missing_ok=True)
                    print(summary, flush=True)
                except Exception:
                    gui.capture("falha-ssh")
                    raise
        finally:
            server.close()
            if gui is not None:
                capture_evidence(gui, args.out)


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "codex":
        fixture(reply=lambda text: "Conferi o cadastro no notebook. Os requisitos foram atendidos.")
    else:
        main()
