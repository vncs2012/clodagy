use super::*;

pub(super) struct Draft {
    parent: u64,
    team: Template,
    pub(super) goal: String,
    focus: bool,
}

fn same_plan(a: &Template, b: &Template) -> bool {
    a.name.eq_ignore_ascii_case(&b.name)
        && a.steps == b.steps
        && a.constraints == b.constraints
        && a.criteria == b.criteria
}

fn matches_receipts(team: &Template, run: &Run) -> bool {
    team.steps.len() == run.steps.len()
        && team.steps.iter().zip(&run.steps).all(|(step, receipt)| {
            step.role == receipt.role
                && step.after == receipt.after
                && step.requires_approval == receipt.requires_approval
                && step.requires_verdict == receipt.requires_verdict
                && step.omit_dependency_results == receipt.omit_dependency_results
        })
}

pub(super) fn reusable_team(run: &Run, library: &[Template]) -> Result<Template, String> {
    if run.plan.is_empty() {
        return library
            .iter()
            .find(|team| {
                team.name.eq_ignore_ascii_case(&run.name)
                    && matches_receipts(team, run)
                    && team.validate().is_ok()
            })
            .cloned()
            .ok_or_else(|| {
                "A execução antiga não tem plano salvo e não há uma equipe correspondente na biblioteca.".into()
            });
    }
    let skill_path = run.plan.iter().find_map(|step| step.skill_entry.clone());
    let team = Template {
        name: run.name.clone(),
        steps: run.plan.clone(),
        pipeline_goal: if skill_path.is_some() {
            "{{objetivo}}".into()
        } else {
            String::new()
        },
        skill_path,
        constraints: run.constraints.clone(),
        criteria: run.criteria.clone(),
        ..Template::default()
    };
    team.validate()?;
    if !matches_receipts(&team, run) {
        return Err("O plano salvo não corresponde às etapas desta execução.".into());
    }
    Ok(library
        .iter()
        .find(|saved| same_plan(saved, &team) && saved.validate().is_ok())
        .cloned()
        .unwrap_or(team))
}

impl Editor {
    pub(super) fn cancel_relaunch(&mut self) {
        self.relaunch = None;
        self.review = None;
        self.error = None;
        self.show_run = true;
    }
}

impl App {
    pub(super) fn prepare_relaunch(&self, run: &Run) -> Result<Draft, String> {
        self.check_round_idle(run.parent, None)?;
        let project = &self.state.projects[self.state.current];
        if project
            .sessions
            .get(&run.parent)
            .is_none_or(|m| m.chat.is_none())
        {
            return Err("A conversa principal desta execução não está disponível.".into());
        }
        Ok(Draft {
            parent: run.parent,
            team: reusable_team(run, &self.state.teams)?,
            goal: String::new(),
            focus: true,
        })
    }

    pub(super) fn relaunch_page(&mut self, ui: &mut Ui, e: &mut Editor) {
        if ui
            .add_enabled(
                !e.review
                    .as_ref()
                    .is_some_and(|launch| launch.parallel.creating()),
                egui::Button::new("‹  Voltar à execução anterior"),
            )
            .clicked()
        {
            e.cancel_relaunch();
            return;
        }
        let draft = e.relaunch.as_mut().unwrap();
        let parent = draft.parent;
        ui.add_space(8.);
        ui.label(RichText::new("Nova execução").font(style::title_font(24.)));
        ui.horizontal_wrapped(|ui| {
            ui.strong(&draft.team.name);
            if let Some(entry) = &draft.team.skill_path {
                ui.weak("Modelo do SKILL.md")
                    .on_hover_text(entry.display().to_string());
            }
        });
        if e.review.is_some() {
            self.team_review(ui, parent, e);
        } else {
            let project = &self.state.projects[self.state.current];
            if let Some(meta) = project.sessions.get(&parent) {
                ui.weak(format!("Conversa principal · {}", meta.name))
                    .on_hover_text(meta.directory(&project.dir).display().to_string());
            }
            ui.add_space(8.);
            let mut review = false;
            let mut save = false;
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let response = e.fields.edit(
                    ui,
                    RichText::new("Objetivo da nova execução").strong(),
                    &mut draft.goal,
                    "Descreva a nova tarefa para esta equipe",
                    3,
                    MAX_TEXT,
                );
                if std::mem::take(&mut draft.focus) {
                    response.request_focus();
                }
                if response.changed() {
                    e.error = None;
                }
                ui.horizontal_wrapped(|ui| {
                    review = style::primary(
                        ui,
                        "Revisar execução",
                        self.scan.is_none() && !e.fields.pending() && !draft.goal.trim().is_empty(),
                    )
                    .clicked();
                    if self
                        .state
                        .teams
                        .iter()
                        .any(|team| same_plan(team, &draft.team))
                    {
                        ui.weak("Equipe salva na biblioteca");
                    } else {
                        save = ui
                            .button("Salvar equipe na biblioteca")
                            .on_hover_text("Disponibiliza esta equipe em outros projetos")
                            .clicked();
                    }
                });
            });
            ui.weak("Ao iniciar, a execução anterior ficará no Histórico.");
            if save {
                if self.state.teams.len() >= MAX_TEAMS {
                    e.error = Some(format!("Você já tem {MAX_TEAMS} equipes salvas."));
                } else {
                    let mut saved = draft.team.clone();
                    saved.name = available_team_name(&saved.name, &self.state.teams);
                    draft.team.name.clone_from(&saved.name);
                    self.state.teams.push(saved);
                    self.dirty = true;
                    self.notice = Some("Equipe salva na biblioteca.".into());
                    e.error = None;
                }
            }
            if review {
                match self
                    .check_round_idle(parent, None)
                    .and_then(|()| self.prepare_team(parent, &draft.team, &draft.goal))
                {
                    Ok(launch) => {
                        e.review = Some(launch);
                        e.error = None;
                    }
                    Err(error) => e.error = Some(error),
                }
            }
        }
        if let Some(error) = &e.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill_team() -> Template {
        let entry = std::path::PathBuf::from("/skills/seu-bugnaldo/SKILL.md");
        Template {
            name: "seu-bugnaldo · Fluxo completo".into(),
            skill_path: Some(entry.clone()),
            pipeline_goal: "{{objetivo}}".into(),
            constraints: "Leia as instruções locais.".into(),
            criteria: "Entregue o parecer.".into(),
            steps: vec![Step {
                role: "Orquestração pela skill".into(),
                agent: "claude-empresa".into(),
                instruction: "Siga a skill.".into(),
                skill_entry: Some(entry),
                ..Step::default()
            }],
            ..Template::default()
        }
    }

    #[test]
    fn recovers_an_unsaved_import_from_its_completed_run() {
        let source = skill_team();
        let mut old = Run::new(7, &source, "Tarefa anterior", false).unwrap();
        old.steps[0].task = Some(11);
        old.steps[0].state = State::Done;
        let recovered = reusable_team(&old, &[starter("codex")]).unwrap();
        assert!(source == recovered);
        let new = Run::new(7, &recovered, "Nova tarefa", false).unwrap();
        assert_eq!(new.goal, "Nova tarefa");
        assert!(new.steps[0].task.is_none());
        assert_eq!(new.steps[0].state, State::Waiting);
    }

    #[test]
    fn uses_a_matching_saved_definition_for_old_receipts_without_a_plan() {
        let source = skill_team();
        let mut old = Run::new(7, &source, "Tarefa anterior", false).unwrap();
        old.plan.clear();
        assert!(reusable_team(&old, &[]).is_err());
        assert!(reusable_team(&old, std::slice::from_ref(&source)).unwrap() == source);
    }
}
