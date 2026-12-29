mod suggestions;

use self::suggestions::{Candidate, Suggestions};
use super::*;
use crate::{
    chat::{History, memory::Memory},
    team::{Receipt, knowledge},
    workspace::Project,
};
use std::{
    io,
    ops::Range,
    sync::{Arc, mpsc},
    thread,
};

const MAX_EXCERPT: usize = 2_000;
const MAX_PREVIEW: usize = 12_000;
const MAX_MATCHES: usize = 30;

#[derive(Default)]
pub(in crate::ui::teams) struct Library {
    catalog: Option<Query<Catalog>>,
    scope: Option<egui::Id>,
    filter: String,
    selected: Option<Selection>,
    preview: Option<Query<Preview>>,
    draft: String,
    role_memory: RoleMemory,
    suggestions: Suggestions,
    showing_suggestion: bool,
}

impl Library {
    fn select_scope(&mut self, scope: egui::Id) {
        if self.scope == Some(scope) {
            return;
        }
        self.scope = Some(scope);
        self.filter.clear();
        self.selected = None;
        self.preview = None;
        self.draft.clear();
        self.role_memory = RoleMemory::default();
        self.suggestions = Suggestions::default();
        self.showing_suggestion = false;
    }
}

enum Query<T> {
    Loading(mpsc::Receiver<Result<T, String>>),
    Ready(T),
    Failed(String),
}

impl<T: Send + 'static> Query<T> {
    fn start(
        ctx: &egui::Context,
        read: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Self {
        let repaint = ctx.clone();
        let (send, receive) = mpsc::channel();
        match thread::Builder::new()
            .name("consulta-local".into())
            .spawn(move || {
                let _ = send.send(read());
                repaint.request_repaint();
            }) {
            Ok(_) => Self::Loading(receive),
            Err(e) => Self::Failed(format!("Consulta local indisponível ({e}).")),
        }
    }

    fn poll(&mut self) {
        let Self::Loading(receive) = self else { return };
        *self = match receive.try_recv() {
            Ok(Ok(value)) => Self::Ready(value),
            Ok(Err(error)) => Self::Failed(error),
            Err(mpsc::TryRecvError::Disconnected) => {
                Self::Failed("A consulta local foi interrompida.".into())
            }
            Err(mpsc::TryRecvError::Empty) => return,
        };
    }
}

struct Catalog {
    sources: Arc<Vec<knowledge::Source>>,
    search_names: Vec<String>,
    terms: Vec<knowledge::relevance::Terms>,
}

