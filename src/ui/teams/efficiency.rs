//! Local, opt-in measurements and dispatch boundaries for team workers.
//! No polling of providers, delayed sends or automatic retries.
mod panel;
use super::*;
use crate::{
    team::{
        Pause, Receipt,
        history::Kind,
        limits::{Budget, Limits},
    },
    ui::{
        conversation::meter::number,
        usage::{Quota, Usage},
    },
};
use std::time::Instant;

#[derive(Default)]
pub(super) struct Control {
    panel: Option<panel::Panel>,
    // Keep the actual profile identity, not just the provider family.
    signals: HashMap<String, (Agent, Quota)>,
}

impl super::Controller {
    pub(in crate::ui) fn observe_quota(&mut self, agent: &Agent, signal: Quota) {
        self.efficiency.observe(agent, signal);
    }
}

impl Control {
    pub(super) fn observe(&mut self, agent: &Agent, signal: Quota) {
        if self
            .signals
            .get(&agent.id)
            .is_some_and(|(prior, q)| prior == agent && q.observed >= signal.observed)
        {
            return;
        }
        self.signals
            .insert(agent.id.clone(), (agent.clone(), signal));
    }

    fn signal(&self, agent: &Agent, usage: Option<&Usage>) -> Option<Quota> {
        let current = self
            .signals
            .get(&agent.id)
            .filter(|(profile, q)| profile == agent && q.current())
            .map(|(_, q)| q);
        if let Some(q) = current
            && usage
                .and_then(Usage::observed)
                .is_none_or(|time| q.observed > time)
        {
            return Some(q.clone());
        }
        // An unsuccessful lookup is not evidence of a recovery.
        usage
            .and_then(Usage::quota)
            .or_else(|| current.filter(|q| q.exhausted).cloned())
    }
}

fn policy(signal: &Quota, limits: Limits) -> Option<Pause> {
    if signal.exhausted {
        return Some(Pause::Quota);
    }
    if limits.warn_percent != 0
        && (signal.warning
            || signal
                .used
                .is_some_and(|used| used >= f64::from(limits.warn_percent.min(100))))
    {
        return Some(Pause::LowQuota);
    }
    None
}

fn describe(signal: &Quota) -> String {
    let mut label = if signal.exhausted {
        "Cota esgotada".to_owned()
    } else if signal.warning {
        "Alerta de cota da CLI".to_owned()
    } else {
        "Cota".to_owned()
    };
    if let Some(percent) = signal.used {
        label.push_str(&format!(" · {percent:.1}% usado").replace('.', ","));
    }
    if let Some(when) = &signal.reset {
        label.push_str(&format!(" · renovação prevista em {when}"));
    }
    label
}

fn pause(step: &mut Receipt, reason: Pause, text: String) {
    step.state = State::Interrupted;
    step.error = Some(text);
    step.pause = Some(reason);
}

pub(super) fn record_failure(step: &mut Receipt, profile: &Agent) {
    pause(
        step,
        Pause::Quota,
        format!(
            "{} informou limite de uso. Confira a cota antes de retomar.",
            profile.name
        ),
    );
}

impl App {
    fn profile_signal(&self, agent: &Agent) -> Option<Quota> {
        self.teams
            .efficiency
            .signal(agent, self.profile_usage.get(&agent.id))
    }

    fn quota_stop(&self, agent: &Agent, manual: Option<Instant>) -> Option<(Pause, String)> {
        let signal = self.profile_signal(agent)?;
        let reason = policy(&signal, self.state.team_limits)?;
        if reason == Pause::Quota
            && signal.used.is_none()
            && signal.reset.is_none()
            && manual.is_some_and(|ack| ack >= signal.observed)
        {
            return None;
        }
        let detail = if reason == Pause::LowQuota {
            "Cota baixa. Confira o percentual de pausa em Consumo e limites."
        } else {
            "Cota esgotada. Atualize a leitura em Consumo e limites depois da renovação."
        };
        // Receipts and coordinator notices persist. Percentages and dates
        // are only displayed inside the volatile profile panel.
        Some((reason, format!("{} · {detail}", agent.name)))
    }

