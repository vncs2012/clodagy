//! A phone confirms a snapshot of a live decision. Only the desktop owns
//! the launch, the checked folders and the transition to the next step.
use super::*;
use crate::{
    remote::{TeamChoice, TeamControl},
    ui::teams::{DecisionKind, Launch, TeamDecision},
};

const STALE: &str = "Esta decisão mudou ou já foi atendida. Atualize a equipe.";

// Only data is sent to the browser. The local revision is bound to the
// opaque version and carried forward until actual dispatch.
struct MobileAction {
    data: Value,
    skill_stamp: Option<[u64; 2]>,
}

impl MobileAction {
    fn matches(&self, version: &str, review_version: Option<u8>) -> bool {
        let required = (self.data["advanced"] == true).then_some(1);
        self.data["version"].as_str() == Some(version) && review_version == required
    }
}

impl Launch {
    pub(in crate::ui::teams) fn check_mobile_skill(&self) -> Result<(), String> {
        if let Some(expected) = self.mobile_skill
            && !matches!(skill::inspect(self), Ok(Some((_, stamp))) if stamp == expected)
        {
            return Err(
                "A skill mudou após a aprovação pelo celular. Revise a execução no computador."
                    .into(),
            );
        }
        Ok(())
    }
}

fn matches_team(d: &TeamDecision, id: &str) -> bool {
    match d.room {
        Some(room) => id == format!("room:{room}"),
        None => id == format!("run:{}", d.parent),
    }
}

fn release_step(run: &mut Run, i: usize, allow: bool) -> Result<String, String> {
    let step = run
        .steps
        .get_mut(i)
        .filter(|s| s.state == State::AwaitingApproval && s.requires_approval && !s.approved)
        .ok_or(STALE)?;
    let role = step.role.clone();
    if allow {
        if !run.approve(i) {
            return Err(STALE.into());
        }
        Ok(format!("{role} · etapa liberada pelo celular."))
    } else {
        // The normal dispatcher blocks dependents and keeps unrelated branches.
        step.state = State::Cancelled;
        Ok(format!("{role} · liberação recusada pelo celular."))
    }
}

impl App {
    fn mobile_control(&self) -> Option<&TeamControl> {
        let control = &self.remote.as_ref()?.team_control;
        (control.enabled() && !self.quit && self.dialog.is_none()).then_some(control)
    }

    fn mobile_preview(&self, d: &TeamDecision) -> Option<(&Launch, Value)> {
        self.mobile_control()?;
        if self.scan.is_some() || !self.decision_current(d) {
            return None;
        }
        let project = self.state.projects.get(d.project)?;
        let meta = project.sessions.get(&d.parent)?;
        if meta.finished {
            return None;
        }
        let (launch, kind, step, mut action) = match d.kind {
            DecisionKind::Plan => {
                let Pending::Review(review) = self.teams.pending.get(&d.parent)? else {
                    return None;
                };
                (
                    &review.launch,
                    "plan",
                    None,
                    self.mobile_plan(d.project, d.parent)?,
                )
            }
            DecisionKind::Release(i) | DecisionKind::Verdict(i) => {
                let live = self.teams.live.get(&d.parent)?;
                let run = project.team_view(d.room)?;
                if run.info.distributed {
                    return None;
                }
                let item = run.steps.get(i)?;
                let worker = item.task.and_then(|id| project.sessions.get(&id));
                let effective = live.step_folder(i).ok()?;
                let text = |input: &str, limit| {
                    plan::review_text(project, meta, worker, effective, input, limit)
                };
                if Folder::resolve(meta.directory(&project.dir)).ok().as_ref() != Some(&live.folder)
                    || Folder::resolve(effective.path()).ok().as_ref() != Some(effective)
                    || item.validation.is_some()
                    // The command and its working directory are reviewed locally.
                    || item.validation_recipe.is_some()
                    || live.recipes.get(i)?.is_some()
                {
                    return None;
                }
                let mut data = json!({
                    "goal": text(&run.goal,plan::TEXT_BYTES)?,
                    "constraints": text(&run.constraints,plan::TEXT_BYTES)?,
                    "criteria": text(&run.criteria,plan::TEXT_BYTES)?,
                });
                if matches!(d.kind, DecisionKind::Release(_)) {
                    let profile = live.profiles.get(i)?;
                    if !item.requires_approval
                        || item.approved
                        || !live.notes.get(i)?.is_empty()
                        || (item.combined
                            && (item.checkout.is_none()
                                || live.step_tree(i) != item.checkout.as_ref()))
                        || !self.catalog.agents.contains(profile)
                        || meta.chat.as_ref()?.profile_limited(profile)
                        || (profile.family == "claude" && !self.claude_trusted.contains(effective))
                        || live.prompt(run, i).len() > crate::chat::MAX_PROMPT_BYTES
                    {
                        return None;
                    }
                    data["instruction"] = json!(text(
                        &live.team.steps.get(i)?.instruction,
                        plan::INSTRUCTION_BYTES
                    )?);
                    plan::model_details(&mut data, live.team.steps.get(i)?, text)?;
                    data["independent"] = json!(item.omit_dependency_results);
                    data["autoCheckpoint"] = json!(item.auto_checkpoint);
                    plan::options(&mut data, live, run, live.summarize.as_ref(), text)?;
                    (live, "release", Some(i), data)
                } else {
                    let answer = live.answers.get(i)?;
                    if !item.requires_verdict
                        || acceptance::checking(item)
                        || !live.decisions.get(i)?.is_empty()
                        || answer.trim().is_empty()
                    {
                        return None;
                    }
                    data["answer"] = json!(text(answer, plan::TEXT_BYTES)?);
                    (live, "verdict", Some(i), data)
                }
            }
        };
        action["kind"] = json!(kind);
        action["step"] = json!(step);
        action["blocked"] = json!(d.blocked);
        Some((launch, action))
    }