impl Catalog {
    fn load() -> Result<Self, String> {
        let sources = knowledge::catalog()?;
        let search_names = sources
            .iter()
            .map(|source| source.label.to_lowercase())
            .collect();
        let terms = sources
            .iter()
            .map(knowledge::Source::search_terms)
            .collect();
        Ok(Self {
            terms,
            sources: Arc::new(sources),
            search_names,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Selection {
    Project(egui::Id),
    Gales(usize),
}

struct Preview {
    source: String,
    text: String,
    truncated: bool,
}

impl Preview {
    fn new(source: String, mut text: String) -> Self {
        let end = text.char_indices().nth(MAX_PREVIEW);
        if let Some((end, _)) = end {
            text.truncate(end);
        }
        Self {
            source,
            text,
            truncated: end.is_some(),
        }
    }
}

pub(super) struct ReviewContext<'a> {
    pub(super) team: &'a str,
    pub(super) role: &'a str,
    pub(super) goal: &'a str,
    pub(super) instruction: &'a str,
}

pub(super) fn browse(
    ui: &mut Ui,
    library: &mut Library,
    project: &Project,
    reference: &mut String,
    context: ReviewContext<'_>,
    memory: &Memory,
) {
    let ReviewContext { team, role, .. } = context;
    let scope = ui.make_persistent_id((
        "team-local-references",
        &project.dir,
        project.standalone,
        team,
        role,
        context.goal,
        context.instruction,
    ));
    library.select_scope(scope);
    ui.push_id(scope, |ui| {
        if let Some(catalog) = &mut library.catalog {
            catalog.poll();
        }
        if let Some(preview) = &mut library.preview {
            preview.poll();
        }

        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let light = !ui.visuals().dark_mode;
                let (icon, _) = ui.allocate_exact_size(egui::vec2(34., 34.), egui::Sense::hover());
                ui.painter()
                    .rect_filled(icon, 9., ui.visuals().selection.bg_fill);
                style::draw_icon(
                    ui.painter(),
                    icon.center(),
                    style::Icon::Workspace,
                    style::accent(light),
                );
                ui.vertical(|ui| {
                    style::eyebrow(ui, "BIBLIOTECA DE CONTEXTO");
                    ui.strong(format!("Referências para {role}"));
                    ui.weak("Trechos anexados ficam no histórico desta etapa.");
                });
                if library.catalog.is_none()
                    && ui
                        .button("Consultar GALES")
                        .on_hover_text("Buscar fontes locais do catálogo")
                        .clicked()
                {
                    library.catalog = Some(Query::start(ui.ctx(), Catalog::load));
                }
            });
        });
        if !reference.is_empty() {
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                attached(ui, reference);
            });
        }
        match &library.catalog {
            Some(Query::Loading(_)) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Localizando fontes locais do GALES…");
                });
            }
            Some(Query::Failed(error)) => {
                ui.weak(error);
                if ui.button("Tentar consultar o GALES novamente").clicked() {
                    library.catalog = Some(Query::start(ui.ctx(), Catalog::load));
                }
            }
            _ => {}
        }

        let catalog = match library.catalog.as_ref() {
            Some(Query::Ready(catalog)) => Some(catalog),
            _ => None,
        };
        let notes: Vec<_> = project
            .lessons
            .iter()
            .filter(|lesson| !project.standalone && lesson.applies_to(team, role))
            .collect();
        if let Some(Selection::Project(key)) = library.selected
            && !notes.iter().any(|lesson| lesson_key(lesson) == key)
        {
            library.selected = None;
            library.preview = None;
            library.draft.clear();
        }
        if notes.is_empty() && !project.standalone {
            ui.weak("Nenhum aprendizado para esta etapa.");
        }
        if !notes.is_empty() || catalog.is_some() {
            ui.add_space(4.);
            style::eyebrow(ui, "FONTES DISPONÍVEIS");
            ui.add(
                TextEdit::singleline(&mut library.filter)
                    .desired_width(f32::INFINITY)
                    .char_limit(160)
                    .hint_text("Buscar por origem, módulo, tarefa ou conteúdo"),
            );
            let filter = library.filter.trim().to_lowercase();
            let height = (ui.ctx().screen_rect().height() * 0.20).clamp(76., 168.);
            let selected = egui::ScrollArea::vertical()
                .id_salt("sources")
                .max_height(height)
                .show(ui, |ui| {
                    list(ui, &notes, catalog, &filter, library.selected)
                })
                .inner;
            if let Some(selection) = selected {
                library.role_memory.clear_preview();
                library.showing_suggestion = false;
                if Some(selection) != library.selected {
                    library.selected = Some(selection);
                    library.draft.clear();
                    library.preview = open_reference(ui.ctx(), selection, &notes, catalog);
                }
            }
        }
        if !library.showing_suggestion {
            show_reference(
                ui,
                library.selected,
                &library.preview,
                &mut library.draft,
                reference,
            );
        }
        if !project.standalone
            && library.role_memory.browse(
                ui,
                project,
                &context,
                memory,
                reference,
                library.showing_suggestion,
            )
        {
            library.selected = None;
            library.preview = None;
            library.draft.clear();
            library.showing_suggestion = false;
        }

        library
            .suggestions
            .refresh(project, &notes, catalog, &context);
        let current = if library.showing_suggestion {
            library.selected.map(Candidate::Reference).or_else(|| {
                library
                    .role_memory
                    .selected
                    .as_ref()
                    .map(|(source, _)| Candidate::History(*source))
            })
        } else {
            None
        };
        if let Some(candidate) = library.suggestions.show(ui, current, project, &notes)
            && current != Some(candidate)
        {
            library.showing_suggestion = true;
            library.selected = None;
            library.preview = None;
            library.draft.clear();
            library.role_memory.clear_preview();
            match candidate {
                Candidate::Reference(selection) => {
                    library.selected = Some(selection);
                    library.preview = open_reference(ui.ctx(), selection, &notes, catalog);
                }
                Candidate::History(source) => library.role_memory.open(ui, project, memory, source),
            }
        }
        if library.showing_suggestion {
            ui.push_id("suggested-preview", |ui| {
                show_reference(
                    ui,
                    library.selected,
                    &library.preview,
                    &mut library.draft,
                    reference,
                );
                library
                    .role_memory
                    .show_preview(ui, project, team, role, reference);
            });
        }
    });
}

