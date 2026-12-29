use crate::{session::Session, terminal, workspace::Meta};
use eframe::egui;
use egui_dock::{Split, TabViewer};
use std::collections::{BTreeMap, HashMap};
pub enum Action {
    HistoryGit(u64),
    SetReviewDirectory(u64, Option<std::path::PathBuf>),
    SetPullRequest(u64, Option<String>),
    EditPreview(u64),
    OpenPreview(u64),
    ClosePreview(u64),
    PreviewNote(u64, String),
    OpenSource(u64, super::source::Request),
    PickAttachment(u64),
    PasteClipboard(u64),
    AttachFiles(u64, super::file_drop::Files),
    InsertTerminalFiles(u64, super::file_drop::Files),
    ChooseTerminalFile {
        task: u64,
        run: u64,
    },
    PasteTerminalFiles(u64),
    PasteTerminalClipboard(u64),
    LinkProject(u64),
    CopyPreviousDirectory(u64),
    SetFinished(u64, bool),
    Delegate(u64),
    OpenAside(u64, Option<String>),
    ChangeQueue(u64, super::conversation::QueueAction),
    VisitTask(u64),
    OpenOverlapTask(u64),
    ComposeWorker {
        parent: u64,
        task: u64,
        text: String,
        send: bool,
    },
    SendToNative(u64, String),
    ReturnResult(u64),
    SetEffort(u64, Option<String>),
    SetModel(u64, Option<crate::chat::models::Model>, bool),
    Inspect(u64, crate::chat::Query),
    Memory(u64),
    ShowChat(u64),
    OpenChat(u64, String),
    ChatTerminal(u64),
    DockTerminal(u64, bool),
    Ports(u64),
    CancelChat(u64),
    SendChat(u64, String, String),
    SendFollowUp(u64, bool),
    CompactContext(u64),
    ContinueChat(u64, String),
    TransferChat(u64, String, String, String),
    Decision(u64, u64, String),
    Switch(u64),
    View(u64, u64),
    Note(u64),
    Rename(u64),
    Close(u64),
    Start(u64),
    Stop(u64),
    Disconnect(u64),
    StopPersistent(crate::persistent::Key),
    PersistentInventory,
    Split(u64, Split),
    Error(String),
}
pub struct Panes<'a> {
    pub persistence: &'a super::persistence::Terminals,
    pub memory: &'a crate::chat::memory::Memory,
    pub chats: &'a mut HashMap<u64, super::conversation::Conversation>,
    pub preview: &'a mut Option<super::preview::web::WebPreview>,
    pub catalog: &'a crate::agents::Catalog,
    pub profile_usage: &'a mut HashMap<String, super::usage::Usage>,
    pub meta: &'a BTreeMap<u64, Meta>,
    pub sessions: &'a mut HashMap<u64, Session>,
    pub notes: &'a HashMap<u64, String>,
    pub focus: &'a mut Option<u64>,
    pub command: Option<Action>,
    pub font: f32,
    pub interactive: bool,
    pub file_drop: Option<&'a mut super::file_drop::Frame>,
    pub dir: &'a std::path::Path,
}
impl TabViewer for Panes<'_> {
    type Tab = u64;
    fn title(&mut self, id: &mut u64) -> egui::WidgetText {
        self.meta
            .get(id)
            .map_or("Sessão", |m| m.name.as_str())
            .into()
    }
    fn id(&mut self, id: &mut u64) -> egui::Id {
        egui::Id::new(("session", *id))
    }
    fn scroll_bars(&self, _: &u64) -> [bool; 2] {
        [false, false]
    }
    fn allowed_in_windows(&self, _: &mut u64) -> bool {
        false
    }
    fn on_close(&mut self, id: &mut u64) -> bool {
        self.command = Some(Action::Close(*id));
        false
    }
    fn on_tab_button(&mut self, id: &mut u64, r: &egui::Response) {
        if r.clicked() {
            *self.focus = Some(*id);
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, id: &mut u64) {
        let Some(meta) = self.meta.get(id) else {
            return;
        };
        let mut adjacent = false;
        if let Some(preview) = self.preview.as_mut().filter(|preview| preview.task == *id) {
            let width = ui.available_width();
            adjacent = meta.chat.is_some()
                && width >= 875.
                && self.chats.get(id).is_none_or(|c| !c.terminal);
            if adjacent {
                egui::SidePanel::right(egui::Id::new(("task-preview", *id)))
                    .resizable(true)
                    .width_range(365. ..=width - 465.)
                    .default_width(width * 0.46)
                    .show_inside(ui, |ui| {
                        if let Some(action) = preview.show(ui, true, self.interactive) {
                            self.command = Some(action);
                        }
                    });
            } else {
                if let Some(c) = self.chats.get_mut(id) {
                    c.preview_adjacent = false;
                }
                if let Some(action) = preview.show(ui, meta.chat.is_some(), self.interactive) {
                    self.command = Some(action);
                }
                return;
            }
        }
        let dir = meta.directory(self.dir);
        let task_status = super::task_list::TaskStatus::observe(
            *id,
            meta,
            self.chats.get(id),
            self.sessions,
            self.persistence,
        );
        if let Some(h) = &meta.chat {
            let watched = self.chats.get(id).and_then(|c| c.watched_task());
            let workers = self
                .meta
                .iter()
                .filter(|(_, m)| m.parent_task == Some(*id))
                .filter_map(|(&task, m)| {
                    let child = m.chat.as_ref()?;
                    let live = self.chats.get(&task);
                    let (status, state) = live.map_or_else(
                        || super::conversation::Conversation::saved_status(child),
                        |c| c.status(child),
                    );
                    let agent = self.catalog.agents.iter().find(|a| a.id == child.agent);
                    Some(super::delegation::Worker {
                        task,
                        name: &m.name,
                        is_aside: m.conversation_aside,
                        profile: agent
                            .and_then(|agent| agent.profile.as_deref())
                            .unwrap_or(&child.caption),
                        caption: &child.caption,
                        family: agent.map_or("", |agent| agent.family.as_str()),
                        status,
                        state,
                        has_result: super::delegation::has_result(child),
                        output: (watched == Some(task))
                            .then(|| super::conversation::Conversation::worker_output(child, live)),
                    })
                })
                .collect::<Vec<_>>();
            let parent = meta
                .parent_task
                .and_then(|task| self.meta.get(&task).map(|m| (task, m.name.as_str())));
            let ledger = self
                .meta
                .iter()
                .filter_map(|(&task, entry)| {
                    if task == *id {
                        return None;
                    }
                    let chat = entry.chat.as_ref()?;
                    if chat.meter.is_empty() {
                        return None;
                    }
                    let mut parent = entry.parent_task;
                    for _ in 0..self.meta.len() {
                        let parent_id = parent?;
                        if parent_id == *id {
                            return Some(super::conversation::meter::Scope {
                                name: &entry.name,
                                ledger: &chat.meter,
                            });
                        }
                        parent = self.meta.get(&parent_id)?.parent_task;
                    }
                    None
                })
                .collect::<Vec<_>>();
            let c = self.chats.entry(*id).or_default();
            c.preview_adjacent = adjacent;
            let dock_fits = ui.available_height() >= 460. && ui.available_width() >= 385.;
            if c.docked_terminal && !dock_fits {
                c.docked_terminal = false;
                c.terminal = true;
            }
            if !c.terminal {
                let focus = *self.focus == Some(*id);
                if focus {
                    *self.focus = None;
                }
                if c.docked_terminal {
                    let (run, runner) = meta.active_run(*id);
                    let height = ui.available_height();
                    egui::TopBottomPanel::bottom(egui::Id::new(("terminal-dock", *id)))
                        .resizable(true)
                        .height_range(123. ..=(height - 310.).min(height * 0.6))
                        .default_height((height * 0.32).max(130.))
                        .frame(
                            egui::Frame::new()
                                .inner_margin(4)
                                .fill(super::style::rail(!ui.visuals().dark_mode)),
                        )
                        .show_inside(ui, |ui| {
                            let session = self.sessions.get_mut(&run);
                            let status = session.as_deref().map(Session::status);
                            let live = status.as_ref().is_some_and(|s| s.running());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.;
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if super::style::icon_button(
                                            ui,
                                            super::style::Icon::Close,
                                            "Recolher terminal e manter o processo",
                                            false,
                                        )
                                        .clicked()
                                        {
                                            self.command = Some(Action::ShowChat(*id));
                                        }
                                        if super::style::icon_button(
                                            ui,
                                            super::style::Icon::Maximize,
                                            "Ampliar terminal",
                                            false,
                                        )
                                        .clicked()
                                        {
                                            self.command = Some(Action::DockTerminal(*id, false));
                                        }
                                        if live {
                                            if super::style::icon_button(
                                                ui,
                                                super::style::Icon::Stop,
                                                "Encerrar processo",
                                                false,
                                            )
                                            .clicked()
                                            {
                                                self.command = Some(Action::Stop(run));
                                            }
                                        } else if ui.small_button("Iniciar").clicked() {
                                            self.command = Some(Action::Start(*id));
                                        }
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(&runner.tool).strong(),
                                                    )
                                                    .truncate(),
                                                )
                                                .on_hover_text(&runner.tool);
                                                if let Some(state) = &status {
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(state.label())
                                                                .small()
                                                                .weak(),
                                                        )
                                                        .truncate(),
                                                    );
                                                }
                                            },
                                        );
                                    },
                                );
                            });
                            if let Some(session) = session {
                                let view = terminal::show(
                                    ui,
                                    session,
                                    self.font,
                                    focus,
                                    self.interactive,
                                    live,
                                    supports_image_paste(self.catalog, runner),
                                );
                                if let Some(action) = terminal_action(
                                    ui,
                                    view,
                                    self.file_drop.as_deref_mut().filter(|_| live),
                                    *id,
                                    run,
                                ) {
                                    self.command = Some(action);
                                }
                            } else {
                                ui.weak("Sem processo. Clique em Iniciar para abrir a CLI.");
                            }
                        });
                } else if meta
                    .runs(*id)
                    .any(|(k, r)| r.agent != h.agent && self.sessions.contains_key(&k))
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.menu_button("Terminais da tarefa", |ui| {
                            for (k, r) in meta
                                .runs(*id)
                                .filter(|(k, _)| self.sessions.contains_key(k))
                            {
                                if ui.button(&r.tool).clicked() {
                                    self.command = Some(Action::View(*id, k));
                                    ui.close_menu();
                                }
                            }
                        });
                    });
                }
                let action = super::conversation::panel(
                    ui,
                    h,
                    c,
                    self.catalog,
                    self.profile_usage,
                    super::conversation::Panel {
                        id: *id,
                        task_status,
                        workers: &workers,
                        ledger: &ledger,
                        parent,
                        name: &meta.name,
                        dir,
                        standalone: meta.local_dir.is_some(),
                        previous_dir: meta.previous_dir.as_deref(),
                        worktree: meta.worktree.as_ref(),
                        project_tasks: self.meta,
                        review_dir: meta.review_dir.as_deref(),
                        pull_request_url: meta.pull_request_url.as_deref(),
                        preview_url: meta.preview_url.as_deref(),
                        focus: focus && !c.docked_terminal,
                        memory: Some(self.memory),
                    },
                    self.file_drop.as_deref_mut(),
                );
                if let Some(a) = super::source::links::take_request(ui.ctx())
                    .map(|reference| Action::OpenSource(*id, reference))
                    .or(action)
                {
                    self.command = Some(a);
                }
                return;
            }
            ui.horizontal(|ui| {
                if ui.small_button("Voltar à conversa").clicked() {
                    self.command = Some(Action::ShowChat(*id));
                }
                if dock_fits && ui.small_button("Acoplar terminal").clicked() {
                    self.command = Some(Action::DockTerminal(*id, true));
                }
            });
        }
        let (run, runner) = meta.active_run(*id);
        let status = self.sessions.get(&run).map(|s| s.status());
        let persistent = meta.persistent.get(&run);
        let connected = status.as_ref().is_some_and(|s| s.running());
        let pr = &mut self.chats.entry(*id).or_default().pull_request;
        let pr_url = meta.pull_request_url.as_deref();
        pr.sync(
            ui.ctx(),
            meta.review_dir.as_deref().unwrap_or(dir),
            pr_url,
            meta.chat.as_ref().map(|h| h.count()),
            (meta.review_dir.is_none() && meta.worktree.is_none()).then_some(meta.name.as_str()),
        );
        ui.horizontal_wrapped(|ui| {
            ui.strong(&runner.tool);
            if meta.chat.is_none()
                && self
                    .catalog
                    .agents
                    .iter()
                    .any(|a| a.id == runner.agent && crate::chat::Adapter::for_agent(a).is_some())
                && ui
                    .button("Abrir conversa")
                    .on_hover_text("Abrir o chat deste perfil na tarefa.")
                    .clicked()
            {
                self.command = Some(Action::OpenChat(*id, runner.agent.clone()));
            }
            if runner.agent == crate::recipe::AGENT
                && status.as_ref().is_some_and(|s| s.running())
                && ui
                    .button("Portas locais")
                    .on_hover_text("Ver portas do processo e escolher a URL do preview")
                    .clicked()
            {
                self.command = Some(Action::Ports(*id));
            }
            if runner.agent != crate::recipe::AGENT
                && ui
                    .button("Trocar agente…")
                    .on_hover_text("Continuar esta tarefa com outra CLI ou perfil · Ctrl+Alt+G")
                    .clicked()
            {
                self.command = Some(Action::Switch(*id));
            }
            if meta.runs(*id).nth(1).is_some() {
                ui.menu_button("Terminais da tarefa", |ui| {
                    for (n, (r, agent)) in meta.runs(*id).enumerate() {
                        let status = self
                            .sessions
                            .get(&r)
                            .map_or_else(|| "sem processo".into(), |s| s.status().label());
                        if ui
                            .selectable_label(
                                r == run,
                                format!("{} · {} · {}", n + 1, agent.tool, status),
                            )
                            .clicked()
                        {
                            self.command = Some(Action::View(*id, r));
                            ui.close_menu();
                        }
                    }
                });
            }
            if self.notes.contains_key(&run) && ui.button("Revisar resumo").clicked() {
                self.command = Some(Action::Note(run));
            }
            if let Some(key) = persistent {
                ui.weak(self.persistence.status(key, connected));
            } else {
                ui.weak(
                    status
                        .as_ref()
                        .map_or_else(|| "Aba restaurada · sem processo".into(), |s| s.label()),
                );
            }
            ui.menu_button("Ações", |ui| {
                if let Some(key) = persistent {
                    if connected && ui.button("Desconectar").clicked() {
                        self.command = Some(Action::Disconnect(run));
                        ui.close_menu();
                    }
                    if !self.persistence.ended(key)
                        && !self.persistence.busy(key)
                        && ui.button("Encerrar sessão persistente…").clicked()
                    {
                        self.command = Some(Action::StopPersistent(key.clone()));
                        ui.close_menu();
                    }
                    if ui.button("Terminais persistentes").clicked() {
                        self.command = Some(Action::PersistentInventory);
                        ui.close_menu();
                    }
                }
                if let Some(a) = task_status.menu(ui, *id) {
                    self.command = Some(a);
                }
                if ui.button("Renomear sessão").clicked() {
                    self.command = Some(Action::Rename(*id));
                    ui.close_menu();
                }
                if ui
                    .button("Dividir à direita")
                    .on_hover_text("Move esta aba para um painel ao lado de outra aba.")
                    .clicked()
                {
                    self.command = Some(Action::Split(*id, Split::Right));
                    ui.close_menu();
                }
                if ui.button("Dividir abaixo").clicked() {
                    self.command = Some(Action::Split(*id, Split::Below));
                    ui.close_menu();
                }
                ui.separator();
                if let Some(s) = self.sessions.get(&run) {
                    if persistent.is_none()
                        && status.as_ref().is_some_and(|s| s.running())
                        && ui.button("Encerrar este processo").clicked()
                    {
                        self.command = Some(Action::Stop(run));
                        ui.close_menu();
                    }
                    if ui.button("Copiar seleção").clicked() {
                        if let Some(t) = s.term().selection_to_string() {
                            ui.ctx().copy_text(t)
                        }
                        ui.close_menu();
                    }
                    if ui.button("Abrir URL selecionado no navegador").clicked() {
                        if let Some(url) = s
                            .term()
                            .selection_to_string()
                            .map(|v| v.trim().to_string())
                            .filter(|v| {
                                (v.starts_with("https://") || v.starts_with("http://"))
                                    && !v.chars().any(char::is_whitespace)
                            })
                        {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                        } else {
                            self.command = Some(Action::Error(
                                "Selecione um endereço HTTP ou HTTPS completo no terminal.".into(),
                            ));
                        }
                        ui.close_menu();
                    }
                    if ui.button("Colar").clicked() {
                        *self.focus = Some(*id);
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        ui.close_menu();
                    }
                    if ui
                        .add_enabled(
                            status.as_ref().is_some_and(|s| s.running()),
                            egui::Button::new("Interromper · Ctrl+C"),
                        )
                        .clicked()
                    {
                        if let Err(e) = s.input(&[3]) {
                            self.command = Some(Action::Error(e.into()))
                        }
                        ui.close_menu();
                    }
                }
                if ui
                    .button(if persistent.is_some() {
                        "Fechar aba"
                    } else {
                        "Encerrar e fechar aba"
                    })
                    .clicked()
                {
                    self.command = Some(Action::Close(*id));
                    ui.close_menu();
                }
                if ui.button(pr.title(pr_url)).clicked() {
                    pr.edit(pr_url);
                    ui.close_menu();
                }
                if ui
                    .button(super::preview::edit_label(meta.preview_url.as_deref()))
                    .clicked()
                {
                    self.command = Some(Action::EditPreview(*id));
                    ui.close_menu();
                }
            });
            if let Some(action) =
                super::preview::button(ui, *id, meta.preview_url.as_deref(), false)
            {
                self.command = Some(action);
            }
        });
        pr.row(ui, pr_url, false);
        if let Some(action) = pr.dialog(ui.ctx(), *id, pr_url) {
            self.command = Some(action);
        }
        ui.add(egui::Label::new(egui::RichText::new(dir.display().to_string()).small()).truncate())
            .on_hover_text(dir.display().to_string());
        if let Some(key) = persistent
            && !connected
        {
            if let Some(e) = self.persistence.error(key) {
                ui.colored_label(ui.visuals().warn_fg_color, e);
            }
            ui.add_enabled_ui(!self.persistence.busy(key), |ui| {
                ui.horizontal_wrapped(|ui| {
                    if !self.persistence.ended(key)
                        && ui
                            .add_enabled(
                                self.persistence.available(),
                                egui::Button::new("Reconectar terminal"),
                            )
                            .clicked()
                    {
                        self.command = Some(Action::Start(*id));
                    }
                    if ui.button("Terminais persistentes").clicked() {
                        self.command = Some(Action::PersistentInventory);
                    }
                });
            });
        }
        if persistent.is_none()
            && !status.as_ref().is_some_and(|s| s.running())
            && ui
                .button(if runner.agent == crate::recipe::AGENT {
                    "Revisar receita…"
                } else {
                    "Iniciar novo processo nesta aba"
                })
                .clicked()
        {
            self.command = Some(Action::Start(*id));
        }
        if let Some(s) = self.sessions.get_mut(&run) {
            let take = *self.focus == Some(*id);
            if take {
                *self.focus = None;
            }
            let live = status.is_some_and(|s| s.running());
            let view = terminal::show(
                ui,
                s,
                self.font,
                take,
                self.interactive,
                live,
                supports_image_paste(self.catalog, runner),
            );
            if let Some(action) = terminal_action(
                ui,
                view,
                self.file_drop.as_deref_mut().filter(|_| live),
                *id,
                run,
            ) {
                self.command = Some(action);
            }
        }
    }
}

