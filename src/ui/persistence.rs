//! Lifecycle of tmux clients. Opening a saved task never starts its agent.
use super::{App, Dialog, Page, style};
use crate::{
    persistent::{Backend, Key},
    session::{FRAME_DELAY, Launch, Session},
    workspace::{AgentRun, Meta},
};
use eframe::egui::{self, RichText};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    io,
    os::fd::{AsRawFd, OwnedFd},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

enum Change {
    Connected(Session),
    Recovered(PathBuf, Session),
    Stopped,
    Forget,
}

struct Job {
    label: &'static str,
    reply: Receiver<io::Result<Change>>,
}

struct LivePane {
    pid: u32,
    lifetime: Option<OwnedFd>,
}
type Inventory = BTreeMap<Key, LivePane>;

#[derive(Default)]
pub(super) struct Terminals {
    backend: Option<Result<Backend, String>>,
    running: Option<Inventory>,
    scan: Option<Receiver<io::Result<Inventory>>>,
    check_saved: bool,
    next_check: Option<Instant>,
    issue: Option<String>,
    jobs: BTreeMap<Key, Job>,
    errors: BTreeMap<Key, String>,
}

impl Terminals {
    pub fn discover(&mut self, root: &Path, path: &OsStr) {
        self.backend = Some(Backend::discover(root, path).map_err(|e| e.to_string()));
        self.check_saved = self.available();
        self.running = None;
        self.issue = None;
        self.scan = None;
    }

    pub fn backend(&self) -> Result<Backend, String> {
        self.backend
            .clone()
            .unwrap_or_else(|| Err("Aguarde a verificação das ferramentas locais.".into()))
    }

    pub fn available(&self) -> bool {
        matches!(self.backend, Some(Ok(_)))
    }

    pub fn changing(&self) -> bool {
        !self.jobs.is_empty()
    }

    fn run(
        &mut self,
        key: Key,
        label: &'static str,
        ctx: &egui::Context,
        op: impl FnOnce() -> io::Result<Change> + Send + 'static,
    ) {
        if self.jobs.contains_key(&key) {
            return;
        }
        let (tx, reply) = mpsc::channel();
        let repaint = ctx.clone();
        self.errors.remove(&key);
        self.jobs.insert(key, Job { label, reply });
        thread::spawn(move || {
            let _ = tx.send(op());
            repaint.request_repaint();
        });
    }

    pub fn start(&mut self, backend: Backend, key: Key, spec: Launch, ctx: &egui::Context) {
        let repaint = ctx.clone();
        self.run(key.clone(), "Iniciando terminal…", ctx, move || {
            backend.create(&key, &spec)?;
            backend
                .attach(&key, spec.history, move || {
                    repaint.request_repaint_after(FRAME_DELAY)
                })
                .map(Change::Connected)
        });
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        let Ok(backend) = self.backend() else { return };
        let (tx, rx) = mpsc::channel();
        self.scan = Some(rx);
        self.issue = None;
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(backend.inventory().map(|entries| {
                entries
                    .into_iter()
                    .filter_map(|(key, pid)| {
                        let lifetime = match crate::process::pidfd(pid) {
                            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => return None,
                            result => result.ok(),
                        };
                        Some((key, LivePane { pid, lifetime }))
                    })
                    .collect()
            }));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, ctx: &egui::Context) -> Vec<(Key, io::Result<Change>)> {
        if let Some(rx) = &self.scan {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                outcome => {
                    self.scan = None;
                    match outcome
                        .unwrap_or_else(|_| Err(io::Error::other("Consulta ao tmux interrompida.")))
                    {
                        Ok(entries) => self.running = Some(entries),
                        Err(e) => {
                            self.running = None;
                            self.issue = Some(e.to_string());
                        }
                    }
                }
            }
        }
        // pidfds signal the end of the same pane even if Linux reuses its
        // numeric PID. Checking them doesn't wake tmux or the terminal CLI.
        if let Some(list) = &mut self.running
            && !list.is_empty()
        {
            let now = Instant::now();
            if self.next_check.is_none_or(|time| now >= time) {
                list.retain(|_, pane| {
                    pane.lifetime.as_ref().is_none_or(|fd| {
                        let mut watch = [crate::process::poll_fd(fd.as_raw_fd(), libc::POLLIN)];
                        crate::process::poll(&mut watch, 0).is_err() || watch[0].revents == 0
                    })
                });
                self.next_check = Some(now + Duration::from_secs(2));
            }
            if !list.is_empty()
                && let Some(next) = self.next_check
            {
                ctx.request_repaint_after(next.saturating_duration_since(now));
            }
        }
        let mut changes = Vec::new();
        self.jobs.retain(|key, job| match job.reply.try_recv() {
            Err(TryRecvError::Empty) => true,
            done => {
                changes.push((
                    key.clone(),
                    done.unwrap_or_else(|_| {
                        Err(io::Error::other("Operação do terminal interrompida."))
                    }),
                ));
                false
            }
        });
        changes
    }

    pub fn busy(&self, key: &Key) -> bool {
        self.jobs.contains_key(key)
    }
    pub fn pid(&self, key: &Key) -> Option<u32> {
        self.running.as_ref()?.get(key).map(|p| p.pid)
    }
    pub fn ended(&self, key: &Key) -> bool {
        self.running
            .as_ref()
            .is_some_and(|list| !list.contains_key(key))
            && !self.busy(key)
    }
    pub fn status(&self, key: &Key, connected: bool) -> &'static str {
        if let Some(job) = self.jobs.get(key) {
            return job.label;
        }
        if connected {
            return "Conectado ao tmux";
        }
        match &self.running {
            Some(list) if list.contains_key(key) => "Em execução · desconectado",
            Some(_) => "Sessão encerrada",
            None => "Desconectado · consultar sessão",
        }
    }
    pub fn error(&self, key: &Key) -> Option<&str> {
        self.errors.get(key).map(String::as_str)
    }
}

