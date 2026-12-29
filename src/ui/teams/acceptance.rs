//! Team dependencies release only after their exact candidate checkouts pass.
mod checkout;

use super::*;
use crate::{
    comparison::evidence::Stamp,
    team::{Receipt, candidate},
    workspace::Project,
};
use checkout::{Checkout, Queue};
use std::collections::BTreeSet;

type Snapshot = Result<Option<Stamp>, String>;

#[derive(Default)]
pub(super) struct DispatchOrder(Vec<u64>);

impl DispatchOrder {
    pub(super) fn parents(&mut self, active: impl Iterator<Item = u64>) -> Vec<u64> {
        let mut new = active.collect::<BTreeSet<_>>();
        self.0.retain(|parent| new.remove(parent));
        self.0.extend(new);
        self.0.clone()
    }

    pub(super) fn dispatched(&mut self, parent: u64) {
        self.remove(parent);
        self.0.push(parent);
    }

    pub(super) fn remove(&mut self, parent: u64) {
        self.0.retain(|id| *id != parent);
    }
}

pub(super) struct Capacity(Option<usize>);

impl Capacity {
    pub(super) fn new(limit: u16, running: usize) -> Self {
        Self((limit != 0).then(|| usize::from(limit).saturating_sub(running)))
    }

    pub(super) fn available(&self) -> bool {
        self.0 != Some(0)
    }

    fn reserve(&mut self) -> bool {
        if let Some(remaining) = &mut self.0 {
            if *remaining == 0 {
                return false;
            }
            *remaining -= 1;
        }
        true
    }

    fn release(&mut self) {
        if let Some(remaining) = &mut self.0 {
            *remaining += 1;
        }
    }
}

pub(super) fn running_workers(projects: &[Project]) -> usize {
    projects
        .iter()
        .flat_map(|project| {
            project.team_run.iter().chain(
                project
                    .sessions
                    .values()
                    .filter_map(|meta| meta.team_chat.as_ref())
                    .flat_map(|room| room.run.iter().chain(room.parallel.values())),
            )
        })
        .flat_map(|run| &run.steps)
        .filter(|step| step.state == State::Running)
        .count()
}

