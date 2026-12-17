use super::{
    Catalog, Project, ReviewContext, RoleSource, Selection, egui, knowledge, lesson_key,
    role_records,
};
use knowledge::relevance::{Match, Search, Terms};
use std::{
    cmp::Reverse,
    time::{Duration, Instant},
};

const LIMIT: usize = 4;
const MAX_LABEL: usize = 76;
const CACHE_AGE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Candidate {
    Reference(Selection),
    History(RoleSource),
}

struct Suggestion {
    candidate: Candidate,
    label: String,
    relevance: Match,
}

#[derive(Default)]
pub(super) struct Suggestions {
    key: Option<egui::Id>,
    last: Option<Instant>,
    matches: Vec<Suggestion>,
}

impl Suggestions {
    pub(super) fn refresh(
        &mut self,
        project: &Project,
        notes: &[&knowledge::Lesson],
        catalog: Option<&Catalog>,
        context: &ReviewContext<'_>,
    ) {
        let key = egui::Id::new((
            context.goal,
            context.instruction,
            context.team,
            context.role,
            notes.len(),
            catalog.is_some(),
            project.sessions.len(),
            project.team_history.len(),
        ));
        let now = Instant::now();
        if self.key == Some(key) && self.last.is_some_and(|last| now - last < CACHE_AGE) {
            return;
        }
        self.key = Some(key);
        self.last = Some(now);
        self.matches = rank(project, notes, catalog, context);
    }

    pub(super) fn show(
        &self,
        ui: &mut egui::Ui,
        current: Option<Candidate>,
        project: &Project,
        notes: &[&knowledge::Lesson],
    ) -> Option<Candidate> {
        let available = self
            .matches
            .iter()
            .filter(|suggestion| match suggestion.candidate {
                Candidate::Reference(Selection::Project(key)) => {
                    notes.iter().any(|lesson| lesson_key(lesson) == key)
                }
                Candidate::History(source) => source.history(project).is_some(),
                Candidate::Reference(Selection::Gales(_)) => true,
            });
        let mut available = available.peekable();
        available.peek()?;
        ui.separator();
        ui.strong("Sugestões de memória");
        let mut selected = None;
        for suggestion in available {
            let reason = format!("Em comum · {}", suggestion.relevance.terms.join(", "));
            let label = format!("{}\n{}", suggestion.label, reason);
            if ui
                .selectable_label(current == Some(suggestion.candidate), label)
                .clicked()
            {
                selected = Some(suggestion.candidate);
            }
        }
        selected
    }
}

fn rank(
    project: &Project,
    notes: &[&knowledge::Lesson],
    catalog: Option<&Catalog>,
    context: &ReviewContext<'_>,
) -> Vec<Suggestion> {
    let query = Search::new(context.goal, context.instruction, context.role);
    if !query.has_context() {
        return Vec::new();
    }
    let mut suggestions = Vec::new();
    let mut consider = |candidate, label: &dyn Fn() -> String, terms: &Terms| {
        if let Some(relevance) = query.compare(terms) {
            suggestions.push(Suggestion {
                candidate,
                label: label(),
                relevance,
            });
        }
    };
    for lesson in notes.iter().rev() {
        let mut terms = Terms::default();
        terms.add(&lesson.text);
        terms.add(&lesson.role);
        consider(
            Candidate::Reference(Selection::Project(lesson_key(lesson))),
            &|| format!("Aprendizado #{} · {}", lesson.task, short(&lesson.text)),
            &terms,
        );
    }
    for (source, goal) in role_records(project, context.team, context.role)
        .into_values()
        .rev()
    {
        let title = &project.sessions[&source.task].name;
        let mut terms = Terms::default();
        terms.add(title);
        terms.add(goal);
        consider(
            Candidate::History(source),
            &|| {
                let description = if goal.trim().is_empty() { title } else { goal };
                format!(
                    "Histórico do papel · tarefa #{} · {}",
                    source.task,
                    short(description)
                )
            },
            &terms,
        );
    }
    if let Some(catalog) = catalog {
        for (index, terms) in catalog.terms.iter().enumerate() {
            consider(
                Candidate::Reference(Selection::Gales(index)),
                &|| format!("GALES · {}", short(&catalog.sources[index].label)),
                terms,
            );
        }
    }
    // Stable ties favor project sources, then the most recent conversations or
    // the order of the catalog already shown in the manual browser.
    suggestions.sort_by_key(|item| Reverse(item.relevance.score));
    suggestions.truncate(LIMIT);
    suggestions
}