impl App {
    pub(super) fn open_terminals(&mut self, ctx: &egui::Context) {
        self.page = Page::Terminals;
        self.compact_nav = false;
        self.persistence.refresh(ctx);
    }

    fn persistent_location(&self, key: &Key) -> Option<(usize, u64, u64)> {
        self.state
            .projects
            .iter()
            .enumerate()
            .find_map(|(index, p)| {
                p.sessions.iter().find_map(|(&task, meta)| {
                    meta.persistent
                        .iter()
                        .find_map(|(&run, saved)| (saved == key).then_some((index, task, run)))
                })
            })
    }

    pub(super) fn task_terminal_pending(&self, task: u64) -> bool {
        self.state
            .projects
            .get(self.state.current)
            .and_then(|p| p.sessions.get(&task))
            .is_some_and(|m| m.persistent.values().any(|key| self.persistence.busy(key)))
    }

    fn show_persistent_tab(&mut self, project: usize, task: u64, run: u64) {
        self.state.current = project;
        let p = &mut self.state.projects[project];
        if let Some(meta) = p.sessions.get_mut(&task) {
            meta.select_run(task, run);
            if meta.chat.is_some() {
                let chat = self.chats.entry(task).or_default();
                chat.terminal = true;
                chat.docked_terminal = false;
            }
        }
        p.select(task);
        self.page = Page::Work;
        self.focus = Some(task);
        self.dirty = true;
    }

    pub(super) fn connect_persistent(&mut self, key: Key, ctx: &egui::Context) {
        let Some((project, task, run)) = self.persistent_location(&key) else {
            return;
        };
        self.show_persistent_tab(project, task, run);
        if self
            .sessions
            .get(&run)
            .is_some_and(|s| s.status().running())
            || self.persistence.busy(&key)
        {
            return;
        }
        let backend = match self.persistence.backend() {
            Ok(b) => b,
            Err(e) => {
                self.notice = Some(e);
                return;
            }
        };
        let history = self.state.history;
        let repaint = ctx.clone();
        self.persistence
            .run(key.clone(), "Reconectando…", ctx, move || {
                backend
                    .attach(&key, history, move || {
                        repaint.request_repaint_after(FRAME_DELAY)
                    })
                    .map(Change::Connected)
            });
    }

    pub(super) fn disconnect_terminal(&mut self, run: u64, ctx: &egui::Context) {
        if let Some(session) = self.sessions.remove(&run) {
            session.stop(); // Terminate only the client attached to the pane.
            self.retiring.push(session);
        }
        self.persistence.refresh(ctx);
    }

    pub(super) fn stop_persistent(&mut self, key: Key, ctx: &egui::Context) {
        match self.persistence.backend() {
            Ok(b) => self
                .persistence
                .run(key.clone(), "Encerrando sessão…", ctx, move || {
                    b.stop(&key).map(|()| Change::Stopped)
                }),
            Err(e) => self.notice = Some(e),
        }
    }

    fn forget_persistent(&mut self, key: Key, ctx: &egui::Context) {
        if let Ok(backend) = self.persistence.backend() {
            self.persistence
                .run(key.clone(), "Verificando registro…", ctx, move || {
                    if backend.probe(&key)?.is_some() {
                        return Err(io::Error::other("A sessão ainda está em execução."));
                    }
                    Ok(Change::Forget)
                });
        }
    }

