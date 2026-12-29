use super::{
    Adapter, Event, MAX_REPLY, Query, Resume, Skill,
    claude::{Claude, valid_session_id},
    protocol::{Exchange, Rpc, Wire},
};
use crate::{agents::Agent, process};
use serde_json::Value;
use std::{
    collections::VecDeque,
    ffi::OsString,
    io::{self, Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::PathBuf,
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    thread,
    time::{Duration, Instant},
};

pub struct FirstPrompt {
    pub machine: Option<crate::machine::Machine>,
    pub remote_skill: bool,
    pub file_sync: Option<(crate::machine::sync::Session, bool)>,
    pub validation_lock: Option<PathBuf>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub skill: Option<Skill>,
    pub fallback: String,
    pub message: String,
    pub memory: Option<Receiver<io::Result<String>>>,
    pub resume: Option<Resume>,
}
pub enum Start {
    Turn(Box<FirstPrompt>),
    Inspect(Query),
}
pub enum Command {
    Prompt(String, Option<Skill>, Option<String>, Option<String>),
    FollowUp(String, bool),
    ChildPrompt(String, String),
    MeterDetails,
    CompactContext,
    Decide(Value, String),
}
pub struct Link {
    tx: SyncSender<Command>,
    wake: UnixStream,
    pub events: Receiver<Event>,
    worker: thread::JoinHandle<()>,
}
impl Link {
    pub fn open(
        agent: Agent,
        path: OsString,
        cwd: PathBuf,
        start: Start,
        repaint: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        let adapter = Adapter::for_agent(&agent)
            .ok_or(io::Error::other("Use o terminal oficial deste perfil."))?;
        let (mut wake_read, wake) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        let (tx, rx) = mpsc::sync_channel(4);
        let (out, events) = mpsc::sync_channel(32);
        let worker = thread::Builder::new()
            .name("conversa-cli".into())
            .spawn(move || {
                let emit = |e| {
                    out.send(e)
                        .map_err(|_| io::Error::other("Conversa fechada."))?;
                    repaint();
                    Ok(())
                };
                let (machine, remote_skill, file_sync) = match &start {
                    Start::Turn(first) => (first.machine.clone(), first.remote_skill, first.file_sync.clone()),
                    Start::Inspect(_) => (None, false, None),
                };
                let result = (|| {
                    let (query, first, skill, model, effort, mut resume, validation_lock) = match start {
                        Start::Inspect(query) => (Some(query), String::new(), None, None, None, None, None),
                        Start::Turn(first) => {
                            let text = match first.memory {
                                Some(rx) => match rx.recv().map_err(|_| {
                                    io::Error::other("Leitura da memória interrompida.")
                                })? {
                                    Ok(ctx) => {
                                        emit(Event::Memory("Contexto recuperado do ai-memory desta tarefa".into()))?;
                                        super::recovery_prompt(&ctx, &first.message)
                                    }
                                    Err(e) => {
                                        emit(Event::Memory(format!("Histórico recente local utilizado. Memória indisponível: {e}")))?;
                                        first.fallback
                                    }
                                },
                                None => first.fallback,
                            };
                            (None, text, first.skill, first.model, first.effort, first.resume, first.validation_lock)
                        }
                    };
                    let copy = if let Some((sync, initial)) = file_sync {
                        let original = machine.as_ref().ok_or(io::Error::other("Destino SSH ausente."))?;
                        if original.family != agent.family { return Err(io::Error::other("A CLI remota mudou.")); }
                        emit(Event::Notice("Conferindo a cópia Git da etapa…".into()))?;
                        let target = sync.prepare(original, &cwd, initial).map_err(io::Error::other)?;
                        // A closed conversation drops the events receiver. Check it
                        // before spawning the CLI, without consuming a queued command.
                        emit(Event::Notice(format!("Cópia Git · {}", target.directory)))?;
                        Some(target)
                    } else {None};
                    let machine = copy.as_ref().or(machine.as_ref());
                    let (exe, cli_dir) = if let Some(m) = machine {
                        if m.family != agent.family { return Err(io::Error::other("A CLI remota mudou.")); }
                        (crate::machine::ssh()?, std::path::Path::new(&m.directory))
                    } else {
                        (agent.exe.ok_or(io::Error::other("Executável ausente."))?, cwd.as_path())
                    };
                    if !cwd.is_absolute() || !cwd.is_dir() {
                        return Err(io::Error::other("Pasta do projeto indisponível."));
                    }
                    let claude_flags = if machine.is_none() && query.is_none() && adapter == Adapter::Claude {
                        let (stream_text, forward_subagents) = if agent.id.starts_with("profile:exec:") {
                            let help = crate::agents::inspect(&exe, &path, "--help", 131072).unwrap_or_default();
                            (help.contains("--include-partial-messages"), help.contains("--forward-subagent-text"))
                        } else {
                            (agent.claude_streaming_text, agent.claude_subagent_text)
                        };
                        [stream_text.then_some("--include-partial-messages"), forward_subagents.then_some("--forward-subagent-text")]
                    } else {
                        [None, None]
                    };
                    loop {
                        let mut args = if machine.is_some() { Vec::new() } else { agent.args.clone() };
                        let mut exchange: Box<dyn Wire> = match adapter {
                            Adapter::Rpc(rpc) => {
                                match rpc {
                                    Rpc::Acp if agent.family == "grok" => args.extend(["agent".into(), "stdio".into()]),
                                    Rpc::Acp => args.push("acp".into()),
                                    Rpc::Codex => args.push("app-server".into()),
                                }
                                let mut ex = Exchange::new(rpc, cli_dir, first.clone())?;
                                ex.first_skill = skill.clone();
                                ex.query = query;
                                ex.first_model = model.clone();
                                ex.first_effort = effort.clone();
                                ex.session_acp = match agent.family.as_str() {
                                    "opencode" => Some(super::protocol::SessionAcp::OpenCode),
                                    "grok" => Some(super::protocol::SessionAcp::Grok),
                                    _ => None,
                                };
                                if rpc == Rpc::Codex || ex.session_acp.is_some() {
                                    ex.resume = resume.take();
                                }
                                Box::new(ex)
                            }
                            Adapter::Claude => {
                                let manual_resume = args.iter().any(|arg| matches!(arg.as_str(), "--resume" | "--continue" | "-r" | "-c")
                                    || arg.starts_with("--resume="));
                                let native = resume.take().filter(|resume| valid_session_id(&resume.id)
                                    && !manual_resume
                                    && !args.iter().any(|arg| matches!(arg.as_str(), "--session-id" | "--fork-session" | "--no-session-persistence")
                                        || arg.starts_with("--session-id=")));
                                args.extend(Claude::ARGS.iter().map(|s| s.to_string()));
                                for flag in claude_flags.into_iter().flatten() {
                                    if !args.iter().any(|arg| arg == flag) {
                                        args.push(flag.into());
                                    }
                                }
                                if let Some(resume) = &native {
                                    args.extend(["--resume".into(), resume.id.clone()]);
                                }
                                let text = native.as_ref().map_or(first.as_str(), |resume| &resume.prompt);
                                let text = skill.as_ref().map_or_else(|| text.to_owned(), |s| s.invocation(text));
                                let mut ex = Claude::new(text);
                                ex.cwd = Some(cli_dir.to_path_buf());
                                ex.meter.resumes_existing = manual_resume || native.is_some();
                                ex.resume_session = native.map(|resume| resume.id);
                                ex.query = query;
                                ex.first_model = model.clone();
                                ex.first_effort = effort.clone();
                                Box::new(ex)
                            }
                        };
                        let proc = if let Some(m) = machine {
                            let ssh_args = m.command(Some(&args), remote_skill)?;
                            process::protocol(&exe, &ssh_args, &cwd, &path, None, None)?
                        } else {
                            process::protocol(&exe, &args, &cwd, &path, agent.config_home.as_ref(), validation_lock.as_deref())?
                        };
                        emit(Event::Connected(proc.pid))?;
                        match run(proc, exchange.as_mut(), &rx, &mut wake_read, &emit, query.is_some())? {
                            ConnectionEnd::Closed => return Ok(()),
                            ConnectionEnd::MissingSession => emit(Event::ResumeUnavailable)?,
                        }
                    }
                })();
                if let Err(e) = result {
                    let event = if let Some(m) = machine {
                        Event::Failure { message: format!("SSH · {} · {e}. Confira a conexão, a pasta e a CLI remota. Não houve repetição local.", m.host), limited: false }
                    } else { match e.kind() {
                        io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset => Event::Disconnected(e.to_string()),
                        _ => Event::Failure { message: e.to_string(), limited: false },
                    }};
                    let _ = emit(event);
                }
            })?;
        Ok(Self {
            tx,
            wake,
            events,
            worker,
        })
    }
    pub fn send(&mut self, cmd: Command) -> io::Result<()> {
        self.tx
            .try_send(cmd)
            .map_err(|_| io::Error::other("Canal da CLI indisponível."))?;
        (&self.wake).write_all(&[1])
    }
    pub fn stop(self) -> thread::JoinHandle<()> {
        drop(self.tx);
        drop(self.wake);
        drop(self.events);
        self.worker
    }
}
const MAX_FRAME: usize = 1024 * 1024;
fn enqueue(queue: &mut VecDeque<u8>, v: &Value) -> io::Result<()> {
    if queue.len() > MAX_FRAME {
        return Err(io::Error::other("Fila de envio da CLI cheia."));
    }
    let mut body = serde_json::to_vec(v)?;
    body.push(b'\n');
    queue.extend(body);
    Ok(())
}
enum ConnectionEnd {
    Closed,
    MissingSession,
}

// The worker owns the nonblocking socket. Never flush a queued user prompt on shutdown.
fn stop_exchange(
    proc: &mut process::Process,
    ex: &mut dyn Wire,
    queue: &VecDeque<u8>,
) -> ConnectionEnd {
    if queue.is_empty() {
        let mut bytes = VecDeque::new();
        for frame in ex.cancel_frames() {
            if enqueue(&mut bytes, &frame).is_err() {
                return ConnectionEnd::Closed;
            }
        }
        if !bytes.is_empty() {
            let start = Instant::now();
            while !bytes.is_empty() && start.elapsed() < Duration::from_millis(200) {
                let mut fd = [process::poll_fd(proc.master.as_raw_fd(), libc::POLLOUT)];
                if process::poll(&mut fd, 25).is_err() {
                    break;
                }
                match proc.master.write(bytes.as_slices().0) {
                    Ok(0) => break,
                    Ok(n) => {
                        bytes.drain(..n);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(_) => break,
                }
            }
            // Give the local agent a bounded opportunity to handle the notification.
            let mut fd = [process::poll_fd(proc.master.as_raw_fd(), libc::POLLIN)];
            let _ = process::poll(&mut fd, 200);
        }
    }
    ConnectionEnd::Closed
}

fn run(
    mut proc: process::Process,
    ex: &mut dyn Wire,
    rx: &Receiver<Command>,
    wake: &mut UnixStream,
    emit: &impl Fn(Event) -> io::Result<()>,
    inspecting: bool,
) -> io::Result<ConnectionEnd> {
    let mut queue = VecDeque::new();
    enqueue(&mut queue, &ex.initialize())?;
    let mut input = Vec::new();
    let mut chunk = [0; 8192];
    let mut waiting_since = None;
    let mut reply_bytes = 0;
    let mut preview_bytes = 0;
    loop {
        let mut fds = [
            process::poll_fd(wake.as_raw_fd(), libc::POLLIN),
            process::poll_fd(
                proc.master.as_raw_fd(),
                libc::POLLIN | if queue.is_empty() { 0 } else { libc::POLLOUT },
            ),
        ];
        let timed = inspecting || !ex.ready();
        if !timed {
            waiting_since = None;
        }
        if timed
            && waiting_since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(30)
        {
            let reason = if inspecting {
                "A CLI não respondeu à consulta em 30 segundos. Confira o perfil e tente novamente."
            } else {
                "A CLI não confirmou a abertura da sessão ou a escolha do modelo em 30 segundos. Consulte o terminal oficial para login e diagnóstico."
            };
            return Err(io::Error::other(reason));
        }
        process::poll(&mut fds, if timed { 1000 } else { -1 })?;
        if fds[0].revents != 0 {
            if wake.read(&mut chunk)? == 0 {
                return Ok(stop_exchange(&mut proc, ex, &queue));
            }
            loop {
                match rx.try_recv() {
                    Ok(Command::Prompt(t, skill, model, effort)) => {
                        reply_bytes = 0;
                        preview_bytes = 0;
                        enqueue(
                            &mut queue,
                            &ex.model_prompt(
                                t,
                                skill.as_ref(),
                                model.as_deref(),
                                effort.as_deref(),
                            )?,
                        )?;
                    }
                    Ok(Command::FollowUp(text, urgent)) => match ex.follow_up(text, urgent) {
                        Ok(frame) => enqueue(&mut queue, &frame)?,
                        Err(e) => emit(Event::FollowUpRejected(e.to_string()))?,
                    },
                    Ok(Command::ChildPrompt(child, text)) => match ex.child_prompt(&child, text) {
                        Ok(frame) => enqueue(&mut queue, &frame)?,
                        Err(e) => emit(Event::ChildMessageResult {
                            child,
                            result: Err(e.to_string()),
                        })?,
                    },
                    Ok(Command::MeterDetails) => {
                        if let Some(frame) = ex.meter_details() {
                            enqueue(&mut queue, &frame)?;
                        }
                    }
                    Ok(Command::CompactContext) => match ex.compact_context() {
                        Ok(frame) => enqueue(&mut queue, &frame)?,
                        Err(error) => emit(Event::CompactionFinished(Err(error.to_string())))?,
                    },
                    Ok(Command::Decide(id, k)) => match ex.decide(id, k) {
                        Ok(response) => enqueue(&mut queue, &response)?,
                        Err(e) => emit(Event::Notice(e.to_string()))?,
                    },
                    Err(TryRecvError::Disconnected) => {
                        return Ok(stop_exchange(&mut proc, ex, &queue));
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
        }
        if fds[1].revents & libc::POLLOUT != 0 && !queue.is_empty() {
            match proc.master.write(queue.as_slices().0) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "A CLI fechou a entrada.",
                    ));
                }
                Ok(n) => {
                    queue.drain(..n);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
            }
        }
        if fds[1].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            let n = match proc.master.read(&mut chunk) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "A CLI fechou a conexão. Abra o terminal oficial para conferir o perfil e o login.",
                    ));
                }
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
                Err(e) => return Err(e),
            };
            for &byte in &chunk[..n] {
                if byte != b'\n' {
                    if input.len() >= MAX_FRAME {
                        return Err(io::Error::other("Evento da CLI excedeu 1 MiB."));
                    }
                    input.push(byte);
                    continue;
                }
                if input.is_empty() {
                    continue;
                }
                let v = serde_json::from_slice(&input).map_err(|_| {
                    io::Error::other(
                        "A CLI não respondeu no protocolo esperado. Use o terminal oficial.",
                    )
                })?;
                input.clear();
                let step = ex.receive(v)?;
                if step.retry_fresh {
                    return Ok(ConnectionEnd::MissingSession);
                }
                for frame in step.frames {
                    enqueue(&mut queue, &frame)?;
                }
                for event in step.events {
                    match &event {
                        Event::TurnStarted | Event::TurnContinues { .. } | Event::Done => {
                            reply_bytes = 0;
                            preview_bytes = 0;
                        }
                        Event::FollowUpAccepted => preview_bytes = 0,
                        Event::Text(s) => reply_bytes += s.len(),
                        Event::TextPreview(s) => preview_bytes += s.len(),
                        Event::TextConfirmed(s) => {
                            preview_bytes = 0;
                            reply_bytes += s.as_ref().map_or(0, String::len);
                        }
                        _ => {}
                    }
                    if reply_bytes + preview_bytes > MAX_REPLY {
                        return Err(io::Error::other(
                            "Resposta excedeu 256 KiB. O trecho recebido está na conversa.",
                        ));
                    }
                    emit(event)?;
                }
                if step.stop {
                    return Ok(ConnectionEnd::Closed);
                }
            }
        }
    }
}
