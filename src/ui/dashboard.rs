//! Workspace overview, reports and pinned task activity.
mod mosaic;

use super::{
    App,
    conversation::Conversation,
    persistence, style,
    task_list::{Group, Pending, TaskStatus},
};
use crate::{agents::Catalog, persistent::Key, session::Session, workspace::Project};
use eframe::egui::{self, Align, Color32, Layout, RichText, Ui};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

#[derive(Default)]
pub(super) struct Dashboard {
    tab: Tab,
    project: Option<usize>,
    filter: Filter,
    more: usize,
    mosaic_picker: Option<mosaic::Picker>,
}

#[derive(Clone, Copy, Default, Hash, PartialEq, Eq)]
enum Tab {
    #[default]
    Overview,
    Reports,
    Mosaic,
    Schedules,
    Diagnostics,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Attention(Pending),
    State(Group),
}

const ATTENTION: [Pending; 3] = [Pending::Decision, Pending::Failure, Pending::Review];
const PAGE_SIZE: usize = 12;

impl Filter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "Todos os estados",
            Self::Attention(kind) => attention_label(kind),
            Self::State(group) => group.title(),
        }
    }

    fn matches(self, task: &Activity<'_>) -> bool {
        match self {
            Self::All => true,
            Self::Attention(kind) => task.pending == Some(kind),
            Self::State(group) => task.status.group == group,
        }
    }
}

fn attention_label(pending: Pending) -> &'static str {
    match pending {
        Pending::Decision => "Sua decisão",
        Pending::Failure => "Falhas",
        Pending::Review => "Para revisar",
    }
}

fn attention_color(ui: &Ui, pending: Pending) -> Color32 {
    match pending {
        Pending::Decision => ui.visuals().warn_fg_color,
        Pending::Failure => ui.visuals().error_fg_color,
        Pending::Review if ui.visuals().dark_mode => Color32::from_rgb(123, 214, 175),
        Pending::Review => Color32::from_rgb(21, 105, 76),
    }
}

struct Activity<'a> {
    id: u64,
    name: &'a str,
    profile: &'a str,
    agent: &'a str,
    project: usize,
    status: TaskStatus,
    pending: Option<Pending>,
    last_message: Option<i64>,
}

impl Activity<'_> {
    fn order_page(tasks: &mut [Self], limit: usize) {
        // Keep the full count for “Mostrar mais”, but sort only displayed rows.
        let page = if limit < tasks.len() {
            tasks.select_nth_unstable_by_key(limit, Self::priority).0
        } else {
            tasks
        };
        page.sort_unstable_by_key(Self::priority);
    }

    fn priority(&self) -> (u8, Reverse<Option<i64>>, Reverse<u64>) {
        let priority = match (self.pending, self.status.group) {
            (Some(Pending::Decision), _) => 0,
            (Some(Pending::Failure), _) => 1,
            (Some(Pending::Review), _) => 2,
            (None, Group::Decision | Group::Running) => 3,
            (None, Group::Open) => 4,
            (None, Group::Finished) => 5,
        };
        (priority, Reverse(self.last_message), Reverse(self.id))
    }
}

#[derive(Default)]
struct Summary<'a> {
    projects: usize,
    running_projects: usize,
    running_tasks: usize,
    active_profiles: HashSet<&'a str>,
    terminals: Terminals<'a>,
}

#[derive(Default)]
struct Terminals<'a> {
    local: usize,
    persistent: HashSet<&'a Key>,
    attached: HashSet<&'a Key>,
}

impl<'a> Terminals<'a> {
    fn observe(&mut self, key: Option<&'a Key>, connected: bool, live_tmux: bool) {
        match key {
            Some(key) if connected || live_tmux => {
                self.persistent.insert(key);
                if connected {
                    self.attached.insert(key);
                }
            }
            None if connected => self.local += 1,
            _ => {}
        }
    }

