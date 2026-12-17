//! Cross-project attention queue and task switcher. Never decide outside the chat.
use super::{
    App, delegation, style,
    task_list::{self, Pending, TaskStatus},
    teams::{DecisionKind, TeamDecision},
};
use crate::workspace::{Meta, Project};
use eframe::egui::{self, Align, Color32, Key, Layout, RichText, ScrollArea, Ui, vec2};
use std::{
    borrow::Cow,
    cmp::Reverse,
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::mpsc,
    thread,
};

#[derive(Default)]
pub(super) struct Inbox {
    project: Option<PathBuf>,
    filter: QueueFilter,
    newest: bool,
    query: String,
    selection: Option<QueueTarget>,
    team_destination: Option<QueueTarget>,
    search: Option<Search>,
}

#[derive(Default)]
struct Search {
    query: String,
    mode: SearchMode,
    selection: Option<u64>,
    message_selection: Option<MessageTarget>,
    open_when_ready: bool,
    messages: MessageResults,
    focus: bool,
    branches: HashMap<PathBuf, String>,
    lookup: Option<mpsc::Receiver<(PathBuf, String)>>,
}

#[derive(Default, PartialEq, Eq)]
enum SearchMode {
    #[default]
    Tasks,
    Messages,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct MessageTarget {
    task: u64,
    sequence: usize,
}

struct MessageMatch {
    target: MessageTarget,
    project: usize,
    time: Option<i64>,
    excerpt: String,
}

#[derive(Default)]
struct MessageResults {
    query: String,
    revision: u64,
    entries: Vec<MessageMatch>,
    pending: Vec<(usize, u64)>,
}

impl MessageResults {
    fn find(&mut self, query: &str, projects: &[Project]) -> &[MessageMatch] {
        let revision = if query.is_empty() {
            0
        } else {
            // Compare only metadata for idle queries. Message text is scanned
            // when the query changes or a transcript is appended or moved.
            let mut stamp = DefaultHasher::new();
            for (project, p) in projects.iter().enumerate() {
                for (&task, meta) in &p.sessions {
                    if let Some(history) = &meta.chat {
                        (project, task, history.discarded, history.messages.len()).hash(&mut stamp);
                    }
                }
            }
            stamp.finish()
        };
        if self.query != query || self.revision != revision {
            self.query.clear();
            self.query.push_str(query);
            self.revision = revision;
            self.entries.clear();
            self.pending.clear();
            if !query.is_empty() {
                for (project, p) in projects.iter().enumerate() {
                    for (&task, meta) in &p.sessions {
                        if meta.chat.is_some() {
                            self.pending.push((project, task));
                        }
                    }
                }
            }
        }
        // Scan in small batches. No copy of the whole workspace is needed to
        // abandon an old query when the user types the next character.
        if !self.pending.is_empty() {
            let words = query.split_whitespace().collect::<Vec<_>>();
            let started = std::time::Instant::now();
            while let Some((project, task)) = self.pending.pop() {
                let Some(history) = projects
                    .get(project)
                    .and_then(|p| p.sessions.get(&task))
                    .and_then(|meta| meta.chat.as_ref())
                else {
                    continue;
                };
                for (offset, message) in history.messages.iter().enumerate() {
                    let lower = message.text.to_lowercase();
                    let Some(start) = words
                        .iter()
                        .map(|word| lower.find(*word))
                        .try_fold(usize::MAX, |start, found| Some(start.min(found?)))
                    else {
                        continue;
                    };
                    self.entries.push(MessageMatch {
                        target: MessageTarget {
                            task,
                            sequence: history.discarded + offset,
                        },
                        project,
                        time: message.sent_at,
                        excerpt: message_excerpt(&message.text, start),
                    });
                }
                if !self.pending.is_empty()
                    && started.elapsed() >= std::time::Duration::from_millis(4)
                {
                    return &[];
                }
            }
            self.entries.sort_unstable_by_key(|entry| {
                Reverse((entry.time, entry.target.task, entry.target.sequence))
            });
        }
        &self.entries
    }
}

fn message_excerpt(text: &str, normalized_start: usize) -> String {
    // Lowercasing can change the UTF-8 length (for example, İ expands to i + dot).
    let mut normalized_offset = 0;
    let anchor = text
        .char_indices()
        .find_map(|(index, ch)| {
            normalized_offset += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
            (normalized_offset > normalized_start).then_some(index)
        })
        .unwrap_or(0);
    let start = text[..anchor]
        .char_indices()
        .rev()
        .nth(28)
        .map_or(0, |(i, _)| i);
    let end = text[anchor..]
        .char_indices()
        .nth(136)
        .map_or(text.len(), |(i, _)| anchor + i);
    let mut excerpt = String::new();
    if start > 0 {
        excerpt.push('…');
    }
    for word in text[start..end].split_whitespace() {
        if !excerpt.is_empty() {
            excerpt.push(' ');
        }
        excerpt.push_str(word);
    }
    if end < text.len() {
        excerpt.push('…');
    }
    excerpt
}

impl Inbox {
    pub(super) fn open_search(&mut self, ctx: &egui::Context, projects: &[Project]) {
        let mut search = Search {
            focus: true,
            ..Default::default()
        };
        // Query each directory once, in series, outside the render loop. Closing
        // the dialog drops the receiver and stops the remaining lookups.
        let dirs = projects
            .iter()
            .flat_map(|p| p.sessions.values().map(|m| m.directory(&p.dir).to_owned()))
            .collect::<HashSet<_>>();
        if !dirs.is_empty() {
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            thread::spawn(move || {
                for dir in dirs {
                    let branch = crate::git::current_branch(&dir).unwrap_or_default();
                    if tx.send((dir, branch)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
            search.lookup = Some(rx);
        }
        self.search = Some(search);
    }

    pub(super) fn searching(&self) -> bool {
        self.search.is_some()
    }

    pub(super) fn close_search(&mut self) {
        self.search = None;
    }
}

#[derive(Clone, Copy)]
struct Entry {
    project: usize,
    id: u64,
    kind: Pending,
    terminal: Option<u64>,
}

impl Entry {
    fn color(self, ui: &Ui) -> Color32 {
        match self.kind {
            Pending::Decision => ui.visuals().warn_fg_color,
            Pending::Failure => ui.visuals().error_fg_color,
            Pending::Review if ui.visuals().dark_mode => Color32::from_rgb(123, 214, 175),
            Pending::Review => Color32::from_rgb(21, 105, 76),
        }
    }

    fn profile(self, task: &Meta) -> &str {
        self.terminal
            .and_then(|run| task.runs(self.id).find(|(id, _)| *id == run))
            .map(|(_, agent)| agent.tool.as_str())
            .or_else(|| task.chat.as_ref().map(|h| h.caption.as_str()))
            .unwrap_or(&task.original.tool)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum QueueFilter {
    #[default]
    All,
    Status(Pending),
    Teams,
}

impl QueueFilter {
    fn matches(self, entry: &QueueItem) -> bool {
        match self {
            Self::All => true,
            Self::Status(kind) => entry.kind() == kind,
            Self::Teams => matches!(entry, QueueItem::Team(_)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum QueueTarget {
    Task(u64),
    Team {
        project: usize,
        parent: u64,
        room: Option<u64>,
        kind: DecisionKind,
    },
}

enum QueueItem {
    Task(Entry),
    Team(TeamDecision),
}

impl QueueItem {
    fn kind(&self) -> Pending {
        match self {
            Self::Task(entry) => entry.kind,
            Self::Team(_) => Pending::Decision,
        }
    }

    fn project(&self) -> usize {
        match self {
            Self::Task(entry) => entry.project,
            Self::Team(decision) => decision.project,
        }
    }

    fn target(&self) -> QueueTarget {
        match self {
            Self::Task(entry) => QueueTarget::Task(entry.id),
            Self::Team(decision) => QueueTarget::Team {
                project: decision.project,
                parent: decision.parent,
                room: decision.room,
                kind: decision.kind,
            },
        }
    }

    fn order(&self) -> (u64, Option<u64>, Option<i64>, u8, usize) {
        match self {
            Self::Task(entry) => (entry.id, None, None, 0, 0),
            Self::Team(decision) => {
                let (kind, stage) = match decision.kind {
                    DecisionKind::Plan => (1, 0),
                    DecisionKind::Release(stage) => (2, stage),
                    DecisionKind::Verdict(stage) => (3, stage),
                };
                (
                    decision.parent,
                    decision.room,
                    decision.waiting_since,
                    kind,
                    stage,
                )
            }
        }
    }

    fn matches_query(&self, query: &str, project: &Project) -> bool {
        if query.is_empty() {
            return true;
        }
        let name = project.name();
        match self {
            Self::Task(entry) => {
                matches_task(query, &name, entry.id, &project.sessions[&entry.id], None)
            }
            Self::Team(decision) => {
                let task = project
                    .sessions
                    .get(&decision.parent)
                    .map_or("", |task| &task.name);
                let fields = format!(
                    "{name}\n{task}\n{}\n{}\n{}\n{}",
                    decision.name,
                    decision.role,
                    decision.goal,
                    decision_label(decision.kind)
                )
                .to_lowercase();
                query.split_whitespace().all(|word| fields.contains(word))
            }
        }
    }
}

fn sort_entries(entries: &mut [QueueItem], newest: bool) {
    // Task IDs are monotonic, including the parent of a team. A team decision
    // can also be ordered by its waiting time within the same parent and room.
    if newest {
        entries.sort_unstable_by_key(|e| (e.kind(), Reverse(e.order())));
    } else {
        entries.sort_unstable_by_key(|e| (e.kind(), e.order()));
    }
}

fn next_decision_index(entries: &[QueueItem], last: Option<QueueTarget>) -> Option<usize> {
    if entries.is_empty() {
        return None;
    }
    Some(
        last.and_then(|target| entries.iter().position(|item| item.target() == target))
            .map_or(0, |index| (index + 1) % entries.len()),
    )
}

fn decision_label(kind: DecisionKind) -> &'static str {
    match kind {
        DecisionKind::Plan => "Plano assistido",
        DecisionKind::Release(_) => "Liberação de etapa",
        DecisionKind::Verdict(_) => "Parecer de revisão",
    }
}

fn waiting_label(since: Option<i64>, now: Option<i64>) -> Cow<'static, str> {
    let Some(seconds) = now.zip(since).map(|(now, since)| now.saturating_sub(since)) else {
        return "Tempo de espera indisponível".into();
    };
    match seconds {
        ..60 => "Há menos de 1 min".into(),
        60..3_600 => format!("Há {} min", seconds / 60).into(),
        3_600..86_400 => format!("Há {} h", seconds / 3_600).into(),
        _ => format!("Há {} d", seconds / 86_400).into(),
    }
}

fn blocked_label(blocked: usize) -> String {
    match blocked {
        1 => "1 etapa bloqueada".into(),
        _ => format!("{blocked} etapas bloqueadas"),
    }
}

fn matches_task(query: &str, project: &str, id: u64, task: &Meta, branch: Option<&str>) -> bool {
    if query.is_empty() {
        return true;
    }
    let mut fields = format!("{project}\n{}", task.name);
    if let Some(h) = &task.chat {
        fields.push_str(&format!("\n{}\n{}", h.caption, h.agent));
    }
    for (_, run) in task.runs(id) {
        fields.push_str(&format!("\n{}\n{}", run.tool, run.agent));
    }
    if let Some(tree) = &task.worktree {
        fields.push_str(&format!("\n{}", tree.branch));
    }
    if let Some(branch) = branch {
        fields.push('\n');
        fields.push_str(branch);
    }
    let fields = fields.to_lowercase();
    query.split_whitespace().all(|word| fields.contains(word))
}

fn keys(ui: &Ui) -> (isize, bool) {
    ui.input_mut(|input| {
        let mut hit = |key| input.consume_key(egui::Modifiers::NONE, key);
        (
            isize::from(hit(Key::ArrowDown)) - isize::from(hit(Key::ArrowUp)),
            hit(Key::Enter),
        )
    })
}

fn select<T, K: Copy + Eq>(
    entries: &[T],
    id: impl Fn(&T) -> K,
    selected: &mut Option<K>,
    movement: isize,
) -> Option<usize> {
    let index = entries
        .iter()
        .position(|e| Some(id(e)) == *selected)
        .unwrap_or(0)
        .saturating_add_signed(movement)
        .min(entries.len().saturating_sub(1));
    *selected = entries.get(index).map(id);
    selected.map(|_| index)
}

impl App {
    fn pending_entries(&self) -> impl Iterator<Item = Entry> + '_ {
        self.state
            .projects
            .iter()
            .enumerate()
            .flat_map(move |(project, p)| {
                p.sessions.iter().filter_map(move |(&id, task)| {
                    let status = TaskStatus::observe(
                        id,
                        task,
                        self.chats.get(&id),
                        &self.sessions,
                        &self.persistence,
                    );
                    let kind = status.pending(task.needs_review)?;
                    Some(Entry {
                        project,
                        id,
                        kind,
                        terminal: if kind == Pending::Failure {
                            status.failed_terminal
                        } else {
                            None
                        },
                    })
                })
            })
    }

    pub(super) fn pending_counts(&self) -> Vec<usize> {
        let mut counts = vec![0; self.state.projects.len()];
        for entry in self.pending_entries() {
            counts[entry.project] += 1;
        }
        self.count_team_decisions(&mut counts);
        counts
    }

    pub(super) fn open_next_decision(&mut self) -> bool {
        let last = match self.page {
            super::Page::Work => self
                .state
                .projects
                .get(self.state.current)
                .and_then(Project::active)
                .filter(|id| {
                    self.chats
                        .get(id)
                        .is_some_and(|c| !c.terminal && c.approval_description().is_some())
                })
                .map(QueueTarget::Task),
            super::Page::Teams => self.inbox.team_destination.filter(|target| {
                matches!(target, QueueTarget::Team { project, parent, .. }
                    if *project == self.state.current && Some(*parent) == self.focus)
            }),
            _ => None,
        };
        let mut entries = self
            .pending_entries()
            .filter(|e| e.kind == Pending::Decision)
            .map(QueueItem::Task)
            .chain(self.team_decisions().into_iter().map(QueueItem::Team))
            .collect::<Vec<_>>();
        sort_entries(&mut entries, false);
        let Some(index) = next_decision_index(&entries, last) else {
            return false;
        };
        self.open_queue_item(&entries[index]);
        true
    }

    fn open_queue_item(&mut self, entry: &QueueItem) {
        match entry {
            QueueItem::Team(decision) => {
                self.inbox.team_destination = Some(entry.target());
                self.open_team_decision(decision);
            }
            QueueItem::Task(entry) => {
                self.inbox.team_destination = None;
                self.open_inbox_task(entry.id);
                if let Some(run) = entry.terminal {
                    if let Some(task) = self.state.projects[entry.project]
                        .sessions
                        .get_mut(&entry.id)
                    {
                        task.select_run(entry.id, run);
                    }
                    if let Some(chat) = self.chats.get_mut(&entry.id) {
                        chat.terminal = true;
                    }
                }
            }
        }
    }

    pub(super) fn inbox_page(&mut self, ui: &mut Ui) {
        let compact = ui.available_width() < 660.;
        let projects = &self.state.projects;
        if self
            .inbox
            .project
            .as_ref()
            .is_some_and(|dir| !projects.iter().any(|p| p.dir == *dir))
        {
            self.inbox.project = None;
        }
        let previous_order = self.inbox.newest;
        let previous_filter = self.inbox.filter;
        let mut new_task = false;
        let mut navigation = (0, false);
        let mut query_edited = false;
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Pendências").font(style::title_font(24.)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        new_task = if compact {
                            style::icon_button(ui, style::Icon::Plus, "Nova tarefa", false)
                                .clicked()
                        } else {
                            ui.add(style::secondary("+  Nova tarefa")).clicked()
                        };
                    });
                });
                let current = projects
                    .iter()
                    .position(|p| Some(&p.dir) == self.inbox.project.as_ref());
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 155.).clamp(95., 235.);
                    let mut selected = current;
                    style::project_filter(ui, "inbox-project", width, projects, &mut selected);
                    if selected != current {
                        self.inbox.project = selected.map(|i| projects[i].dir.clone());
                    }
                    egui::ComboBox::from_id_salt("inbox-order")
                        .selected_text(if self.inbox.newest {
                            "Mais recentes"
                        } else {
                            "Mais antigas"
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.inbox.newest, false, "Mais antigas");
                            ui.selectable_value(&mut self.inbox.newest, true, "Mais recentes");
                        })
                        .response
                        .on_hover_text(
                            "Ordem de criação das tarefas e das conversas principais em cada grupo",
                        );
                });
                let field = ui.make_persistent_id("inbox-query");
                if !self.inbox.searching()
                    && self.dialog.is_none()
                    && !self.compact_nav
                    && ui.memory(|m| {
                        !m.any_popup_open()
                            && m.top_modal_layer().is_none()
                            && m.focused().is_none_or(|id| id == field)
                    })
                {
                    navigation = keys(ui);
                }
                query_edited = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.inbox.query)
                            .id(field)
                            .desired_width(f32::INFINITY)
                            .hint_text("Buscar pendências"),
                    )
                    .changed();
            });
        if new_task {
            self.open_new_task();
            return;
        }

        let query = self.inbox.query.trim().to_lowercase();
        let mut entries = self
            .pending_entries()
            .map(QueueItem::Task)
            .chain(self.team_decisions().into_iter().map(QueueItem::Team))
            .filter(|e| {
                let project = &self.state.projects[e.project()];
                self.inbox
                    .project
                    .as_ref()
                    .is_none_or(|dir| *dir == project.dir)
                    && e.matches_query(&query, project)
            })
            .collect::<Vec<_>>();
        ui.horizontal_wrapped(|ui| {
            for (filter, label) in [
                (QueueFilter::All, "Todas"),
                (QueueFilter::Status(Pending::Decision), "Sua decisão"),
                (QueueFilter::Teams, "De equipes"),
                (QueueFilter::Status(Pending::Failure), "Falhas"),
                (QueueFilter::Status(Pending::Review), "Para revisar"),
            ] {
                let count = entries.iter().filter(|e| filter.matches(e)).count();
                ui.selectable_value(&mut self.inbox.filter, filter, format!("{label}  {count}"));
            }
        });
        ui.separator();
        entries.retain(|e| self.inbox.filter.matches(e));
        sort_entries(&mut entries, self.inbox.newest);
        let (movement, enter) = navigation;
        let previous = self.inbox.selection;
        let Some(mut index) = select(
            &entries,
            QueueItem::target,
            &mut self.inbox.selection,
            movement,
        ) else {
            ui.add_space((ui.available_height() * 0.25).max(0.));
            ui.vertical_centered(|ui| {
                ui.heading("Nenhuma pendência");
                if self.inbox.project.is_some()
                    || self.inbox.filter != QueueFilter::All
                    || !self.inbox.query.is_empty()
                {
                    if ui.button("Limpar filtros").clicked() {
                        self.inbox.project = None;
                        self.inbox.filter = QueueFilter::All;
                        self.inbox.query.clear();
                    }
                } else {
                    ui.weak(
                        "Decisões, falhas e respostas recebidas em segundo plano aparecerão aqui.",
                    );
                }
            });
            return;
        };
        let mut open = enter;
        let height = ui.available_height().max(1.);
        let list_width = if compact {
            ui.available_width()
        } else {
            ui.available_width() * 0.56
        };
        let now = crate::chat::now_timestamp();
        if entries.iter().any(
            |item| matches!(item, QueueItem::Team(decision) if decision.waiting_since.is_some()),
        ) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(60));
        }
        let mut content = |ui: &mut Ui| {
            ui.allocate_ui_with_layout(
                vec2(list_width, height),
                Layout::top_down(Align::Min),
                |ui| {
                    ScrollArea::vertical()
                        .id_salt("pending-items")
                        .auto_shrink([false, false])
                        .max_height(height)
                        .show(ui, |ui| {
                            for (i, entry) in entries.iter().enumerate() {
                                let p = &self.state.projects[entry.project()];
                                let response = pending_row(ui, entry, p, i == index, now);
                                if i == index
                                    && (previous != self.inbox.selection
                                        || previous_order != self.inbox.newest
                                        || previous_filter != self.inbox.filter
                                        || query_edited)
                                {
                                    response.scroll_to_me(None);
                                }
                                if response.clicked() {
                                    response.surrender_focus();
                                    index = i;
                                    self.inbox.selection = Some(entry.target());
                                    open |= matches!(entry, QueueItem::Team(_))
                                        || compact
                                        || response.double_clicked();
                                }
                            }
                        });
                },
            );
            if compact {
                return;
            }
            ui.separator();
            let entry = &entries[index];
            ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical()
                    .id_salt(("pending-detail", entry.target()))
                    .show(ui, |ui| {
                        egui::Frame::new().inner_margin(15).show(ui, |ui| {
                            open |= match entry {
                                QueueItem::Task(entry) => {
                                    self.pending_detail(ui, *entry, index, entries.len())
                                }
                                QueueItem::Team(decision) => team_detail(
                                    ui,
                                    decision,
                                    &self.state.projects[decision.project],
                                    now,
                                ),
                            };
                        });
                    });
            });
        };
        if compact {
            content(ui);
        } else {
            ui.horizontal_top(content);
        }
        if open {
            self.open_queue_item(&entries[index]);
        }
    }

    fn pending_detail(&self, ui: &mut Ui, entry: Entry, index: usize, total: usize) -> bool {
        let p = &self.state.projects[entry.project];
        let task = &p.sessions[&entry.id];
        let title = match entry.kind {
            Pending::Decision => "Decisão solicitada",
            Pending::Failure if entry.terminal.is_some() => "Falha no terminal",
            Pending::Failure => "Falha na conversa",
            Pending::Review => "Para revisar",
        };
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(entry.color(ui), RichText::new(title).strong());
            ui.weak(format!("{} de {total}", index + 1));
        });
        ui.add_space(8.);
        ui.add(egui::Label::new(RichText::new(&task.name).font(style::title_font(20.))).wrap());
        ui.weak(format!("{}   /   {}", p.name(), entry.profile(task)));
        ui.add_space(8.);
        let open = style::primary(
            ui,
            if entry.terminal.is_some() {
                "Abrir terminal"
            } else {
                "Abrir conversa"
            },
            true,
        )
        .clicked();
        ui.separator();
        let history = task.chat.as_ref();
        let text = match entry.kind {
            Pending::Decision => self
                .chats
                .get(&entry.id)
                .and_then(|c| c.approval_description()),
            Pending::Failure => history.and_then(|h| h.status.as_deref()),
            Pending::Review => history.and_then(delegation::last_answer),
        };
        if let Some(session) = entry.terminal.and_then(|id| self.sessions.get(&id)) {
            ui.label(session.status().label());
        } else if let Some(text) = text {
            ui.add(egui::Label::new(crate::chat::excerpt(text, 1200)).wrap());
        }
        if entry.kind == Pending::Decision {
            ui.weak("Confira o pedido completo e responda na conversa original.");
        }
        ui.add_space(12.);
        style::eyebrow(ui, "PASTA");
        ui.add(egui::Label::new(task.directory(&p.dir).display().to_string()).wrap());
        if let Some(tree) = &task.worktree {
            style::eyebrow(ui, "BRANCH");
            ui.add(egui::Label::new(&tree.branch).wrap());
        }
        open
    }

    pub(super) fn global_search(&mut self, ctx: &egui::Context) {
        let Some(search) = &mut self.inbox.search else {
            return;
        };
        if let Some(rx) = &search.lookup {
            for (dir, branch) in rx.try_iter() {
                if !branch.is_empty() {
                    search.branches.insert(dir, branch);
                }
            }
        }
        let mut open = None;
        let mut close = false;
        let modal = style::modal(ctx, "task-switcher").show(ctx, |ui| {
            style::dialog_width(ui, 560.);
            ui.horizontal(|ui| {
                style::dialog_title(ui, "Buscar", style::Icon::Search);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = style::icon_button(ui, style::Icon::Close, "Fechar", false).clicked();
                });
            });
            let mut changed_mode = false;
            ui.horizontal(|ui| {
                changed_mode |= ui
                    .selectable_value(&mut search.mode, SearchMode::Tasks, "Tarefas")
                    .changed();
                changed_mode |= ui
                    .selectable_value(&mut search.mode, SearchMode::Messages, "Mensagens")
                    .changed();
            });
            if changed_mode {
                search.selection = None;
                search.message_selection = None;
            }
            let messages = search.mode == SearchMode::Messages;
            let field = ui.make_persistent_id("global-query");
            if search.focus && !ui.is_sizing_pass() && ui.is_enabled() {
                ui.memory_mut(|m| m.request_focus(field));
                search.focus = !ui.memory(|m| m.had_focus_last_frame(field));
                if search.focus {
                    ctx.request_repaint();
                }
            }
            let (movement, enter) = if ui.memory(|m| m.has_focus(field)) {
                keys(ui)
            } else {
                (0, false)
            };
            let edit = ui.add(
                egui::TextEdit::singleline(&mut search.query)
                    .id(field)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(10, 9))
                    .hint_text(if messages {
                        "Texto da mensagem"
                    } else {
                        "Nome, projeto, perfil ou branch"
                    }),
            );
            if changed_mode && !ui.is_sizing_pass() {
                edit.request_focus();
                search.focus = true;
                ctx.request_repaint();
            }
            let edited = edit.changed();
            let query = search.query.trim().to_lowercase();
            let projects = &self.state.projects;
            let height = (ctx.screen_rect().height() - 244.).clamp(60., 320.);
            if messages {
                open = message_search(
                    ui,
                    search,
                    projects,
                    &query,
                    (movement, enter),
                    edited || changed_mode,
                    height,
                )
                .map(|target| (target.task, Some(target.sequence)));
                search_footer(ui);
                return;
            }
            let reset = edited || changed_mode || search.selection.is_none();
            if reset {
                search.selection = None;
            }
            let mut results = Vec::new();
            for (index, project) in projects.iter().enumerate() {
                let name = project.name();
                for (&id, task) in &project.sessions {
                    let branch = search
                        .branches
                        .get(task.directory(&project.dir))
                        .map(String::as_str);
                    if matches_task(&query, &name, id, task, branch) {
                        results.push((index, id));
                    }
                }
            }
            results.sort_unstable_by_key(|&(_, id)| std::cmp::Reverse(id));
            let selected = select(&results, |&(_, id)| id, &mut search.selection, movement);
            if enter {
                open = search.selection.map(|id| (id, None));
            }
            ui.small(format!(
                "Resultados ({}) · Inclui tarefas arquivadas e finalizadas",
                results.len()
            ));
            let scroll = search_scroll(
                ui,
                "global-results",
                height,
                task_list::ROW_HEIGHT,
                reset,
                selected.filter(|_| movement != 0),
            );
            if results.is_empty() {
                scroll.show(ui, |ui| {
                    ui.weak("Nenhuma tarefa encontrada.");
                });
            } else {
                scroll.show_rows(ui, task_list::ROW_HEIGHT, results.len(), |ui, rows| {
                    for position in rows {
                        let (index, id) = results[position];
                        let project = &projects[index];
                        let task = &project.sessions[&id];
                        let status = TaskStatus::observe(
                            id,
                            task,
                            self.chats.get(&id),
                            &self.sessions,
                            &self.persistence,
                        );
                        let mut subtitle =
                            format!("{}  /  {}", project.name(), status.profile(id, task));
                        if let Some(branch) = search
                            .branches
                            .get(task.directory(&project.dir))
                            .or_else(|| task.worktree.as_ref().map(|tree| &tree.branch))
                        {
                            subtitle.push_str(&format!("  /  {branch}"));
                        }
                        let marked = Some(position) == selected;
                        let response = task_list::row(
                            ui,
                            &task.name,
                            &subtitle,
                            status,
                            marked,
                            project.dock.find_tab(&id).is_none(),
                            task.needs_review,
                        );
                        if response.clicked() {
                            open = Some((id, None));
                        }
                    }
                });
            }
            search_footer(ui);
        });
        if close || modal.should_close() || open.is_some() {
            self.inbox.close_search();
        }
        if let Some((id, sequence)) = open {
            if let Some(sequence) = sequence
                && !self.state.projects.iter().any(|project| {
                    project
                        .sessions
                        .get(&id)
                        .and_then(|task| task.chat.as_ref())
                        .is_some_and(|history| {
                            (history.discarded..history.count()).contains(&sequence)
                        })
                })
            {
                self.notice = Some("A mensagem saiu do histórico local.".into());
                return;
            }
            self.open_inbox_task(id);
            if let Some(sequence) = sequence
                && let Some(chat) = self.chats.get_mut(&id)
            {
                chat.reveal_message(sequence);
            }
        }
    }
}

