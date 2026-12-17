use super::*;
use crate::{
    team::{
        room::{Room, Speaker},
        routing::{self, Target},
    },
    ui::{Dialog, project_link},
};
use std::path::PathBuf;
mod board;
mod finish;
pub(super) mod messages;
mod overview;
pub(super) use overview::Overview;
mod people;
mod project;
pub(super) use people::comments;
mod workspace;
pub(super) use workspace::Layout;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    #[default]
    Chat,
    Flow,
    Activity,
    History,
    Board,
    People,
    Messages,
}

impl Tab {
    pub(super) fn for_run(run: &Run) -> Self {
        if run.active() || run.steps.iter().any(|step| step.state != State::Done) {
            Self::Flow
        } else {
            Self::Chat
        }
    }
}

pub(super) struct Setup {
    chat: bool,
    open_board: bool,
    folder: Option<PathBuf>,
    coordinator: String,
    name: String,
    selected: usize,
    pub(super) return_room: Option<u64>,
}

impl App {
    pub(super) fn setup_room(&self, e: &mut Editor, chat: bool) {
        e.room = None;
        e.error = None;
        e.setup = Some(Setup {
            chat,
            open_board: false,
            folder: self
                .state
                .projects
                .get(self.state.current)
                .filter(|p| !p.standalone)
                .map(|p| p.dir.clone()),
            coordinator: if chat && e.template.runs_skill() {
                e.template.steps[0].agent.clone()
            } else {
                self.catalog
                    .agents
                    .iter()
                    .filter(|a| a.family != "opencode" && Adapter::for_agent(a).is_some())
                    .min_by_key(|a| a.id != self.state.selected_agent)
                    .map_or_else(String::new, |a| a.id.clone())
            },
            name: String::new(),
            selected: 0,
            return_room: None,
        });
    }

    pub(super) fn setup_group(&self, editor: &mut Editor, source: Option<u64>) {
        let current_room = source.and_then(|id| self.room_data(self.state.current, id));
        let team = current_room.map(|room| room.team.clone()).or_else(|| {
            editor
                .show_run
                .then(|| {
                    self.state
                        .projects
                        .get(self.state.current)?
                        .team_run
                        .as_ref()
                })
                .flatten()
                .and_then(|run| relaunch::reusable_team(run, &self.state.teams).ok())
        });
        if let Some(team) = team {
            let saved = self.state.teams.iter().position(|saved| saved == &team);
            editor.load(saved, team);
        }
        self.setup_room(editor, true);
        if let Some(setup) = &mut editor.setup {
            setup.return_room = source;
            if let Some(room) = current_room
                && !room.team.runs_skill()
                && self
                    .catalog
                    .agents
                    .iter()
                    .any(|agent| agent.id == room.coordinator)
            {
                setup.coordinator.clone_from(&room.coordinator);
            }
        }
    }

    pub(in crate::ui::teams) fn show_team_target(
        &mut self,
        index: usize,
        parent: u64,
        room: Option<u64>,
        decision: Option<DecisionKind>,
    ) {
        let mut e = std::mem::take(&mut self.teams.editor);
        self.enter_room(&mut e, index, parent, room.is_some());
        e.before_import = None;
        e.show_run = room.is_none();
        e.focus_chat = false;
        if decision != Some(DecisionKind::Plan) {
            e.tab = Tab::Flow;
            e.focus_step = match decision {
                Some(DecisionKind::Release(i) | DecisionKind::Verdict(i)) => Some(i),
                _ => None,
            };
        }
        self.teams.editor = e;
        self.compact_nav = false;
        self.inbox.close_search();
        self.page = crate::ui::Page::Teams;
    }

    pub(in crate::ui) fn open_dashboard_room(&mut self, index: usize, id: u64) {
        let mut e = std::mem::take(&mut self.teams.editor);
        self.enter_room(&mut e, index, id, true);
        e.before_import = None;
        self.teams.editor = e;
        self.compact_nav = false;
        self.inbox.close_search();
        self.page = crate::ui::Page::Teams;
    }

    fn enter_room(&mut self, e: &mut Editor, index: usize, id: u64, chat: bool) {
        e.overview.open = false;
        self.state.current = index;
        self.state.projects[index].select(id);
        self.focus = Some(id);
        e.parent = Some(id);
        e.room = chat.then_some(id);
        e.workspace.reset_selection();
        e.focus_step = None;
        e.tab = Tab::Chat;
        e.library = false;
        e.project = Some(index);
        e.focus_chat = true;
        e.review = None;
        e.relaunch = None;
        e.repair = None;
        e.resume = None;
        e.show_history = false;
        e.setup = None;
        e.import = None;
        e.error = None;
        e.share = false;
        e.goal.clear();
        e.parameters.clear();
        e.show_run = false;
        e.picker = Default::default();
        self.dirty = true;
    }