#[derive(Default)]
pub(super) struct Checks {
    jobs: Queue<Vec<Work>>,
    candidates: HashMap<Checkout, Stamp>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Inspect,
    Dispatch,
    StartValidation,
    Accept,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Work {
    index: usize,
    action: Action,
}

impl Checks {
    pub(super) fn inspect(&mut self, ctx: &egui::Context, folder: &Folder) -> Option<Snapshot> {
        let checkout = Checkout::main(folder);
        self.jobs.update(
            ctx,
            HashMap::from([(
                checkout.clone(),
                vec![Work {
                    index: 0,
                    action: Action::Inspect,
                }],
            )]),
        );
        let result = self.jobs.result(&checkout)?.clone();
        self.jobs.discard(&checkout);
        Some(result)
    }
}

pub(super) fn hold_for_check(s: &mut Receipt) {
    if s.state == State::Done
        && (s.requires_verdict || s.combine_source || checkout_reader(s) || flow_writer(s))
    {
        s.state = State::AwaitingVerdict;
    }
}

pub(super) fn checking(s: &Receipt) -> bool {
    s.state == State::AwaitingVerdict
        && ((!s.requires_verdict && (s.combine_source || checkout_reader(s) || flow_writer(s)))
            || s.verdict
                .as_ref()
                .is_some_and(|v| v.approved && (s.candidate.is_some() || v.manual)))
}

fn checkout_reader(s: &Receipt) -> bool {
    s.checkout.is_some() && !s.checkout_writer
}

fn flow_writer(s: &Receipt) -> bool {
    s.checkout_writer
        && s.checkout.as_ref().is_some_and(|tree| {
            tree.branch
                .starts_with(crate::worktree::FLOW_CARD_BRANCH_PREFIX)
        })
}

fn serial_busy(run: &Run, sequential: bool) -> bool {
    sequential
        && run
            .steps
            .iter()
            .any(|s| matches!(s.state, State::Running | State::AwaitingVerdict))
}

pub(super) fn needs_polling(run: &Run, live: &Launch, capacity: &Capacity) -> bool {
    let can_dispatch = capacity.available() && !serial_busy(run, live.sequential());
    !run.active()
        || live.checks.jobs.pending()
        || run.steps.iter().enumerate().any(|(i, s)| {
            if matches!(s.state, State::Waiting | State::AwaitingApproval)
                && (if s.combined && s.checkout.is_none() {
                    s.after.iter().all(|&n| run.steps[n].state == State::Done)
                } else {
                    live.step_folder(i).is_err()
                })
            {
                return true;
            }
            step_needs_polling(run, s, can_dispatch)
        })
}

fn step_needs_polling(run: &Run, step: &Receipt, can_dispatch: bool) -> bool {
    if step.state != State::Waiting {
        return checking(step);
    }
    let mut states = step.after.iter().map(|&n| run.steps[n].state);
    ((can_dispatch || (step.requires_approval && !step.approved))
        && states.clone().all(|state| state == State::Done))
        || states.any(State::prevents_start)
}

fn reviewed_ancestors(run: &Run, i: usize) -> impl Iterator<Item = usize> {
    let mut ancestors = vec![false; i + 1];
    ancestors[i] = true;
    for n in (0..=i).rev() {
        if ancestors[n] {
            for &parent in &run.steps[n].after {
                ancestors[parent] = true;
            }
        }
    }
    ancestors
        .into_iter()
        .take(i)
        .enumerate()
        .filter_map(|(n, is_ancestor)| {
            (is_ancestor
                && (run.steps[n].requires_verdict
                    || run.steps[n].combine_source
                    || flow_writer(&run.steps[n])))
            .then_some(n)
        })
}

fn block(s: &mut Receipt, reason: impl Into<String>) {
    s.state = State::Blocked;
    s.error = Some(reason.into());
}

const STALE: &str = "A versão do código mudou. O parecer anterior continua no histórico desta etapa. Valide a nova versão antes de prosseguir.";
const ISOLATED_STALE: &str = "O candidato da worktree mudou. As etapas dependentes precisam da versão entregue pela etapa responsável.";
const FOLDER_CHANGED: &str = "A pasta da equipe mudou. Confira a versão e repita a validação.";

struct Plan {
    work: Work,
    checkout: Checkout,
    ancestors: Vec<(usize, Checkout)>,
    resume: Option<Checkout>,
    reader: bool,
    writer: bool,
}

impl Plan {
    fn new(live: &Launch, run: &Run, index: usize, action: Action) -> Result<Self, String> {
        let checkout = if action == Action::Dispatch && flow_writer(&run.steps[index]) {
            Checkout::step(live, index)?
        } else {
            Checkout::candidate(live, index)?
        };
        let ancestors = reviewed_ancestors(run, index)
            .map(|n| Ok((n, Checkout::candidate(live, n)?)))
            .collect::<Result<_, String>>()?;
        let owner = live.tree_owner(index);
        Ok(Self {
            work: Work { index, action },
            checkout,
            ancestors,
            resume: live
                .resume_version
                .as_ref()
                .map(|_| Checkout::step(live, 0))
                .transpose()?,
            reader: live.step_tree(index).is_some() && owner != Some(index),
            writer: owner == Some(index),
        })
    }

    fn checkouts(&self) -> impl Iterator<Item = &Checkout> {
        std::iter::once(&self.checkout)
            .chain(self.ancestors.iter().map(|(_, checkout)| checkout))
            .chain(&self.resume)
    }

    fn enqueue(&self, requests: &mut HashMap<Checkout, Vec<Work>>) {
        for checkout in self.checkouts() {
            let work = requests.entry(checkout.clone()).or_default();
            if work.last() != Some(&self.work) {
                work.push(self.work);
            }
        }
    }

