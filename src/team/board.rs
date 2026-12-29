//! Persistent cards for a team room. An active card records progress for restoration.

use super::{Step, Template};
use crate::chat::models::Model;
use crate::issues::{Issue, Source};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod queue;
pub(crate) use queue::{Rules, Schedule, Strategy};

pub(crate) const MAX_CARDS: usize = 48;
pub(crate) const MAX_TITLE: usize = 120;
pub(crate) const MAX_DETAILS: usize = 1200;
const MAX_CONTEXT_BYTES: usize = 8 * 1024;
const CONTEXT_OPEN: &str = "\n\n<quadro_da_sala>\n";
const CONTEXT_CLOSE: &str = "\n</quadro_da_sala>";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Status {
    Todo,
    Doing,
    Blocked,
    Review,
    Done,
}

impl Status {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Todo => "A fazer",
            Self::Doing => "Em andamento",
            Self::Blocked => "Bloqueado",
            Self::Review => "Para revisar",
            Self::Done => "Concluído",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum ColumnMode {
    Manual,
    Confirm,
    #[default]
    Automatic,
}

/// A missing entry inherits its parent. An explicit entry with no model uses
/// the profile's own default, even when the board pins a specific model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ModelChoice {
    pub agent: String,
    pub model: Option<Model>,
    pub effort: Option<String>,
}