    pub(super) fn poll_persistence(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.persistence.check_saved)
            && self.persistence.scan.is_none()
            && self
                .state
                .projects
                .iter()
                .any(|p| p.sessions.values().any(|m| !m.persistent.is_empty()))
        {
            self.persistence.refresh(ctx);
        }
        let changes = self.persistence.poll(ctx);
        if changes.is_empty() {
            return;
        }
        for (key, change) in changes {
            let location = self.persistent_location(&key);
            match change {
                Ok(Change::Connected(session)) => {
                    if let Some((_, _, run)) = location {
                        self.sessions.insert(run, session);
                    }
                }
                Ok(Change::Recovered(dir, session)) => {
                    let (project, task, run) =
                        location.unwrap_or_else(|| self.register_recovered_terminal(key, dir));
                    self.sessions.insert(run, session);
                    self.show_persistent_tab(project, task, run);
                }
                Ok(Change::Stopped) => {
                    if let Some((_, _, run)) = location
                        && let Some(session) = self.sessions.remove(&run)
                    {
                        session.stop();
                        self.retiring.push(session);
                    }
                }
                Ok(Change::Forget) => {
                    if let Some((project, task, run)) = location {
                        let p = &mut self.state.projects[project];
                        let meta = p.sessions.get_mut(&task).expect("tarefa do terminal");
                        meta.persistent.remove(&run);
                        // Only the synthetic recovery card has no original
                        // profile to keep. Named tasks keep their metadata.
                        if meta.original.agent == "clodagy:tmux"
                            && meta.chat.is_none()
                            && meta.runs(task).count() == 1
                        {
                            p.close_tab(task);
                            p.sessions.remove(&task);
                            self.sessions.remove(&run);
                        }
                        self.dirty = true;
                    }
                }
                Err(e) => {
                    let message = e.to_string();
                    self.persistence.errors.insert(key, message.clone());
                    self.notice = Some(message);
                }
            }
        }
        self.persistence.refresh(ctx);
    }

    fn recover_persistent(&mut self, key: Key, pid: u32, ctx: &egui::Context) {
        let backend = match self.persistence.backend() {
            Ok(backend) => backend,
            Err(error) => {
                self.notice = Some(error);
                return;
            }
        };
        let history = self.state.history;
        let repaint = ctx.clone();
        self.persistence
            .run(key.clone(), "Recuperando terminal…", ctx, move || {
                let dir = std::fs::read_link(format!("/proc/{pid}/cwd"))?;
                if backend.probe(&key)? != Some(pid) || !dir.is_dir() {
                    return Err(io::Error::other(
                        "O painel ou sua pasta mudou. Atualize o inventário.",
                    ));
                }
                let session = backend.attach(&key, history, move || {
                    repaint.request_repaint_after(FRAME_DELAY)
                })?;
                Ok(Change::Recovered(dir, session))
            });
    }

    fn register_recovered_terminal(&mut self, key: Key, dir: PathBuf) -> (usize, u64, u64) {
        let project = self
            .state
            .projects
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.standalone && dir.starts_with(&p.dir))
            .max_by_key(|(_, p)| p.dir.components().count())
            .map(|(i, _)| i)
            .unwrap_or_else(|| {
                self.state
                    .standalone_project(self.store.root.join("conversas"))
            });
        let task = self.state.id();
        let mut meta = Meta::new(
            format!("Terminal recuperado {task}"),
            AgentRun {
                agent: "clodagy:tmux".into(),
                tool: "Terminal persistente".into(),
            },
        );
        meta.local_dir = Some(dir);
        meta.persistent.insert(task, key);
        self.state.projects[project].sessions.insert(task, meta);
        self.dirty = true;
        (project, task, task)
    }
}

enum Choice {
    Connect(Key),
    Recover(Key, u32),
    Disconnect(u64),
    Stop(Key),
    Forget(Key),
}

