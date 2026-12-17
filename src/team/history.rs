//! The archive retains evidence and links, never the authority to dispatch.
use super::{Receipt, Run, State};
use serde::{Deserialize, Serialize};

pub const LIMIT: usize = 24;
#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Round,
    Correction,
    Resume,
}
impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Round => "Execução",
            Self::Correction => "Correção",
            Self::Resume => "Retomada",
        }
    }
}
/// Cost reference for a completed step omitted from a continuation. These
/// counters are historical, never a new charge or a credit to the budget.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reuse {
    pub role: String,
    pub executor: String,
    pub tokens: Option<u64>,
    pub partial: bool,
}

impl Reuse {
    pub fn omitted(previous: &Run, selected: &[usize]) -> Vec<Self> {
        // Only the immediately preceding round is relevant. A second retry
        // must not claim the same skipped step from the initial plan again.
        previous
            .steps
            .iter()
            .enumerate()
            .filter(|(i, s)| !selected.contains(i) && s.state == State::Done && s.task.is_some())
            .map(|(_, s)| Self {
                role: s.role.clone(),
                executor: s.executor.clone(),
                tokens: s.usage.and_then(|total| total.tokens).map(|t| t.total()),
                partial: s.usage.is_some_and(|total| total.partial),
            })
            .collect()
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Info {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub distributed: bool,
    /// Identity of the local skill launcher. Older rooms only recorded its profile ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) skill_profile: Option<u64>,
    #[serde(
        default,
        skip_serializing_if = "super::collaboration::Discussion::is_empty"
    )]
    pub(crate) discussion: super::collaboration::Discussion,
    /// The mobile summary can identify the card without copying its description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) card_title: Option<String>,
    /// None indicates that this version of the receipt predates tracking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reuse: Option<Vec<Reuse>>,
    #[serde(default)]
    pub budget: crate::team::limits::Budget,
    pub started_at: Option<i64>,
    pub kind: Kind,
    pub location: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sequential: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    #[serde(
        default,
        skip_serializing_if = "super::collaboration::Discussion::is_empty"
    )]
    pub(crate) discussion: super::collaboration::Discussion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reuse: Option<Vec<Reuse>>,
    pub parent: u64,
    pub name: String,
    pub goal: String,
    pub started_at: Option<i64>,
    pub kind: Kind,
    pub steps: Vec<Receipt>,
    pub constraints: String,
    pub criteria: String,
}

impl Entry {
    fn archive(run: &Run, mut steps: Vec<Receipt>, kind: Kind) -> Self {
        for step in &mut steps {
            step.approved = false;
            step.validation_recipe = None;
        }
        Self {
            discussion: Default::default(),
            reuse: run.info.reuse.clone(),
            parent: run.parent,
            name: run.name.clone(),
            goal: run.goal.clone(),
            started_at: run.info.started_at,
            kind,
            steps,
            constraints: run.constraints.clone(),
            criteria: run.criteria.clone(),
        }
    }
}
pub fn replace(slot: &mut Option<Run>, history: &mut Vec<Entry>, next: Run) {
    if let Some(old) = slot.replace(next) {
        archive(history, old);
    }
}
pub fn archive(history: &mut Vec<Entry>, mut old: Run) {
    // Import any pre-archive corrections once on first replacement.
    let mut kind = old.info.kind;
    if old.info.location.is_empty() {
        for attempt in std::mem::take(&mut old.previous) {
            history.push(Entry::archive(&old, attempt.steps, kind));
            kind = Kind::Correction;
        }
    }
    let steps = std::mem::take(&mut old.steps);
    let mut entry = Entry::archive(&old, steps, kind);
    entry.discussion = old.info.discussion;
    history.push(entry);
    history.drain(..history.len().saturating_sub(LIMIT));
}