impl From<&Step> for ModelChoice {
    fn from(step: &Step) -> Self {
        Self {
            agent: step.agent.clone(),
            model: step.model.clone(),
            effort: step.effort.clone(),
        }
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Models(pub BTreeMap<usize, ModelChoice>);

impl Models {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    // Resolve before pruning the graph. Indices always identify original room roles.
    pub fn apply(&self, team: &Template) -> Template {
        let mut configured = team.clone();
        for (i, step) in configured.steps.iter_mut().enumerate() {
            if let Some(choice) = self.0.get(&i) {
                if step.skill_entry.is_some() {
                    step.agent.clone_from(&choice.agent);
                }
                if step.agent == choice.agent {
                    step.model.clone_from(&choice.model);
                    step.effort.clone_from(&choice.effort);
                }
            }
        }
        configured
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Board {
    pub mode: ColumnMode,
    #[serde(skip_serializing_if = "Schedule::is_default")]
    pub schedule: Schedule,
    #[serde(skip_serializing_if = "Models::is_empty")]
    pub models: Models,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub column_running: bool,
    pub cards: Vec<Card>,
    pub active: Option<u64>,
    last_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Card {
    pub id: u64,
    pub title: String,
    #[serde(default, skip_serializing_if = "Rules::is_empty")]
    pub rules: Rules,
    pub details: String,
    pub member: Option<usize>,
    pub status: Status,
    pub last_task: Option<u64>,
    #[serde(default, skip_serializing_if = "Models::is_empty")]
    pub models: Models,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow_failure: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
}

/// Evidence retained with the card even after older room rounds are archived.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Review {
    pub worktree: String,
    pub branch: String,
    pub base: String,
    pub candidate: crate::comparison::evidence::Stamp,
    pub steps: Vec<ReviewStep>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ReviewStep {
    pub role: String,
    pub state: String,
    pub task: Option<u64>,
    pub verdict: Option<String>,
    pub validation: Option<String>,
}

impl Card {
    pub(crate) fn goal(&self) -> String {
        let mut goal = if self.details.is_empty() {
            self.title.clone()
        } else {
            format!("{}\n\n{}", self.title, self.details)
        };
        if let Some((_, url)) = self.source.as_ref().and_then(Source::link)
            && !goal.split_whitespace().any(|word| word == url)
        {
            goal.push_str(&format!("\n\nIssue de origem · {url}"));
        }
        goal
    }
}

impl Board {
    pub(crate) fn is_empty(&self) -> bool {
        self.cards.is_empty()
            && self.active.is_none()
            && self.last_id == 0
            && self.models.is_empty()
            && self.schedule.is_default()
            && self.mode == ColumnMode::Automatic
    }

    pub(crate) fn set_models(&mut self, card: Option<u64>, models: Models) -> Result<(), String> {
        if self.active.is_some() {
            return Err("Aguarde o fim da execução para alterar os modelos.".into());
        }
        if let Some(id) = card {
            let i = self.editable_index(id)?;
            if matches!(self.cards[i].status, Status::Review | Status::Done) {
                return Err("Reabra o cartão antes de alterar os modelos.".into());
            }
            self.cards[i].models = models;
        } else {
            self.models = models;
        }
        Ok(())
    }

    pub(crate) fn create(
        &mut self,
        team: &Template,
        title: &str,
        details: &str,
        member: Option<usize>,
    ) -> Result<u64, String> {
        if self.cards.len() >= MAX_CARDS {
            return Err(format!("O quadro comporta até {MAX_CARDS} cartões."));
        }
        let (title, details) = validate_fields(team, title, details, member)?;
        let id = self
            .cards
            .iter()
            .fold(self.last_id, |highest, card| highest.max(card.id))
            .checked_add(1)
            .ok_or_else(|| "O quadro esgotou a numeração dos cartões.".to_owned())?;
        self.cards.push(Card {
            rules: Rules::default(),
            id,
            title: title.to_owned(),
            details: details.to_owned(),
            member,
            status: Status::Todo,
            last_task: None,
            models: Models::default(),
            source: None,
            review: None,
            flow_failure: None,
            report: None,
        });
        self.last_id = id;
        Ok(id)
    }

    pub(crate) fn contains_issue(&self, source: &Source) -> bool {
        self.cards
            .iter()
            .filter_map(|card| card.source.as_ref())
            .any(|existing| existing.matches(source))
    }

    pub(crate) fn import_issues(
        &mut self,
        team: &Template,
        issues: &[Issue],
    ) -> Result<(), String> {
        if issues.is_empty() {
            return Err("Selecione pelo menos uma issue.".into());
        }
        // Commit the entire selection only after every card has been validated.
        let mut draft = self.clone();
        let member = (team.runs_skill() && team.steps.len() == 1).then_some(0);
        for issue in issues {
            if draft.contains_issue(&issue.source) {
                return Err("Uma das issues selecionadas já está no quadro.".into());
            }
            draft.create(team, &issue.title, &issue.details, member)?;
            draft.cards.last_mut().unwrap().source = Some(issue.source.clone());
        }
        *self = draft;
        Ok(())
    }

    pub(crate) fn update(
        &mut self,
        team: &Template,
        id: u64,
        title: &str,
        details: &str,
        member: Option<usize>,
    ) -> Result<(), String> {
        let index = self.editable_index(id)?;
        let (title, details) = validate_fields(team, title, details, member)?;
        let card = &mut self.cards[index];
        if card.status == Status::Review {
            return Err("Mova o cartão para A fazer antes de editar e validar novamente.".into());
        }
        card.title = title.to_owned();
        card.details = details.to_owned();
        card.member = member;
        Ok(())
    }

    pub(crate) fn set_status(&mut self, id: u64, status: Status) -> Result<(), String> {
        let index = self.editable_index(id)?;
        if status == Status::Review && self.cards[index].status != Status::Review {
            return Err("O cartão só vai para Para revisar após a validação da entrega.".into());
        }
        if self.cards[index].status == Status::Review && status == Status::Done {
            return Err("Aprove o relatório ou revise a integração antes de concluir.".into());
        }
        self.cards[index].status = status;
        Ok(())
    }

    pub(crate) fn remove(&mut self, id: u64) -> Result<(), String> {
        let index = self.editable_index(id)?;
        if self.cards.iter().any(|c| c.rules.after.contains(&id)) {
            return Err("Remova as dependências deste cartão antes de excluí-lo.".into());
        }
        self.last_id = self.last_id.max(id);
        self.cards.remove(index);
        Ok(())
    }

    pub(crate) fn get(&self, id: u64) -> Option<&Card> {
        self.cards.iter().find(|card| card.id == id)
    }

    pub(crate) fn begin(&mut self, id: u64) -> Result<(), String> {
        self.begin_as(id, None)
    }

    /// Commit a reviewed assignment only when its own round starts.
    pub(crate) fn begin_as(&mut self, id: u64, assignment: Option<usize>) -> Result<(), String> {
        if self.active.is_some() {
            return Err("Já há um cartão em execução nesta sala.".into());
        }
        let index = self.editable_index(id)?;
        let card = &mut self.cards[index];
        if card.status == Status::Done {
            return Err("Reabra o cartão concluído para executá-lo.".into());
        }
        if assignment.is_some() && card.member.is_some() && card.member != assignment {
            return Err("O responsável pelo cartão mudou. Confira o quadro.".into());
        }
        let member = card
            .member
            .or(assignment)
            .ok_or("Defina um responsável para executar o cartão.")?;
        card.member = Some(member);
        card.status = Status::Doing;
        card.review = None;
        card.report = None;
        card.flow_failure = None;
        self.active = Some(id);
        Ok(())
    }

    pub(crate) fn begin_column(&mut self, id: u64, member: usize) -> Result<(), String> {
        if !self
            .get(id)
            .is_some_and(|c| matches!(c.status, Status::Todo | Status::Blocked))
        {
            return Err("Mova o cartão para A fazer antes de iniciar outra execução.".into());
        }
        self.begin_as(id, Some(member))?;
        self.column_running = true;
        self.cards
            .iter_mut()
            .find(|c| c.id == id)
            .unwrap()
            .last_task = None;
        Ok(())
    }

    pub(crate) fn finish_report(&mut self, task: Option<u64>, report: String) {
        self.column_running = false;
        if let Some(id) = self.active.take()
            && let Some(card) = self.cards.iter_mut().find(|c| c.id == id)
        {
            card.status = Status::Review;
            card.report = Some(report);
            card.last_task = task;
        }
    }

    pub(crate) fn approve_report(&mut self, id: u64) -> Result<(), String> {
        let i = self.editable_index(id)?;
        let card = &mut self.cards[i];
        if card.status != Status::Review
            || card.report.is_none()
            || card.review.is_some()
            || card.flow_failure.is_some()
        {
            return Err("Relatório indisponível para aprovação.".into());
        }
        card.status = Status::Done;
        Ok(())
    }

    pub(crate) fn finish(&mut self, success: bool, task: Option<u64>) {
        self.column_running = false;
        if let Some(id) = self.active.take()
            && let Some(card) = self.cards.iter_mut().find(|card| card.id == id)
        {
            card.status = if success {
                Status::Done
            } else {
                Status::Blocked
            };
            if task.is_some() {
                card.last_task = task;
            }
        }
    }

    pub(crate) fn finish_flow(
        &mut self,
        task: Option<u64>,
        review: Option<Review>,
        failure: Option<&str>,
    ) {
        self.column_running = false;
        if let Some(id) = self.active.take()
            && let Some(card) = self.cards.iter_mut().find(|card| card.id == id)
        {
            card.status = if failure.is_none() && review.is_some() {
                Status::Review
            } else {
                Status::Blocked
            };
            card.last_task = task.or(card.last_task);
            card.review = review;
            card.flow_failure = (card.status == Status::Blocked).then(|| {
                crate::chat::excerpt(failure.unwrap_or("O cartão terminou sem evidências."), 4096)
            });
        }
    }

    pub(crate) fn context(&self, team: &Template) -> String {
        if self.cards.is_empty() {
            return String::new();
        }
        let mut cards: Vec<_> = self.cards.iter().collect();
        cards.sort_by_key(|card| (self.active != Some(card.id), card.status == Status::Done));

        let mut context = format!("{CONTEXT_OPEN}{{\"cartoes\":[");
        let suffix = |omitted| format!("],\"cartoes_omitidos\":{omitted}}}{CONTEXT_CLOSE}");
        let limit = MAX_CONTEXT_BYTES - suffix(cards.len()).len();
        let mut included = 0;
        for card in cards {
            let active = self.active == Some(card.id);
            let role = card
                .member
                .and_then(|index| team.steps.get(index))
                .map(|step| step.role.as_str());
            let serialize = |details: Option<&str>| {
                let mut entry = serde_json::json!({
                    "id": card.id,
                    "titulo": card.title,
                    "detalhes": details,
                    "papel": role,
                    "status": card.status.label(),
                    "em_execucao": active,
                });
                if details.is_none() {
                    entry["detalhes_omitidos"] = true.into();
                }
                // Keep the delimiters outside all JSON string values.
                entry
                    .to_string()
                    .replace('<', "\\u003c")
                    .replace('>', "\\u003e")
            };
            let separator = if included == 0 { "" } else { "," };
            let remaining = limit.saturating_sub(context.len() + separator.len());
            let mut entry = serialize(Some(&card.details));
            if entry.len() > remaining && !card.details.is_empty() {
                entry = serialize(None);
            }
            if entry.len() <= remaining {
                context.push_str(separator);
                context.push_str(&entry);
                included += 1;
            }
        }
        context.push_str(&suffix(self.cards.len() - included));
        context
    }

    fn editable_index(&self, id: u64) -> Result<usize, String> {
        if self.active == Some(id) {
            return Err("Aguarde a execução deste cartão terminar.".into());
        }
        self.cards
            .iter()
            .position(|card| card.id == id)
            .ok_or_else(|| "Cartão não encontrado.".to_owned())
    }
}

fn validate_fields<'a>(
    team: &Template,
    title: &'a str,
    details: &'a str,
    member: Option<usize>,
) -> Result<(&'a str, &'a str), String> {
    let title = title.trim();
    let details = details.trim();
    if title.is_empty() || title.chars().count() > MAX_TITLE {
        return Err(format!("Informe um título de até {MAX_TITLE} caracteres."));
    }
    if details.chars().count() > MAX_DETAILS {
        return Err(format!("Escreva detalhes de até {MAX_DETAILS} caracteres."));
    }
    if member.is_some_and(|index| team.steps.get(index).is_none()) {
        return Err("O papel selecionado não existe nesta equipe.".into());
    }
    Ok((title, details))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::Step;
    use serde_json::{Value, json};

    fn team() -> Template {
        Template {
            steps: vec![Step {
                role: "Revisão".into(),
                ..Step::default()
            }],
            ..Template::default()
        }
    }

    #[test]
    fn pinned_card_overrides_board_and_profile_defaults_across_reload() {
        let mut team = team();
        let step = &mut team.steps[0];
        step.skill_entry = Some("SKILL.md".into());
        step.agent = "claude".into();
        let mut board = Board::default();
        let mut choice = ModelChoice::from(&*step);
        choice.agent = "codex".into();
        choice.model = Some(serde_json::from_value(json!({"id":"test","name":"Teste"})).unwrap());
        choice.effort = Some("high".into());
        board
            .set_models(None, Models(BTreeMap::from([(0, choice.clone())])))
            .unwrap();
        assert!(!board.is_empty());
        let id = board.create(&team, "Primeiro", "", Some(0)).unwrap();
        let second = board.create(&team, "Segundo", "", Some(0)).unwrap();
        let original = ModelChoice::from(&team.steps[0]);
        board
            .set_models(Some(id), Models(BTreeMap::from([(0, original.clone())])))
            .unwrap();
        let mut restored: Board =
            serde_json::from_str(&serde_json::to_string(&board).unwrap()).unwrap();
        let effective = |b: &Board, id| {
            let plan = b.get(id).unwrap().models.apply(&b.models.apply(&team));
            assert_eq!(plan.steps[0].skill_entry, team.steps[0].skill_entry);
            ModelChoice::from(&plan.steps[0])
        };
        assert_eq!(effective(&restored, id), original);
        assert_eq!(effective(&restored, second), choice);
        restored.set_models(Some(id), Models::default()).unwrap();
        assert_eq!(effective(&restored, id), choice);
        restored.set_models(None, Models::default()).unwrap();
        assert_eq!(effective(&restored, id), original);
        assert_eq!(team.steps[0].agent, "claude");
        restored.begin(id).unwrap();
        assert!(restored.set_models(None, Models::default()).is_err());
        assert!(restored.set_models(Some(id), Models::default()).is_err());
    }

    #[test]
    fn role_choices_only_affect_the_matching_step_and_profile() {
        let mut team = team();
        team.steps.push(Step {
            role: "QA".into(),
            agent: "codex".into(),
            ..Default::default()
        });
        let mut qa = ModelChoice::from(&team.steps[1]);
        qa.effort = Some("medium".into());
        let overrides = Models(BTreeMap::from([(1, qa)]));
        let plan = overrides.apply(&team);
        assert!(plan.steps[0] == team.steps[0]);
        assert_eq!(plan.steps[1].effort.as_deref(), Some("medium"));
        team.steps[1].agent = "claude".into();
        assert!(overrides.apply(&team) == team);
    }

    #[test]
    fn review_evidence_survives_reload_and_is_cleared_on_a_new_attempt() {
        let team = team();
        let mut board = Board::default();
        let id = board.create(&team, "Corrigir", "", Some(0)).unwrap();
        board.begin(id).unwrap();
        let review = Review {
            worktree: "/tmp/checkout".into(),
            branch: "clodagy/card".into(),
            base: "base".into(),
            candidate: crate::comparison::evidence::Stamp {
                head: "head".into(),
                fingerprint: "v1:example".into(),
            },
            steps: vec![ReviewStep {
                role: "Testes".into(),
                state: "Concluída".into(),
                task: Some(42),
                verdict: Some("Aprovado".into()),
                validation: Some("cargo test".into()),
            }],
        };
        board.finish_flow(Some(42), Some(review.clone()), None);
        let mut restored: Board =
            serde_json::from_value(serde_json::to_value(&board).unwrap()).unwrap();
        assert_eq!(restored.get(id).unwrap().status, Status::Review);
        assert_eq!(restored.get(id).unwrap().review, Some(review.clone()));
        restored.set_status(id, Status::Todo).unwrap();
        restored.begin(id).unwrap();
        assert_eq!(restored.get(id).unwrap().review, None);
        restored.finish_flow(None, Some(review), Some("Parecer reprovado"));
        assert_eq!(restored.get(id).unwrap().status, Status::Blocked);
        assert!(restored.get(id).unwrap().review.is_some());
        assert_eq!(
            restored.get(id).unwrap().flow_failure.as_deref(),
            Some("Parecer reprovado")
        );
        assert!(restored.set_status(id, Status::Review).is_err());
    }

    fn context_data(text: &str) -> Value {
        let json = text
            .strip_prefix(CONTEXT_OPEN)
            .and_then(|text| text.strip_suffix(CONTEXT_CLOSE))
            .unwrap();
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn active_card_is_protected_and_finish_sets_the_execution_result() {
        let team = team();
        let mut board = Board::default();
        let first = board
            .create(&team, " Revisar ", " Corrigir ", Some(0))
            .unwrap();
        let second = board.create(&team, "Entregar", "", Some(0)).unwrap();
        assert_eq!(board.get(first).unwrap().status, Status::Todo);
        assert_eq!(board.get(first).unwrap().goal(), "Revisar\n\nCorrigir");
        assert_eq!(board.get(second).unwrap().goal(), "Entregar");
        board.begin(first).unwrap();
        assert_eq!(board.active, Some(first));
        assert_eq!(board.get(first).unwrap().status, Status::Doing);
        assert!(board.begin(second).is_err());
        assert!(board.update(&team, first, "Outro", "", None).is_err());
        assert!(board.set_status(first, Status::Done).is_err());
        assert!(board.remove(first).is_err());
        board.update(&team, second, "Enviar", "", Some(0)).unwrap();
        board.finish(false, Some(100));
        assert_eq!(board.active, None);
        assert_eq!(board.get(first).unwrap().status, Status::Blocked);
        assert_eq!(board.get(first).unwrap().last_task, Some(100));
        board.begin(first).unwrap();
        board.finish(true, Some(101));
        assert_eq!(board.get(first).unwrap().status, Status::Done);
        assert_eq!(board.get(first).unwrap().last_task, Some(101));
        assert!(board.begin(first).is_err());
        board.set_status(first, Status::Todo).unwrap();
        board.begin(first).unwrap();
        board.finish(false, None);
        assert_eq!(board.get(first).unwrap().last_task, Some(101));
    }

    #[test]
    fn board_rejects_invalid_fields_and_enforces_unicode_and_capacity_limits() {
        let team = team();
        let mut board = Board::default();
        let title = "é".repeat(MAX_TITLE);
        let details = "💡".repeat(MAX_DETAILS);
        assert!(board.create(&team, " \n\t ", "", None).is_err());
        assert!(board.create(&team, &format!("{title}x"), "", None).is_err());
        assert!(
            board
                .create(&team, "T", &format!("{details}x"), None)
                .is_err()
        );
        assert!(board.create(&team, "T", "", Some(1)).is_err());
        let id = board.create(&team, &title, &details, None).unwrap();
        assert!(board.begin(id).is_err());
        assert!(board.update(&team, id, "T", "", Some(usize::MAX)).is_err());
        assert_eq!(board.get(id).unwrap().title, title);
        for _ in 1..MAX_CARDS {
            board.create(&team, "T", "", None).unwrap();
        }
        assert!(board.create(&team, "T", "", None).is_err());
        assert!(board.begin(999).is_err());
        assert!(board.set_status(999, Status::Todo).is_err());
        assert!(board.remove(999).is_err());
        assert!(board.update(&team, 999, "T", "", None).is_err());
        board.remove(id).unwrap();
        assert!(board.create(&team, "T", "", None).unwrap() > MAX_CARDS as u64);
    }

    #[test]
    fn persistence_preserves_monotonic_ids_and_restoration_interrupts_only_the_active_card() {
        let team = team();
        let mut board: Board = serde_json::from_value(json!({})).unwrap();
        assert!(board.is_empty());
        let first = board.create(&team, "Revisar", "", Some(0)).unwrap();
        let second = board.create(&team, "Manual", "", None).unwrap();
        board.begin(first).unwrap();
        board.set_status(second, Status::Doing).unwrap();

        let mut restored: Board =
            serde_json::from_value(serde_json::to_value(&board).unwrap()).unwrap();
        assert_eq!(restored.cards, board.cards);
        assert_eq!(restored.active, Some(first));
        restored.finish(false, None);
        restored.finish(true, Some(100));
        assert_eq!(restored.active, None);
        assert_eq!(restored.get(first).unwrap().status, Status::Blocked);
        assert_eq!(restored.get(first).unwrap().last_task, None);
        assert_eq!(restored.get(second).unwrap().status, Status::Doing);
        restored.remove(first).unwrap();
        restored.remove(second).unwrap();
        assert!(!restored.is_empty());
        assert_eq!(restored.context(&team), "");

        let mut empty: Board =
            serde_json::from_value(serde_json::to_value(restored).unwrap()).unwrap();
        assert_eq!(empty.create(&team, "Novo", "", None).unwrap(), second + 1);

        let mut stale: Board = serde_json::from_value(json!({ "active": 999 })).unwrap();
        stale.finish(false, None);
        assert!(stale.is_empty());
    }

    #[test]
    fn column_execution_is_explicit_and_never_restarts_after_restoration() {
        let mut room = crate::team::room::Room::new(team(), "local".into());
        let board = &mut room.board;
        let id = board.create(&room.team, "Primeiro", "", None).unwrap();
        assert_eq!(board.mode, ColumnMode::Automatic);
        board.set_status(id, Status::Doing).unwrap();
        assert!(!board.column_running);
        assert!(board.begin_column(id, 0).is_err());
        board.set_status(id, Status::Todo).unwrap();
        board.begin_column(id, 0).unwrap();
        assert!(board.begin_column(id, 0).is_err());
        let mut restored: crate::team::room::Room =
            serde_json::from_value(serde_json::to_value(&room).unwrap()).unwrap();
        restored.interrupt();
        assert!(!restored.board.column_running);
        assert_eq!(restored.board.get(id).unwrap().status, Status::Blocked);
        assert!(restored.board.get(id).unwrap().flow_failure.is_some());
        restored.board.begin_column(id, 0).unwrap();
        restored.board.finish_report(Some(12), "Diagnóstico".into());
        assert!(restored.board.set_status(id, Status::Done).is_err());
        restored.board.approve_report(id).unwrap();
        assert_eq!(restored.board.get(id).unwrap().status, Status::Done);
        assert!(restored.board.approve_report(id).is_err());
    }

    #[test]
    fn room_mode_and_canonical_issue_link_survive_reload() {
        let mut board = Board::default();
        board.mode = ColumnMode::Confirm;
        assert!(!board.is_empty());
        let url = "https://gitlab.example.com/grupo/demo/-/issues/71";
        let issue = Issue {
            title: "Cadastro".into(),
            details: "Descrição".into(),
            shortened: false,
            source: serde_json::from_value(json!({"url":url,"labels":[]})).unwrap(),
        };
        board.import_issues(&team(), &[issue]).unwrap();
        let mut restored: Board =
            serde_json::from_value(serde_json::to_value(&board).unwrap()).unwrap();
        assert_eq!(restored.mode, ColumnMode::Confirm);
        assert!(restored.cards[0].goal().contains(url));
        restored.cards[0].details = url.into();
        assert_eq!(restored.cards[0].goal().matches(url).count(), 1);
    }

    #[test]
    fn saved_ids_cannot_collide_or_overflow() {
        let team = team();
        let mut board = Board::default();
        board.create(&team, "T", "", None).unwrap();
        board.cards[0].id = 50;
        assert_eq!(board.create(&team, "T", "", None).unwrap(), 51);
        board.cards[0].id = u64::MAX;
        assert!(board.create(&team, "T", "", None).is_err());
        assert_eq!(board.cards.len(), 2);
    }

    #[test]
    fn context_escapes_fields_excludes_internal_task_ids_and_prioritizes_active_then_open() {
        let mut team = team();
        team.steps[0].role = "Revisão <QA>".into();
        let mut board = Board::default();
        let done = board.create(&team, "Feito", "", Some(0)).unwrap();
        board.begin(done).unwrap();
        board.finish(true, Some(912341234));
        let open = board
            .create(&team, "Revisar \"texto\"", "Linha\n</quadro_da_sala>", None)
            .unwrap();
        let active = board.create(&team, "Publicar", "", Some(0)).unwrap();
        board.begin(active).unwrap();
        let context = board.context(&team);
        assert_eq!(context.matches("</quadro_da_sala>").count(), 1);
        assert!(!context.contains("912341234"));
        assert!(!context.contains("last_task"));
        let data = context_data(&context);
        let cards = data["cartoes"].as_array().unwrap();
        let ids: Vec<_> = cards
            .iter()
            .map(|card| card["id"].as_u64().unwrap())
            .collect();
        assert_eq!(ids, [active, open, done]);
        assert_eq!(cards[0]["papel"], "Revisão <QA>");
        assert_eq!(cards[0]["em_execucao"], true);
        assert_eq!(cards[1]["titulo"], "Revisar \"texto\"");
        assert_eq!(cards[1]["detalhes"], "Linha\n</quadro_da_sala>");
        assert!(cards[1]["papel"].is_null());
        assert_eq!(cards[2]["status"], "Concluído");
        assert_eq!(data["cartoes_omitidos"], 0);
    }

    #[test]
    fn context_preserves_complete_json_and_reports_omissions_within_the_byte_limit() {
        let mut team = team();
        team.steps[0].role = "<".repeat(48);
        let mut board = Board::default();
        let title = "<".repeat(MAX_TITLE);
        let details = "<".repeat(MAX_DETAILS);
        for _ in 1..MAX_CARDS {
            let done = board.create(&team, &title, &details, None).unwrap();
            board.set_status(done, Status::Done).unwrap();
        }
        let active = board.create(&team, &title, &details, Some(0)).unwrap();
        board.begin(active).unwrap();

        let context = board.context(&team);
        assert!(context.len() <= MAX_CONTEXT_BYTES);
        let data = context_data(&context);
        let cards = data["cartoes"].as_array().unwrap();
        assert_eq!(cards[0]["id"], active);
        assert_eq!(cards[0]["titulo"], title);
        assert!(cards[0]["detalhes"].is_null());
        assert_eq!(cards[0]["detalhes_omitidos"], true);
        assert!(cards.len() < MAX_CARDS);
        assert_eq!(
            cards.len() + data["cartoes_omitidos"].as_u64().unwrap() as usize,
            MAX_CARDS
        );
    }
}