    pub(super) fn room_picker(&mut self, ui: &mut Ui, e: &mut Editor) {
        if !self.state.projects.iter().any(|p| {
            p.sessions
                .values()
                .any(|m| m.team_chat.is_some() && !m.team_finished())
        }) {
            return;
        }
        let mut choice = None;
        egui::ComboBox::from_id_salt("team-chat-picker")
            .width(136.)
            .selected_text("Conversas")
            .show_ui(ui, |ui| {
                for (index, p) in self.state.projects.iter().enumerate() {
                    let mut shown = false;
                    for (&id, m) in p
                        .sessions
                        .iter()
                        .rev()
                        .filter(|(_, m)| m.team_chat.is_some() && !m.team_finished())
                    {
                        if !shown {
                            ui.weak(p.name());
                            shown = true;
                        }
                        let room = m.team_chat.as_ref().unwrap();
                        let active = room.pending || room.run.as_ref().is_some_and(Run::active);
                        let mut name = if active {
                            format!("●  {}", m.name)
                        } else {
                            m.name.clone()
                        };
                        let unread = room.mailbox.unread();
                        if unread > 0 {
                            name.push_str(&format!(" ({unread})"));
                        }
                        if ui
                            .selectable_label(e.room == Some(id), name)
                            .on_hover_text(format!(
                                "{} · {}",
                                room.team.name,
                                m.directory(&p.dir).display()
                            ))
                            .clicked()
                        {
                            choice = Some((index, id));
                        }
                    }
                }
            });
        if let Some((index, id)) = choice {
            self.enter_room(e, index, id, true);
        }
    }