fn open_reference(
    ctx: &egui::Context,
    selection: Selection,
    notes: &[&knowledge::Lesson],
    catalog: Option<&Catalog>,
) -> Option<Query<Preview>> {
    match selection {
        Selection::Project(key) => notes
            .iter()
            .find(|lesson| lesson_key(lesson) == key)
            .map(|lesson| Query::Ready(Preview::new(lesson_label(lesson), lesson.text.clone()))),
        Selection::Gales(index) => catalog.map(|catalog| {
            let sources = Arc::clone(&catalog.sources);
            Query::start(ctx, move || {
                let source = &sources[index];
                Ok(Preview::new(
                    format!("GALES · {}", source.label),
                    source.read()?,
                ))
            })
        }),
    }
}

fn show_reference(
    ui: &mut Ui,
    selected: Option<Selection>,
    preview: &Option<Query<Preview>>,
    draft: &mut String,
    reference: &mut String,
) {
    if let Some(preview) = preview {
        match preview {
            Query::Loading(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Lendo a fonte…");
                });
            }
            Query::Failed(error) => {
                ui.weak(error);
            }
            Query::Ready(preview) => {
                style::settings_card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.push_id(selected, |ui| prepare_excerpt(ui, preview, draft, false));
                });
            }
        }
    }
    if matches!(preview, Some(Query::Ready(_))) || !draft.is_empty() {
        edit_excerpt(ui, draft, reference);
    }
}