    fn active(&self) -> usize {
        self.local + self.persistent.len()
    }

    fn disconnected(&self) -> usize {
        self.persistent.len() - self.attached.len()
    }
}

impl App {
    pub(super) fn open_diagnostics(&mut self) {
        self.dashboard.tab = Tab::Diagnostics;
        self.page = super::Page::Dashboard;
        self.compact_nav = false;
    }

    pub(super) fn dashboard_page(&mut self, ui: &mut Ui) {
        style::page_column(ui, 1152., |ui| {
            ui.label(RichText::new("Painel").font(style::title_font(24.)));
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.dashboard.tab, Tab::Overview, "Visão geral");
                ui.selectable_value(&mut self.dashboard.tab, Tab::Reports, "Relatórios");
                ui.selectable_value(&mut self.dashboard.tab, Tab::Mosaic, "Mosaico");
                let pending = self.pending_schedules();
                let label = if pending == 0 {
                    "Agendamentos".into()
                } else {
                    format!("Agendamentos ({pending})")
                };
                ui.selectable_value(&mut self.dashboard.tab, Tab::Schedules, label);
                ui.selectable_value(&mut self.dashboard.tab, Tab::Diagnostics, "Diagnóstico");
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt(("dashboard", self.dashboard.tab))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(6.);
                    match self.dashboard.tab {
                        Tab::Overview => self.dashboard_overview(ui),
                        Tab::Reports => self.reports_page(ui),
                        Tab::Mosaic => self.dashboard_mosaic(ui),
                        Tab::Schedules => self.schedules_page(ui),
                        Tab::Diagnostics => self.diagnostics_page(ui),
                    }
                    ui.add_space(16.);
                });
        });
    }

    fn dashboard_overview(&mut self, ui: &mut Ui) {
        let projects = &self.state.projects;
        self.dashboard.filters(ui, projects);
        let project_filter = self.dashboard.project;
        let (summary, mut tasks) = snapshot(
            projects,
            project_filter,
            &self.chats,
            &self.sessions,
            &self.persistence,
        );
        let names = projects.iter().map(Project::name).collect::<Vec<_>>();

        let standalone = project_filter.is_some_and(|index| projects[index].standalone);
        summary.cards(
            ui,
            tasks.len(),
            standalone,
            &self.catalog,
            self.scan.is_some(),
        );
        ui.add_space(12.);

        section_title(ui, "Precisa de atenção");
        let mut filter = self.dashboard.filter;
        ui.horizontal_wrapped(|ui| {
            for kind in ATTENTION {
                let count = tasks
                    .iter()
                    .filter(|task| task.pending == Some(kind))
                    .count();
                let target = Filter::Attention(kind);
                let selected = filter == target;
                let text = RichText::new(format!("{}  {count}", attention_label(kind)));
                let text = if count == 0 && !selected {
                    text.weak()
                } else {
                    let color = attention_color(ui, kind);
                    text.color(if selected {
                        style::code_ink(color, !ui.visuals().dark_mode)
                    } else {
                        color
                    })
                    .strong()
                };
                if ui.selectable_label(selected, text).clicked() {
                    filter = if selected { Filter::All } else { target };
                }
            }
        });
        ui.add_space(10.);
        if filter != self.dashboard.filter {
            self.dashboard.filter = filter;
            self.dashboard.more = 0;
        }

        section_title(ui, "Atividades prioritárias");
        let mut selected = None;
        let mut show_more = false;
        let limit = self.dashboard.more.saturating_add(PAGE_SIZE);
        tasks.retain(|task| filter.matches(task));
        Activity::order_page(&mut tasks, limit);
        if tasks.is_empty() {
            ui.weak(if projects.is_empty() {
                "As tarefas aparecem aqui assim que forem criadas."
            } else {
                "Nenhuma tarefa para os filtros selecionados."
            });
        } else {
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (index, task) in tasks.iter().take(limit).enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    if ui
                        .push_id(task.id, |ui| activity_row(ui, task, &names[task.project]))
                        .inner
                    {
                        selected = Some(task.id);
                    }
                }
            });
            let remaining = tasks.len().saturating_sub(limit).min(PAGE_SIZE);
            if remaining > 0 {
                let label = if remaining == 1 {
                    "Mostrar mais 1 tarefa".to_owned()
                } else {
                    format!("Mostrar mais {remaining} tarefas")
                };
                show_more = ui.button(label).clicked();
            }
        }
        if show_more {
            self.dashboard.more = self.dashboard.more.saturating_add(PAGE_SIZE);
        }
        if let Some(id) = selected {
            self.open_inbox_task(id);
        }
    }
}