    pub(super) fn room_setup(&mut self, ui: &mut Ui, e: &mut Editor, s: &mut Setup) -> bool {
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            if ui.button("‹  Equipes").clicked() {
                close = true;
            }
            ui.weak("/");
            ui.strong(if s.chat {
                "Chat de equipe"
            } else {
                "Executar fluxo"
            });
        });
        ui.add_space(14.);
        ui.label(
            RichText::new(if s.chat {
                "Nova conversa de equipe"
            } else {
                "Preparar fluxo"
            })
            .font(style::title_font(26.)),
        );
        ui.weak(if s.chat {
            "A conversa começa com o orquestrador desta equipe."
        } else {
            "Crie a conversa principal e revise o objetivo antes de iniciar as etapas."
        });
        ui.add_space(13.);
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label("Equipe");
            egui::ComboBox::from_id_salt("setup-team")
                .width(ui.available_width())
                .truncate()
                .selected_text(format!("{}  ·  {} {}", e.template.name, e.template.steps.len(), if e.template.steps.len() == 1 {
                        "etapa"
                    } else {
                        "etapas"
                    }))
                .show_ui(ui, |ui| {
                    for (i, t) in self.state.teams.iter().enumerate() {
                        if ui.selectable_label(e.selected == Some(i), &t.name).clicked() {
                            if s.chat && t.runs_skill() {
                                s.coordinator.clone_from(&t.steps[0].agent);
                            }
                            e.load(Some(i), t.clone());
                            s.selected = 0;
                        }
                    }
                    if self.state.teams.is_empty() {
                        ui.weak("Use o editor para salvar outras equipes.");
                    }
                });
            ui.add_space(6.);
            ui.label("Nome da conversa");
            ui.add(TextEdit::singleline(&mut s.name).desired_width(f32::INFINITY).hint_text(&e.template.name).char_limit(96));
            ui.add_space(6.);
            ui.label("Projeto");
            egui::ComboBox::from_id_salt("setup-folder")
                .width(ui.available_width())
                .truncate()
                .selected_text(s.folder.as_ref().map_or_else(|| "Sem projeto".to_owned(), |p| p.display().to_string()))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.folder, None, "Sem projeto");
                    for p in self.state.projects.iter().filter(|p| !p.standalone) {
                        ui.selectable_value(&mut s.folder, Some(p.dir.clone()), p.name()).on_hover_text(p.dir.display().to_string());
                    }
                });
            if s.folder.is_none() {
                ui.weak("Esta conversa terá uma pasta própria. Você pode vinculá-la a um projeto mais tarde.");
            }
            ui.add_space(6.);
            ui.label(if s.chat { "Orquestrador" } else { "Perfil da conversa principal" });
            let caption = self.catalog.agents.iter().find(|a| a.id == s.coordinator).map_or_else(|| "Escolher perfil".into(), Agent::caption);
            egui::ComboBox::from_id_salt("setup-coordinator").width(ui.available_width()).truncate().selected_text(caption).show_ui(ui, |ui| {
                for a in self.catalog.agents.iter().filter(|a| Adapter::for_agent(a).is_some() && a.family != "opencode") {
                    ui.selectable_value(&mut s.coordinator, a.id.clone(), a.caption());
                }
            });
        });
        ui.add_space(12.);
        let valid = e.template.validate();
        if let Err(reason) = &valid {
            ui.colored_label(ui.visuals().error_fg_color, reason);
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Papéis");
                for (i, step) in e.template.steps.iter().enumerate() {
                    ui.selectable_value(&mut s.selected, i, &step.role);
                }
            });
            let step = &e.template.steps[s.selected.min(e.template.steps.len() - 1)];
            if s.chat && step.skill_entry.is_some() && step.agent != s.coordinator {
                ui.weak("A skill usará o modelo e o esforço padrão do perfil escolhido para esta conversa.");
            } else if let Some(a) = self.catalog.agents.iter().find(|a| a.id == step.agent) {
                ui.weak(executor(step, a));
            } else {
                ui.weak("Perfil indisponível");
            }
        }
        if s.chat && e.template.runs_skill() {
            ui.weak("O orquestrador executa a skill local após sua revisão. A equipe salva permanece igual.");
        } else if s.chat {
            ui.weak("Mensagens sem @ usam a CLI do orquestrador e suas permissões locais. Você revisa o plano antes de iniciar os agentes.");
        }
        ui.add_space(10.);
        let mut start = false;
        let available = self.catalog.agents.iter().any(|a| {
            a.id == s.coordinator && a.family != "opencode" && Adapter::for_agent(a).is_some()
        });
        if !available {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Escolha um perfil disponível para a conversa.",
            );
        }
        ui.horizontal_wrapped(|ui| {
            start = style::primary(
                ui,
                if s.chat {
                    "Criar conversa"
                } else {
                    "Preparar execução"
                },
                valid.is_ok() && self.scan.is_none() && available,
            )
            .clicked();
            close |= ui.button("Cancelar").clicked();
        });
        if start {
            let result = (|| {
                let location =
                    if let Some(path) = &s.folder {
                        let index = self
                            .state
                            .projects
                            .iter()
                            .position(|p| !p.standalone && &p.dir == path)
                            .ok_or("Projeto indisponível.")?;
                        if !s.chat
                            && self.state.projects[index]
                                .team_run
                                .as_ref()
                                .is_some_and(Run::active)
                        {
                            return Err("O projeto já tem um fluxo em execução.".to_owned());
                        }
                        TaskLocation::Project(index, None)
                    } else {
                        if !s.chat
                            && self.state.projects.iter().any(|p| {
                                p.standalone && p.team_run.as_ref().is_some_and(Run::active)
                            })
                        {
                            return Err("Já há um fluxo em execução sem projeto.".to_owned());
                        }
                        TaskLocation::Standalone
                    };
                let name = if s.name.trim().is_empty() {
                    format!("{} · {}", e.template.name, self.state.next)
                } else {
                    s.name.trim().to_owned()
                };
                let id = self.create_task(
                    ui.ctx(),
                    &s.coordinator,
                    &name,
                    Mode::Chat,
                    location,
                    TaskFocus::PreserveDesktop,
                )?;
                let index = self
                    .state
                    .projects
                    .iter()
                    .position(|p| p.sessions.contains_key(&id))
                    .unwrap();
                if s.chat {
                    self.state.projects[index]
                        .sessions
                        .get_mut(&id)
                        .unwrap()
                        .team_chat = Some(Room::new(e.template.clone(), s.coordinator.clone()));
                }
                self.enter_room(e, index, id, s.chat);
                if s.chat && s.open_board {
                    e.tab = Tab::Board;
                    e.focus_chat = false;
                }
                if !s.chat {
                    e.library = true;
                }
                Ok::<_, String>(())
            })();
            match result {
                Ok(()) => close = true,
                Err(error) => e.error = Some(error),
            }
        }
        if let Some(error) = &e.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if close {
            e.room = e.room.or(s.return_room);
            e.error = None;
        }
        !close
    }

    pub(super) fn chat_room_page(&mut self, ui: &mut Ui, e: &mut Editor, id: u64) {
        let source = (self.state.current, e.room);
        let changed = |app: &App, ed: &Editor| {
            (app.state.current, ed.room) != source
                || ed.overview.open
                || ed.setup.is_some()
                || (ed.room.is_none()
                    && app.state.projects[app.state.current]
                        .team_run
                        .as_ref()
                        .is_none_or(|run| run.parent != id))
        };
        let review =
            e.room.is_some() && matches!(self.teams.pending.get(&id), Some(Pending::Review(_)));
        if e.resume.is_some() {
            egui::ScrollArea::vertical()
                .id_salt(("resume", id))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    style::page_column(ui, 1152., |ui| self.resume_panel(ui, e));
                });
            return;
        }
        if e.repair.is_some() {
            egui::ScrollArea::vertical()
                .id_salt(("repair", id))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    style::page_column(ui, 1152., |ui| self.repair_panel(ui, e));
                });
            return;
        }
        let width = ui.available_width();
        let wide_groups = width >= 805.;
        let wide_round = width >= 1080. && e.tab == Tab::Chat;
        if wide_groups {
            self.group_rail(ui, e, Some(id));
            if changed(self, e) {
                return;
            }
        }
        if wide_round && !e.workspace.round_hidden {
            self.round_rail(ui, e, id);
        }
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(
                if width < 600. { 10 } else { 21 },
                10,
            ))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if !self.workspace_header(ui, e, id, review, wide_groups, wide_round) {
                    return;
                }
                if !wide_groups && e.workspace.groups_open {
                    self.team_rail(ui, e, Some(id), true);
                    if changed(self, e) {
                        return;
                    }
                    ui.separator();
                }
                if !wide_round && e.workspace.round_expanded {
                    self.round_panel(ui, e, id, true);
                    ui.separator();
                }
                egui::ScrollArea::vertical()
                    .id_salt(("room-scroll", id, e.tab as u8, review))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(member) = e.workspace.agent.clone()
                            && e.tab == Tab::Chat
                        {
                            self.agent_page(ui, e, id, &member);
                        } else {
                            self.workspace_body(ui, e, id, review);
                        }
                        if let Some(err) = &e.error {
                            ui.colored_label(ui.visuals().error_fg_color, err);
                        }
                    });
            });
    }

    fn workspace_header(
        &mut self,
        ui: &mut Ui,
        e: &mut Editor,
        id: u64,
        review: bool,
        wide_groups: bool,
        wide_round: bool,
    ) -> bool {
        let index = self.state.current;
        let project = &self.state.projects[index];
        let meta = project.sessions.get(&id);
        let room = e.room.and_then(|_| meta?.team_chat.as_ref());
        let standalone = project.standalone;
        let run = project.team_view(e.room);
        let (name, description) = if let (Some(room), Some(meta)) = (room, meta) {
            (meta.name.clone(), room.team.name.clone())
        } else if let Some(run) = run {
            (run.name.clone(), excerpt(&run.goal, 150))
        } else {
            return false;
        };
        let path = meta
            .map_or(project.dir.as_path(), |m| m.directory(&project.dir))
            .display()
            .to_string();
        let project_name = if standalone {
            "Sem projeto".into()
        } else {
            project.name()
        };
        let ready_for_next = run.is_some_and(|run| !run.active())
            && !review
            && self.check_round_idle(id, e.room).is_ok();
        let label = run.map(|run| self.conversation_status(run));
        let principal = meta.is_some();
        let closed = meta.is_some_and(|meta| meta.team_finished());
        let principal_task = room
            .filter(|r| r.team.runs_skill())
            .and_then(|r| r.run.as_ref()?.steps.first()?.task)
            .filter(|task| {
                project
                    .sessions
                    .get(task)
                    .is_some_and(|m| m.parent_task == Some(id))
            })
            .unwrap_or(id);
        let others_have_unread = !wide_groups
            && self
                .state
                .projects
                .iter()
                .flat_map(|p| &p.sessions)
                .any(|(&task, meta)| {
                    e.room != Some(task)
                        && meta
                            .team_chat
                            .as_ref()
                            .is_some_and(|room| room.mailbox.unread() > 0)
                });
        let mut exit = false;
        let mut create = false;
        ui.horizontal_wrapped(|ui| {
            exit = ui.small_button("‹ Biblioteca").clicked();
            ui.weak(&project_name).on_hover_text(&path);
            if !wide_groups
                && ui
                    .small_button(if others_have_unread {
                        "Grupos e agentes •"
                    } else {
                        "Grupos e agentes"
                    })
                    .on_hover_text(if others_have_unread {
                        "Há novas mensagens em outras salas."
                    } else {
                        "Mostrar grupos e agentes"
                    })
                    .clicked()
            {
                e.workspace.groups_open = !e.workspace.groups_open;
                e.workspace.round_expanded = false;
            }
            if standalone && principal && ui.small_button("Vincular projeto…").clicked() {
                self.dialog = Some(Dialog::LinkProject(project_link::Form::new(id)));
            }
            create = ui.small_button("+ Nova conversa").clicked();
            if ui
                .small_button(if wide_round {
                    "Gerenciar"
                } else {
                    "Gerenciar equipes"
                })
                .on_hover_text("Gerenciar equipes")
                .clicked()
            {
                e.managing = true;
            }
            e.machines.button(ui);
            if ui
                .small_button(if wide_round {
                    "Painel"
                } else {
                    "Painel da rodada"
                })
                .clicked()
            {
                if wide_round {
                    e.workspace.round_hidden = !e.workspace.round_hidden;
                } else {
                    e.workspace.round_expanded = !e.workspace.round_expanded;
                    e.workspace.groups_open = false;
                }
            }
        });
        if exit {
            e.room = None;
            e.error = None;
            e.library = true;
            e.tab = Tab::Chat;
            e.show_run = false;
            e.focus_step = None;
            e.workspace.reset_selection();
            return false;
        }
        if create {
            self.setup_group(e, e.room);
            return false;
        }
        ui.add_space(7.);
        let mut new_round = false;
        let mut reopen = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(name).font(style::title_font(24.)));
            if closed {
                ui.weak("Equipe finalizada");
                reopen = ui.button("Reabrir equipe").clicked();
            } else if e.room.is_none()
                && let Some((text, state)) = label
            {
                ui.colored_label(state_color(ui, state), text);
            }
            if ready_for_next {
                new_round = if e.room.is_some() {
                    let label = if room.is_some_and(|r| r.team.runs_skill()) {
                        "Responder"
                    } else {
                        "+ Nova rodada"
                    };
                    style::primary(ui, label, true).clicked()
                } else {
                    ui.add_enabled(
                        run.is_some_and(|r| !self.project_reply_busy(r)),
                        style::secondary("+ Nova execução"),
                    )
                    .on_hover_text("Preparar outro objetivo para a equipe")
                    .clicked()
                };
            }
        });
        let unread = room.map(|room| room.mailbox.unread());
        let principal_above = principal && room.is_some() && ui.available_width() < 765.;
        if principal_above {
            ui.horizontal_wrapped(|ui| {
                ui.weak(description);
                if ui.small_button("Abrir orquestrador").clicked() {
                    self.open_inbox_task(principal_task);
                }
            });
        } else {
            ui.weak(description);
        }
        ui.add_space(5.);
        let compact_action = ui.available_width() < 650.;
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Tab::Chat, "Conversa"),
                (Tab::Flow, "Fluxo"),
                (Tab::Activity, "Atividade"),
                (Tab::History, "Histórico"),
                (Tab::Board, "Quadro"),
                (Tab::People, "Pessoas"),
            ] {
                let selected = e.tab == tab && e.workspace.agent.is_none();
                if ui.selectable_label(selected, label).clicked() {
                    e.tab = tab;
                    e.workspace.agent = None;
                    e.error = None;
                }
            }
            if let Some(unread) = unread {
                let label = if unread == 0 {
                    "Mensagens".into()
                } else {
                    format!("Mensagens ({unread})")
                };
                let selected = e.tab == Tab::Messages && e.workspace.agent.is_none();
                if ui.selectable_label(selected, label).clicked() {
                    e.tab = Tab::Messages;
                    e.workspace.agent = None;
                    e.error = None;
                }
            }
            if principal_above {
                return;
            }
            ui.separator();
            let title = if e.room.is_some() {
                "Abrir orquestrador"
            } else {
                "Conversa principal"
            };
            if principal
                && ui
                    .small_button(if compact_action { "Principal" } else { title })
                    .on_hover_text(title)
                    .clicked()
            {
                self.open_inbox_task(principal_task);
            }
        });
        if reopen {
            match self.team_change(index, id, e.room.is_some()) {
                Ok(change) => self.apply_team_change(change),
                Err(reason) => self.notice = Some(reason.into()),
            }
            return false;
        }
        if new_round && e.room.is_none() {
            self.new_project_run(e);
            return false;
        }
        if new_round {
            let room = self.room_data_mut(index, id).unwrap();
            if !room.team.runs_skill() && room.draft.trim().is_empty() {
                room.draft = "@todos ".into();
                self.dirty = true;
            }
            e.tab = Tab::Chat;
            e.workspace.agent = None;
            e.focus_chat = true;
            e.focus_step = None;
            e.error = None;
        }
        ui.separator();
        true
    }

    fn workspace_body(&mut self, ui: &mut Ui, e: &mut Editor, id: u64, review: bool) {
        let index = self.state.current;
        let has_run = self.state.projects[index].team_view(e.room).is_some();
        match e.tab {
            Tab::People => self.people_page(ui, e, id),
            Tab::Messages if e.room.is_some() => self.messages_page(ui, e, id),
            Tab::Messages => self.project_conversation(ui, e, id),
            Tab::Board if e.room.is_none() => self.project_board(ui, e),
            Tab::Chat if e.room.is_none() => self.project_conversation(ui, e, id),
            Tab::Board => self.room_board(ui, e, id),
            Tab::History => self.round_history(ui, e),
            Tab::Chat if review => self.review_round(ui, e, id),
            Tab::Chat => self.chat_timeline(ui, e, id),
            Tab::Flow | Tab::Activity if review => {
                if ui.button("Revisar distribuição na conversa").clicked() {
                    e.tab = Tab::Chat;
                }
                ui.weak("Plano proposto. A rodada ainda não foi iniciada.");
                if e.tab == Tab::Flow
                    && let Some(Pending::Review(plan)) = self.teams.pending.get_mut(&id)
                {
                    roles(ui, &plan.launch.team, &mut plan.selected);
                }
            }
            Tab::Flow if has_run => self.room_receipt(ui, e),
            Tab::Activity if has_run => self.team_activity(ui, e),
            Tab::Activity => {
                ui.weak("As operações dos agentes aparecem aqui quando a rodada começa.");
            }
            Tab::Flow => {
                let team = &self.room_data(index, id).unwrap().team;
                let selected = e.focus_step.get_or_insert(0);
                *selected = (*selected).min(team.steps.len().saturating_sub(1));
                roles(ui, team, selected);
            }
        }
    }

    fn review_round(&mut self, ui: &mut Ui, e: &mut Editor, id: u64) {
        let Some(Pending::Review(mut preview)) = self.teams.pending.remove(&id) else {
            return;
        };
        let verdicts = |team: &Template| team.steps.iter().filter(|s| s.requires_verdict).count();
        let before_review = verdicts(&preview.launch.team);
        if review::options(
            ui,
            &mut preview.launch,
            &self.state.projects[self.state.current],
            Some(&mut preview.selected),
            &self.memory,
            &mut e.fields,
        ) {
            self.teams.efficiency.open_limits(
                self.state.team_limits,
                &preview.launch.team.steps,
                None,
            );
        }
        // The review panel can toggle the verdict for one stage per frame.
        if before_review != verdicts(&preview.launch.team) {
            let updated = self.consultation_options(self.state.current, id, &preview.launch.team);
            preview.launch.consultations.refresh(updated);
        }
        let quota_status = self.check_profiles(&preview.launch).and_then(|()| {
            preview
                .launch
                .check_machines(&self.state.projects[self.state.current])
        });
        if let Err(reason) = &quota_status {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        }
        let launch = &mut preview.launch;
        launch
            .parallel
            .show(ui, &launch.team, &launch.folder, &self.store.root);
        let team = &launch.team;
        ui.horizontal_wrapped(|ui| {
            let title = if launch.first_orchestrator().is_some() {
                "Revisar pedido"
            } else if team.runs_skill() && launch.continuity.task(0).is_some() {
                "Revisar resposta"
            } else {
                "Revisar rodada"
            };
            ui.label(RichText::new(title).font(style::title_font(20.)));
            ui.weak(format!(
                "{} de {}",
                team.steps.len(),
                self.room_data(self.state.current, id)
                    .unwrap()
                    .team
                    .steps
                    .len()
            ));
        });
        ui.label(&launch.goal);
        ui.weak(launch.folder.display());
        ui.add_space(7.);
        roles(ui, team, &mut preview.selected);
        let step = &team.steps[preview.selected];
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.strong(&step.role);
                ui.weak(executor(step, &launch.profiles[preview.selected]));
                if step.requires_verdict {
                    ui.strong("Exige parecer");
                }
                if step.requires_approval {
                    ui.colored_label(ui.visuals().warn_fg_color, "Exige liberação");
                }
            });
            if step.omit_dependency_results {
                ui.weak("Revisão independente, sem respostas das dependências.");
            }
            let instruction =
                if let Some((base, task)) = step.instruction.rsplit_once(routing::ASSIGNMENT) {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong("Tarefa da rodada");
                        ui.add(egui::Label::new(task).wrap().selectable(true));
                    });
                    base
                } else {
                    &step.instruction
                };
            egui::ScrollArea::vertical()
                .id_salt(("round-instruction", id, preview.selected))
                .max_height(95.)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(instruction).wrap().selectable(true));
                });
        });
        ui.add_space(7.);
        if team
            .steps
            .iter()
            .any(|s| !s.after.is_empty() && !s.omit_dependency_results)
        {
            ui.checkbox(
                &mut preview.share,
                "Compartilhar respostas com dependentes diretos",
            )
            .on_hover_text("Até 3 KiB por resposta, exceto para a revisão independente.");
        }
        let coordinator = self.coordinator(self.state.current, id).ok();
        if team.runs_skill() {
            ui.weak("Use Abrir orquestrador para acompanhar os scripts, as aprovações e os subagentes da CLI.");
        } else {
            ui.add_enabled_ui(coordinator.is_some(), |ui| {
                ui.checkbox(&mut preview.summarize, "Enviar resultados ao orquestrador para uma síntese")
                    .on_hover_text("Um turno adicional com até 2 KiB de cada resposta, se todas as etapas forem concluídas.");
            });
        }
        if let Some(task) = launch.first_orchestrator() {
            ui.weak(format!(
                "O orquestrador vai responder nesta conversa (#{task})."
            ));
        } else {
            launch.continuity.review(ui, &launch.team, &launch.parallel);
        }
        round_consultations(ui, id, launch);
        launch.execution_notice(ui);
        let trust = launch.needs_folder_trust(self)
            || (preview.summarize
                && coordinator.is_some_and(|a| a.family == "claude")
                && !self.claude_trusted.contains(&launch.folder));
        if trust {
            ui.label(claude_trust::DESCRIPTION);
            launch.explain_trust(ui, self);
        }
        let (start, cancel) = ui
            .horizontal_wrapped(|ui| {
                (
                    style::primary(
                        ui,
                        match (
                            trust,
                            launch.team.runs_skill() && launch.continuity.task(0).is_some(),
                        ) {
                            (true, true) => "Confiar e continuar",
                            (false, true) => "Continuar conversa",
                            (true, false) => "Confiar e iniciar rodada",
                            (false, false) => "Iniciar rodada",
                        },
                        self.scan.is_none()
                            && !e.fields.pending()
                            && quota_status.is_ok()
                            && launch.parallel.ready().is_ok(),
                    )
                    .clicked(),
                    ui.add_enabled(
                        !launch.parallel.creating(),
                        egui::Button::new("Descartar plano"),
                    )
                    .clicked(),
                )
            })
            .inner;
        if cancel {
            e.error = self
                .discard_round(self.state.current, id, &preview, false)
                .err();
            if e.error.is_none() {
                return;
            }
        } else if start {
            match self.begin_round(self.state.current, id, &mut preview, trust) {
                Ok(()) => {
                    e.error = None;
                    e.focus_step = None;
                    ui.ctx().request_repaint();
                    return;
                }
                Err(error) => e.error = Some(error),
            }
        }
        self.teams.pending.insert(id, Pending::Review(preview));
    }

    fn chat_timeline(&mut self, ui: &mut Ui, e: &mut Editor, id: u64) {
        use timeline::{Author, Entry};
        let index = self.state.current;
        let room = self.room_data(index, id).unwrap();
        if let Some(run) = &room.run {
            let (label, state) = crate::team::history::status(&run.steps);
            let light = !ui.visuals().dark_mode;
            let stroke = style::line(light).lerp_to_gamma(style::accent(light), 0.25);
            egui::Frame::new()
                .fill(style::surface(light).lerp_to_gamma(style::accent(light), 0.08))
                .stroke((1., stroke))
                .inner_margin(egui::Margin::symmetric(12, 9))
                .corner_radius(9)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.strong("Rodada atual");
                        ui.colored_label(state_color(ui, state), label);
                        if ui.small_button("Ver fluxo").clicked() {
                            e.tab = Tab::Flow;
                        }
                    });
                    ui.add(egui::Label::new(excerpt(&run.goal, 230)).wrap())
                        .on_hover_text(&run.goal);
                });
            ui.add_space(6.);
        }
        let native = room.team.runs_skill();
        let mut entries = room
            .posts
            .iter()
            .map(|p| Entry {
                attachments: vec![],
                author: match p.speaker {
                    Speaker::User => Author::User,
                    Speaker::Coordinator => Author::Coordinator,
                    Speaker::Member if native => Author::Coordinator,
                    Speaker::Member => Author::Member,
                    Speaker::Notice => Author::Notice,
                },
                name: if native && p.speaker == Speaker::Member {
                    "Orquestrador".into()
                } else {
                    p.name.clone()
                },
                text: crate::ui::teams::visible_post(&self.state.projects[index], p).into_owned(),
                task: p.task,
                state: p.state,
                time: p.time,
            })
            .collect::<Vec<_>>();
        let mut gate = false;
        let mut pending = false;
        let mut partial = false;
        if let Some(run) = room.run.as_ref().filter(|r| r.active()) {
            for step in &run.steps {
                if !step.state.pending() && step.state != State::Running {
                    continue;
                }
                if step.state == State::AwaitingVerdict {
                    gate |= !acceptance::checking(step);
                    pending |= step.can_cancel();
                    continue;
                }
                gate |= step.state == State::AwaitingApproval;
                pending |= step.state.pending();
                let chat = step.task.and_then(|task| self.chats.get(&task));
                let text = if let Some(detail) = chat.and_then(|c| c.approval_description()) {
                    format!("Aguardando sua decisão na conversa do agente. {detail}")
                } else if let Some(c) = chat {
                    let preview = c.team_preview();
                    partial |= !preview.is_empty();
                    preview
                } else if step.state == State::AwaitingApproval {
                    "Abra Fluxo para conferir as dependências e liberar a etapa.".to_owned()
                } else {
                    dependencies(&step.after)
                };
                entries.push(Entry {
                    attachments: vec![],
                    author: if native {
                        Author::Coordinator
                    } else {
                        Author::Member
                    },
                    name: step.active_helper().map_or_else(
                        || {
                            if native {
                                "Orquestrador".into()
                            } else {
                                step.role.clone()
                            }
                        },
                        |h| format!("{} · Apoio a {}", h.role, step.role),
                    ),
                    text,
                    task: step.task,
                    state: Some(step.state),
                    time: None,
                });
            }
        }
        let agent = if native {
            self.catalog
                .agents
                .iter()
                .find(|a| a.id == room.team.steps[0].agent)
        } else {
            self.coordinator(index, id).ok()
        }
        .cloned();
        let caption = agent
            .as_ref()
            .map_or_else(|| "Orquestrador indisponível".into(), Agent::caption);
        let untrusted = agent
            .as_ref()
            .filter(|a| !native && a.family == "claude")
            .and_then(|_| self.coordinator_folder(index, id).ok())
            .filter(|folder| !self.claude_trusted.contains(folder));
        let trust = untrusted.is_some();
        let chat = self.chats.get(&id);
        let busy = room.pending
            || room.run.as_ref().is_some_and(Run::active)
            || chat.is_some_and(|c| c.busy);
        let asking = matches!(self.teams.pending.get(&id), Some(Pending::Asking { .. }));
        if asking {
            let msg = if chat.and_then(|c| c.approval_description()).is_some() {
                "Abra a conversa do orquestrador para responder à solicitação da CLI."
            } else if matches!(
                self.teams.pending.get(&id),
                Some(Pending::Asking { summary: true, .. })
            ) {
                "Preparando a síntese…"
            } else {
                "Analisando o pedido…"
            };
            entries.push(Entry {
                attachments: vec![],
                author: Author::Coordinator,
                name: "Orquestrador".into(),
                text: msg.into(),
                task: Some(id),
                state: Some(State::Running),
                time: None,
            });
        }
        let compact = ui.available_width() < 700.;
        let reserve = if ui.available_width() < 440. {
            155.
        } else {
            124.
        } + if e.error.is_some() { 42. } else { 0. }
            + if trust { 50. } else { 0. };
        let closed = self.state.projects[index].sessions[&id].team_finished();
        let reserve = if closed { 0. } else { reserve };
        let height = (ui.available_height() - reserve).max(148.);
        if let Some(action) = timeline::show(
            ui,
            id,
            &entries,
            height,
            &mut e.workspace.markdown,
            timeline::View::Paginated,
        ) {
            action.apply(self, ui.ctx());
            return;
        }
        if closed {
            return;
        }
        if partial {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(400));
        }
        ui.add_space(6.);
        let mut submit = false;
        let mut cancel = false;
        let mut stop = false;
        let mut grant = false;
        let mut changed = false;
        let mut paste = false;
        let room = self.state.projects[index]
            .sessions
            .get_mut(&id)
            .unwrap()
            .team_chat
            .as_mut()
            .unwrap();
        let input = self
            .chats
            .entry(id)
            .or_default()
            .room_input
            .get_or_insert_default();
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let hint = if !native {
                "Escreva ao orquestrador ou use @ para escolher um papel…"
            } else if room.run.is_some() {
                "Continue a conversa…"
            } else {
                "Escreva ao orquestrador…"
            };
            let edit = input.room_edit(ui, id, &mut room.draft, hint, &mut paste);
            if e.focus_chat {
                edit.request_focus();
                e.focus_chat = false;
            }
            changed = edit.changed();
            let shortcut = edit.has_focus() && !busy && ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
            ui.add_space(4.);
            ui.horizontal_wrapped(|ui| {
                let mut mention = None;
                let to_orchestrator = coordinator_selected(room);
                let destination = if to_orchestrator { "@  Orquestrador" } else { "@  Destinatário" };
                egui::ComboBox::from_id_salt(("team-address", id)).selected_text(destination).width(146.).show_ui(ui, |ui| {
                    if ui.selectable_label(to_orchestrator, "Orquestrador").clicked() {
                        mention = Some(String::new());
                    }
                    if ui.selectable_label(false, "@todos").clicked() {
                        mention = Some("@todos ".into());
                    }
                    for (i, step) in room.team.steps.iter().enumerate() {
                        if ui.selectable_label(false, format!("@{}  ·  {}", i + 1, step.role)).clicked() {
                            let tag = format!("@{} ", step.role);
                            let unambiguous = matches!(routing::address(&room.team,&format!("{tag}teste")),Ok((Target::Member(n),_)) if n==i);
                            mention = Some(if unambiguous { tag } else { format!("@{} ", i + 1) });
                        }
                    }
                });
                if let Some(prefix) = mention {
                    room.draft = address_draft(room, &prefix);
                    // The next paste belongs after the updated mention, even on an empty draft.
                    if let Some(mut state) = TextEdit::load_state(ui.ctx(), edit.id) {
                        use egui::text::{CCursor, CCursorRange};
                        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(room.draft.chars().count()))));
                        state.store(ui.ctx(), edit.id);
                    }
                    e.focus_chat = true;
                    changed = true;
                }
                if busy {
                    if pending {
                        cancel = ui.button("Cancelar pendentes").clicked();
                    }
                    if asking {
                        stop = ui.button("Interromper").clicked();
                    }
                    if !asking && style::primary(ui, if gate { "Decidir no fluxo" } else { "Acompanhar" }, true).clicked() {
                        e.tab = if gate { Tab::Flow } else { Tab::Activity };
                        e.focus_step = None;
                    }
                } else {
                    let target = routing::address(&room.team, &room.draft).ok().map(|(target, _)| target);
                    let direct = native || matches!(target, Some(Target::Member(_) | Target::Everyone));
                    let label = match target {
                        Some(Target::Member(i)) => room.team.steps[i].role.clone(),
                        Some(Target::Everyone) => "Equipe inteira".into(),
                        None if room.draft.trim_start().starts_with('@') => "Confira o destinatário e o pedido".into(),
                        _ => caption,
                    };
                    if !compact {
                        ui.weak(crate::chat::excerpt(&label, 42));
                    }
                    let title = if native && room.run.is_some() {
                        "Revisar resposta"
                    } else if native && to_orchestrator {
                        "Revisar pedido"
                    } else if direct {
                        "Revisar rodada"
                    } else if trust {
                        "Confiar e enviar"
                    } else {
                        "Enviar"
                    };
                    let enabled = !input.importing() && !paste && !room.draft.trim().is_empty() && (direct || agent.is_some());

                    grant = trust && !direct;
                    let tip = if grant { "Confirme a pasta para enviar" } else { "Ctrl+Enter" };
                    submit = style::primary(ui, title, enabled).on_hover_text(tip).clicked() || (enabled && shortcut && !grant);
                }
                paste |= input.room_button(ui);
            });
            if grant && let Some(folder) = &untrusted {
                ui.weak(folder.display());
                ui.weak(claude_trust::DESCRIPTION);
            }
        });
        if changed {
            self.dirty = true;
            e.error = None;
        }
        if paste {
            input.paste_room_text(id, &mut self.clipboard, &self.store.root, ui.ctx());
            e.focus_chat = true;
            return;
        }
        if stop {
            self.act(crate::ui::pane::Action::CancelChat(id), ui.ctx());
        }
        if cancel {
            if let Some(run) = self.room_data_mut(index, id).and_then(|r| r.run.as_mut()) {
                run.cancel_waiting();
            }
            self.dirty = true;
            ui.ctx().request_repaint();
        }
        if submit {
            if grant
                && routing::address(
                    &self.room_data(index, id).unwrap().team,
                    &self.room_data(index, id).unwrap().draft,
                )
                .is_ok()
                && let Some(folder) = untrusted
            {
                if self.coordinator_folder(index, id).as_ref().ok() != Some(&folder) {
                    e.error = Some(claude_trust::CHANGED.into());
                    return;
                }
                self.claude_trusted.insert(folder);
            }
            e.error = self.chat_request(ui.ctx(), id).err();
            e.focus_step = None;
        }
    }
}