fn supports_image_paste(
    catalog: &crate::agents::Catalog,
    runner: &crate::workspace::AgentRun,
) -> bool {
    catalog
        .agents
        .iter()
        .any(|agent| agent.id == runner.agent && agent.family == "claude")
}

fn terminal_action(
    ui: &egui::Ui,
    view: terminal::View,
    drop: Option<&mut super::file_drop::Frame>,
    task: u64,
    run: u64,
) -> Option<Action> {
    let shortcut_id = view.response.id.with(("clipboard-shortcut", run));
    let paste_fallback = if view.paste_images && view.response.has_focus() {
        let mut shortcut = ui.data_mut(|data| {
            data.get_temp::<super::clipboard::ClipboardShortcut>(shortcut_id)
                .unwrap_or_default()
        });
        let requested = ui.input(|input| shortcut.fallback_requested(&input.events));
        ui.data_mut(|data| data.insert_temp(shortcut_id, shortcut));
        requested
    } else {
        ui.data_mut(|data| data.remove::<super::clipboard::ClipboardShortcut>(shortcut_id));
        false
    };
    if let Some(files) = drop.and_then(|drop| {
        drop.target(
            ui,
            view.response.rect,
            "Solte para inserir os caminhos no terminal",
        )
    }) {
        view.response.request_focus();
        return Some(Action::InsertTerminalFiles(run, files));
    }
    match view.file_action {
        Some(terminal::FileAction::Choose) => Some(Action::ChooseTerminalFile { task, run }),
        Some(terminal::FileAction::Paste) => Some(Action::PasteTerminalFiles(run)),
        Some(terminal::FileAction::PasteClipboard) => Some(Action::PasteTerminalClipboard(run)),
        None if paste_fallback => Some(Action::PasteTerminalClipboard(run)),
        None => view.error.map(Action::Error),
    }
}