fn short(text: &str) -> String {
    let spaced = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = spaced.chars();
    let mut label: String = chars.by_ref().take(MAX_LABEL).collect();
    if chars.next().is_some() {
        label.push('…');
    }
    label
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::teams::page::library::tests::{run, session};

    #[test]
    fn ranks_scoped_notes_and_linked_history_without_reading_transcripts() {
        let mut project = Project::new("/projeto".into());
        project.sessions.insert(1, session(None));
        project.sessions.insert(2, session(Some(1)));
        project.sessions.insert(3, session(Some(1)));
        let mut previous = run(1, "Entrega", "QA", 2);
        previous.goal = "Conferir inscrição eletrônica".into();
        project.team_run = Some(previous);
        let mut unrelated = run(1, "Entrega", "QA", 3);
        unrelated.goal = "Validar calendário mensal".into();
        project
            .sessions
            .get_mut(&3)
            .unwrap()
            .chat
            .as_mut()
            .unwrap()
            .append("CLI".into(), "Segredo: inscrição eletrônica".into());
        crate::team::history::replace(&mut project.team_run, &mut project.team_history, unrelated);
        for (task, role, text, team) in [
            (
                3,
                "QA",
                "Inscrição eletrônica requer recibo.",
                Some("Entrega"),
            ),
            (
                4,
                "QA",
                "Inscrição eletrônica de outro cliente.",
                Some("Outra"),
            ),
            (
                5,
                "Implementação",
                "Inscrição eletrônica restrita.",
                Some("Entrega"),
            ),
            (6, "Implementação", "Inscrição regular compartilhada.", None),
            (7, "QA", "Tarefa para verificar.", None),
        ] {
            knowledge::remember(&mut project.lessons, task, role, text, team).unwrap();
        }
        let context = ReviewContext {
            team: "Entrega",
            role: "QA",
            goal: "Conferir INSCRICAO ELETRONICA",
            instruction: "",
        };
        let notes: Vec<_> = project
            .lessons
            .iter()
            .filter(|lesson| lesson.applies_to(context.team, context.role))
            .collect();
        let matches = rank(&project, &notes, None, &context);
        assert_eq!(matches.len(), 3);
        assert_eq!(
            matches[0].label,
            "Aprendizado #3 · Inscrição eletrônica requer recibo."
        );
        assert!(
            matches[1]
                .label
                .starts_with("Histórico do papel · tarefa #2")
        );
        assert_eq!(
            matches[2].label,
            "Aprendizado #6 · Inscrição regular compartilhada."
        );
        assert!(rank(&Project::new("/outro".into()), &[], None, &context).is_empty());
    }

    #[test]
    fn cache_refreshes_immediately_when_a_note_is_removed_or_the_request_changes() {
        let mut project = Project::new("/projeto".into());
        knowledge::remember(&mut project.lessons, 1, "QA", "Cadastro", None).unwrap();
        let mut context = ReviewContext {
            team: "Entrega",
            role: "QA",
            goal: "Cadastro",
            instruction: "",
        };
        let mut cache = Suggestions::default();
        cache.refresh(&project, &[&project.lessons[0]], None, &context);
        assert_eq!(cache.matches.len(), 1);
        context.goal = "Relatórios";
        cache.refresh(&project, &[&project.lessons[0]], None, &context);
        assert!(cache.matches.is_empty());
        context.goal = "Cadastro";
        cache.refresh(&project, &[&project.lessons[0]], None, &context);
        project.lessons.clear();
        cache.refresh(&project, &[], None, &context);
        assert!(cache.matches.is_empty());
    }
}