fn round_consultations(ui: &mut Ui, id: u64, launch: &mut Launch) {
    let helpers = &mut launch.consultations.helpers;
    if helpers.is_empty() {
        return;
    }
    let selected = helpers.iter().filter(|helper| helper.enabled).count();
    let state = match selected {
        0 => "Desativado".into(),
        1 => "1 papel selecionado".into(),
        count => format!("{count} papéis selecionados"),
    };
    egui::CollapsingHeader::new(format!("Apoio durante a rodada · {state}"))
        .id_salt(("round-consultations", id))
        .show(ui, |ui| {
            ui.label("Cada etapa elegível pode pedir apoio a um dos papéis selecionados. O limite é de um pedido por agente e até dois níveis de apoio.");
            ui.weak("O apoio pode consumir cota e usa as permissões do próprio perfil na pasta de quem fez o pedido. A resposta volta automaticamente ao solicitante.");
            ui.add_space(4.);
            for helper in helpers {
                ui.push_id(helper.member, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(
                            &mut helper.enabled,
                            format!("{} · {}", helper.step.role, helper.profile.caption()),
                        );
                        ui.menu_button("Instruções e modelo", |ui| {
                            ui.set_max_width(365.);
                            ui.strong(&helper.step.role);
                            ui.weak(executor(&helper.step, &helper.profile));
                            egui::ScrollArea::vertical()
                                .max_height(200.)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(&helper.step.instruction)
                                            .wrap()
                                            .selectable(true),
                                    );
                                });
                        });
                    });
                });
            }
        });
}