pub fn status(steps: &[Receipt]) -> (&'static str, State) {
    for (state, label) in [
        (State::AwaitingApproval, "Aguardando liberação"),
        (State::AwaitingVerdict, "Aguardando verificação"),
        (State::Running, "Em execução"),
        (State::Waiting, "Aguardando"),
        (State::Rejected, "Reprovada"),
        (State::Failed, "Com falha"),
        (State::Interrupted, "Interrompida"),
        (State::Blocked, "Bloqueada"),
        (State::Cancelled, "Cancelada"),
    ] {
        if steps.iter().any(|s| s.state == state) {
            return (label, state);
        }
    }
    ("Concluída", State::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{Step, Template};

    #[test]
    fn fresh_run_on_same_task_keeps_comments_only_in_archive() {
        let mut before = run(1);
        before
            .info
            .discussion
            .add(None, "nota privada da rodada")
            .unwrap();
        let id = before.info.discussion.id;
        let mut current = Some(before);
        let mut history = Vec::new();
        replace(&mut current, &mut history, run(2));
        let next = current.unwrap();
        assert_eq!(next.parent, history[0].parent);
        assert!(next.info.discussion.id != id);
        assert!(next.info.discussion.is_empty());
        assert_eq!(
            history[0].discussion.comments[0].text,
            "nota privada da rodada"
        );
        let saved = serde_json::to_value(&next).unwrap();
        assert!(saved["info"].get("discussion").is_none());
    }

    fn run(i: u64) -> Run {
        let team = Template {
            name: "Oficina".into(),
            steps: vec![Step {
                role: "Implementação".into(),
                agent: "codex".into(),
                instruction: "Instrução exclusiva do plano".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut r = Run::new(1, &team, &format!("Pedido {i}"), false).unwrap();
        r.steps[0].task = Some(i + 2);
        r.steps[0].state = State::Interrupted;
        r.steps[0].approved = true;
        r.info.location = "pasta-interna".into();
        r
    }

    #[test]
    fn archived_receipts_keep_task_links_but_not_a_plan_or_approval() {
        let mut slot = Some(run(0));
        let mut history = Vec::new();
        replace(&mut slot, &mut history, run(1));
        assert_eq!(history.len(), 1);
        assert!(!history[0].steps[0].approved);
        let text = serde_json::to_string(&history).unwrap();
        assert!(!text.contains("pasta-interna") && !text.contains("Instrução exclusiva"));
        let restored: Vec<Entry> = serde_json::from_str(&text).unwrap();
        assert_eq!(restored[0].steps[0].task, Some(2));
        assert_eq!(status(&restored[0].steps).1, State::Interrupted);
        assert_eq!(slot.unwrap().plan.len(), 1);
    }

    #[test]
    fn reuse_only_counts_completed_measured_or_unknown_work_left_out_of_the_next_plan() {
        use crate::chat::meter::{Tokens, Total};
        let mut old = run(0);
        let mut done = old.steps[0].clone();
        done.state = State::Done;
        done.usage = Some(Total {
            tokens: Some(Tokens {
                input: 100,
                cache_read: 20,
                cache_write: 8,
                output: 11,
            }),
            partial: true,
            ..Total::default()
        });
        old.steps = vec![done.clone(); 6];
        old.steps[1].task = Some(3);
        old.steps[1].usage = None;
        old.steps[2].task = None;
        old.steps[3].state = State::Interrupted;
        old.steps[4].state = State::Cancelled;
        old.steps[5].task = Some(4);
        let reuse = Reuse::omitted(&old, &[5]);
        assert_eq!(reuse.len(), 2);
        assert_eq!(reuse[0].tokens, Some(139));
        assert!(reuse[0].partial);
        assert_eq!(reuse[1].tokens, None);
        assert_eq!(reuse[0].role, done.role);
        assert_eq!(reuse[0].executor, done.executor);

        let mut next = run(1);
        next.info.kind = Kind::Resume;
        next.info.reuse = Some(reuse.clone());
        // Only steps newly skipped on the following attempt may contribute.
        assert!(Reuse::omitted(&next, &[0]).is_empty());
        let mut history = Vec::new();
        archive(&mut history, next);
        let saved = serde_json::to_value(&history[0]).unwrap();
        let restored: Entry = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.reuse, Some(reuse));
    }

    #[test]
    fn a_local_dispatch_error_with_an_unsent_draft_is_not_a_worker_turn() {
        let mut step = run(0).steps.pop().unwrap();
        step.state = State::Failed;
        assert_eq!(step.started_task(), Some(2));
        step.error = Some("A pasta mudou antes do envio.".into());
        assert_eq!(step.started_task(), None);
        step.state = State::Interrupted;
        assert_eq!(step.started_task(), Some(2));
    }

    #[test]
    fn old_rounds_have_no_reuse_record_while_a_tracked_empty_round_does() {
        let old = run(0);
        let json = serde_json::to_value(&old).unwrap();
        assert!(json["info"].get("reuse").is_none());
        let mut restored: Run = serde_json::from_value(json).unwrap();
        assert_eq!(restored.info.reuse, None);
        restored.info.reuse = Some(Vec::new());
        let mut history = Vec::new();
        archive(&mut history, restored);
        assert_eq!(
            serde_json::to_value(&history[0]).unwrap()["reuse"],
            serde_json::json!([])
        );
    }

    #[test]
    fn history_is_bounded_and_scoped_to_the_replaced_slot() {
        let mut a = crate::workspace::Project::new("/tmp/a".into());
        let b = crate::workspace::Project::new("/tmp/b".into());
        for i in 0..(LIMIT as u64 + 4) {
            replace(&mut a.team_run, &mut a.team_history, run(i));
        }
        assert_eq!(a.team_history.len(), LIMIT);
        assert_eq!(a.team_history[0].goal, "Pedido 3");
        assert!(b.team_history.is_empty());
    }
}