    // Called at dispatch, including after a Git check or manual approval. Running
    // processes finish normally. The next launch uses only reported token counts.
    pub(super) fn hold_team_step(&self, run: &mut Run, live: &Launch, i: usize) -> bool {
        let limit = self.state.team_limits.tokens;
        if limit != 0 && Budget::total(run).tokens >= limit {
            pause(
                &mut run.steps[i],
                Pause::Tokens,
                format!(
                    "O consumo medido atingiu o limite de {} tokens. Revise Consumo e limites antes de retomar.",
                    number(limit)
                ),
            );
            return true;
        }
        if !live.machines.contains_key(&i)
            && let Some((reason, text)) = self.quota_stop(&live.profiles[i], live.manual_quota)
        {
            pause(&mut run.steps[i], reason, text);
            return true;
        }
        false
    }

    pub(super) fn summary_hold(&self, run: &Run, agent: &Agent) -> Option<String> {
        let limit = self.state.team_limits.tokens;
        if limit != 0 && Budget::total(run).tokens >= limit {
            return Some(
                "Síntese não enviada. O consumo medido atingiu o limite de tokens.".into(),
            );
        }
        self.quota_stop(agent, None)
            .map(|(_, reason)| format!("Síntese não enviada. {reason}"))
    }

    // A failed CLI turn can have no quota measurement (or an unsupported CLI).
    // Never interpret elapsed time, an app restart or an empty read as recovery.
    pub(super) fn resume_needs_confirmation(&self, run: &Run, launch: &Launch) -> bool {
        launch.profiles.iter().any(|agent| {
            let prior = run.steps.iter().zip(&run.plan).any(|(step, plan)| {
                plan.agent == agent.id && matches!(step.pause, Some(Pause::Quota | Pause::LowQuota))
            });
            if !prior {
                return false;
            }
            let usage = self.profile_usage.get(&agent.id);
            match self.profile_signal(agent) {
                Some(q) => {
                    q.exhausted
                        && q.used.is_none()
                        && q.reset.is_none()
                        && (!Usage::supported(agent)
                            || usage.is_some_and(|u| {
                                u.failed_or_empty() && u.observed().is_some_and(|t| t >= q.observed)
                            }))
                }
                None => true,
            }
        })
    }

    pub(in crate::ui) fn check_profile_quota(
        &self,
        agent: &Agent,
        manual: Option<Instant>,
    ) -> Result<(), String> {
        if self
            .profile_usage
            .get(&agent.id)
            .is_some_and(Usage::reading)
        {
            return Err(format!("Aguarde a consulta de cota de {}.", agent.name));
        }
        match self.quota_stop(agent, manual) {
            Some((_, text)) => Err(text),
            None => Ok(()),
        }
    }

    pub(super) fn check_profiles(&self, live: &Launch) -> Result<(), String> {
        live.profiles
            .iter()
            .enumerate()
            .filter(|(i, _)| !live.machines.contains_key(i))
            .try_for_each(|(_, agent)| self.check_profile_quota(agent, live.manual_quota))
    }

    pub(super) fn repeat_budget(&self, run: &Run, kind: Kind) -> Result<Budget, String> {
        let next = Budget::next(run, kind);
        next.allowed(self.state.team_limits)?;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_only_on_a_structured_signal_and_respects_the_configured_threshold() {
        let mut q = Quota::exhausted_now();
        let mut limits = Limits::default();
        assert_eq!(policy(&q, limits), Some(Pause::Quota));
        q.exhausted = false;
        assert_eq!(policy(&q, limits), None);
        q.used = Some(89.99);
        assert_eq!(policy(&q, limits), None);
        q.used = Some(90.);
        assert_eq!(policy(&q, limits), Some(Pause::LowQuota));
        q.used = None;
        q.warning = true;
        assert_eq!(policy(&q, limits), Some(Pause::LowQuota));
        limits.warn_percent = 0;
        assert_eq!(policy(&q, limits), None);
        assert_eq!(policy(&Quota::exhausted_now(), limits), Some(Pause::Quota));
    }
}
