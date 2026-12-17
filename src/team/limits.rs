//! Round limits and the measured token budget for one execution chain.
use super::{Receipt, Run, correction, history::Kind};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Copy, Clone, PartialEq, Eq, Debug)]
#[serde(default)]
pub struct Limits {
    pub concurrent: u16,
    pub rounds: u16,
    pub retries: u16,
    pub tokens: u64,
    pub warn_percent: u16,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            concurrent: 0,
            rounds: 0,
            retries: 0,
            tokens: 0,
            warn_percent: 90,
        }
    }
}

impl Limits {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn correction_limit(&self) -> usize {
        if self.retries == 0 {
            correction::MAX_RETRIES
        } else {
            usize::from(self.retries.min(8))
        }
    }
}

/// The round counts include the current round. Stored usage includes only
/// earlier rounds; use `total` to add the current round's receipts.
#[derive(Serialize, Deserialize, Copy, Clone, PartialEq, Eq, Default, Debug)]
#[serde(default)]
pub struct Budget {
    pub rounds: u32,
    pub retries: u32,
    pub tokens: u64,
    pub measured: u32,
    pub started: u32,
    pub partial: bool,
}

impl Budget {
    pub fn first() -> Self {
        Self {
            rounds: 1,
            ..Self::default()
        }
    }

    pub fn total(run: &Run) -> Self {
        let mut budget = run.info.budget;
        if budget == Self::default() {
            budget = Self::legacy(run);
        }
        budget.rounds = budget.rounds.max(1);
        budget.include(&run.steps);
        budget.partial |= budget.measured < budget.started;
        budget
    }

    fn legacy(run: &Run) -> Self {
        let previous = u32::try_from(run.previous.len()).unwrap_or(u32::MAX);
        let corrections = previous.max(u32::from(run.info.kind == Kind::Correction));
        // A legacy resume did not append its predecessor to `previous`.
        let resumed = u32::from(run.info.kind == Kind::Resume);
        let mut budget = Self {
            rounds: 1_u32.saturating_add(corrections).saturating_add(resumed),
            retries: corrections,
            partial: corrections > previous || resumed > 0,
            ..Self::default()
        };
        for attempt in &run.previous {
            let before = budget.measured;
            budget.include(&attempt.steps);
            budget.partial |= budget.measured == before;
        }
        budget
    }

    fn include(&mut self, steps: &[Receipt]) {
        for step in steps.iter().filter(|step| step.started_task().is_some()) {
            self.started = self.started.saturating_add(1);
            if let Some(usage) = step.usage
                && let Some(tokens) = usage.tokens
            {
                self.measured = self.measured.saturating_add(1);
                self.tokens = self.tokens.saturating_add(tokens.total());
                self.partial |= usage.partial;
            } else {
                self.partial = true;
            }
        }
    }

    pub fn next(old: &Run, kind: Kind) -> Self {
        if kind == Kind::Round {
            return Self::first();
        }
        let mut budget = Self::total(old);
        budget.rounds = budget.rounds.saturating_add(1);
        budget.retries = budget
            .retries
            .saturating_add(u32::from(kind == Kind::Correction));
        budget
    }

    pub fn allowed(&self, limits: Limits) -> Result<(), String> {
        if limits.rounds > 0 && self.rounds > u32::from(limits.rounds) {
            return Err(if limits.rounds == 1 {
                "Esta execução atingiu o limite de uma rodada.".into()
            } else {
                format!(
                    "Esta execução atingiu o limite de {} rodadas.",
                    number(u64::from(limits.rounds))
                )
            });
        }
        let corrections = limits.correction_limit() as u32;
        if self.retries > corrections {
            return Err(if corrections == 1 {
                "Esta execução atingiu o limite de uma correção.".into()
            } else {
                format!("Esta execução atingiu o limite de {corrections} correções.")
            });
        }
        if limits.tokens > 0 && self.tokens >= limits.tokens {
            return Err(format!(
                "O consumo medido atingiu o limite de {}.",
                token_label(limits.tokens)
            ));
        }
        Ok(())
    }

    pub fn usage_label(&self) -> String {
        let partial = if self.partial || self.measured < self.started {
            " · medição parcial"
        } else {
            ""
        };
        if self.measured == 0 && self.tokens == 0 {
            return format!("Consumo de tokens ainda sem medição{partial}");
        }
        let coverage = if self.measured == 1 && self.started == 1 {
            "1 etapa medida".to_owned()
        } else {
            format!(
                "{} de {} etapas medidas",
                number(u64::from(self.measured)),
                number(u64::from(self.started))
            )
        };
        format!("{} · {coverage}{partial}", token_label(self.tokens))
    }
}

fn token_label(tokens: u64) -> String {
    if tokens == 1 {
        "1 token".into()
    } else {
        format!("{} tokens", number(tokens))
    }
}

