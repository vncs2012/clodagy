//! Persistent cards for a team room. An active card records progress for restoration.

use super::Template;
use crate::issues::{Issue, Source};
use serde::{Deserialize, Serialize};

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

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Board {
    pub cards: Vec<Card>,
    pub active: Option<u64>,
    last_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Card {
    pub id: u64,
    pub title: String,
    pub details: String,
    pub member: Option<usize>,
    pub status: Status,
    pub last_task: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow_failure: Option<String>,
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
        if self.details.is_empty() {
            self.title.clone()
        } else {
            format!("{}\n\n{}", self.title, self.details)
        }
    }
}

impl Board {
    pub(crate) fn is_empty(&self) -> bool {
        self.cards.is_empty() && self.active.is_none() && self.last_id == 0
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
            id,
            title: title.to_owned(),
            details: details.to_owned(),
            member,
            status: Status::Todo,
            last_task: None,
            source: None,
            review: None,
            flow_failure: None,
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
            return Err(
                "O cartão só vai para Para revisar após concluir a validação do lote.".into(),
            );
        }
        self.cards[index].status = status;
        Ok(())
    }

    pub(crate) fn remove(&mut self, id: u64) -> Result<(), String> {
        let index = self.editable_index(id)?;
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
        card.flow_failure = None;
        self.active = Some(id);
        Ok(())
    }

    pub(crate) fn finish(&mut self, success: bool, task: Option<u64>) {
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