    fn verify(
        &self,
        run: &Run,
        live: &Launch,
        resume_version: Option<&Option<Stamp>>,
    ) -> Option<Snapshot> {
        let capture = |checkout| live.checks.jobs.result(checkout);
        // A completed failure is enough to block this stage even when another
        // checkout is still being captured for a different dependency.
        if let Some(error) = self
            .checkouts()
            .find_map(|checkout| capture(checkout).and_then(|snapshot| snapshot.as_ref().err()))
        {
            return Some(Err(error.clone()));
        }
        let stamp = capture(&self.checkout)?.as_ref().ok()?;
        let i = self.work.index;
        if let Some((checkout, expected)) = self.resume.as_ref().zip(resume_version)
            && capture(checkout)?.as_ref().ok()? != expected
        {
            return Some(Err(
                "A versão mudou antes do primeiro envio da retomada. Revise a pasta e prepare uma nova rodada.".into(),
            ));
        }
        for (n, checkout) in &self.ancestors {
            let approved = &run.steps[*n];
            if approved.state != State::Done
                || &approved.candidate != capture(checkout)?.as_ref().ok()?
            {
                return Some(Err(STALE.into()));
            }
        }
        if self.work.action == Action::Dispatch
            && run.steps[i].auto_checkpoint
            && (stamp.is_none() || live.coordination.protection.expected(i) != stamp.as_ref())
        {
            return Some(Err("A versão mudou após o checkpoint automático. Revise as alterações e prepare uma nova rodada.".into()));
        }
        if let Some(joined) = live.joined(i)
            && Some(&joined.stamp) != stamp.as_ref()
        {
            return Some(Err(ISOLATED_STALE.into()));
        }
        if self.reader
            && !matches_candidate(live.checks.candidates.get(&self.checkout), stamp.as_ref())
        {
            return Some(Err(ISOLATED_STALE.into()));
        }
        if self.writer
            && self.work.action == Action::Dispatch
            && !matches_candidate(live.step_base_stamp(i), stamp.as_ref())
        {
            return Some(Err(
                "A worktree mudou desde o preparo. Confira a branch e prepare uma nova execução."
                    .into(),
            ));
        }
        let capture_source = self.work.action == Action::Accept
            && (run.steps[i].combine_source || flow_writer(&run.steps[i]))
            && !run.steps[i].requires_verdict
            && run.steps[i].candidate.is_none();
        if capture_source && stamp.is_none() {
            return Some(Err("Sem versão Git para a integração.".into()));
        }
        if self.work.action != Action::Dispatch
            && !capture_source
            && run.steps[i].candidate != *stamp
        {
            return Some(Err(if self.reader && !run.steps[i].requires_verdict {
                ISOLATED_STALE
            } else {
                STALE
            }
            .into()));
        }
        if stamp.is_none() && live.recipes[i].is_some() {
            return Some(Err("A receita exige uma versão Git identificável.".into()));
        }
        for checkout in self.checkouts() {
            if let Err(error) = checkout.check_folder() {
                return Some(Err(error));
            }
        }
        Some(Ok(stamp.clone()))
    }
}

fn matches_candidate(expected: Option<&Stamp>, stamp: Option<&Stamp>) -> bool {
    stamp.is_some_and(|stamp| expected.is_none_or(|expected| expected == stamp))
}

impl Launch {
    pub(super) fn check_consultation_folder(&self, index: usize) -> Result<(), String> {
        Checkout::step(self, index)?.check_identity()
    }