    fn mobile_action(&self, d: &TeamDecision) -> Option<MobileAction> {
        let (launch, mut action) = self.mobile_preview(d)?;
        let control = self.mobile_control()?;
        let mut skill_stamp = None;
        if !matches!(d.kind, DecisionKind::Verdict(_))
            && let Some((skill, stamp)) = skill::inspect(launch).ok()?
        {
            if launch
                .mobile_skill
                .is_some_and(|expected| stamp != expected)
            {
                return None;
            }
            skill_stamp = Some(stamp);
            action["skill"] = skill;
        }
        let summary = if action["summarize"] == true {
            let agent = self.coordinator(d.project, d.parent).ok()?;
            if launch
                .summarize
                .as_ref()
                .is_some_and(|approved| approved != agent)
            {
                return None;
            }
            Some(crate::ui::conversation::profile_identity(agent))
        } else {
            None
        };
        action["version"] = json!(control.version((
            d.project,
            d.parent,
            d.room,
            d.kind,
            launch.mobile_id,
            &launch.folder,
            &launch.goal,
            (
                skill_stamp,
                summary,
                launch.continuity.card.as_ref().map(|c| c.id)
            ),
            serde_json::to_vec(&launch.team).ok()?,
            action.to_string(),
        ))?);
        Some(MobileAction {
            data: action,
            skill_stamp,
        })
    }

    pub(in crate::ui) fn mobile_decision_available(&self, d: &TeamDecision) -> bool {
        self.mobile_action(d).is_some()
    }

    fn mobile_batch(&self, index: usize, parent: u64) -> Option<Value> {
        let project = self.state.projects.get(index)?;
        let meta = project.sessions.get(&parent)?;
        let room = meta.team_chat.as_ref()?;
        let status = self.autonomy_status_in(index, parent)?;
        let text = |s: &String| team_text(project, Some(meta), None, s, MESSAGE_BYTES);
        let version = self.mobile_control().and_then(|control| {
            let live = self.teams.live.get(&parent)?;
            if live.room != Some(parent)
                || room.run.as_ref()?.parent != parent
                || status.result.is_some()
                || status.stopping
                || (!status.waiting && status.next.is_empty())
            {
                return None;
            }
            control.version((
                "stop",
                index,
                parent,
                live.mobile_id,
                status.completed,
                status.waiting,
                &status.current,
                &status.next,
            ))
        });
        Some(json!({
            "completed":status.completed,"total":status.total,"tokens":status.tokens,
            "partial":status.partial,"limit":status.limit,"current":status.current.as_ref().map(text),
            "next":status.next.iter().map(text).collect::<Vec<_>>(),
            "waiting":status.waiting,"stopping":status.stopping,"result":status.result.as_ref().map(text),
            "version":version,
        }))
    }

    pub(super) fn add_mobile_controls(&self, index: usize, team: Team<'_>, value: &mut Value) {
        if matches!(team, Team::Archived(_)) {
            return;
        }
        if let Team::Room(parent, ..) = team
            && let Some(batch) = self.mobile_batch(index, parent)
        {
            value["batch"] = batch;
        }
        if self.mobile_control().is_some() {
            let id = team.id();
            value["actions"] = Value::Array(
                self.team_decisions_ref()
                    .iter()
                    .filter(|d| {
                        d.project == index && d.parent == team.task() && matches_team(d, &id)
                    })
                    .filter_map(|d| self.mobile_action(d).map(|action| action.data))
                    .collect(),
            );
        }
    }