fn number(n: u64) -> String {
    let digits = n.to_string();
    let mut grouped = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chat::meter::{Tokens, Total},
        team::{Step, Template, correction::Attempt},
    };

    fn run() -> Run {
        let step = Step {
            role: "Implementação".into(),
            agent: "codex".into(),
            instruction: "Confira o cadastro.".into(),
            ..Default::default()
        };
        let team = Template {
            name: "Oficina".into(),
            steps: vec![step.clone(), step],
            ..Default::default()
        };
        Run::new(1, &team, "Conferir cadastro", false).unwrap()
    }

    fn measured(step: &mut Receipt, task: u64, input: u64) {
        step.task = Some(task);
        step.usage = Some(Total {
            tokens: Some(Tokens {
                input,
                ..Tokens::default()
            }),
            ..Total::default()
        });
    }

    #[test]
    fn missing_configuration_deserializes_with_existing_correction_default() {
        let parsed: Limits = serde_json::from_str("{}").unwrap();
        assert!(parsed.is_default());
        assert_eq!(parsed.warn_percent, 90);
        assert_eq!(parsed.correction_limit(), correction::MAX_RETRIES);
        let parsed: Limits = serde_json::from_str(r#"{"retries":65535,"warn_percent":0}"#).unwrap();
        assert!(!parsed.is_default());
        assert_eq!(parsed.warn_percent, 0);
        assert_eq!(parsed.correction_limit(), 8);
        assert_eq!(
            serde_json::from_str::<Budget>("{}").unwrap(),
            Budget::default()
        );
    }

    #[test]
    fn missing_and_partial_usage_are_distinct_from_measured_zero() {
        let mut run = run();
        run.info.budget = Budget::first();
        assert!(!Budget::total(&run).partial);
        run.steps[0].task = Some(2);
        run.steps[0].usage = Some(Total::default());
        let unknown = Budget::total(&run);
        assert_eq!(
            (unknown.tokens, unknown.started, unknown.measured),
            (0, 1, 0)
        );
        assert!(unknown.partial);
        assert!(!unknown.usage_label().contains("0 tokens"));

        measured(&mut run.steps[0], 2, 0);
        let zero = Budget::total(&run);
        assert_eq!((zero.tokens, zero.started, zero.measured), (0, 1, 1));
        assert!(!zero.partial);
        assert!(zero.usage_label().contains("0 tokens"));

        run.steps[0].usage.as_mut().unwrap().partial = true;
        assert!(Budget::total(&run).partial);
    }

    #[test]
    fn past_usage_is_counted_once_when_an_execution_has_a_persisted_budget() {
        let mut old = run();
        old.info.budget = Budget::first();
        measured(&mut old.steps[0], 2, 1_234);
        let mut correction = run();
        correction.info.kind = Kind::Correction;
        correction.info.budget = Budget::next(&old, Kind::Correction);
        correction.previous.push(Attempt {
            steps: old.steps,
            failed: 0,
            developer: 0,
            reason: "Conferir de novo".into(),
        });
        measured(&mut correction.steps[0], 3, 2_000);
        let resume = Budget::next(&correction, Kind::Resume);
        assert_eq!((resume.rounds, resume.retries), (3, 1));
        assert_eq!(
            (resume.tokens, resume.started, resume.measured),
            (3_234, 2, 2)
        );
        assert_eq!(resume.usage_label(), "3.234 tokens · 2 de 2 etapas medidas");
        assert_eq!(Budget::next(&correction, Kind::Round), Budget::first());
    }

    #[test]
    fn a_legacy_resume_retains_corrections_and_marks_missing_measurements() {
        let mut earlier = run();
        measured(&mut earlier.steps[0], 2, 1_000);
        earlier.steps[1].task = Some(3);
        let mut old = run();
        old.info.kind = Kind::Resume;
        old.info.location = "pasta registrada".into();
        old.previous.push(Attempt {
            steps: earlier.steps,
            failed: 1,
            developer: 0,
            reason: "Conferir de novo".into(),
        });
        measured(&mut old.steps[0], 4, 1_010);
        let budget = Budget::next(&old, Kind::Correction);
        assert_eq!((budget.rounds, budget.retries), (4, 2));
        assert_eq!(
            (budget.tokens, budget.started, budget.measured),
            (2_010, 3, 2)
        );
        assert!(budget.partial);
    }

    #[test]
    fn thresholds_are_inclusive_for_round_counts_and_exclusive_for_tokens() {
        let limits = Limits {
            rounds: 2,
            retries: 1,
            tokens: 9_000,
            ..Limits::default()
        };
        let mut budget = Budget {
            rounds: 2,
            retries: 1,
            tokens: 8_999,
            ..Budget::default()
        };
        assert!(budget.allowed(limits).is_ok());
        budget.rounds += 1;
        assert!(budget.allowed(limits).unwrap_err().contains("rodadas"));
        budget.rounds -= 1;
        budget.retries += 1;
        assert!(budget.allowed(limits).unwrap_err().contains("uma correção"));
        budget.retries -= 1;
        budget.tokens += 1;
        budget.partial = true;
        assert!(budget.allowed(limits).unwrap_err().contains("9.000 tokens"));
    }

    #[test]
    fn counters_saturate_on_the_next_correction() {
        let mut old = run();
        old.info.budget = Budget {
            rounds: u32::MAX,
            retries: u32::MAX,
            tokens: u64::MAX,
            started: u32::MAX,
            measured: u32::MAX,
            partial: false,
        };
        measured(&mut old.steps[0], 2, 1);
        let budget = Budget::next(&old, Kind::Correction);
        assert_eq!(budget, old.info.budget);
    }
}