    pub(super) fn check_requests(&self, run: &Run) -> Result<(), String> {
        for (i, step) in self.team.steps.iter().enumerate() {
            if self.recipes[i].is_some() && !step.requires_verdict {
                return Err("Exija um parecer antes de associar uma validação local.".into());
            }
        }
        run.check_prompts(&self.team, |i| self.context(i))
    }
}

impl App {
    pub(super) fn advance_team(
        &mut self,
        ctx: &egui::Context,
        project: usize,
        run: &mut Run,
        live: &mut Launch,
        capacity: &mut Capacity,
    ) {
        self.dirty |= live.prepare_joins(ctx, run, &self.store.root);
        for (i, step) in run.steps.iter_mut().enumerate() {
            if step.combined && step.checkout.is_none() {
                continue;
            }
            if matches!(step.state, State::Waiting | State::AwaitingApproval)
                && let Err(reason) = live.step_folder(i)
            {
                block(step, reason);
            }
        }
        let mut ready = run.ready();
        if live.sequential() {
            ready.truncate(usize::from(!serial_busy(run, true)));
        }
        let mut plans = Vec::new();
        for i in 0..run.steps.len() {
            if !checking(&run.steps[i]) {
                continue;
            }
            let action = if live.recipes[i].is_some() {
                let step = &mut run.steps[i];
                if let Some(record) = &mut step.validation {
                    if !self.poll_team_validation(ctx, record) {
                        continue;
                    }
                    if let Some(error) = validation_error(record, step.candidate.as_ref()) {
                        block(step, error);
                        continue;
                    }
                    Action::Accept
                } else {
                    Action::StartValidation
                }
            } else {
                Action::Accept
            };
            add_plan(&mut plans, run, live, i, action);
        }
        for i in ready {
            if run.steps[i].combined && run.steps[i].checkout.is_none() {
                continue;
            }
            // Wait for a user-requested profile reading before using its slot.
            if self
                .profile_usage
                .get(&live.profiles[i].id)
                .is_some_and(|usage| usage.reading())
            {
                continue;
            }
            if !capacity.reserve() {
                break;
            }
            if run.steps[i].auto_checkpoint {
                if self.hold_team_step(run, live, i) {
                    capacity.release();
                    continue;
                }
                match self.checkpoint_ready(ctx, run, live, i) {
                    Ok(false) => continue,
                    Ok(true) => {}
                    Err(reason) => {
                        run.steps[i].state = State::Interrupted;
                        run.steps[i].error = Some(reason);
                        capacity.release();
                        continue;
                    }
                }
            }
            if run.steps[i].auto_checkpoint
                || live.resume_version.is_some()
                || live.step_tree(i).is_some()
                || run.steps[i].requires_verdict
                || reviewed_ancestors(run, i).next().is_some()
            {
                if !add_plan(&mut plans, run, live, i, Action::Dispatch) {
                    capacity.release();
                }
            } else if !self.dispatch_step(ctx, project, run, live, i) {
                capacity.release();
            }
        }

        let main_unchanged = plans.is_empty()
            || self.coordinator_folder(project, run.parent).as_ref().ok() == Some(&live.folder);
        let mut requests = HashMap::new();
        if main_unchanged {
            for plan in &plans {
                plan.enqueue(&mut requests);
            }
        }
        live.checks.jobs.update(ctx, requests);
        let resume_version = live.resume_version.clone();
        for plan in plans {
            let i = plan.work.index;
            let result = if main_unchanged {
                plan.verify(run, live, resume_version.as_ref())
            } else {
                Some(Err(FOLDER_CHANGED.into()))
            };
            // A dispatch with a pending capture keeps its reservation in
            // this pass so a later round cannot repeatedly take its turn.
            let Some(result) = result else {
                continue;
            };
            let stamp = match result {
                Ok(stamp) => stamp,
                Err(reason) => {
                    if plan.work.action == Action::Dispatch {
                        capacity.release();
                    }
                    block(&mut run.steps[i], reason);
                    continue;
                }
            };
            match plan.work.action {
                Action::Accept => {
                    if (run.steps[i].combine_source || flow_writer(&run.steps[i]))
                        && let Some(stamp) = stamp
                    {
                        run.steps[i].candidate = Some(stamp.clone());
                        live.checks.candidates.insert(plan.checkout, stamp);
                    }
                    run.steps[i].state = State::Done;
                }
                Action::StartValidation => {
                    let step = &mut run.steps[i];
                    let recipe = live.recipes[i].as_ref().unwrap();
                    let expected = stamp.as_ref().unwrap();
                    self.dirty = true;
                    step.validation_recipe = Some(recipe.clone());
                    match self.start_team_validation(
                        ctx,
                        project,
                        run.parent,
                        &plan.checkout.folder,
                        recipe,
                        expected,
                    ) {
                        Ok(validation) => step.validation = Some(validation),
                        Err(error) => block(step, error),
                    }
                }
                Action::Dispatch => {
                    let step = &mut run.steps[i];
                    if step.requires_verdict || plan.reader {
                        step.candidate.clone_from(&stamp);
                    }
                    if self.dispatch_step(ctx, project, run, live, i) {
                        live.resume_version = None;
                        if let Some(stamp) = stamp.filter(|_| plan.reader) {
                            live.checks.candidates.entry(plan.checkout).or_insert(stamp);
                        }
                    } else {
                        capacity.release();
                    }
                }
                Action::Inspect => unreachable!(),
            }
        }
        run.ready();
    }

