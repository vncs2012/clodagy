//! Project-local comparison records. Loading a record never launches a CLI or a test.
use crate::{recipe::Recipe, worktree::Worktree};
use serde::{Deserialize, Serialize};

pub(crate) mod checkout;
pub(crate) mod evidence;

#[derive(Clone, Serialize, Deserialize)]
pub struct Comparison {
    pub id: u64,
    pub objective: String,
    pub base: String,
    pub recipe: Recipe,
    pub attempts: [Attempt; 2],
    pub selected: Option<usize>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Attempt {
    pub profile: String,
    pub caption: String,
    pub tree: Option<Worktree>,
    pub task: Option<u64>,
    pub issue: Option<String>,
    pub validation: Option<Validation>,
}

impl Attempt {
    pub fn new(profile: String, caption: String) -> Self {
        Self {
            profile,
            caption,
            tree: None,
            task: None,
            issue: None,
            validation: None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Validation {
    pub task: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    pub head: String,
    pub fingerprint: String,
    pub started_at: i64,
    pub elapsed_ms: Option<u64>,
    pub code: Option<i32>,
    pub error: Option<String>,
}

pub const SIDES: [&str; 2] = ["A", "B"];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_pending_second_attempt_and_a_manual_choice_survive_round_trip_without_launch_state() {
        let record = Comparison {
            id: 17,
            objective: "Validar entrada".into(),
            base: "a".repeat(40),
            recipe: Recipe {
                name: "Verificação".into(),
                command: "cargo test".into(),
                ..Default::default()
            },
            attempts: [
                Attempt::new("codex".into(), "Codex".into()),
                Attempt::new("agy".into(), "Antigravity".into()),
            ],
            selected: Some(0),
        };
        let mut project = crate::workspace::Project::new("/proj".into());
        project.comparisons.push(record);
        let restored: crate::workspace::Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        let c = &restored.comparisons[0];
        assert_eq!(c.selected, Some(0));
        assert_eq!(c.base, "a".repeat(40));
        assert_eq!(c.recipe.command, "cargo test");
        assert!(c.attempts[1].tree.is_none() && c.attempts[1].task.is_none());
        let mut json = serde_json::to_value(restored).unwrap();
        json.as_object_mut().unwrap().remove("comparisons");
        assert!(
            serde_json::from_value::<crate::workspace::Project>(json)
                .unwrap()
                .comparisons
                .is_empty()
        );
    }
}