fn snapshot<'a>(
    projects: &'a [Project],
    project_filter: Option<usize>,
    chats: &HashMap<u64, Conversation>,
    sessions: &HashMap<u64, Session>,
    persistence: &persistence::Terminals,
) -> (Summary<'a>, Vec<Activity<'a>>) {
    let mut summary = Summary::default();
    let mut tasks = Vec::new();
    for (index, project) in projects.iter().enumerate() {
        if project_filter.is_some_and(|selected| selected != index) {
            continue;
        }
        summary.projects += usize::from(!project.standalone);
        let mut active = false;
        for (&id, meta) in &project.sessions {
            let chat = chats.get(&id);
            let status = TaskStatus::observe(id, meta, chat, sessions, persistence);
            let running = status.group == Group::Running;
            summary.running_tasks += usize::from(running);
            active |= running;
            if let Some(history) = &meta.chat
                && chat.is_some_and(|chat| {
                    chat.busy || chat.has_active_child() || chat.approval_description().is_some()
                })
            {
                summary.active_profiles.insert(&history.agent);
            }
            for (run, agent) in meta.runs(id) {
                let connected = sessions
                    .get(&run)
                    .is_some_and(|session| session.status().running());
                let key = meta.persistent.get(&run);
                let live_tmux = key.is_some_and(|key| persistence.pid(key).is_some());
                summary.terminals.observe(key, connected, live_tmux);
                if (connected || live_tmux) && !agent.agent.starts_with("clodagy:") {
                    summary.active_profiles.insert(&agent.agent);
                }
            }
            tasks.push(Activity {
                id,
                name: &meta.name,
                profile: status.profile(id, meta),
                agent: meta
                    .chat
                    .as_ref()
                    .map_or(&meta.active_run(id).1.agent, |h| &h.agent),
                project: index,
                status,
                pending: status.pending(meta.needs_review),
                last_message: meta
                    .chat
                    .as_ref()
                    .and_then(|history| history.messages.iter().rev().find_map(|msg| msg.sent_at)),
            });
        }
        summary.running_projects += usize::from(active && !project.standalone);
    }
    (summary, tasks)
}

impl Dashboard {
    fn filters(&mut self, ui: &mut Ui, projects: &[Project]) {
        if self.project.is_some_and(|index| index >= projects.len()) {
            self.project = None;
        }
        let previous = (self.project, self.filter);
        let available = ui.available_width();
        let compact = available < 490.;
        let stack = available < 220.;
        let width = if stack {
            available.min(210.)
        } else if compact {
            ((available - 12.) / 2.).min(210.)
        } else {
            210.
        };
        let controls = |ui: &mut Ui| {
            ui.spacing_mut().interact_size.y = 29.;
            style::project_filter(ui, "dashboard-project", width, projects, &mut self.project)
                .on_hover_text("Filtrar o painel por projeto");
            egui::ComboBox::from_id_salt("dashboard-state")
                .selected_text(self.filter.label())
                .width(if compact { width } else { 170. })
                .truncate()
                .show_ui(ui, |ui| {
                    let filters = [Filter::All]
                        .into_iter()
                        .chain(ATTENTION.map(Filter::Attention))
                        .chain([Group::Running, Group::Open, Group::Finished].map(Filter::State));
                    for filter in filters {
                        ui.selectable_value(&mut self.filter, filter, filter.label());
                    }
                })
                .response
                .on_hover_text("Filtrar as atividades por estado da tarefa");
        };
        if stack {
            ui.vertical(controls);
        } else {
            ui.horizontal(controls);
        }
        ui.add_space(8.);
        if previous != (self.project, self.filter) {
            self.more = 0;
        }
    }
}