    pub(in crate::ui) fn remote_team_decide(
        &mut self,
        team: &str,
        version: &str,
        choice: TeamChoice,
        evidence: Option<&str>,
        review_version: Option<u8>,
    ) -> Result<(), String> {
        self.mobile_control()
            .ok_or("Decisões pelo celular indisponíveis. Confira o computador.")?;
        if choice == TeamChoice::Stop {
            if review_version.is_some() {
                return Err(STALE.into());
            }
            let parent = team
                .strip_prefix("room:")
                .and_then(|id| id.parse::<u64>().ok())
                .ok_or(STALE)?;
            let index = self
                .state
                .projects
                .iter()
                .position(|p| p.sessions.contains_key(&parent))
                .ok_or(STALE)?;
            if team != format!("room:{parent}")
                || self
                    .mobile_batch(index, parent)
                    .is_none_or(|b| b["version"].as_str() != Some(version))
            {
                return Err(STALE.into());
            }
            self.stop_autonomy_in(index, parent);
            if let Some(room) = self.room_data_mut(index, parent) {
                room.add(Speaker::Notice, "Parada do lote solicitada pelo celular.");
            }
            self.dirty = true;
            return Ok(());
        }
        let (d, skill_stamp) = self
            .team_decisions_ref()
            .iter()
            .filter(|d| matches_team(d, team))
            .find_map(|d| {
                let action = self.mobile_action(d)?;
                action
                    .matches(version, review_version)
                    .then(|| (d.clone(), action.skill_stamp))
            })
            .ok_or(STALE)?;
        match (d.kind, choice) {
            (DecisionKind::Plan, TeamChoice::Start | TeamChoice::Discard) => self
                .apply_mobile_plan(
                    d.project,
                    d.parent,
                    choice == TeamChoice::Start,
                    skill_stamp,
                ),
            (DecisionKind::Release(i), TeamChoice::Release | TeamChoice::Deny) => {
                let run = self.state.projects[d.project]
                    .team_view_mut(d.room)
                    .ok_or(STALE)?;
                let live = self.teams.live.get_mut(&d.parent).ok_or(STALE)?;
                let note = release_step(run, i, choice == TeamChoice::Release)?;
                if choice == TeamChoice::Release {
                    live.mobile_skill = skill_stamp;
                }
                if let Some(room) = d.room.and_then(|id| self.room_data_mut(d.project, id)) {
                    room.add(Speaker::Notice, &note);
                }
                self.dirty = true;
                Ok(())
            }
            (DecisionKind::Verdict(i), TeamChoice::Approve | TeamChoice::Reject) => self
                .decide_step(
                    d.project,
                    d.room,
                    i,
                    choice == TeamChoice::Approve,
                    Some(evidence.ok_or(STALE)?),
                ),
            _ => Err(STALE.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advanced_decisions_need_both_the_current_snapshot_and_a_compatible_review() {
        let mut action = MobileAction {
            data: json!({"version":"current"}),
            skill_stamp: None,
        };
        assert!(action.matches("current", None));
        assert!(!action.matches("current", Some(1)));
        action.data["advanced"] = json!(true);
        assert!(action.matches("current", Some(1)));
        assert!(!action.matches("before", Some(1)));
        for version in [None, Some(0), Some(2)] {
            assert!(!action.matches("current", version));
        }
    }

    fn gated_run() -> Run {
        let step = |role: &str, after: Vec<usize>, requires_approval| Step {
            role: role.into(),
            agent: "codex".into(),
            instruction: "Verifique os arquivos".into(),
            after,
            requires_approval,
            ..Step::default()
        };
        let team = Template {
            name: "Revisão".into(),
            steps: vec![
                step("Autoria", vec![], true),
                step("Revisão", vec![0], false),
                step("Documentação", vec![], false),
            ],
            ..Template::default()
        };
        Run::new(1, &team, "Revisar arquivos", false).unwrap()
    }

    #[test]
    fn releasing_only_returns_the_expected_step_to_the_normal_dispatcher() {
        let mut run = gated_run();
        assert!(release_step(&mut run, 0, true).is_err());
        assert_eq!(run.ready(), vec![2]);
        assert!(release_step(&mut run, 2, true).is_err());
        assert!(release_step(&mut run, 0, true).is_ok());
        assert_eq!(run.steps[0].state, State::Waiting);
        assert!(run.steps[0].approved && run.steps[0].task.is_none());
        assert!(release_step(&mut run, 0, false).is_err());
        assert_eq!(run.ready(), vec![0, 2]);
    }

    #[test]
    fn denying_a_step_blocks_only_its_dependents() {
        let mut run = gated_run();
        run.ready();
        assert!(release_step(&mut run, 0, false).is_ok());
        assert!(release_step(&mut run, 0, true).is_err());
        assert_eq!(run.ready(), vec![2]);
        assert_eq!(run.steps[0].state, State::Cancelled);
        assert_eq!(run.steps[1].state, State::Blocked);
        assert!(!run.steps[0].approved);
    }
}
