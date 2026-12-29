//! Live decisions are navigation targets, never permission to run a step.
//! Only the controller of the current process can have an actionable round.
use super::{App, Pending, State, acceptance};
use crate::{
    chat::now_timestamp,
    team::Receipt,
    ui::{Page, notifications::Notice},
};
use eframe::egui;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::ui) enum DecisionKind {
    Plan,
    Release(usize),
    Verdict(usize),
}

#[derive(Clone, Debug)]
pub(in crate::ui) struct TeamDecision {
    pub project: usize,
    pub parent: u64,
    pub room: Option<u64>,
    pub kind: DecisionKind,
    pub name: String,
    pub goal: String,
    pub role: String,
    pub waiting_since: Option<i64>,
    pub blocked: usize,
}

fn kind(i: usize, step: &Receipt) -> Option<DecisionKind> {
    match step.state {
        State::AwaitingApproval => Some(DecisionKind::Release(i)),
        State::AwaitingVerdict if !acceptance::checking(step) => Some(DecisionKind::Verdict(i)),
        _ => None,
    }
}

// Dependencies only point backwards. Count each waiting descendant once,
// including the join of parallel branches, excluding the decision itself.
fn blocked_by(steps: &[Receipt], index: usize) -> usize {
    let mut blocked = [false; crate::team::MAX_STEPS];
    blocked[index] = true;
    let mut count = 0;
    for (i, step) in steps.iter().enumerate().skip(index + 1) {
        if step.state == State::Waiting && step.after.iter().any(|&n| blocked[n]) {
            blocked[i] = true;
            count += 1;
        }
    }
    count
}

impl App {
    pub(in crate::ui) fn running_team_workers(&self) -> HashSet<u64> {
        let mut ids = HashSet::new();
        for (&parent, live) in &self.teams.live {
            let Some(run) = self
                .state
                .projects
                .iter()
                .filter_map(|p| p.sessions.get(&parent).map(|_| p))
                .find_map(|p| p.team_view(live.room))
                .filter(|r| r.parent == parent)
            else {
                continue;
            };
            ids.extend(
                run.steps
                    .iter()
                    .filter(|s| s.state == State::Running)
                    .filter_map(|s| s.task),
            );
        }
        for &(parent, card) in self.teams.siblings.keys() {
            if let Some(run) = self.state.projects.iter().find_map(|p| {
                p.sessions
                    .get(&parent)?
                    .team_chat
                    .as_ref()?
                    .parallel
                    .get(&card)
            }) {
                ids.extend(
                    run.steps
                        .iter()
                        .filter(|s| s.state == State::Running)
                        .filter_map(|s| s.task),
                );
            }
        }
        ids
    }

    pub(super) fn decision_current(&self, d: &TeamDecision) -> bool {
        let Some(project) = self.state.projects.get(d.project) else {
            return false;
        };
        if !project.sessions.contains_key(&d.parent) {
            return false;
        }
        match d.kind {
            DecisionKind::Plan => {
                matches!(self.teams.pending.get(&d.parent), Some(Pending::Review(_)))
            }
            DecisionKind::Release(i) | DecisionKind::Verdict(i) => {
                self.teams
                    .live
                    .get(&d.parent)
                    .is_some_and(|live| live.room == d.room)
                    && project
                        .team_view(d.room)
                        .filter(|r| r.parent == d.parent)
                        .and_then(|r| r.steps.get(i))
                        .and_then(|s| kind(i, s))
                        == Some(d.kind)
            }
        }
    }

    pub(in crate::ui) fn refresh_team_decisions(&mut self, ctx: &egui::Context) {
        // Reuse labels and wait times across frames. Neither historical receipts
        // nor an already approved verdict under local validation need attention.
        let mut pending = std::mem::take(&mut self.teams.decisions);
        pending.retain(|d| self.decision_current(d));
        let previous = pending.len();
        for (&parent, item) in &self.teams.pending {
            let Pending::Review(review) = item else {
                continue;
            };
            if pending
                .iter()
                .any(|d| d.parent == parent && d.kind == DecisionKind::Plan)
            {
                continue;
            }
            let Some(project) = self
                .state
                .projects
                .iter()
                .position(|p| p.sessions.contains_key(&parent))
            else {
                continue;
            };
            let launch = &review.launch;
            pending.push(TeamDecision {
                project,
                parent,
                room: Some(parent),
                kind: DecisionKind::Plan,
                name: launch.team.name.clone(),
                goal: launch.goal.clone(),
                role: "Plano da rodada".into(),
                waiting_since: now_timestamp(),
                blocked: launch.team.steps.len(),
            });
        }
        for (&parent, live) in &self.teams.live {
            let Some((project, run)) = self.state.projects.iter().enumerate().find_map(|(i, p)| {
                p.team_view(live.room)
                    .filter(|r| r.parent == parent)
                    .map(|r| (i, r))
            }) else {
                continue;
            };
            for (i, step) in run.steps.iter().enumerate() {
                let Some(kind) = kind(i, step) else { continue };
                if let Some(current) = pending
                    .iter_mut()
                    .find(|d| d.parent == parent && d.kind == kind)
                {
                    // A parallel branch may have failed while this gate stayed open.
                    current.blocked = blocked_by(&run.steps, i);
                    continue;
                }
                pending.push(TeamDecision {
                    project,
                    parent,
                    room: live.room,
                    kind,
                    name: run.name.clone(),
                    goal: run.goal.clone(),
                    role: step.role.clone(),
                    waiting_since: now_timestamp(),
                    blocked: blocked_by(&run.steps, i),
                });
            }
        }
        for (i, d) in pending.iter().enumerate().skip(previous) {
            if pending[previous..i]
                .iter()
                .any(|other| other.parent == d.parent)
                || self.viewing_team(ctx, d.project, d.parent)
            {
                continue;
            }
            let count = pending
                .iter()
                .filter(|other| other.parent == d.parent)
                .count();
            let label = if count > 1 {
                format!("{} · {count} decisões", d.name)
            } else {
                format!("{} · {}", d.name, d.role)
            };
            self.notifications.post(
                ctx,
                d.parent,
                &label,
                &self.state.projects[d.project].name(),
                Notice::TeamDecision,
                self.state.hide_notification_names,
            );
        }
        self.teams.decisions = pending;
    }