impl Summary<'_> {
    fn cards(
        &self,
        ui: &mut Ui,
        tasks: usize,
        standalone: bool,
        catalog: &Catalog,
        scanning: bool,
    ) {
        let ready = catalog.agents.iter().filter(|agent| agent.ready).count();
        let cards = [
            (
                style::Icon::Folder,
                "Projetos",
                self.projects,
                if standalone {
                    "Conversas sem projeto".to_owned()
                } else {
                    format!("{} em atividade", self.running_projects)
                },
                "Projetos registrados no recorte selecionado. A atividade indica pelo menos uma tarefa em execução.",
            ),
            (
                style::Icon::Check,
                "Tarefas",
                tasks,
                format!("{} em execução", self.running_tasks),
                "Todas as tarefas no recorte de projetos, incluindo as finalizadas e as subtarefas.",
            ),
            (
                style::Icon::Subagents,
                "Agentes ativos",
                self.active_profiles.len(),
                if scanning && catalog.agents.is_empty() {
                    "Verificando perfis locais…".to_owned()
                } else if ready == 1 {
                    "1 perfil local disponível".into()
                } else {
                    format!("{ready} perfis locais disponíveis")
                },
                "Cada perfil com conversa, subagente ou terminal em atividade conta uma vez. A disponibilidade de perfis locais vale para todo o aplicativo.",
            ),
            (
                style::Icon::Agents,
                "Terminais ativos",
                self.terminals.active(),
                match self.terminals.disconnected() {
                    1 => "1 desconectado".into(),
                    n => format!("{n} desconectados"),
                },
                "Terminais ativos vinculados a tarefas, incluindo sessões persistentes tmux desconectadas.",
            ),
        ];
        let columns = if ui.available_width() >= 800. {
            4
        } else if ui.available_width() >= 380. {
            2
        } else {
            1
        };
        for (index, row) in cards.chunks(columns).enumerate() {
            if index > 0 {
                ui.add_space(7.);
            }
            ui.columns(columns, |uis| {
                for (ui, (icon, label, count, detail, help)) in uis.iter_mut().zip(row) {
                    style::settings_card(ui)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 2.;
                            let icon_pos =
                                ui.available_rect_before_wrap().right_top() + egui::vec2(-9., 9.);
                            style::draw_icon(
                                ui.painter(),
                                icon_pos,
                                *icon,
                                style::accent(!ui.visuals().dark_mode),
                            );
                            ui.label(RichText::new(*label).strong());
                            ui.label(RichText::new(count.to_string()).font(style::title_font(27.)));
                            ui.add(
                                egui::Label::new(RichText::new(detail).small().weak()).truncate(),
                            )
                            .on_hover_text(detail);
                        })
                        .response
                        .on_hover_text(*help);
                }
            });
        }
    }
}

fn section_title(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).font(style::title_font(17.)));
    ui.add_space(3.);
}

