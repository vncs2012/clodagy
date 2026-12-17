use super::{App, Folder, Meta, Pending, Project, Run, Speaker, Value, json, team_text};
use crate::ui::teams::{Launch, rounds::Review};

pub(super) const TEXT_BYTES: usize = 4_000;
pub(super) const INSTRUCTION_BYTES: usize = 8 * 1024;
const DESKTOP_REVIEW: &str = "Revise o plano atual no computador.";

fn supported_options(review: &Review) -> bool {
    let launch = &review.launch;
    // The phone confirms choices already made on the desktop. It never
    // configures a command, a destination, a folder grant or a previous chat.
    launch.machines.is_empty()
        && launch.file_sync.stages.is_empty()
        && launch.file_sync.snapshot.is_none()
        && (!launch.team.runs_skill() || !review.summarize)
        && launch.parallel.uses_existing_folder()
        && launch.continuity.supports_mobile_plan()
        && launch
            .consultations
            .helpers
            .iter()
            .all(|helper| !helper.enabled)
        && launch.references.iter().all(String::is_empty)
        && launch.recipes.iter().all(Option::is_none)
        && launch.notes.iter().all(String::is_empty)
        && launch.answers.iter().all(String::is_empty)
        && launch.decisions.iter().all(String::is_empty)
        && launch.correction.is_none()
        && launch.reuse.is_none()
        && launch.resume_version.is_none()
        && launch.summarize.is_none()
        && launch.manual_quota.is_none()
}

pub(super) fn review_text(
    project: &Project,
    meta: &Meta,
    worker: Option<&Meta>,
    folder: &Folder,
    input: &str,
    limit: usize,
) -> Option<String> {
    let canonical = folder.path().to_string_lossy();
    // Recognize the resolved folder as well as the configured paths.
    let resolved = if canonical.len() > 1 && input.contains(canonical.as_ref()) {
        std::borrow::Cow::Owned(input.replace(canonical.as_ref(), "[pasta de trabalho]"))
    } else {
        std::borrow::Cow::Borrowed(input)
    };
    let full = team_text(project, Some(meta), worker, &resolved, usize::MAX);
    // A shortened instruction, restriction or goal cannot authorize the full plan.
    (full.len() <= limit).then_some(full)
}

pub(super) fn model_details(
    data: &mut Value,
    plan: &crate::team::Step,
    text: impl Fn(&str, usize) -> Option<String>,
) -> Option<()> {
    if let Some(model) = &plan.model {
        data["model"] = json!(text(&model.id, 512)?);
    }
    if let Some(effort) = &plan.effort {
        data["effort"] = json!(text(crate::chat::models::effort_label(effort), 128)?);
    }
    Some(())
}