fn search_footer(ui: &mut Ui) {
    ui.separator();
    ui.weak("↑ ↓  Navegar    ·    Enter  Abrir    ·    Esc  Voltar");
}

fn search_scroll(
    ui: &Ui,
    salt: &str,
    height: f32,
    row_height: f32,
    reset: bool,
    moved_to: Option<usize>,
) -> ScrollArea {
    let scroll = ScrollArea::vertical()
        .id_salt(salt)
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, false]);
    if let Some(index) = moved_to {
        let id = ui.make_persistent_id(egui::Id::new(salt));
        let offset =
            egui::scroll_area::State::load(ui.ctx(), id).map_or(0., |state| state.offset.y);
        let top = index as f32 * (row_height + ui.spacing().item_spacing.y);
        scroll.vertical_scroll_offset(offset.clamp((top + row_height - height).max(0.), top))
    } else if reset {
        scroll.vertical_scroll_offset(0.)
    } else {
        scroll
    }
}

fn message_search(
    ui: &mut Ui,
    search: &mut Search,
    projects: &[Project],
    query: &str,
    keys: (isize, bool),
    reset: bool,
    height: f32,
) -> Option<MessageTarget> {
    const ROW_HEIGHT: f32 = 51.;
    let (movement, enter) = keys;
    if reset {
        search.message_selection = None;
        search.open_when_ready = false;
    }
    search.messages.find(query, projects);
    if !search.messages.pending.is_empty() {
        search.open_when_ready |= enter;
        ui.ctx().request_repaint();
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Buscando no histórico local…");
        });
        ui.allocate_space(vec2(ui.available_width(), height));
        return None;
    }
    let enter = std::mem::take(&mut search.open_when_ready) || enter;
    let results = &search.messages.entries;
    let selected = select(
        results,
        |entry| entry.target,
        &mut search.message_selection,
        movement,
    );
    let mut open = if enter {
        search.message_selection
    } else {
        None
    };
    ui.small(format!("Resultados ({}) · Histórico local", results.len()));
    let scroll = search_scroll(
        ui,
        "global-message-results",
        height,
        ROW_HEIGHT,
        reset,
        selected.filter(|_| movement != 0),
    );
    if results.is_empty() {
        scroll.show(ui, |ui| {
            ui.weak(if query.is_empty() {
                "Digite para buscar no histórico das conversas."
            } else {
                "Nenhuma mensagem encontrada."
            });
        });
    } else {
        scroll.show_rows(ui, ROW_HEIGHT, results.len(), |ui, rows| {
            for index in rows {
                let entry = &results[index];
                let (rect, response) = ui.allocate_exact_size(
                    vec2(ui.available_width(), ROW_HEIGHT),
                    egui::Sense::click(),
                );
                let Some(project) = projects.get(entry.project) else {
                    continue;
                };
                let Some(task) = project.sessions.get(&entry.target.task) else {
                    continue;
                };
                let Some(message) = task.chat.as_ref().and_then(|history| {
                    let index = entry.target.sequence.checked_sub(history.discarded)?;
                    history.messages.get(index)
                }) else {
                    continue;
                };
                let context = format!(
                    "{}  /  {}  /  {}",
                    project.name(),
                    task.name,
                    message.author
                );
                let marked = selected == Some(index);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        true,
                        marked,
                        format!("{}. {}", entry.excerpt, context),
                    )
                });
                let light = !ui.visuals().dark_mode;
                let painter = ui.painter_at(rect);
                if marked || response.hovered() {
                    let fill = if marked {
                        ui.visuals().selection.bg_fill
                    } else {
                        style::surface(light)
                    };
                    painter.rect_filled(rect, 7., fill);
                } else {
                    painter.hline(rect.x_range(), rect.bottom() - 1., (1., style::line(light)));
                }
                for (text, y, font, ink) in [
                    (
                        entry.excerpt.as_str(),
                        6.,
                        style::title_font(14.),
                        ui.visuals().text_color(),
                    ),
                    (
                        context.as_str(),
                        29.,
                        egui::FontId::proportional(13.),
                        style::muted(light),
                    ),
                ] {
                    let galley = egui::WidgetText::from(RichText::new(text).font(font).color(ink))
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Truncate),
                            (rect.width() - 24.).max(1.),
                            egui::TextStyle::Body,
                        );
                    painter.galley(rect.min + vec2(12., y), galley, ink);
                }
                let response = response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("{}\n{context}", entry.excerpt));
                if response.clicked() {
                    open = Some(entry.target);
                }
            }
        });
    }
    open
}