    fn viewing_team(&self, ctx: &egui::Context, project: usize, parent: u64) -> bool {
        self.state.current == project
            && self.page == Page::Teams
            && self.state.projects[project].active() == Some(parent)
            && self.dialog.is_none()
            && !self.inbox.searching()
            && ctx.input(|i| i.focused && i.viewport().minimized != Some(true))
    }

    pub(super) fn notify_column(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        id: u64,
        card: u64,
        approved: bool,
    ) {
        if self.viewing_team(ctx, index, id) {
            return;
        }
        let status = if approved {
            "Para revisar"
        } else {
            "Bloqueado"
        };
        self.notifications.post(
            ctx,
            id,
            &format!("Cartão #{card} · {status}"),
            &self.state.projects[index].name(),
            Notice::TeamFinished { complete: approved },
            self.state.hide_notification_names,
        );
    }

    pub(super) fn notify_team_finished(
        &mut self,
        ctx: &egui::Context,
        project: usize,
        parent: u64,
        room: Option<u64>,
    ) {
        if self.viewing_team(ctx, project, parent) {
            return;
        }
        let p = &self.state.projects[project];
        let Some(run) = p.team_view(room).filter(|r| r.parent == parent) else {
            return;
        };
        let done = run.steps.iter().filter(|s| s.state == State::Done).count();
        let label = format!("{} · {done} de {} concluídas", run.name, run.steps.len());
        self.notifications.post(
            ctx,
            parent,
            &label,
            &p.name(),
            Notice::TeamFinished {
                complete: done == run.steps.len(),
            },
            self.state.hide_notification_names,
        );
    }

    pub(in crate::ui) fn count_team_decisions(&self, counts: &mut [usize]) {
        for d in &self.teams.decisions {
            if let Some(count) = counts.get_mut(d.project) {
                *count += 1;
            }
        }
    }

    pub(in crate::ui) fn team_decisions_ref(&self) -> &[TeamDecision] {
        &self.teams.decisions
    }

    pub(in crate::ui) fn team_decisions(&self) -> Vec<TeamDecision> {
        self.teams.decisions.clone()
    }

    pub(in crate::ui) fn open_team_decision(&mut self, d: &TeamDecision) {
        if self.decision_current(d) {
            self.show_team_target(d.project, d.parent, d.room, Some(d.kind));
        } else {
            self.notice = Some("Esta decisão já saiu das pendências.".into());
        }
    }

    pub(in crate::ui) fn open_team_notice(&mut self, parent: u64) {
        if let Some(d) = self
            .teams
            .decisions
            .iter()
            .find(|d| d.parent == parent)
            .cloned()
        {
            self.open_team_decision(&d);
            return;
        }
        let Some(index) = self
            .state
            .projects
            .iter()
            .position(|p| p.sessions.contains_key(&parent))
        else {
            return;
        };
        let project = &self.state.projects[index];
        let room = project.sessions[&parent]
            .team_chat
            .is_some()
            .then_some(parent);
        if project.team_view(room).is_some_and(|r| r.parent == parent) {
            self.show_team_target(index, parent, room, None);
        } else {
            self.open_inbox_task(parent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{Step, verdict};

    fn step(state: State, after: &[usize]) -> Receipt {
        let mut receipt = Receipt::from(&Step {
            after: after.to_vec(),
            ..Default::default()
        });
        receipt.state = state;
        receipt
    }

    #[test]
    fn counts_each_waiting_descendant_once_and_skips_independent_work() {
        let mut stages = [
            step(State::AwaitingApproval, &[]),
            step(State::Waiting, &[0]),
            step(State::Waiting, &[0]),
            step(State::Waiting, &[1, 2]),
            step(State::Waiting, &[]),
            step(State::Blocked, &[0]),
        ];
        assert_eq!(blocked_by(&stages, 0), 3);
        assert_eq!(blocked_by(&stages, 1), 1);
        assert_eq!(blocked_by(&stages, 3), 0);
        assert_eq!(kind(0, &stages[0]), Some(DecisionKind::Release(0)));
        assert_eq!(kind(1, &stages[1]), None);
        stages[3].state = State::Blocked;
        assert_eq!(blocked_by(&stages, 0), 2);
    }

    #[test]
    fn automatic_validation_is_not_a_manual_decision() {
        let mut s = step(State::AwaitingVerdict, &[0]);
        assert_eq!(kind(1, &s), Some(DecisionKind::Verdict(1)));
        s.verdict = Some(verdict::manual(true, "Conferido").unwrap());
        assert_eq!(kind(1, &s), None);
        s.state = State::Done;
        assert_eq!(kind(1, &s), None);
    }
}