fn preview(project: &Project, meta: &Meta, folder: &Folder, run: &Run) -> Option<Value> {
    let text = |input: &str, limit| review_text(project, meta, None, folder, input, limit);
    let goal = text(&run.goal, TEXT_BYTES)?;
    let constraints = text(&run.constraints, TEXT_BYTES)?;
    let criteria = text(&run.criteria, TEXT_BYTES)?;
    let steps = run
        .steps
        .iter()
        .zip(&run.plan)
        .enumerate()
        .map(|(id, (step, plan))| {
            let mut data = json!({
                "id": id,
                "role": text(&step.role, 192)?,
                "executor": text(&step.executor, 512)?,
                "instruction": text(&plan.instruction, INSTRUCTION_BYTES)?,
                "dependsOn": step.after,
                "requiresApproval": step.requires_approval,
                "requiresVerdict": step.requires_verdict,
                "independent": step.omit_dependency_results,
                "autoCheckpoint": step.auto_checkpoint,
            });
            model_details(&mut data, plan, text)?;
            Some(data)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(json!({
        "steps": steps,
        "goal": goal,
        "constraints": constraints,
        "criteria": criteria,
    }))
}

// The same options must be visible at the plan and at any subsequent
// release gate. Render the receipt's effective settings, including overrides.
pub(super) fn options(
    data: &mut Value,
    launch: &Launch,
    run: &Run,
    summary: Option<&crate::agents::Agent>,
    text: impl Fn(&str, usize) -> Option<String>,
) -> Option<()> {
    let card = launch.continuity.card.as_ref();
    let overrides = launch.coordination.enabled.iter().any(Option::is_some);
    let explicit = |step: &Value| step.get("model").is_some() || step.get("effort").is_some();
    let models = data["steps"]
        .as_array()
        .map_or_else(|| explicit(data), |steps| steps.iter().any(explicit));
    if models
        || run.share
        || run.info.sequential
        || launch.team.runs_skill()
        || summary.is_some()
        || card.is_some()
        || overrides
    {
        data["advanced"] = json!(true);
        data["share"] = json!(run.share);
        data["sequential"] = json!(run.info.sequential);
        data["summarize"] = json!(summary.is_some());
        if overrides {
            data["checkpointOverrides"] = json!(true);
        }
        if let Some(agent) = summary {
            data["summaryExecutor"] = json!(text(&agent.caption(), 512)?);
        }
        if let Some(card) = card {
            data["card"] = json!({"title":text(&card.title, 512)?});
        }
    }
    Some(())
}

impl App {
    pub(super) fn mobile_plan(&self, index: usize, parent: u64) -> Option<Value> {
        let project = self.state.projects.get(index)?;
        let meta = project.sessions.get(&parent)?;
        let room = meta.team_chat.as_ref()?;
        let Pending::Review(review) = self.teams.pending.get(&parent)? else {
            return None;
        };
        if self.quit
            || self.dialog.is_some()
            || meta.finished
            || meta.turn_pending
            || !meta.message_queue.is_empty()
            || self.chats.get(&parent).is_some_and(|c| c.busy)
            || !room.pending
            || room.persistent
            || !room.agents.is_empty()
            || room.team != review.room_team
            || room.coordinator != review.room_coordinator
            || meta.chat.as_ref()?.agent != room.coordinator
            || review.launch.room != Some(parent)
            || !supported_options(review)
            || review.launch.needs_folder_trust(self)
        {
            return None;
        }
        let (checked, run) = self.check_round(index, parent, review).ok()?;
        if checked.coordination.git != review.launch.coordination.git
            || checked.summarize.as_ref().is_some_and(|agent| {
                agent.family == "claude" && !self.claude_trusted.contains(&checked.folder)
            })
        {
            return None;
        }
        let mut data = preview(project, meta, &checked.folder, &run)?;
        options(
            &mut data,
            &review.launch,
            &run,
            checked.summarize.as_ref(),
            |input, limit| review_text(project, meta, None, &checked.folder, input, limit),
        )?;
        Some(data)
    }

    pub(super) fn apply_mobile_plan(
        &mut self,
        index: usize,
        parent: u64,
        start: bool,
        skill_stamp: Option<[u64; 2]>,
    ) -> Result<(), String> {
        // remote_team_decide just recomputed the complete preview and matched
        // its version on this UI thread. begin_round checks the launch again.
        let Some(Pending::Review(mut review)) = self.teams.pending.remove(&parent) else {
            return Err(DESKTOP_REVIEW.into());
        };
        let result = if start {
            self.begin_round(index, parent, &mut review, false)
        } else {
            self.discard_round(index, parent, &review, true)
        };
        if result.is_err() {
            self.teams.pending.insert(parent, Pending::Review(review));
            return Err(DESKTOP_REVIEW.into());
        }
        if start {
            let live = self
                .teams
                .live
                .get_mut(&parent)
                .expect("begin_round installs the reviewed launch");
            live.mobile_skill = skill_stamp;
            if let Some(room) = self.room_data_mut(index, parent) {
                room.add(Speaker::Notice, "Plano aprovado pelo celular.");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        team::{Step, Template},
        workspace::AgentRun,
    };

    fn sample() -> (Project, Meta, Folder, Run) {
        let project = Project::new("/projeto-de-teste".into());
        let mut meta = Meta::new(
            "Sala".into(),
            AgentRun {
                agent: "codex".into(),
                tool: String::new(),
            },
        );
        meta.local_dir = Some("/pasta-local-de-teste".into());
        let folder = Folder::resolve(&std::env::temp_dir()).unwrap();
        let team = Template {
            name: "Equipe de teste".into(),
            steps: vec![
                Step {
                    role: "Implementação".into(),
                    agent: "codex".into(),
                    instruction: format!("Trabalhe em {}.", folder.display()),
                    requires_approval: true,
                    ..Default::default()
                },
                Step {
                    role: "Revisão".into(),
                    agent: "codex".into(),
                    instruction: "Revise em /pasta-local-de-teste.".into(),
                    after: vec![0],
                    requires_verdict: true,
                    omit_dependency_results: true,
                    ..Default::default()
                },
            ],
            constraints: "Mantenha o escopo em /projeto-de-teste.".into(),
            criteria: "Execute as verificações.".into(),
            ..Default::default()
        };
        let mut run = Run::new(42, &team, "Revisar o resultado", false).unwrap();
        run.steps[0].auto_checkpoint = true;
        (project, meta, folder, run)
    }

    #[test]
    fn preview_hides_local_paths_and_keeps_the_plan_order_and_gates() {
        let (project, meta, folder, run) = sample();
        let plan = preview(&project, &meta, &folder, &run).unwrap();
        let steps = plan["steps"].as_array().unwrap();
        assert_eq!(steps[0]["id"], 0);
        assert_eq!(steps[0]["requiresApproval"], true);
        assert_eq!(steps[0]["autoCheckpoint"], true);
        assert_eq!(steps[0]["instruction"], "Trabalhe em [pasta de trabalho].");
        assert_eq!(steps[1]["id"], 1);
        assert_eq!(steps[1]["dependsOn"], json!([0]));
        assert_eq!(steps[1]["requiresVerdict"], true);
        assert_eq!(steps[1]["independent"], true);
        assert_eq!(steps[1]["instruction"], "Revise em [pasta de trabalho].");
        assert_eq!(
            plan["constraints"],
            "Mantenha o escopo em [pasta do projeto]."
        );
        assert_eq!(plan["criteria"], "Execute as verificações.");
        assert_eq!(plan["goal"], "Revisar o resultado");
    }

    #[test]
    fn only_explicit_model_and_effort_are_included_in_the_preview() {
        let (project, meta, folder, mut run) = sample();
        run.plan[0].model =
            Some(serde_json::from_value(json!({"id":"fixture", "name":"Simulado"})).unwrap());
        run.plan[0].effort = Some("xhigh".into());
        let data = preview(&project, &meta, &folder, &run).unwrap();
        assert_eq!(data["steps"][0]["model"], "fixture");
        assert_eq!(data["steps"][0]["effort"], "Extra alto");
        assert!(data["steps"][1].get("model").is_none());
        assert!(data["steps"][1].get("effort").is_none());
        run.plan[0].model.as_mut().unwrap().id = "x".repeat(513);
        assert!(preview(&project, &meta, &folder, &run).is_none());
    }

    #[test]
    fn oversized_instruction_and_criteria_require_desktop_review() {
        let (project, meta, folder, mut run) = sample();
        run.plan[0].instruction = "é".repeat(INSTRUCTION_BYTES / 2);
        let plan = preview(&project, &meta, &folder, &run).unwrap();
        assert_eq!(plan["steps"][0]["instruction"], run.plan[0].instruction);
        run.plan[0].instruction.push('é');
        assert!(preview(&project, &meta, &folder, &run).is_none());
        run.plan[0].instruction = "Confira".into();
        run.criteria = "é".repeat(TEXT_BYTES / 2 + 1);
        assert!(preview(&project, &meta, &folder, &run).is_none());
    }
}