fn team_detail(ui: &mut Ui, decision: &TeamDecision, project: &Project, now: Option<i64>) -> bool {
    ui.colored_label(
        ui.visuals().warn_fg_color,
        RichText::new(decision_label(decision.kind)).strong(),
    );
    ui.add_space(8.);
    ui.add(egui::Label::new(RichText::new(&decision.name).font(style::title_font(20.))).wrap());
    ui.weak(project.name());
    if decision.kind != DecisionKind::Plan && !decision.role.is_empty() {
        ui.label(&decision.role);
    }
    ui.horizontal_wrapped(|ui| {
        ui.weak(waiting_label(decision.waiting_since, now).as_ref());
        ui.weak("·");
        ui.weak(blocked_label(decision.blocked));
    });
    ui.add_space(8.);
    let open = style::primary(ui, "Abrir decisão", true).clicked();
    if !decision.goal.is_empty() {
        ui.separator();
        ui.add(egui::Label::new(crate::chat::excerpt(&decision.goal, 1200)).wrap());
    }
    open
}

fn pending_row(
    ui: &mut Ui,
    entry: &QueueItem,
    project: &Project,
    selected: bool,
    now: Option<i64>,
) -> egui::Response {
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 62.), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return response;
    }
    let (title, subtitle, metrics, icon, label, color) = match entry {
        QueueItem::Task(entry) => {
            let (icon, label) = match entry.kind {
                Pending::Decision => (style::Icon::Alert, "Decisão"),
                Pending::Failure => (style::Icon::Close, "Falha"),
                Pending::Review => (style::Icon::Check, "Revisar"),
            };
            let task = &project.sessions[&entry.id];
            (
                Cow::Borrowed(task.name.as_str()),
                format!("{}   /   {}", project.name(), entry.profile(task)),
                None,
                icon,
                label,
                entry.color(ui),
            )
        }
        QueueItem::Team(decision) => {
            let title = if decision.kind == DecisionKind::Plan || decision.role.is_empty() {
                Cow::Borrowed(decision.name.as_str())
            } else {
                format!("{} · {}", decision.role, decision.name).into()
            };
            let label = decision_label(decision.kind);
            (
                title,
                format!("{label}   /   {}", project.name()),
                Some(format!(
                    "{} · {}",
                    blocked_label(decision.blocked),
                    waiting_label(decision.waiting_since, now)
                )),
                style::Icon::Alert,
                label,
                ui.visuals().warn_fg_color,
            )
        }
    };
    response.widget_info(|| {
        if let Some(metrics) = &metrics {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                true,
                format!("Abrir {title}. {subtitle}. {metrics}"),
            )
        } else {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                true,
                selected,
                format!("{label}. {title}. {subtitle}"),
            )
        }
    });
    let light = !ui.visuals().dark_mode;
    let painter = ui.painter_at(r);
    if selected || response.hovered() {
        painter.rect_filled(
            r,
            7.,
            if selected {
                ui.visuals().selection.bg_fill
            } else {
                style::surface(light)
            },
        );
    }
    if selected {
        painter.rect_filled(
            egui::Rect::from_min_size(r.min + vec2(0., 6.), vec2(3., r.height() - 12.)),
            2.,
            style::accent(light),
        );
    } else {
        painter.hline(r.x_range(), r.bottom() - 1., (1., style::line(light)));
    }
    style::draw_icon(&painter, r.left_center() + vec2(22., 0.), icon, color);
    let badge = metrics.is_none() && r.width() > 250.;
    if badge {
        painter.text(
            r.right_center() - vec2(13., 0.),
            egui::Align2::RIGHT_CENTER,
            label,
            style::title_font(13.),
            color,
        );
    }
    let width = (r.width() - if badge { 118. } else { 46. }).max(1.);
    let text = |text: &str, y, font, ink| {
        let galley = egui::WidgetText::from(RichText::new(text).font(font).color(ink)).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            width,
            egui::TextStyle::Body,
        );
        painter.galley(r.min + vec2(42., y), galley, ink);
    };
    let team = metrics.is_some();
    text(
        &title,
        if team { 5. } else { 10. },
        style::title_font(15.),
        ui.visuals().text_color(),
    );
    text(
        &subtitle,
        if team { 23. } else { 34. },
        egui::FontId::proportional(13.),
        style::muted(light),
    );
    let tooltip = if let Some(metrics) = metrics {
        text(&metrics, 42., egui::FontId::proportional(13.), color);
        format!("{title}\n{subtitle}\n{metrics}")
    } else {
        format!("{title}\n{subtitle}")
    };
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_crosses_fields_and_includes_additional_profiles_and_finished_tasks() {
        let mut task: Meta = serde_json::from_value(serde_json::json!({
            "name": "Validar CEP", "agent":"codex", "tool":"Codex CLI",
            "worktree": {"dir":"/tmp/example","branch":"feat/Endereco"},
            "chat":{"agent":"claude","caption":"Perfil Pessoal","messages":[]}
        }))
        .unwrap();
        task.add_run(
            9,
            crate::workspace::AgentRun {
                agent: "local".into(),
                tool: "Sandbox".into(),
            },
        );
        task.finished = true;
        assert!(matches_task(
            "loja cep pessoal ender sandbox",
            "Loja",
            4,
            &task,
            None
        ));
        assert!(!matches_task("loja cep outra", "Loja", 4, &task, None));
        assert!(matches_task(
            "loja cep outra",
            "Loja",
            4,
            &task,
            Some("outra")
        ));
    }

    #[test]
    fn sorting_preserves_priority_and_navigation_follows_identity() {
        let item = |kind, id| {
            QueueItem::Task(Entry {
                kind,
                id,
                project: 0,
                terminal: None,
            })
        };
        let task = QueueTarget::Task;
        let mut entries = [
            item(Pending::Review, 2),
            item(Pending::Decision, 5),
            item(Pending::Failure, 1),
            item(Pending::Decision, 3),
        ];
        sort_entries(&mut entries, false);
        assert_eq!(
            entries.each_ref().map(QueueItem::target),
            [task(3), task(5), task(1), task(2)]
        );
        let mut selection = Some(task(5));
        sort_entries(&mut entries, true);
        assert_eq!(
            entries.each_ref().map(QueueItem::target),
            [task(5), task(3), task(1), task(2)]
        );
        assert_eq!(
            select(&entries, QueueItem::target, &mut selection, 0),
            Some(0)
        );
        assert_eq!(
            select(&entries, QueueItem::target, &mut selection, -1),
            Some(0)
        );
        assert_eq!(
            select(&entries, QueueItem::target, &mut selection, 1),
            Some(1)
        );
        assert_eq!(selection, Some(task(3)));
        assert_eq!(
            select(&entries[..0], QueueItem::target, &mut selection, 1),
            None
        );
        assert_eq!(selection, None);
    }

    fn team_item(project: usize, parent: u64, room: Option<u64>, kind: DecisionKind) -> QueueItem {
        QueueItem::Team(TeamDecision {
            project,
            parent,
            room,
            kind,
            name: "Entrega".into(),
            goal: "Conferir CEP".into(),
            role: "Revisão".into(),
            waiting_since: Some(120),
            blocked: 2,
        })
    }

    #[test]
    fn team_decisions_keep_distinct_targets_for_filtering_and_navigation() {
        let mut entries = [
            team_item(1, 9, Some(9), DecisionKind::Plan),
            team_item(0, 3, None, DecisionKind::Release(1)),
            QueueItem::Task(Entry {
                project: 0,
                id: 3,
                kind: Pending::Decision,
                terminal: None,
            }),
            team_item(0, 3, Some(3), DecisionKind::Release(1)),
            team_item(0, 3, None, DecisionKind::Release(0)),
            team_item(0, 3, None, DecisionKind::Verdict(0)),
        ];
        assert_eq!(
            entries
                .iter()
                .filter(|e| QueueFilter::All.matches(e))
                .count(),
            6
        );
        assert_eq!(
            entries
                .iter()
                .filter(|e| QueueFilter::Status(Pending::Decision).matches(e))
                .count(),
            6
        );
        assert_eq!(
            entries
                .iter()
                .filter(|e| QueueFilter::Status(Pending::Review).matches(e))
                .count(),
            0
        );
        assert_eq!(
            entries
                .iter()
                .filter(|e| QueueFilter::Teams.matches(e))
                .count(),
            5
        );
        let targets = entries
            .iter()
            .map(QueueItem::target)
            .collect::<HashSet<_>>();
        assert_eq!(targets.len(), 6);
        let release = entries[1].target();
        sort_entries(&mut entries, false);
        assert_eq!(entries[0].target(), QueueTarget::Task(3));
        let mut selected = Some(release);
        assert_eq!(
            select(&entries, QueueItem::target, &mut selected, 0),
            Some(2)
        );
        assert_eq!(next_decision_index(&entries, selected), Some(3));
        assert_eq!(
            next_decision_index(&entries, Some(entries[5].target())),
            Some(0)
        );
        assert_eq!(next_decision_index(&[], selected), None);
    }

    #[test]
    fn team_search_covers_project_kind_role_and_goal() {
        let project = Project::new("/tmp/Loja".into());
        let entry = team_item(0, 3, None, DecisionKind::Release(0));
        assert!(entry.matches_query("loja entrega liberação revisão cep", &project));
        assert!(!entry.matches_query("loja parecer", &project));
    }

    #[test]
    fn waiting_and_blocked_labels_handle_old_decisions_and_pluralization() {
        assert_eq!(
            waiting_label(None, Some(120)),
            "Tempo de espera indisponível"
        );
        assert_eq!(waiting_label(Some(180), Some(120)), "Há menos de 1 min");
        assert_eq!(waiting_label(Some(0), Some(120)), "Há 2 min");
        assert_eq!(waiting_label(Some(0), Some(7_200)), "Há 2 h");
        assert_eq!(waiting_label(Some(0), Some(86_400)), "Há 1 d");
        assert_eq!(blocked_label(0), "0 etapas bloqueadas");
        assert_eq!(blocked_label(1), "1 etapa bloqueada");
    }

    #[test]
    fn reopening_search_clears_its_previous_query() {
        let mut inbox = Inbox::default();
        inbox.open_search(&egui::Context::default(), &[]);
        inbox.search.as_mut().unwrap().query.push_str("old query");
        inbox.close_search();
        inbox.open_search(&egui::Context::default(), &[]);
        assert!(inbox.search.unwrap().query.is_empty());
    }

    #[test]
    fn message_search_keys_archived_results_by_their_absolute_position() {
        let mut closed = Project::new("/tmp/Loja".into());
        let mut task: Meta = serde_json::from_value(serde_json::json!({
            "name": "Checkout", "agent": "codex", "tool": "Codex CLI", "finished": true,
            "draft": "texto particular",
            "chat": {"agent": "codex", "caption": "Codex CLI", "discarded": 82, "messages": [
                {"author": "Você", "text": "validar CEP"},
                {"author": "CLI", "text": format!("{}\n\nValidar CEP em São Paulo", "İ ".repeat(90))},
                {"author": "CLI", "text": "corrigido telefone"}
            ]}
        }))
        .unwrap();
        assert!(closed.dock.find_tab(&7).is_none());
        closed.sessions.insert(7, task.clone());
        let mut open = Project::new("/tmp/Oficina".into());
        let history = task.chat.as_mut().unwrap();
        history.messages.truncate(1);
        history.messages[0].sent_at = Some(15);
        open.sessions.insert(8, task);
        open.select(8);
        let mut cache = MessageResults::default();
        let mut projects = [closed, open];
        let hits = cache.find("validar cep", &projects);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].target.task, 8);
        assert_eq!(hits[1].target.task, 7);
        assert_eq!(hits[1].target.sequence, 83);
        assert!(hits[1].excerpt.starts_with('…'));
        assert!(hits[1].excerpt.contains("Validar CEP em São Paulo"));
        assert!(!hits[1].excerpt.contains('\n'));
        let mut selected = Some(hits[1].target);
        assert_eq!(select(hits, |hit| hit.target, &mut selected, 1), Some(2));
        assert_eq!(selected.unwrap().sequence, 82);
        projects[1]
            .sessions
            .get_mut(&8)
            .unwrap()
            .chat
            .as_mut()
            .unwrap()
            .append_user("Vamos validar CEP?".into(), Some(20));
        assert_eq!(cache.find("validar cep", &projects)[0].target.sequence, 83);
        assert!(cache.find("texto particular", &projects).is_empty());
        assert!(cache.find("cep telefone", &projects).is_empty());
    }
}