    fn dispatch_step(
        &mut self,
        ctx: &egui::Context,
        project: usize,
        run: &mut Run,
        live: &Launch,
        i: usize,
    ) -> bool {
        if self.hold_team_step(run, live, i) {
            return false;
        }
        match self.launch_member(ctx, project, run, live, i) {
            Ok(()) => {
                run.steps[i].state = State::Running;
                true
            }
            Err(reason) => {
                run.steps[i].state = State::Failed;
                run.steps[i].error = Some(reason);
                false
            }
        }
    }
}

fn add_plan(plans: &mut Vec<Plan>, run: &mut Run, live: &Launch, i: usize, action: Action) -> bool {
    match Plan::new(live, run, i, action) {
        Ok(plan) => {
            plans.push(plan);
            true
        }
        Err(reason) => {
            block(&mut run.steps[i], reason);
            false
        }
    }
}

fn validation_error(
    record: &crate::comparison::Validation,
    expected: Option<&Stamp>,
) -> Option<String> {
    record.error.clone().or_else(|| {
        (record.code != Some(0)
            || expected.is_none_or(|stamp| {
                record.head != stamp.head || record.fingerprint != stamp.fingerprint
            }))
        .then(|| "A validação local não passou na versão esperada.".into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::Step;

    fn sample() -> Run {
        let team = Template {
            name: "Validação".into(),
            steps: [vec![], vec![0], vec![0, 1], vec![]]
                .into_iter()
                .enumerate()
                .map(|(i, after)| Step {
                    role: format!("Etapa {i}"),
                    agent: "codex".into(),
                    instruction: "Conferir".into(),
                    after,
                    requires_verdict: i == 0,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        Run::new(1, &team, "Exemplo", false).unwrap()
    }

    fn stamp(id: &str) -> Stamp {
        Stamp {
            head: "a".repeat(40),
            fingerprint: id.into(),
        }
    }

    #[test]
    fn counts_running_workers_in_project_rounds_and_rooms_across_projects() {
        use crate::workspace::{AgentRun, Meta};

        let mut first = Project::new("/first".into());
        let mut second = Project::new("/second".into());
        let mut project_run = sample();
        project_run.steps[0].state = State::Running;
        project_run.steps[1].state = State::AwaitingVerdict;
        project_run.steps[2].state = State::AwaitingApproval;
        first.team_run = Some(project_run);

        let mut room_run = sample();
        room_run.steps[0].state = State::Running;
        room_run.steps[3].state = State::Running;
        let mut room = crate::team::room::Room::new(Template::default(), "codex".into());
        room.run = Some(room_run);
        let mut meta = Meta::new(
            "Equipe".into(),
            AgentRun {
                agent: "codex".into(),
                tool: "Codex".into(),
            },
        );
        meta.turn_pending = true;
        meta.team_chat = Some(room);
        second.sessions.insert(1, meta);
        assert_eq!(running_workers(&[first, second]), 3);
    }

    #[test]
    fn capacity_is_shared_and_a_released_reservation_can_be_reused() {
        let mut capacity = Capacity::new(3, 2);
        assert!(capacity.reserve());
        assert!(!capacity.available());
        assert!(!capacity.reserve());
        capacity.release();
        assert!(capacity.reserve());
        assert!(!capacity.reserve());

        assert!(!Capacity::new(2, 3).available());
        assert!(Capacity::new(3, 2).available());
        let mut unlimited = Capacity::new(0, usize::MAX);
        assert!(unlimited.reserve());
        assert!(unlimited.reserve());
        assert!(unlimited.available());
    }

    #[test]
    fn a_dispatched_round_yields_to_waiters_and_new_rounds_join_behind_them() {
        let mut order = DispatchOrder::default();
        assert_eq!(order.parents([20, 10, 30].into_iter()), [10, 20, 30]);
        order.dispatched(10);
        assert_eq!(
            order.parents([30, 10, 40, 20].into_iter()),
            [20, 30, 10, 40]
        );
        order.dispatched(20);
        assert_eq!(
            order.parents([60, 40, 30, 10].into_iter()),
            [30, 10, 40, 60]
        );
    }

    #[test]
    fn a_full_capacity_defers_dispatch_and_still_polls_approval_and_failure() {
        let mut run = sample();
        assert!(step_needs_polling(&run, &run.steps[0], true));
        assert!(!step_needs_polling(&run, &run.steps[0], false));
        run.steps[0].requires_approval = true;
        assert!(step_needs_polling(&run, &run.steps[0], false));
        run.steps[0].approved = true;
        assert!(!step_needs_polling(&run, &run.steps[0], false));
        run.steps[0].state = State::Failed;
        assert!(step_needs_polling(&run, &run.steps[1], false));

        run.steps[0].state = State::AwaitingVerdict;
        run.decide(0, true, "Conferência manual").unwrap();
        hold_for_check(&mut run.steps[0]);
        assert!(step_needs_polling(&run, &run.steps[0], false));
    }

    #[test]
    fn reviews_each_ancestor_once_and_only_on_its_dependency_path() {
        let run = sample();
        assert_eq!(reviewed_ancestors(&run, 1).collect::<Vec<_>>(), [0]);
        assert_eq!(reviewed_ancestors(&run, 2).collect::<Vec<_>>(), [0]);
        assert_eq!(reviewed_ancestors(&run, 3).next(), None);
    }

    #[test]
    fn isolated_reader_pins_full_candidate_on_first_dispatch() {
        let baseline = stamp("v1:abc");
        let modified = stamp("v1:def");
        assert!(matches_candidate(None, Some(&baseline)));
        assert!(matches_candidate(Some(&baseline), Some(&baseline)));
        assert!(!matches_candidate(Some(&baseline), Some(&modified)));
        assert!(!matches_candidate(None, None));
    }

    #[test]
    fn reader_without_verdict_checks_its_result_before_releasing_dependents() {
        let mut run = sample();
        run.steps[0].state = State::Done;
        let reader = &mut run.steps[1];
        reader.state = State::Running;
        reader.checkout = Some(crate::worktree::Worktree {
            dir: "/isolated".into(),
            branch: "clodagy/isolated".into(),
            base_commit: None,
        });
        reader.candidate = Some(stamp("v1:abc"));
        reader.complete(None);
        hold_for_check(reader);
        assert!(checking(reader));
        assert!(reader.verdict.is_none());
        assert_eq!(run.ready(), [3]);

        block(&mut run.steps[1], ISOLATED_STALE);
        assert_eq!(run.ready(), [3]);
        assert_eq!(run.steps[2].state, State::Blocked);
    }

    #[test]
    fn sequential_waits_for_checks_and_manual_verdicts() {
        let mut run = sample();
        assert!(!serial_busy(&run, true));
        run.steps[0].state = State::Running;
        assert!(serial_busy(&run, true));
        assert!(!serial_busy(&run, false));
        run.steps[0].state = State::AwaitingVerdict;
        assert!(serial_busy(&run, true));
        run.steps[0].state = State::AwaitingApproval;
        assert!(!serial_busy(&run, true));
    }

    #[test]
    fn without_git_only_a_manual_decision_can_proceed_to_the_check() {
        let mut run = sample();
        let qa = &mut run.steps[0];
        qa.state = State::Running;
        qa.complete(Some(r#"{"approved":true,"evidence":"Relato da CLI"}"#));
        hold_for_check(qa);
        assert!(!checking(qa));
        assert_eq!(run.ready(), [3]);
        run.decide(0, true, "Conferido manualmente").unwrap();
        hold_for_check(&mut run.steps[0]);
        assert!(checking(&run.steps[0]));
        assert_eq!(run.ready(), [3]);
    }
}