impl App {
    pub(super) fn persistent_terminals_page(&mut self, ui: &mut egui::Ui) {
        let mut choice = None;
        let ctx = ui.ctx().clone();
        if self.persistence.available()
            && self.persistence.scan.is_none()
            && self.persistence.running.is_none()
            && self.persistence.issue.is_none()
        {
            self.persistence.refresh(&ctx);
        }
        style::settings_column(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading("Terminais persistentes");
                if ui
                    .add_enabled(
                        self.persistence.available() && self.persistence.scan.is_none(),
                        egui::Button::new("Atualizar"),
                    )
                    .clicked()
                {
                    self.persistence.refresh(&ctx);
                }
                if self.persistence.scan.is_some() {
                    ui.spinner();
                }
            });
            ui.label("Desconectar mantém a CLI em execução no tmux local.");
            if let Err(error) = self.persistence.backend() {
                ui.colored_label(ui.visuals().warn_fg_color, error);
            }
            if let Some(error) = &self.persistence.issue {
                ui.colored_label(ui.visuals().warn_fg_color, error);
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("persistent-terminal-list")
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let mut registered = std::collections::HashSet::new();
                    for project in &self.state.projects {
                        for (&id, meta) in &project.sessions {
                            for (&run, key) in &meta.persistent {
                                registered.insert(key);
                                let connected = self
                                    .sessions
                                    .get(&run)
                                    .is_some_and(|session| session.status().running());
                                let ended = !connected && self.persistence.ended(key);
                                ui.push_id(run, |ui| {
                                    style::settings_card(ui).show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal_wrapped(|ui| {
                                            ui.strong(&meta.name);
                                            ui.label(self.persistence.status(key, connected));
                                        });
                                        let tool = meta
                                            .runs(id)
                                            .find(|(k, _)| *k == run)
                                            .map_or("", |(_, r)| r.tool.as_str());
                                        ui.weak(format!("{} · {tool}", project.name()));
                                        let dir =
                                            meta.directory(&project.dir).display().to_string();
                                        ui.add(
                                            egui::Label::new(RichText::new(&dir).small())
                                                .truncate(),
                                        )
                                        .on_hover_text(dir);
                                        if let Some(e) = self.persistence.error(key) {
                                            ui.colored_label(ui.visuals().error_fg_color, e);
                                        }
                                        ui.add_enabled_ui(!self.persistence.busy(key), |ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                if ended {
                                                    if ui.button("Remover registro").clicked() {
                                                        choice = Some(Choice::Forget(key.clone()));
                                                    }
                                                } else {
                                                    if ui
                                                        .add_enabled(
                                                            connected
                                                                || self.persistence.available(),
                                                            egui::Button::new(if connected {
                                                                "Abrir terminal"
                                                            } else {
                                                                "Reconectar"
                                                            }),
                                                        )
                                                        .clicked()
                                                    {
                                                        choice = Some(Choice::Connect(key.clone()));
                                                    }
                                                    if connected
                                                        && ui.button("Desconectar").clicked()
                                                    {
                                                        choice = Some(Choice::Disconnect(run));
                                                    }
                                                    if ui
                                                        .add_enabled(
                                                            self.persistence.available(),
                                                            egui::Button::new("Encerrar sessão…"),
                                                        )
                                                        .clicked()
                                                    {
                                                        choice = Some(Choice::Stop(key.clone()));
                                                    }
                                                }
                                            });
                                        });
                                    });
                                    ui.add_space(6.);
                                });
                            }
                        }
                    }
                    let mut recovered = 0;
                    if let Some(live) = &self.persistence.running {
                        for (key, pane) in live.iter().filter(|(k, _)| !registered.contains(k)) {
                            let pid = pane.pid;
                            recovered += 1;
                            ui.push_id(key.as_str(), |ui| {
                                style::settings_card(ui).show(ui, |ui| {
                                    ui.strong("Terminal em execução sem tarefa vinculada");
                                    ui.weak(format!("Processo local {pid}"));
                                    ui.add_enabled_ui(!self.persistence.busy(key), |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.button("Recuperar terminal").clicked() {
                                                choice = Some(Choice::Recover(key.clone(), pid));
                                            }
                                            if ui.button("Encerrar sessão…").clicked() {
                                                choice = Some(Choice::Stop(key.clone()));
                                            }
                                        });
                                    });
                                });
                            });
                        }
                    }
                    if registered.is_empty() && recovered == 0 && self.persistence.scan.is_none() {
                        ui.strong("Nenhum terminal registrado");
                        ui.label(
                            "Em Nova tarefa, escolha Terminal e marque Manter terminal ao sair.",
                        );
                    }
                });
        });
        match choice {
            Some(Choice::Connect(key)) => self.connect_persistent(key, &ctx),
            Some(Choice::Recover(key, pid)) => self.recover_persistent(key, pid, &ctx),
            Some(Choice::Disconnect(run)) => self.disconnect_terminal(run, &ctx),
            Some(Choice::Stop(key)) => self.dialog = Some(Dialog::StopPersistent(key)),
            Some(Choice::Forget(key)) => self.forget_persistent(key, &ctx),
            None => {}
        }
    }
}
