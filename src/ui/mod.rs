mod activation;
mod agents_page;
mod attachment_image;
mod brand;
mod claude_trust;
mod clipboard;
mod comparison;
mod conversation;
mod dashboard;
mod delegation;
mod desktop;
mod diagnostics;
mod file_drop;
mod folder;
mod handoff;
mod history_git;
mod inbox;
mod launcher;
mod navigation;
mod new_task;
mod notifications;
mod pane;
mod persistence;
mod preferences;
mod preview;
mod project_link;
mod pull_request;
mod recipes;
mod reports;
mod scheduler;
mod schedules;
mod settings;
mod source;
mod style;
mod system_theme;
mod task_list;
mod teams;
mod titlebar;
mod usage;
mod validations;
use crate::chat::{Adapter, History};
use crate::{
    agents::{self, Agent, Catalog},
    session::{FRAME_DELAY, Launch, PasteInput, Session},
    storage::Store,
    workspace::{AgentRun, Meta, WorkLayout, Workspace},
};
use eframe::egui::{self, Key};
use egui_dock::{DockArea, Split};
use new_task::{Mode, TaskLocation};
use pane::{Action, Panes};
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

pub use desktop::Desktop;

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Dashboard,
    Work,
    Inbox,
    Validations,
    Compare,
    Teams,
    Terminals,
    Agents,
    Preferences,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TaskFocus {
    OpenOnDesktop,
    PreserveDesktop,
}
enum Dialog {
    HistoryGit(Box<history_git::Form>),
    Project(folder::Picker),
    LinkProject(project_link::Form),
    TrustClaude {
        project: usize,
        query: Option<crate::chat::Query>,
        source: conversation::InputSource,
        task: u64,
        target: String,
        text: Option<String>,
        folder: claude_trust::Folder,
    },
    New(new_task::Form),
    RegisterCli(agents_page::Registration),
    Delegate(Box<delegation::Form>),
    Aside(Box<conversation::aside::Form>),
    Recipes(recipes::Form),
    Ports(recipes::Ports),
    Switch(handoff::Transfer),
    Note(u64, String),
    Rename {
        id: u64,
        name: String,
        focus: bool,
    },
    Preview {
        id: u64,
        url: String,
        focus: bool,
    },
    Source(source::Viewer),
    AttachmentImage(attachment_image::Viewer),
    Attachment {
        task: u64,
        picker: folder::Picker,
    },
    TerminalFile {
        task: u64,
        run: u64,
        picker: folder::Picker,
    },
    Close(u64),
    Stop(u64),
    StopPersistent(crate::persistent::Key),
    Quit,
}
struct App {
    state: Workspace,
    system_theme: Option<system_theme::Watcher>,
    memory: crate::chat::memory::Memory,
    clipboard: clipboard::Clipboard,
    x11_drop: Option<file_drop::X11>,
    store: Store,
    catalog: Catalog,
    profile_usage: HashMap<String, usage::Usage>,
    scan: Option<Receiver<Catalog>>,
    sessions: HashMap<u64, Session>,
    retiring: Vec<Session>,
    chats: HashMap<u64, conversation::Conversation>,
    preview: Option<preview::web::WebPreview>,
    notifications: notifications::Notifications,
    remote: Option<crate::remote::Server>,
    remote_fixed: Option<crate::remote::FixedLink>,
    remote_error: Option<String>,
    claude_trusted: HashSet<claude_trust::Folder>,
    closed_chats: Vec<thread::JoinHandle<()>>,
    page: Page,
    dialog: Option<Dialog>,
    focus: Option<u64>,
    notes: HashMap<u64, String>,
    dashboard: dashboard::Dashboard,
    diagnostics: diagnostics::Diagnostics,
    schedules: schedules::Schedules,
    scheduler: scheduler::Runtime,
    reports: reports::Reports,
    inbox: inbox::Inbox,
    validations: validations::Validations,
    comparison: comparison::Controller,
    teams: teams::Controller,
    persistence: persistence::Terminals,
    compact_nav: bool,
    sidebar_hidden: bool,
    system_titlebar: bool,
    notice: Option<String>,
    agent_filters: agents_page::Filters,
    quit: bool,
    dirty: bool,
    submitted_layout: Option<WorkLayout>,
    draft_save_after: Option<Instant>,
}
impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        dir: Option<PathBuf>,
        system_titlebar: bool,
        icon: &egui::IconData,
    ) -> io::Result<Self> {
        let ctx = cc.egui_ctx.clone();
        let (mut state, store, recovery) = Store::load(move || ctx.request_repaint())?;
        crate::process::configure_queries(store.root.clone());
        let project_error = dir
            .and_then(|d| state.open(&d).err())
            .map(|e| e.to_string());
        let notice = match (recovery, project_error) {
            (Some(recovery), Some(error)) => Some(format!("{recovery} {error}")),
            (recovery, error) => recovery.or(error),
        };
        state.select_project(state.current);
        style::load_fonts(&cc.egui_ctx);
        brand::load(&cc.egui_ctx, icon);
        style::install(&cc.egui_ctx);
        let chats = state
            .projects
            .iter()
            .flat_map(|project| &project.sessions)
            .filter(|(_, task)| task.chat.is_some() && !task.draft.is_empty())
            .map(|(&id, task)| (id, conversation::Conversation::with_draft(&task.draft)))
            .collect();
        let mut app = Self {
            state,
            system_theme: None,
            memory: crate::chat::memory::Memory::new(store.root.join("ai-memory")),
            clipboard: clipboard::Clipboard::new(cc, &cc.egui_ctx),
            x11_drop: file_drop::X11::new(cc),
            store,
            catalog: Catalog::default(),
            profile_usage: HashMap::new(),
            scan: None,
            sessions: HashMap::new(),
            retiring: vec![],
            chats,
            preview: None,
            notifications: Default::default(),
            remote: None,
            remote_fixed: None,
            remote_error: None,
            claude_trusted: HashSet::new(),
            closed_chats: vec![],
            page: Page::Work,
            dialog: None,
            focus: None,
            notes: HashMap::new(),
            dashboard: Default::default(),
            diagnostics: Default::default(),
            schedules: Default::default(),
            scheduler: Default::default(),
            reports: Default::default(),
            inbox: inbox::Inbox::default(),
            validations: Default::default(),
            comparison: Default::default(),
            teams: Default::default(),
            persistence: Default::default(),
            compact_nav: false,
            sidebar_hidden: false,
            system_titlebar,
            notice,
            agent_filters: agents_page::Filters::default(),
            quit: false,
            dirty: true,
            submitted_layout: None,
            draft_save_after: None,
        };
        app.restore_schedules();
        app.sync_theme(&cc.egui_ctx);
        app.refresh(&cc.egui_ctx);
        app.restore_remote(&cc.egui_ctx);
        Ok(app)
    }
    fn sync_theme(&mut self, ctx: &egui::Context) {
        let manual = if self.state.light {
            egui::Theme::Light
        } else {
            egui::Theme::Dark
        };
        let theme = if self.state.follow_system_theme {
            self.system_theme
                .get_or_insert_with(|| system_theme::Watcher::start(ctx))
                .theme(ctx.system_theme())
                .unwrap_or(manual)
        } else {
            self.system_theme = None;
            manual
        };
        if ctx.theme() != theme {
            ctx.set_theme(theme);
        }
    }
    fn refresh(&mut self, ctx: &egui::Context) {
        self.clear_profile_usage();
        let manual = self.state.manual.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(agents::scan(&manual));
            ctx.request_repaint();
        });
        self.scan = Some(rx);
    }
    fn receive(&mut self) {
        for usage in self.profile_usage.values_mut() {
            usage.poll(&mut self.closed_chats);
        }
        if let Some(c) = self.scan.as_ref().and_then(|r| r.try_recv().ok()) {
            self.catalog = c;
            self.persistence
                .discover(&self.store.root, &self.catalog.path);
            self.scan = None;
            if !self.state.selected_agent.starts_with("profile:")
                && !self
                    .catalog
                    .agents
                    .iter()
                    .any(|a| a.ready && a.id == self.state.selected_agent)
            {
                self.state.selected_agent = self
                    .catalog
                    .agents
                    .iter()
                    .find(|a| a.ready)
                    .map_or(String::new(), |a| a.id.clone());
                self.dirty = true;
            }
        }
        self.retiring.retain(|s| s.status().running());
    }
    fn clear_profile_usage(&mut self) {
        for (_, mut usage) in self.profile_usage.drain() {
            usage.stop(&mut self.closed_chats);
        }
    }
    fn pick_project(&mut self, ctx: &egui::Context) {
        let dir = self
            .state
            .projects
            .get(self.state.current)
            .filter(|p| !p.standalone)
            .map(|p| p.dir.clone())
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));
        self.dialog = Some(Dialog::Project(folder::Picker::new(dir, ctx)));
    }
    fn spawn_agent(
        &self,
        ctx: &egui::Context,
        id: &str,
        resume: bool,
        dir: &Path,
    ) -> Result<(Session, AgentRun), String> {
        if self.scan.is_some() {
            return Err("Aguarde a verificação das CLIs.".into());
        }
        let agent = self
            .catalog
            .agents
            .iter()
            .find(|a| a.ready && a.id == id)
            .ok_or("CLI indisponível. Verifique o executável em Agentes locais.")?;
        let session = self.spawn_terminal(ctx, agent, resume, dir)?;
        Ok((
            session,
            AgentRun {
                agent: agent.id.clone(),
                tool: agent.caption(),
            },
        ))
    }
    fn spawn_terminal(
        &self,
        ctx: &egui::Context,
        agent: &Agent,
        resume: bool,
        dir: &Path,
    ) -> Result<Session, String> {
        let spec = self.terminal_launch(agent, resume, dir)?;
        let ctx = ctx.clone();
        Session::new(spec, move || ctx.request_repaint_after(FRAME_DELAY))
            .map_err(|e| e.to_string())
    }

    fn terminal_launch(&self, agent: &Agent, resume: bool, dir: &Path) -> Result<Launch, String> {
        let exe = agent.exe.clone().ok_or("Executável ausente.")?;
        let mut args = agent.args.clone();
        if resume {
            args.push(
                agent
                    .resume
                    .clone()
                    .ok_or("Esta instalação não oferece retomada verificada.")?,
            );
        }
        if !dir.is_dir() {
            return Err(format!("Pasta de trabalho indisponível: {}", dir.display()));
        }
        Ok(Launch {
            config_home: agent.config_home.clone(),
            validation_lock: (agent.family == "claude")
                .then(|| self.store.root.join(crate::validation_queue::LOCK_FILE)),
            exe,
            args,
            cwd: dir.to_path_buf(),
            path: self.catalog.path.clone(),
            history: self.state.history,
        })
    }
    fn launch_selected(&mut self, ctx: &egui::Context, mode: Mode) {
        let agent = self.state.selected_agent.clone();
        let location = self
            .state
            .projects
            .get(self.state.current)
            .filter(|p| !p.standalone)
            .map_or(TaskLocation::Standalone, |_| {
                TaskLocation::Project(self.state.current, None)
            });
        if let Err(error) =
            self.create_task(ctx, &agent, "", mode, location, TaskFocus::OpenOnDesktop)
        {
            self.notice = Some(error);
        }
    }

    fn create_task(
        &mut self,
        ctx: &egui::Context,
        agent: &str,
        name: &str,
        mode: Mode,
        location: TaskLocation,
        focus: TaskFocus,
    ) -> Result<u64, String> {
        if self.scan.is_some() {
            return Err("Aguarde a verificação das CLIs.".into());
        }
        let agent = self
            .catalog
            .agents
            .iter()
            .find(|a| a.ready && a.id == agent)
            .ok_or("CLI indisponível. Verifique o executável em Agentes locais.")?;
        let runner = AgentRun {
            agent: agent.id.clone(),
            tool: agent.caption(),
        };
        let history = if mode == Mode::Chat {
            Adapter::for_agent(agent).ok_or("Conversa indisponível para este perfil.")?;
            Some(History {
                memory_key: self
                    .memory
                    .binary
                    .as_ref()
                    .and_then(|_| crate::chat::memory::new_key().ok()),
                agent: runner.agent.clone(),
                caption: runner.tool.clone(),
                ..Default::default()
            })
        } else {
            None
        };
        let mut reserved_id = None;
        let (project, worktree, local_dir, parent) = match location {
            TaskLocation::Project(index, worktree) => {
                self.state
                    .projects
                    .get(index)
                    .filter(|p| !p.standalone)
                    .ok_or("Projeto indisponível.")?;
                (Some(index), worktree, None, None)
            }
            TaskLocation::Standalone => {
                let dir = self
                    .store
                    .create_conversation_directory()
                    .map_err(|error| {
                        format!("Não foi possível criar a pasta da conversa ({error}).")
                    })?;
                (None, None, Some(dir), None)
            }
            TaskLocation::Subtask {
                reserved,
                project: index,
                parent,
                isolated,
            } => {
                if let Some(id) = reserved {
                    if id >= self.state.next
                        || self
                            .state
                            .projects
                            .iter()
                            .any(|p| p.sessions.contains_key(&id))
                    {
                        return Err("A reserva da tarefa de equipe não é mais válida.".into());
                    }
                    reserved_id = Some(id);
                }
                // A dependency can finish while a different project has focus.
                let meta = self
                    .state
                    .projects
                    .get(index)
                    .and_then(|p| p.sessions.get(&parent))
                    .ok_or("A conversa principal foi fechada.")?;
                (
                    Some(index),
                    isolated.or_else(|| meta.worktree.clone()),
                    meta.local_dir.clone(),
                    Some(parent),
                )
            }
        };
        let mut persistent_launch = None;
        let session = if mode == Mode::Chat {
            None
        } else {
            let dir = worktree
                .as_ref()
                .map(|tree| tree.dir.as_path())
                .or(local_dir.as_deref())
                .or_else(|| project.map(|index| self.state.projects[index].dir.as_path()))
                .ok_or("Pasta de trabalho indisponível.")?;
            if mode.persistent() {
                let spec = self.terminal_launch(agent, mode.resumes(), dir)?;
                persistent_launch = Some((
                    self.persistence.backend()?,
                    crate::persistent::Key::new().map_err(|e| e.to_string())?,
                    spec,
                ));
                None
            } else {
                match self.spawn_terminal(ctx, agent, mode.resumes(), dir) {
                    Ok(session) => Some(session),
                    Err(error) if worktree.is_some() => {
                        self.notice = Some(format!(
                            "Tarefa criada. Falha ao abrir o terminal ({error})."
                        ));
                        None
                    }
                    Err(error) => {
                        if project.is_none() {
                            let _ = std::fs::remove_dir(dir);
                        }
                        return Err(error);
                    }
                }
            }
        };
        let index = match project {
            Some(index) => {
                if focus == TaskFocus::OpenOnDesktop {
                    self.state.select_project(index);
                }
                index
            }
            None => {
                let directory = local_dir
                    .as_deref()
                    .and_then(Path::parent)
                    .ok_or("Pasta da conversa indisponível.")?
                    .to_path_buf();
                if focus == TaskFocus::OpenOnDesktop {
                    self.state.select_standalone(directory);
                    self.state.current
                } else {
                    self.state.standalone_project(directory)
                }
            }
        };
        let id = reserved_id.unwrap_or_else(|| self.state.id());
        let project = &mut self.state.projects[index];
        let name = name.trim();
        let mut meta = Meta::new(
            if name.is_empty() {
                format!("Tarefa {id}")
            } else {
                name.into()
            },
            runner,
        );
        meta.chat = history;
        meta.worktree = worktree;
        meta.local_dir = local_dir;
        meta.parent_task = parent;
        if let Some((backend, key, spec)) = persistent_launch {
            meta.persistent.insert(id, key.clone());
            self.persistence.start(backend, key, spec, ctx);
        }
        if let Some(session) = session {
            self.sessions.insert(id, session);
        }
        project.sessions.insert(id, meta);
        if focus == TaskFocus::OpenOnDesktop {
            project.select(id);
            self.focus = Some(id);
            self.page = Page::Work;
        }
        self.dirty = true;
        Ok(id)
    }

    fn restart_terminal(&mut self, ctx: &egui::Context, task: u64) {
        let Some(project) = self.state.projects.get(self.state.current) else {
            return;
        };
        let Some(meta) = project.sessions.get(&task) else {
            return;
        };
        let (run, runner) = meta.active_run(task);
        if self
            .sessions
            .get(&run)
            .is_some_and(|s| s.status().running())
        {
            return;
        }
        if runner.agent == crate::recipe::AGENT {
            self.open_recipes(Some(runner.tool.clone()));
            return;
        }
        if let Some(key) = meta.persistent.get(&run).cloned() {
            self.connect_persistent(key, ctx);
            return;
        }
        match self.spawn_agent(ctx, &runner.agent, false, meta.directory(&project.dir)) {
            Ok((session, _)) => {
                self.sessions.insert(run, session);
                let project = &mut self.state.projects[self.state.current];
                project.sessions.get_mut(&task).unwrap().finished = false;
                project.select(task);
                self.focus = Some(task);
                self.dirty = true;
                self.page = Page::Work;
            }
            Err(e) => self.notice = Some(e),
        }
    }
    fn close(&mut self, id: u64) {
        self.close_preview(id);
        let Some(p) = self.state.projects.get_mut(self.state.current) else {
            return;
        };
        let Some(meta) = p.sessions.get_mut(&id) else {
            return;
        };
        let mut interrupted = None;
        if let Some(mut conversation) = self.chats.remove(&id) {
            interrupted = conversation.cancel_task(meta, &self.memory);
            if meta.chat.is_some() {
                conversation.save_draft(&mut meta.draft);
                if !meta.draft.is_empty() {
                    self.chats
                        .insert(id, conversation::Conversation::with_draft(&meta.draft));
                }
            }
            self.closed_chats.extend(conversation.retired);
        }
        for (run, _) in meta.runs(id) {
            self.notes.remove(&run);
            if let Some(session) = self.sessions.remove(&run) {
                session.stop();
                self.retiring.push(session);
            }
        }
        let terminal_only = meta.chat.is_none() && meta.persistent.is_empty();
        if let Some(result) = interrupted {
            result.record(p);
        }
        p.close_tab(id);
        if terminal_only {
            p.sessions.remove(&id);
            for child in p
                .sessions
                .values_mut()
                .filter(|m| m.parent_task == Some(id))
            {
                child.parent_task = None;
            }
        }
        self.dirty = true;
    }
    fn set_task_finished(
        &mut self,
        project: usize,
        id: u64,
        finished: bool,
    ) -> Result<(), &'static str> {
        let meta = self
            .state
            .projects
            .get_mut(project)
            .and_then(|project| project.sessions.get_mut(&id))
            .ok_or("Tarefa indisponível.")?;
        if meta.finished == finished {
            return Ok(());
        }
        let status = task_list::TaskStatus::observe(
            id,
            meta,
            self.chats.get(&id),
            &self.sessions,
            &self.persistence,
        );
        if status.finish_action() != Some(finished) {
            return Err(
                "Aguarde a execução ou resolva a aprovação pendente para finalizar a tarefa.",
            );
        }
        meta.mark_finished(finished);
        self.dirty = true;
        Ok(())
    }

    fn act(&mut self, a: Action, ctx: &egui::Context) {
        match a {
            Action::SetReviewDirectory(id, directory) => {
                if let Some(meta) = self.state.projects[self.state.current]
                    .sessions
                    .get_mut(&id)
                {
                    meta.review_dir = directory;
                    self.dirty = true;
                    ctx.request_repaint();
                }
            }
            Action::LinkProject(id) => {
                if self.state.standalone_family(id).is_some() {
                    self.dialog = Some(Dialog::LinkProject(project_link::Form::new(id)));
                }
            }
            Action::CopyPreviousDirectory(id) => {
                if let Some(directory) = self
                    .state
                    .projects
                    .get(self.state.current)
                    .and_then(|project| project.sessions.get(&id))
                    .and_then(|task| task.previous_dir.as_ref())
                {
                    ctx.copy_text(directory.display().to_string());
                }
            }
            Action::SetPullRequest(id, url) => {
                if let Some(meta) = self.state.projects[self.state.current]
                    .sessions
                    .get_mut(&id)
                {
                    meta.pull_request_url = url;
                    self.dirty = true;
                    ctx.request_repaint();
                }
            }
            Action::SetFinished(id, finished) => {
                let _ = self.set_task_finished(self.state.current, id, finished);
            }
            Action::Delegate(id) => self.open_delegation(id, ctx),
            Action::HistoryGit(id) => self.open_git_history(id, false, ctx),
            Action::VisitTask(id) => self.visit_chat(id),
            Action::OpenOverlapTask(id) => {
                let project = &mut self.state.projects[self.state.current];
                if project.sessions.contains_key(&id) {
                    project.select(id);
                    self.focus = Some(id);
                    self.dirty = true;
                }
            }
            Action::ComposeWorker {
                parent,
                task,
                text,
                send,
            } => {
                if let Err(error) = self.compose_worker(parent, task, text, send, ctx) {
                    self.notice = Some(error);
                }
            }
            Action::SendToNative(parent, child) => self.send_to_native_child(parent, &child, ctx),
            Action::ReturnResult(id) => {
                if let Err(error) = self.return_result(id) {
                    self.notice = Some(error);
                }
            }
            Action::SetModel(id, model, return_to_effort) => {
                if self.chats.get(&id).is_some_and(|c| !c.busy)
                    && let Some(h) = self.state.projects[self.state.current]
                        .sessions
                        .get_mut(&id)
                        .and_then(|m| m.chat.as_mut())
                {
                    if h.model.as_ref().map(|m| &m.id) != model.as_ref().map(|m| &m.id) {
                        h.effort = None;
                        h.meter.context = None;
                    }
                    h.model = model;
                    self.dirty = true;
                    if return_to_effort
                        && let Err(e) = self.inspect_cli(id, crate::chat::Query::Effort, ctx)
                    {
                        self.notice = Some(e);
                    }
                }
            }
            Action::SetEffort(id, effort) => {
                if self.chats.get(&id).is_some_and(|c| !c.busy)
                    && let Some(h) = self.state.projects[self.state.current]
                        .sessions
                        .get_mut(&id)
                        .and_then(|m| m.chat.as_mut())
                {
                    // Refresh metadata for workspaces saved before ACP family names were stored.
                    if let Some(model) = &mut h.model
                        && let Some(current) = self.chats[&id]
                            .models_for_display()
                            .iter()
                            .find(|m| m.id == model.id)
                    {
                        model.family_name.clone_from(&current.family_name);
                    }
                    h.effort = effort;
                    self.dirty = true;
                }
            }
            Action::Inspect(id, query) => {
                if let Err(e) = self.inspect_cli(id, query, ctx) {
                    self.notice = Some(e);
                }
            }
            Action::Memory(id) => {
                if let Some(h) = self.state.projects[self.state.current]
                    .sessions
                    .get_mut(&id)
                    .and_then(|m| m.chat.as_mut())
                {
                    if h.memory_id().is_some() {
                        h.memory_paused = true;
                    } else {
                        match h
                            .memory_key
                            .clone()
                            .map_or_else(crate::chat::memory::new_key, Ok)
                        {
                            Ok(key) => {
                                h.memory_paused = false;
                                h.memory_key = Some(key);
                                h.opening = crate::chat::memory::opening(&h.messages);
                                if h.count() > 0 {
                                    self.chats.entry(id).or_default().checkpoint(
                                        h,
                                        &self.memory,
                                        ctx,
                                    );
                                }
                            }
                            Err(e) => self.notice = Some(e.to_string()),
                        }
                    }
                    self.dirty = true;
                }
            }
            Action::ChatTerminal(id) => self.open_chat_terminal(id, ctx),
            Action::Ports(id) => self.open_ports(id, ctx),
            Action::DockTerminal(id, docked) => {
                let c = self.chats.entry(id).or_default();
                c.terminal = !docked;
                c.docked_terminal = docked;
                self.focus = Some(id);
            }
            Action::OpenChat(id, target) => {
                let history = self.state.projects[self.state.current]
                    .sessions
                    .get(&id)
                    .and_then(|task| task.chat.as_ref());
                if history.is_some_and(|h| h.agent != target && h.count() > 0) {
                    self.visit_chat(id);
                    self.chats
                        .entry(id)
                        .or_default()
                        .open_transfer(Some(target));
                    return;
                }
                if let Err(e) = self.send_chat(id, &target, Some(""), ctx) {
                    self.notice = Some(e);
                } else {
                    self.focus = Some(id);
                }
            }
            Action::ShowChat(id) => {
                let chat = self.chats.entry(id).or_default();
                chat.terminal = false;
                chat.docked_terminal = false;
                self.focus = Some(id);
            }
            Action::OpenAside(id, excerpt) => self.open_aside(id, excerpt),
            Action::ChangeQueue(id, change) => {
                if let Err(error) = self.change_message_queue(id, change) {
                    self.notice = Some(error);
                }
            }
            Action::SendChat(id, target, message) => {
                if let Err(e) = self.send_message(
                    id,
                    &target,
                    Some(&message),
                    conversation::InputSource::Composer,
                    ctx,
                ) {
                    self.notice = Some(e);
                }
            }
            Action::PickAttachment(task) => {
                if self.dialog.is_none()
                    && let Some(project) = self.state.projects.get(self.state.current)
                    && let Some(meta) = project.sessions.get(&task)
                {
                    let directory = meta.directory(&project.dir).to_path_buf();
                    self.dialog = Some(Dialog::Attachment {
                        task,
                        picker: folder::Picker::file(directory, ctx),
                    });
                }
            }
            Action::AttachFiles(task, files) => {
                if self.dialog.is_none() {
                    self.attach_files(task, files, ctx);
                }
            }
            Action::InsertTerminalFiles(run, files) => {
                if let Some(session) = self.sessions.get_mut(&run)
                    && let Err(error) = crate::terminal::receive_paste(session, ctx, move || {
                        files.paths().map(|paths| Some(PasteInput::Paths(paths)))
                    })
                {
                    self.notice = Some(error.into());
                }
            }
            Action::ChooseTerminalFile { task, run } => {
                if self.dialog.is_none()
                    && let Some(project) = self.state.projects.get(self.state.current)
                    && let Some(meta) = project.sessions.get(&task)
                {
                    let directory = meta.directory(&project.dir).to_path_buf();
                    self.dialog = Some(Dialog::TerminalFile {
                        task,
                        run,
                        picker: folder::Picker::file(directory, ctx),
                    });
                }
            }
            Action::PasteTerminalFiles(run) => {
                if let Some(session) = self.sessions.get_mut(&run) {
                    let result = match self.clipboard.request_files() {
                        Ok(Some(files)) => {
                            crate::terminal::receive_paste(session, ctx, move || {
                                files.read().map(|paths| Some(PasteInput::Paths(paths)))
                            })
                            .map_err(str::to_owned)
                        }
                        Ok(None) => {
                            Err("A área de transferência não contém arquivos locais.".into())
                        }
                        Err(error) => Err(format!(
                            "Falha ao acessar a área de transferência ({error})."
                        )),
                    };
                    if let Err(error) = result {
                        self.notice = Some(error);
                    }
                }
            }
            Action::PasteTerminalClipboard(run) => {
                if let Some(session) = self.sessions.get_mut(&run) {
                    match self.clipboard.request_paste(true) {
                        Ok(Some(read)) => {
                            let storage = self.store.root.clone();
                            let number = session.clipboard_images.len() + 1;
                            let result = crate::terminal::receive_paste(session, ctx, move || {
                                use clipboard::Pasted;
                                Ok(match read.read()? {
                                    Some(Pasted::Text(text)) => Some(PasteInput::Text(text)),
                                    Some(Pasted::Png(png)) => Some(PasteInput::Image(
                                        crate::chat::attachment::DraftFile::png(
                                            &storage, run, number, &png,
                                        )?,
                                    )),
                                    None => None,
                                })
                            });
                            if let Err(error) = result {
                                self.notice = Some(error.into());
                            }
                        }
                        Ok(None) => (),
                        Err(error) => {
                            self.notice = Some(format!(
                                "Falha ao acessar a área de transferência ({error})."
                            ))
                        }
                    }
                }
            }
            Action::PasteClipboard(task) => {
                if self.dialog.is_none() {
                    self.paste_clipboard(task, conversation::InputSource::Composer, ctx);
                }
            }
            Action::SendFollowUp(id, urgent) => {
                if let Some(conversation) = self.chats.get_mut(&id)
                    && let Err(error) = conversation.send_follow_up(urgent)
                {
                    self.notice = Some(error.to_string());
                }
            }
            Action::CompactContext(id) => {
                if let Some(conversation) = self.chats.get_mut(&id)
                    && let Err(error) = conversation.compact_context()
                {
                    self.notice = Some(error.to_string());
                }
            }
            Action::TransferChat(id, target, text, note) => {
                if let Err(e) = self.send_message(
                    id,
                    &target,
                    Some(&text),
                    conversation::InputSource::Transfer(note),
                    ctx,
                ) {
                    self.notice = Some(e);
                }
            }
            Action::ContinueChat(id, target) => {
                if let Err(e) = self.send_chat(id, &target, None, ctx) {
                    self.notice = Some(e);
                }
            }
            Action::Decision(id, key, value) => {
                if let Some(c) = self.chats.get_mut(&id)
                    && let Err(e) = c.decide(key, value)
                {
                    self.notice = Some(e.to_string());
                }
            }
            Action::CancelChat(id) => {
                let project = &mut self.state.projects[self.state.current];
                if let Some(task) = project.sessions.get_mut(&id)
                    && task.chat.is_some()
                    && let Some(c) = self.chats.get_mut(&id)
                {
                    if let Some(result) = c.cancel_task(task, &self.memory) {
                        result.record(project);
                    }
                    self.dirty = true;
                }
            }
            Action::Stop(run) => {
                let key = self.state.projects[self.state.current]
                    .sessions
                    .values()
                    .find_map(|m| m.persistent.get(&run))
                    .cloned();
                self.dialog = Some(key.map_or(Dialog::Stop(run), Dialog::StopPersistent));
            }
            Action::PersistentInventory => self.open_terminals(ctx),
            Action::Disconnect(run) => self.disconnect_terminal(run, ctx),
            Action::StopPersistent(key) => self.dialog = Some(Dialog::StopPersistent(key)),
            Action::Switch(task) => self.open_transfer(task),
            Action::View(task, run) => {
                if let Some(m) = self.state.projects[self.state.current]
                    .sessions
                    .get_mut(&task)
                {
                    m.select_run(task, run);
                    let chat = self.chats.entry(task).or_default();
                    chat.terminal = true;
                    chat.docked_terminal = false;
                    self.focus = Some(task);
                    self.dirty = true;
                }
            }
            Action::Note(run) => {
                if let Some(text) = self.notes.get(&run) {
                    self.dialog = Some(Dialog::Note(run, text.clone()));
                }
            }
            Action::Start(id) => self.restart_terminal(ctx, id),
            Action::Error(e) => self.notice = Some(e),
            Action::Close(id) => {
                if self.task_terminal_pending(id) {
                    self.notice = Some("Aguarde a operação do terminal terminar.".into());
                    return;
                }
                if self.chats.get(&id).is_some_and(|c| c.connected())
                    || self.state.projects[self.state.current]
                        .sessions
                        .get(&id)
                        .is_some_and(|m| {
                            m.runs(id).any(|(run, _)| {
                                self.sessions
                                    .get(&run)
                                    .is_some_and(|s| s.status().running())
                            })
                        })
                {
                    self.dialog = Some(Dialog::Close(id))
                } else {
                    self.close(id)
                }
            }
            Action::Rename(id) => {
                if let Some(m) = self.state.projects[self.state.current].sessions.get(&id) {
                    self.dialog = Some(Dialog::Rename {
                        id,
                        name: m.name.clone(),
                        focus: true,
                    });
                }
            }
            Action::EditPreview(id) => {
                if let Some(task) = self.state.projects[self.state.current].sessions.get(&id) {
                    self.dialog = Some(Dialog::Preview {
                        id,
                        url: task.preview_url.clone().unwrap_or_default(),
                        focus: true,
                    });
                }
            }
            Action::OpenPreview(id) => self.open_preview(ctx, id),
            Action::ClosePreview(id) => self.close_preview(id),
            Action::PreviewNote(id, note) => self.draft_preview_note(id, &note),
            Action::OpenSource(id, reference) => {
                if self.dialog.is_none()
                    && let Some(project) = self.state.projects.get(self.state.current)
                    && let Some(task) = project.sessions.get(&id)
                {
                    self.dialog = Some(Dialog::Source(source::Viewer::new(
                        ctx,
                        reference,
                        if project.standalone {
                            task.directory(&project.dir)
                        } else {
                            &project.dir
                        },
                        task,
                        self.chats
                            .get(&id)
                            .and_then(|chat| chat.pull_request.base()),
                    )));
                }
            }
            Action::Split(id, dir) => {
                let p = &mut self.state.projects[self.state.current];
                if p.dock
                    .find_tab(&id)
                    .is_some_and(|(s, n, _)| p.dock[s][n].tabs_count() > 1)
                {
                    p.divide(id, dir);
                    self.focus = Some(id);
                    self.dirty = true;
                } else {
                    self.notice = Some("Para dividir este painel, abra uma segunda aba nele ou arraste uma aba de outro painel até a borda.".into());
                }
            }
        }
    }
    fn active_count(&self) -> usize {
        self.chats.values().filter(|c| c.connected()).count()
            + self
                .sessions
                .values()
                .chain(&self.retiring)
                .filter(|s| s.status().running())
                .count()
    }
    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.creating_team_checkout()
            || self.team_limits_open()
            || self.dialog.is_some()
            || self.compact_nav
            || self.inbox.searching()
            || ctx.memory(|m| m.top_modal_layer().is_some())
        {
            return;
        }
        if matches!(
            self.page,
            Page::Dashboard
                | Page::Inbox
                | Page::Validations
                | Page::Terminals
                | Page::Compare
                | Page::Teams
        ) && !ctx.memory(|m| m.any_popup_open())
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            if self.page == Page::Teams && self.cancel_team_import() {
                return;
            }
            self.page = Page::Work;
            return;
        }
        if !self.state.shortcuts {
            return;
        }
        let m = egui::Modifiers {
            ctrl: true,
            alt: true,
            ..Default::default()
        };
        let hit = |k| ctx.input_mut(|i| i.consume_key(m, k));
        if hit(Key::K) {
            self.open_search(ctx);
        } else if hit(Key::Num1) {
            self.page = Page::Dashboard;
            self.compact_nav = false;
        } else if hit(Key::E) {
            self.page = Page::Teams;
            self.compact_nav = false;
        } else if hit(Key::U) {
            self.page = Page::Validations;
        } else if hit(Key::M) {
            self.page = Page::Compare;
            self.compact_nav = false;
        } else if hit(Key::S) {
            self.open_terminals(ctx);
        } else if hit(Key::L) {
            self.open_recipes(None);
        } else if hit(Key::I) {
            self.page = Page::Inbox;
        } else if hit(Key::D) {
            if !self.open_next_decision() {
                self.notice = Some("Nenhuma decisão pendente".into());
            }
        } else if hit(Key::O) {
            self.pick_project(ctx)
        } else if hit(Key::T) {
            self.launch_selected(ctx, new_task::Mode::Terminal)
        } else if hit(Key::A) {
            self.page = Page::Agents
        } else if hit(Key::P) {
            self.page = Page::Preferences
        } else if hit(Key::B) {
            self.page = Page::Work
        } else if hit(Key::Q) {
            self.request_quit(ctx)
        } else if self.page == Page::Work
            && let Some(p) = self.state.projects.get_mut(self.state.current)
            && let Some(id) = p.active()
        {
            if hit(Key::Z) {
                self.open_git_history(id, false, ctx);
            } else if hit(Key::G) {
                if p.sessions
                    .get(&id)
                    .is_some_and(|m| m.original.agent == crate::recipe::AGENT)
                {
                    self.open_recipes(None);
                } else if p.sessions.get(&id).is_some_and(|m| m.chat.is_some())
                    && self.chats.get(&id).is_none_or(|c| !c.terminal)
                {
                    let c = self.chats.entry(id).or_default();
                    if !c.busy {
                        c.open_transfer(None);
                    }
                } else {
                    self.open_transfer(id)
                }
            } else if hit(Key::W) {
                self.act(Action::Close(id), ctx)
            } else if hit(Key::R) {
                self.act(Action::Rename(id), ctx)
            } else if hit(Key::H) {
                self.act(Action::Split(id, Split::Right), ctx)
            } else if hit(Key::J) {
                self.act(Action::Split(id, Split::Below), ctx)
            } else if hit(Key::N) {
                let next = p
                    .sessions
                    .range((id + 1)..)
                    .next()
                    .or_else(|| p.sessions.iter().next())
                    .map(|(k, _)| *k);
                if let Some(n) = next {
                    p.select(n);
                    self.focus = Some(n);
                    self.dirty = true;
                    self.page = Page::Work;
                }
            }
        }
    }
    fn request_quit(&mut self, ctx: &egui::Context) {
        if self.creating_worktree()
            || self.persistence.changing()
            || self.validations.applying_limit()
        {
            self.notice = Some("Aguarde a operação local em andamento.".into());
            return;
        }
        if self.active_count() > 0 {
            self.dialog = Some(Dialog::Quit)
        } else {
            self.quit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
    fn work(&mut self, ui: &mut egui::Ui, file_drop: &mut file_drop::Frame) {
        let Some(p) = self.state.projects.get(self.state.current) else {
            self.welcome(ui);
            return;
        };
        let (first_tab, second_tab) = {
            let mut tabs = p.dock.iter_all_tabs().map(|(_, &id)| id);
            (tabs.next(), tabs.next())
        };
        let light = !ui.visuals().dark_mode;
        if first_tab.is_none() {
            let name = p.name();
            let path = (!p.standalone).then(|| p.dir.display().to_string());
            egui::ScrollArea::vertical().show(ui, |ui| {
                style::page_column(ui, 820., |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(26.), egui::Sense::hover());
                        style::draw_icon(
                            ui.painter(),
                            rect.center(),
                            if path.is_some() {
                                style::Icon::Folder
                            } else {
                                style::Icon::Chat
                            },
                            style::accent(light),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&name).font(style::title_font(25.)),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&name);
                    });
                    if let Some(path) = path {
                        ui.add(
                            egui::Label::new(egui::RichText::new(&path).weak().monospace())
                                .truncate(),
                        )
                        .on_hover_text(path);
                    }
                    let gap = if ui.ctx().screen_rect().height() < 550. {
                        0.
                    } else {
                        12.
                    };
                    ui.add_space(gap);
                    ui.separator();
                    ui.add_space(gap);
                    self.launcher(ui);
                });
            });
            return;
        }

        let p = &mut self.state.projects[self.state.current];
        let mut viewer = Panes {
            persistence: &self.persistence,
            memory: &self.memory,
            meta: &p.sessions,
            chats: &mut self.chats,
            preview: &mut self.preview,
            catalog: &self.catalog,
            profile_usage: &mut self.profile_usage,
            notes: &self.notes,
            sessions: &mut self.sessions,
            focus: &mut self.focus,
            command: None,
            font: self.state.font,
            interactive: self.dialog.is_none() && !self.compact_nav && !self.inbox.searching(),
            file_drop: (self.dialog.is_none() && !self.compact_nav && !self.inbox.searching())
                .then_some(file_drop),
            dir: &p.dir,
        };
        let mut dock_style = egui_dock::Style::from_egui(ui.style().as_ref());
        let canvas = ui.visuals().panel_fill;
        dock_style.tab_bar.height = 30.;
        dock_style.tab_bar.bg_fill = canvas;
        dock_style.tab_bar.hline_color = style::line(light);
        dock_style.tab.tab_body.bg_fill = canvas;
        dock_style.tab.tab_body.stroke = egui::Stroke::NONE;
        for tab in [
            &mut dock_style.tab.active,
            &mut dock_style.tab.focused,
            &mut dock_style.tab.inactive,
            &mut dock_style.tab.hovered,
        ] {
            tab.outline_color = egui::Color32::TRANSPARENT;
        }
        dock_style.tab.inactive.bg_fill = canvas;
        dock_style.tab.active.bg_fill = style::surface(light);
        dock_style.tab.focused.bg_fill = style::surface(light);
        if let (Some(only), None) = (first_tab, second_tab)
            && p.sessions.get(&only).is_some_and(|m| m.chat.is_some())
        {
            let mut id = only;
            egui_dock::TabViewer::ui(&mut viewer, ui, &mut id);
            if let Some(a) = viewer.command {
                self.act(a, ui.ctx());
            }
            return;
        }
        DockArea::new(&mut p.dock)
            .id(egui::Id::new(("dock", self.state.current)))
            .style(dock_style)
            .show_leaf_close_all_buttons(false)
            .show_leaf_collapse_buttons(false)
            .tab_context_menus(false)
            .show_inside(ui, &mut viewer);
        if let Some(a) = viewer.command {
            self.act(a, ui.ctx())
        }
    }
    fn draw(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.sync_theme(ctx);
        if let Some(e) = self.store.error.lock().unwrap().take() {
            // Let the next interaction retry even if the dock itself is unchanged.
            self.submitted_layout = None;
            self.notice = Some(format!("Falha ao salvar a organização: {e}"));
        }
        if self.remote.is_none() {
            self.receive();
            self.process_chats(ctx);
        }
        self.poll_persistence(ctx);
        self.poll_comparison(ctx);
        self.poll_team_checkouts();
        if !self.quit && self.dialog.is_none() && !ctx.input(|i| i.viewport().close_requested()) {
            self.poll_schedules(ctx);
            self.poll_teams(ctx);
        }
        self.refresh_team_decisions(ctx);
        self.process_notifications(ctx, frame);
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit {
            if self.creating_worktree()
                || self.persistence.changing()
                || self.validations.applying_limit()
            {
                self.notice = Some("Aguarde a operação local em andamento.".into());
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else if self.active_count() > 0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.dialog = Some(Dialog::Quit);
            }
        }
        self.shortcuts(ctx);
        for s in self.sessions.values_mut() {
            s.visible(false);
            if let Some(error) = crate::terminal::poll_paste(s) {
                self.notice = Some(error);
            }
        }
        let counts = self.pending_counts();
        let (running, waiting) = self.validation_counts(ctx);
        self.titlebar(ctx, counts.iter().sum(), running + waiting);
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let chats = self.chats.values().filter(|c| c.connected()).count();
                let terminals = self
                    .sessions
                    .values()
                    .filter(|s| s.status().running())
                    .count();
                ui.small(format!(
                    "{chats} {} · {terminals} {}",
                    if chats == 1 {
                        "conversa conectada"
                    } else {
                        "conversas conectadas"
                    },
                    if terminals == 1 {
                        "terminal"
                    } else {
                        "terminais"
                    }
                ));
                if self.notice.is_none()
                    && self
                        .state
                        .projects
                        .iter()
                        .any(|p| p.sessions.values().any(|m| !m.persistent.is_empty()))
                    && ui.small_button("Terminais persistentes").clicked()
                {
                    self.open_terminals(ctx);
                }
                if let Some(n) = &self.notice {
                    ui.separator();
                    if ui
                        .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let close = ui.small_button("Fechar").clicked();
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(n)
                                        .small()
                                        .color(style::accent(!ui.visuals().dark_mode)),
                                )
                                .truncate(),
                            )
                            .on_hover_text(n);
                            close
                        })
                        .inner
                    {
                        self.notice = None;
                    }
                } else if self.scan.is_some() {
                    ui.separator();
                    ui.small("Verificando CLIs…");
                } else if ui.available_width() >= 245. {
                    ui.separator();
                    let tools = self.catalog.groups().len();
                    let profiles = self.catalog.agents.iter().filter(|a| a.ready).count();
                    ui.small(format!(
                        "{tools} {} · {profiles} {}",
                        if tools == 1 {
                            "ferramenta"
                        } else {
                            "ferramentas"
                        },
                        if profiles == 1 {
                            "perfil disponível"
                        } else {
                            "perfis disponíveis"
                        }
                    ));
                }
            });
        });
        if self.page == Page::Work || self.rail_navigation(ctx) {
            self.sidebar(ctx, &counts, running + waiting);
        }
        let mut file_drop = self.clipboard.file_drop(ctx).unwrap_or_else(|| {
            self.x11_drop
                .as_ref()
                .map_or_else(file_drop::Frame::default, |x11| x11.frame(ctx))
        });
        egui::CentralPanel::default().show(ctx, |ui| match self.page {
            Page::Work => self.work(ui, &mut file_drop),
            Page::Dashboard => self.dashboard_page(ui),
            Page::Inbox => self.inbox_page(ui),
            Page::Validations => self.validations_page(ui),
            Page::Compare => self.comparison_page(ui),
            Page::Teams => self.teams_page(ui),
            Page::Terminals => self.persistent_terminals_page(ui),
            Page::Agents => self.agents_page(ui),
            Page::Preferences => self.preferences(ui),
        });
        if let Some(preview) = &mut self.preview {
            preview.finish_frame(ctx.input(|i| i.viewport().minimized == Some(true)));
        }
        if !self.system_titlebar && self.dialog.is_none() {
            titlebar::resize_edges(ctx);
        }
        if let Some(file) = attachment_image::take_request(ctx)
            && self.dialog.is_none()
        {
            self.dialog = Some(Dialog::AttachmentImage(attachment_image::Viewer::new(
                ctx, file,
            )));
        }
        if self.dialog.is_none() {
            self.global_search(ctx);
        } else {
            self.inbox.close_search();
        }
        if self.creating_team_checkout() {
            style::modal(ctx, "team-preparing-checkouts").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.strong("Preparando pastas da equipe…");
                });
            });
        }
        self.dialogs(ctx);
        self.team_limits_dialog(ctx);
        self.process_message_queues(ctx);
        // A divider drag can span many frames. Compare with the last submission,
        // not with the beginning of the release frame.
        if !self.dirty && self.page == Page::Work && ctx.input(|i| i.pointer.any_released()) {
            self.dirty = self.state.work_layout() != self.submitted_layout;
        }
        self.save_if_dirty(ctx);
    }

    fn save_if_dirty(&mut self, ctx: &egui::Context) {
        const DRAFT_SAVE_DELAY: Duration = Duration::from_millis(400);
        let now = Instant::now();
        for (&id, chat) in self
            .chats
            .iter_mut()
            .filter(|(_, chat)| chat.draft_changed())
        {
            if let Some(task) = self
                .state
                .projects
                .iter_mut()
                .find_map(|p| p.sessions.get_mut(&id))
                && chat.save_draft(&mut task.draft)
            {
                self.draft_save_after.get_or_insert(now + DRAFT_SAVE_DELAY);
            }
        }
        if self.dirty
            || self
                .draft_save_after
                .is_some_and(|deadline| deadline <= now)
        {
            self.submit_workspace();
            self.dirty = false;
            self.draft_save_after = None;
        } else if let Some(deadline) = self.draft_save_after {
            ctx.request_repaint_after(deadline.saturating_duration_since(now));
        }
    }

    fn update_pending_turns(&mut self) {
        for project in &mut self.state.projects {
            for (id, task) in &mut project.sessions {
                task.turn_pending = self.chats.get(id).is_some_and(|chat| chat.busy)
                    && task
                        .chat
                        .as_ref()
                        .is_some_and(|history| history.outcome.is_none());
            }
        }
    }

    fn submit_confirmed_workspace(
        &mut self,
        wake: impl FnOnce() + Send + 'static,
    ) -> Receiver<Result<(), String>> {
        self.submitted_layout = self.state.work_layout();
        self.store.submit_confirmed(&self.state, wake)
    }

    fn submit_workspace(&mut self) {
        self.update_pending_turns();
        self.submitted_layout = self.state.work_layout();
        self.store.submit(&self.state);
    }

    fn shutdown(&mut self) {
        self.remote = None;
        crate::process::stop_queries();
        for s in self.sessions.values().chain(&self.retiring) {
            s.stop();
        }
        self.clipboard = clipboard::Clipboard::X11;
        self.preview = None;
        self.clear_profile_usage();
        self.stop_chats();
        self.submit_workspace();
        for s in self.sessions.values_mut().chain(&mut self.retiring) {
            s.join();
        }
        crate::process::join_queries();
    }
}