fn coordinator_selected(room: &Room) -> bool {
    !room.draft.trim_start().starts_with('@')
        || match routing::address(&room.team, &room.draft) {
            Ok((Target::Coordinator, _)) => true,
            Ok((Target::Member(0), _)) => room.team.runs_skill(),
            _ => false,
        }
}

fn address_draft(room: &Room, prefix: &str) -> String {
    let text = room.draft.trim_start();
    let body = routing::address(&room.team, text)
        .map(|(_, body)| body)
        .unwrap_or_else(|_| {
            let tag = text.trim_end();
            if tag == "@"
                || matches!(routing::address(&room.team, &format!("{tag} teste")),
            Ok((_, body)) if body == "teste")
            {
                String::new()
            } else {
                text.to_owned()
            }
        });
    format!("{prefix}{body}")
}

fn roles(ui: &mut Ui, team: &Template, selected: &mut usize) {
    if ui.available_width() >= 690. && team.steps.len() > 1 {
        execution::preview(ui, team, selected);
    } else {
        ui.horizontal_wrapped(|ui| {
            for (i, s) in team.steps.iter().enumerate() {
                ui.selectable_value(selected, i, format!("{}  {}", i + 1, s.role))
                    .on_hover_text(dependencies(&s.after));
            }
        });
    }
}