fn activity_row(ui: &mut Ui, task: &Activity<'_>, project: &str) -> bool {
    let compact = ui.available_width() < 640.;
    let (status, color) = match task.pending {
        Some(Pending::Failure) if task.status.group == Group::Running => {
            ("Falha · Em execução", attention_color(ui, Pending::Failure))
        }
        Some(Pending::Review) if task.status.group == Group::Running => (
            "Para revisar · Em execução",
            attention_color(ui, Pending::Review),
        ),
        Some(Pending::Review) => ("Para revisar", attention_color(ui, Pending::Review)),
        Some(kind) => (task.status.label, attention_color(ui, kind)),
        None if task.status.group == Group::Running => {
            (task.status.label, style::accent(!ui.visuals().dark_mode))
        }
        None => (task.status.label, ui.visuals().weak_text_color()),
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = if compact { 60. } else { 42. };
        let (icon, _) = ui.allocate_exact_size(egui::Vec2::splat(21.), egui::Sense::hover());
        let width = (ui.available_width() - if compact { 66. } else { 320. }).max(60.);
        ui.allocate_ui_with_layout(egui::vec2(width, 0.), Layout::top_down(Align::Min), |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 3.;
            ui.add(
                egui::Label::new(RichText::new(task.name).font(style::title_font(15.))).truncate(),
            )
            .on_hover_text(task.name);
            let description = format!("{project}  ·  {}", task.profile);
            ui.add(egui::Label::new(RichText::new(&description).size(13.).weak()).truncate())
                .on_hover_text(description);
            if compact {
                ui.add(egui::Label::new(RichText::new(status).color(color).size(13.)).truncate())
                    .on_hover_text(status);
            }
        });
        if !compact {
            let (dot, _) = ui.allocate_exact_size(egui::Vec2::splat(9.), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 3.5, color);
            ui.allocate_ui_with_layout(
                egui::vec2(174., 22.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_width(174.);
                    ui.add(
                        egui::Label::new(RichText::new(status).size(14.).color(color)).truncate(),
                    )
                    .on_hover_text(status);
                },
            );
        }
        let open = ui
            .with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(style::secondary(if compact {
                    "Abrir"
                } else {
                    "Abrir tarefa"
                }))
                .on_hover_text(format!("Abrir tarefa «{}»", task.name))
            })
            .inner;
        // The first widget is laid out before the title block sets the row height.
        let icon = icon.translate(egui::vec2(0., open.rect.center().y - icon.center().y));
        style::family_icon(ui.painter(), icon, task.agent, !ui.visuals().dark_mode);
        ui.interact(icon, ui.id().with("activity-profile"), egui::Sense::hover())
            .on_hover_text(task.profile);
        open.clicked()
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chat::{History, Outcome},
        workspace::{AgentRun, Meta},
    };

    #[test]
    fn long_project_name_keeps_state_filter_inside_compact_panel() {
        let project = Project::new("projeto-muito-longo-".repeat(12).into());
        let mut dashboard = Dashboard {
            project: Some(0),
            ..Dashboard::default()
        };
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(500., 430.),
            )),
            ..egui::RawInput::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(466.);
                let right = ui.max_rect().right();
                dashboard.filters(ui, std::slice::from_ref(&project));
                assert!(ui.min_rect().right() <= right);
            });
        });
    }

    fn activity(id: u64, pending: Option<Pending>, last_message: Option<i64>) -> Activity<'static> {
        let mut status = TaskStatus::open();
        if pending == Some(Pending::Failure) {
            status.group = Group::Running;
        }
        Activity {
            id,
            name: "Tarefa",
            profile: "Codex CLI",
            agent: "codex",
            project: 0,
            status,
            pending,
            last_message,
        }
    }

    #[test]
    fn expanding_the_page_keeps_the_same_priority_order_as_the_full_list() {
        let mut tasks: Vec<_> = (1..=720)
            .map(|id| {
                let pending = match id % 17 {
                    1 => Some(Pending::Decision),
                    2 => Some(Pending::Failure),
                    3 => Some(Pending::Review),
                    _ => None,
                };
                activity(id, pending, (id % 4 != 0).then_some((id % 7) as i64))
            })
            .collect();
        let mut expected: Vec<_> = tasks.iter().map(Activity::priority).collect();
        expected.sort_unstable();
        for limit in [PAGE_SIZE, PAGE_SIZE * 2, tasks.len(), usize::MAX] {
            Activity::order_page(&mut tasks, limit);
            let page: Vec<_> = tasks.iter().take(limit).map(Activity::priority).collect();
            assert_eq!(page, expected[..limit.min(expected.len())]);
        }
    }

    #[test]
    fn activity_orders_attention_before_other_work_and_keeps_concurrent_states() {
        let mut tasks = [
            activity(5, None, Some(200)),
            activity(6, Some(Pending::Review), Some(199)),
            activity(12, Some(Pending::Failure), Some(180)),
            activity(2, Some(Pending::Failure), Some(181)),
            activity(1, Some(Pending::Decision), None),
        ];
        tasks.sort_unstable_by_key(Activity::priority);
        assert_eq!(tasks.each_ref().map(|task| task.id), [1, 2, 12, 6, 5]);
        assert!(Filter::State(Group::Running).matches(&tasks[1]));
        assert!(Filter::Attention(Pending::Failure).matches(&tasks[1]));
        assert!(!Filter::Attention(Pending::Review).matches(&tasks[1]));
    }

    #[test]
    fn live_persistent_terminals_are_counted_once() {
        let attached = Key::try_from("a".repeat(32)).unwrap();
        let detached = Key::try_from("b".repeat(32)).unwrap();
        let ended = Key::try_from("c".repeat(32)).unwrap();
        let mut terminals = Terminals::default();
        terminals.observe(Some(&attached), true, true);
        terminals.observe(Some(&attached), false, true);
        terminals.observe(Some(&detached), false, true);
        terminals.observe(Some(&ended), false, false);
        terminals.observe(None, true, false);
        terminals.observe(None, false, false);
        assert_eq!(terminals.active(), 3);
        assert_eq!(terminals.disconnected(), 1);
    }

    #[test]
    fn workspace_counts_profiles_once_and_keeps_standalone_and_named_project_tasks_distinct() {
        let mut projects = [
            Project::new("/workspace/proj".into()),
            Project::new("/other/proj".into()),
            Project::new("/storage/conversas".into()),
        ];
        projects[2].standalone = true;
        let task = |outcome, finished| {
            let mut task = Meta::new(
                "Tarefa".into(),
                AgentRun {
                    agent: "codex".into(),
                    tool: "Codex CLI".into(),
                },
            );
            task.chat = Some(History {
                agent: "codex".into(),
                caption: "Codex CLI".into(),
                outcome,
                ..History::default()
            });
            task.finished = finished;
            task
        };
        projects[0].sessions.insert(8, task(None, false));
        projects[0].sessions.insert(9, task(None, false));
        projects[1]
            .sessions
            .insert(10, task(Some(Outcome::Failed), false));
        projects[2]
            .sessions
            .insert(11, task(Some(Outcome::Completed), true));
        let mut chats = HashMap::new();
        for id in [8, 9] {
            let mut chat = Conversation::default();
            chat.busy = true;
            chats.insert(id, chat);
        }
        let sessions = HashMap::new();
        let terminals = persistence::Terminals::default();
        let (summary, tasks) = snapshot(&projects, None, &chats, &sessions, &terminals);
        assert_eq!(summary.projects, 2);
        assert_eq!(summary.running_projects, 1);
        assert_eq!(summary.running_tasks, 2);
        assert_eq!(summary.active_profiles, HashSet::from(["codex"]));
        assert_eq!(tasks.len(), 4);
        assert_eq!(tasks[2].pending, Some(Pending::Failure));
        let (_, tasks) = snapshot(&projects, Some(1), &chats, &sessions, &terminals);
        assert_eq!(tasks.iter().map(|task| task.id).collect::<Vec<_>>(), [10]);
        let (summary, tasks) = snapshot(&projects, Some(2), &chats, &sessions, &terminals);
        assert_eq!(summary.projects, 0);
        assert_eq!(tasks[0].status.group, Group::Finished);
    }
}