// Show only the author and the text. Internal attachment metadata and JSON
// escaping are not useful context for a human preparing a short excerpt.
fn readable_memory(raw: &str) -> String {
    #[derive(serde::Deserialize)]
    struct Line {
        author: String,
        text: String,
    }
    raw.lines()
        .filter_map(|line| match serde_json::from_str::<Line>(line) {
            Ok(msg) => Some(format!("{}\n{}", msg.author, msg.text)),
            Err(_) if matches!(line, "Início da tarefa:" | "Mensagens recentes:") => {
                Some(line.trim_end_matches(':').into())
            }
            Err(_) => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[derive(Default)]
struct RoleMemory {
    sources: Option<Vec<RoleSource>>,
    selected: Option<(RoleSource, RoleRead)>,
    draft: String,
}

enum RoleRead {
    Loading(mpsc::Receiver<io::Result<String>>),
    Unavailable,
    Ready(Preview),
}

impl RoleMemory {
    fn clear_preview(&mut self) {
        self.selected = None;
        self.draft.clear();
    }

    fn browse(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        context: &ReviewContext<'_>,
        memory: &Memory,
        reference: &mut String,
        showing_suggestion: bool,
    ) -> bool {
        let ReviewContext { role, team, .. } = *context;
        let button = if self.sources.is_some() {
            "Atualizar tarefas anteriores"
        } else {
            "Consultar memória deste papel"
        };
        if ui.button(button).clicked() {
            self.sources = Some(role_sources(project, team, role));
            if !showing_suggestion {
                self.clear_preview();
            }
        }
        if self.sources.is_none() {
            return false;
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|(source, _)| source.history(project).is_none())
        {
            self.clear_preview();
        }
        let mut selected = None;
        let sources = self.sources.as_deref().unwrap_or_default();
        egui::ScrollArea::vertical()
            .id_salt("role-memory-sources")
            .max_height(132.)
            .show(ui, |ui| {
                let mut count = 0;
                for source in sources {
                    if source.history(project).is_some() {
                        let active = !showing_suggestion
                            && self
                                .selected
                                .as_ref()
                                .is_some_and(|(current, _)| current == source);
                        if ui
                            .selectable_label(
                                active,
                                format!(
                                    "Tarefa #{} · conversa principal #{}",
                                    source.task, source.parent
                                ),
                            )
                            .clicked()
                            && !active
                        {
                            selected = Some(*source);
                        }
                        count += 1;
                    }
                }
                if count == 0 {
                    ui.weak("Nenhuma tarefa anterior disponível para este papel na equipe.");
                }
            });
        if let Some(source) = selected {
            self.open(ui, project, memory, source);
        }
        if !showing_suggestion || selected.is_some() {
            self.show_preview(ui, project, team, role, reference);
        }
        selected.is_some()
    }

    fn open(&mut self, ui: &Ui, project: &Project, memory: &Memory, source: RoleSource) {
        let Some(history) = source.history(project) else {
            return;
        };
        self.draft.clear();
        let repaint = ui.ctx().clone();
        let read = if memory.binary.is_some() {
            memory
                .load_for_delegation(history, move || repaint.request_repaint())
                .map_or(RoleRead::Unavailable, RoleRead::Loading)
        } else {
            RoleRead::Unavailable
        };
        self.selected = Some((source, read));
    }

    fn show_preview(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        team: &str,
        role: &str,
        reference: &mut String,
    ) {
        if self
            .selected
            .as_ref()
            .is_some_and(|(source, _)| source.history(project).is_none())
        {
            self.clear_preview();
        }
        if let Some((source, read)) = &mut self.selected {
            let label = |origin| format!("{origin} · {team} · {role} · tarefa #{}", source.task);
            if let RoleRead::Loading(receive) = read {
                match receive.try_recv() {
                    Ok(Ok(text)) if !text.trim().is_empty() => {
                        *read = RoleRead::Ready(Preview::new(
                            label("ai-memory"),
                            readable_memory(&text),
                        ));
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                    _ => *read = RoleRead::Unavailable,
                }
            }
            match read {
                RoleRead::Loading(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("Lendo a memória da tarefa…");
                    });
                }
                RoleRead::Unavailable => {
                    ui.weak("O ai-memory está indisponível para esta tarefa.");
                    if ui.button("Ver histórico local desta tarefa").clicked()
                        && let Some(h) = source.history(project)
                    {
                        *read = RoleRead::Ready(Preview::new(
                            label("Histórico local"),
                            readable_memory(&h.context()),
                        ));
                    }
                }
                RoleRead::Ready(preview) => {
                    ui.push_id(
                        ("role-memory-preview", source.task, source.revision),
                        |ui| {
                            prepare_excerpt(ui, preview, &mut self.draft, true);
                            if !self.draft.is_empty() {
                                edit_excerpt(ui, &mut self.draft, reference);
                            }
                        },
                    );
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RoleSource {
    task: u64,
    parent: u64,
    revision: egui::Id,
}

impl RoleSource {
    fn linked_history(project: &Project, parent: u64, task: u64) -> Option<&History> {
        let meta = project.sessions.get(&task)?;
        let history = meta.chat.as_ref()?;
        (task != parent
            && meta.parent_task == Some(parent)
            && project.sessions.contains_key(&parent)
            && !meta.turn_pending
            && history.count() > 0)
            .then_some(history)
    }

    fn revision(history: &History) -> egui::Id {
        egui::Id::new((history.count(), history.memory_id()))
    }

    fn history(self, project: &Project) -> Option<&History> {
        Self::linked_history(project, self.parent, self.task)
            .filter(|h| self.revision == Self::revision(h))
    }
}

fn role_sources(project: &Project, team: &str, role: &str) -> Vec<RoleSource> {
    role_records(project, team, role)
        .into_values()
        .rev()
        .take(MAX_MATCHES)
        .map(|(source, _)| source)
        .collect()
}

fn role_records<'a>(
    project: &'a Project,
    team: &str,
    role: &str,
) -> BTreeMap<u64, (RoleSource, &'a str)> {
    if project.standalone {
        return BTreeMap::new();
    }
    let mut sources = BTreeMap::new();
    let mut add_steps = |parent, goal: &'a str, steps: &[Receipt]| {
        for step in steps.iter().filter(|step| step.role == role) {
            if step.state == State::Running || step.state.pending() {
                continue;
            }
            if let Some(task) = step.task
                && let Some(history) = RoleSource::linked_history(project, parent, task)
            {
                sources.entry(task).or_insert((
                    RoleSource {
                        task,
                        parent,
                        revision: RoleSource::revision(history),
                    },
                    goal,
                ));
            }
        }
    };
    let rooms: Vec<_> = project
        .sessions
        .iter()
        .filter_map(|(&id, meta)| meta.team_chat.as_ref().map(|room| (id, room)))
        .collect();
    let runs = project.team_run.iter().chain(
        rooms
            .iter()
            .filter_map(|(id, room)| room.run.as_ref().filter(|run| run.parent == *id)),
    );
    for run in runs.filter(|run| run.name == team) {
        add_steps(run.parent, &run.goal, &run.steps);
        for attempt in &run.previous {
            add_steps(run.parent, &run.goal, &attempt.steps);
        }
    }
    let archive = project.team_history.iter().chain(
        rooms
            .iter()
            .flat_map(|(id, room)| room.history.iter().filter(move |entry| entry.parent == *id)),
    );
    for entry in archive.filter(|entry| entry.name == team) {
        add_steps(entry.parent, &entry.goal, &entry.steps);
    }
    sources
}

fn list(
    ui: &mut Ui,
    notes: &[&knowledge::Lesson],
    catalog: Option<&Catalog>,
    filter: &str,
    selected: Option<Selection>,
) -> Option<Selection> {
    let project = notes
        .iter()
        .rev()
        .filter(|lesson| {
            filter.is_empty()
                || lesson_label(lesson).to_lowercase().contains(filter)
                || lesson.text.to_lowercase().contains(filter)
        })
        .map(|lesson| (Selection::Project(lesson_key(lesson)), lesson_label(lesson)));
    let gales = catalog.into_iter().flat_map(|catalog| {
        catalog
            .search_names
            .iter()
            .enumerate()
            .filter(|(_, name)| name.contains(filter))
            .map(|(index, _)| {
                (
                    Selection::Gales(index),
                    format!("GALES · {}", catalog.sources[index].label),
                )
            })
    });
    let mut selected_now = None;
    let mut project = project.peekable();
    let mut gales = gales.peekable();
    if project.peek().is_none() && gales.peek().is_none() {
        ui.weak("Nenhuma fonte encontrada.");
    }
    let matches = gales
        .by_ref()
        .take(MAX_MATCHES)
        .chain(project.by_ref().take(MAX_MATCHES));
    for (id, title) in matches {
        let icon = match id {
            Selection::Project(_) => style::Icon::Folder,
            Selection::Gales(_) => style::Icon::Preview,
        };
        if style::list_row(ui, &title, Some(icon), selected == Some(id)).clicked() {
            selected_now = Some(id);
        }
    }
    if project.peek().is_some() || gales.peek().is_some() {
        ui.weak("Refine a busca para encontrar mais fontes.");
    }
    selected_now
}

fn lesson_label(lesson: &knowledge::Lesson) -> String {
    let origin = lesson.team.as_deref().unwrap_or("Projeto");
    format!("{origin} · Conversa {} · {}", lesson.task, lesson.role)
}

fn lesson_key(lesson: &knowledge::Lesson) -> egui::Id {
    egui::Id::new((lesson.task, &lesson.team, &lesson.role, &lesson.text))
}

fn prepare_excerpt(ui: &mut Ui, preview: &Preview, draft: &mut String, require_selection: bool) {
    ui.strong(&preview.source);
    if preview.truncated {
        ui.weak("Prévia dos primeiros 12.000 caracteres.");
    }
    let text = preview.text.as_str();
    let range = egui::ScrollArea::vertical()
        .id_salt("source-preview")
        .max_height(130.)
        .show(ui, |ui| {
            let mut read_only = text;
            let field = TextEdit::multiline(&mut read_only)
                .desired_width(f32::INFINITY)
                .desired_rows(3)
                .show(ui);
            field
                .state
                .cursor
                .range(&field.galley)
                .map(|range| range.as_sorted_char_range())
                .filter(|range| !range.is_empty())
        })
        .inner;
    let label = if require_selection || range.is_some() {
        "Usar seleção como rascunho"
    } else {
        "Usar início como rascunho"
    };
    if ui
        .add_enabled(
            !text.trim().is_empty() && (!require_selection || range.is_some()),
            egui::Button::new(label).small(),
        )
        .clicked()
    {
        *draft = excerpt(text, range);
    }
}

fn excerpt(text: &str, range: Option<Range<usize>>) -> String {
    let (start, count) = range.map_or((0, MAX_EXCERPT), |range| (range.start, range.len()));
    text.chars()
        .skip(start)
        .take(count.min(MAX_EXCERPT))
        .collect()
}

fn edit_excerpt(ui: &mut Ui, draft: &mut String, reference: &mut String) {
    ui.label("Trecho para esta etapa");
    ui.add(
        TextEdit::multiline(draft)
            .desired_width(f32::INFINITY)
            .desired_rows(3)
            .char_limit(MAX_EXCERPT)
            .hint_text("Selecione na prévia ou cole aqui até 2.000 caracteres"),
    );
    let prepared = draft.trim();
    let within_limit = prepared.chars().count() <= MAX_EXCERPT;
    if !within_limit {
        ui.weak("Reduza o trecho a 2.000 caracteres.");
    }
    let label = if reference.is_empty() {
        "Adicionar trecho à etapa"
    } else {
        "Substituir trecho anexado"
    };
    if ui
        .add_enabled(
            within_limit && !prepared.is_empty() && prepared != reference.as_str(),
            egui::Button::new(label),
        )
        .clicked()
    {
        *reference = prepared.to_owned();
    }
}

fn attached(ui: &mut Ui, reference: &mut String) {
    ui.horizontal_wrapped(|ui| {
        ui.strong("Trecho anexado");
        if ui.small_button("Remover trecho").clicked() {
            reference.clear();
        }
    });
    if !reference.is_empty() {
        egui::ScrollArea::vertical()
            .id_salt("attached-excerpt")
            .max_height(85.)
            .show(ui, |ui| {
                ui.add(egui::Label::new(reference.as_str()).wrap().selectable(true));
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        team::{correction::Attempt, history, room::Room},
        workspace::{AgentRun, Meta},
    };

    #[test]
    fn readable_checkpoint_keeps_message_text_without_attachment_metadata() {
        let raw = r#"{"author":"QA","text":"Conferir\no campo","attachments":["privado.txt"]}
{"author":"Você","text":"Tudo certo."}"#;
        assert_eq!(
            super::readable_memory(raw),
            "QA\nConferir\no campo\n\nVocê\nTudo certo."
        );
    }

    #[test]
    fn changing_the_step_discards_the_old_preview_and_draft() {
        let mut library = Library::default();
        let first = egui::Id::new((1, "QA"));
        let second = egui::Id::new((2, "QA"));
        library.select_scope(first);
        library.draft = "Trecho em revisão".into();
        library.preview = Some(Query::Ready(Preview::new(
            "Fonte local".into(),
            "Texto".into(),
        )));
        let (send, receive) = mpsc::channel();
        library.role_memory.selected = Some((
            RoleSource {
                task: 2,
                parent: 1,
                revision: egui::Id::new(0),
            },
            RoleRead::Loading(receive),
        ));
        library.role_memory.draft = "Trecho da memória".into();
        library.select_scope(first);
        assert!(!library.draft.is_empty() && library.preview.is_some());
        assert!(!library.role_memory.draft.is_empty() && library.role_memory.selected.is_some());
        library.select_scope(second);
        assert!(library.draft.is_empty() && library.preview.is_none());
        assert!(library.role_memory.draft.is_empty() && library.role_memory.selected.is_none());
        assert!(send.send(Ok("Resposta atrasada".into())).is_err());
    }

    #[test]
    fn copies_selected_character_offsets_within_the_excerpt_limit() {
        assert_eq!(excerpt("é✓texto", Some(0..2)), "é✓");
        assert_eq!(excerpt("é✓texto", Some(1..3)), "✓t");
        let long = "á".repeat(MAX_EXCERPT + 1);
        assert_eq!(
            excerpt(&long, Some(0..MAX_EXCERPT + 1)).chars().count(),
            MAX_EXCERPT
        );
        assert_eq!(excerpt(&long, None).chars().count(), MAX_EXCERPT);
    }

    pub(super) fn session(parent_task: Option<u64>) -> Meta {
        let mut meta = Meta::new(
            "Tarefa".into(),
            AgentRun {
                agent: "codex".into(),
                tool: "codex".into(),
            },
        );
        let mut chat = History::default();
        chat.append("CLI".into(), "Histórico da tarefa".into());
        meta.chat = Some(chat);
        meta.parent_task = parent_task;
        meta
    }

    pub(super) fn run(parent: u64, team: &str, role: &str, task: u64) -> Run {
        let template = Template {
            name: team.into(),
            steps: vec![Step {
                role: role.into(),
                agent: "codex".into(),
                instruction: "Implementar".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut run = Run::new(parent, &template, "Entrega", false).unwrap();
        run.steps[0].task = Some(task);
        run.steps[0].state = State::Done;
        run
    }

    #[test]
    fn enumerates_only_linked_receipts_from_the_exact_team_and_role() {
        let mut p = Project::new("/projeto".into());
        p.sessions.insert(1, session(None));
        p.sessions.insert(2, session(None));
        for task in 3..=9 {
            p.sessions.insert(task, session(Some(1)));
        }
        p.sessions.insert(10, session(Some(2)));
        p.sessions.insert(11, session(Some(2)));

        p.team_run = Some(run(1, "Entrega", "Implementação", 3));
        for previous in [
            run(1, "Entrega", "QA", 4),
            run(1, "Outra", "Implementação", 5),
            run(1, "Entrega", "Implementação", 6),
        ] {
            history::replace(&mut p.team_run, &mut p.team_history, previous);
        }
        let previous_steps = run(1, "Entrega", "Implementação", 7).steps;
        let live = p.team_run.as_mut().unwrap();
        live.previous.push(Attempt {
            steps: previous_steps,
            failed: 0,
            developer: 0,
            reason: "Motivo".into(),
        });
        // The same task appears twice and should have one entry.
        live.steps.push(live.steps[0].clone());
        // An unlinked worker and an in-progress worker cannot be consulted.
        p.sessions.get_mut(&8).unwrap().parent_task = Some(2);
        live.steps
            .append(&mut run(1, "Entrega", "Implementação", 8).steps);
        let mut running = run(1, "Entrega", "Implementação", 9);
        running.steps[0].state = State::Running;
        live.steps.append(&mut running.steps);

        let mut room = Room::new(Template::default(), "codex".into());
        room.run = Some(run(2, "Entrega", "Implementação", 10));
        history::replace(
            &mut room.run,
            &mut room.history,
            run(2, "Entrega", "Implementação", 11),
        );
        p.sessions.get_mut(&2).unwrap().team_chat = Some(room);

        let sources = role_sources(&p, "Entrega", "Implementação");
        assert_eq!(
            sources.iter().map(|s| s.task).collect::<Vec<_>>(),
            [11, 10, 7, 6, 3]
        );
        assert!(role_sources(&p, "Entrega", "implementação").is_empty());
        assert!(role_sources(&p, "entrega", "Implementação").is_empty());
        assert!(
            role_sources(&Project::new("/outro".into()), "Entrega", "Implementação").is_empty()
        );
        p.standalone = true;
        assert!(role_sources(&p, "Entrega", "Implementação").is_empty());
    }

    #[test]
    fn a_changed_or_detached_chat_invalidates_the_preview_source() {
        let mut p = Project::new("/projeto".into());
        p.sessions.insert(1, session(None));
        p.sessions.insert(2, session(Some(1)));
        p.team_run = Some(run(1, "Entrega", "Implementação", 2));
        let source = role_sources(&p, "Entrega", "Implementação")[0];
        assert!(source.history(&p).is_some());
        let meta = p.sessions.get_mut(&2).unwrap();
        meta.chat
            .as_mut()
            .unwrap()
            .append("CLI".into(), "Outro turno".into());
        assert!(source.history(&p).is_none());
        let current = role_sources(&p, "Entrega", "Implementação")[0];
        assert!(current.history(&p).is_some());
        p.sessions.get_mut(&2).unwrap().parent_task = None;
        assert!(current.history(&p).is_none());
        assert!(role_sources(&p, "Entrega", "Implementação").is_empty());
    }
}
