//! Only explicit confirmation can start a new round. Never replay a provider session.
use super::*;
use crate::{
    comparison::evidence::Stamp,
    team::{history, resume, room::Speaker},
};

pub(super) struct Draft {
    review: repair::Repeat,
    parent: u64,
    tasks: Vec<Option<u64>>,
    check: acceptance::Checks,
    phase: Phase,
    error: Option<String>,
}
enum Phase {
    Inspecting,
    Ready(Option<Stamp>),
    Confirming(Option<Stamp>, bool),
    Stale,
}
fn check_location(old: &Run, folder: &Folder) -> Result<(), String> {
    if old.info.location.is_empty() {
        return Err("Rodada sem registro da pasta de origem. Prepare uma nova execução.".into());
    }
    if old.info.location != folder.confirmation(old.parent, "equipes") {
        return Err("A pasta de origem mudou desde a execução. Prepare uma nova rodada.".into());
    }
    Ok(())
}

impl App {
    pub(super) fn prepare_resume(&self, room: Option<u64>) -> Result<Draft, String> {
        let index = self.state.current;
        let old = self.state.projects[index]
            .team_view(room)
            .ok_or("Rodada ausente.")?;
        self.check_round_idle(old.parent, room)?;
        self.repeat_budget(old, history::Kind::Resume)?;
        let plan = resume::plan(old)?;
        let mut launch =
            self.prepare_team_in(index, old.parent, &plan.team, &old.goal, room.is_some())?;
        check_location(old, &launch.folder)?;
        launch.inherit_destination(old, &plan.indices, None)?;
        for (i, &source) in plan.indices.iter().enumerate() {
            launch.recipes[i].clone_from(&old.steps[source].validation_recipe);
        }
        let preview = Run::new(old.parent, &plan.team, &old.goal, false)?;
        let base_chars = (0..plan.indices.len())
            .map(|i| launch.prompt(&preview, i).chars().count())
            .sum();
        Ok(Draft {
            review: repair::Repeat {
                launch,
                indices: plan.indices,
                selected: 0,
                library: Default::default(),
                base_chars,
            },
            parent: old.parent,
            tasks: old.steps.iter().map(|s| s.task).collect(),
            check: Default::default(),
            phase: Phase::Inspecting,
            error: None,
        })
    }

    fn confirm_resume(
        &mut self,
        draft: &Draft,
        stamp: Option<Stamp>,
        grant: bool,
    ) -> Result<(), String> {
        let index = self.state.current;
        let project = &self.state.projects[index];
        let room = draft.review.launch.room;
        let old = project
            .team_view(room)
            .filter(|old| {
                old.parent == draft.parent
                    && old
                        .steps
                        .iter()
                        .map(|s| s.task)
                        .eq(draft.tasks.iter().copied())
            })
            .ok_or("A rodada mudou. Revise a execução atual.")?;
        self.check_round_idle(old.parent, room)?;
        let plan = resume::plan(old)?;
        let preview = &draft.review.launch;
        if plan.indices != draft.review.indices
            || plan.team != preview.team
            || old.goal != preview.goal
        {
            return Err("O plano mudou. Revise a execução atual.".into());
        }
        let budget = self.repeat_budget(old, history::Kind::Resume)?;
        if self.resume_needs_confirmation(old, preview) && preview.manual_quota.is_none() {
            return Err("Confirme a liberação da cota antes de retomar.".into());
        }
        let mut live = self.checked_repeat(old, &draft.review, room, grant)?;
        check_location(old, &live.folder)?;
        if stamp.is_none() && live.recipes.iter().any(Option::is_some) {
            return Err("A validação exige uma versão Git. Prepare outra rodada.".into());
        }
        // Manual release can happen later. Check again at dispatch.
        live.resume_version = Some(stamp);
        let mut next = live.receipt(old.parent, false)?;
        next.previous.clone_from(&old.previous);
        next.info.kind = history::Kind::Resume;
        next.info.card_title.clone_from(&old.info.card_title);
        next.info.reuse = Some(history::Reuse::omitted(old, &plan.indices));
        next.info.budget = budget;
        let project = &mut self.state.projects[index];
        let meta = project
            .sessions
            .get_mut(&draft.parent)
            .ok_or("Conversa principal indisponível.")?;
        if room.is_some() {
            let chat = meta
                .team_chat
                .as_mut()
                .ok_or("Chat de equipe indisponível.")?;
            chat.add(
                Speaker::Notice,
                "Retomada confirmada. Veja a execução anterior no Histórico.",
            );
            history::replace(&mut chat.run, &mut chat.history, next);
        } else {
            history::replace(&mut project.team_run, &mut project.team_history, next);
        }
        meta.finished = false;
        if grant {
            self.claude_trusted.extend(live.claude_folders().cloned());
        }
        self.teams.live.insert(draft.parent, live);
        self.dirty = true;
        Ok(())
    }

    pub(super) fn resume_panel(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let Some(mut draft) = editor.resume.take() else {
            return;
        };
        if matches!(draft.phase, Phase::Inspecting | Phase::Confirming(_, _))
            && let Some(snapshot) = draft
                .check
                .inspect(ui.ctx(), draft.review.launch.repeat_folder())
        {
            match (snapshot, &draft.phase) {
                (Ok(stamp), Phase::Inspecting) => draft.phase = Phase::Ready(stamp),
                (Ok(stamp), Phase::Confirming(prior, grant)) if *prior == stamp => {
                    match self.confirm_resume(&draft, stamp, *grant) {
                        Ok(()) => {
                            editor.focus_step = None;
                            editor.error = None;
                            editor.workspace.reset_selection();
                            editor.tab = rooms::Tab::Flow;
                            ui.ctx().request_repaint();
                            return;
                        }
                        Err(msg) => draft.error = Some(msg),
                    }
                }
                (Ok(_), _) => {
                    draft.error = Some(
                        "A versão Git mudou. Volte e confira uma nova prévia antes de retomar."
                            .into(),
                    )
                }
                (Err(msg), _) => draft.error = Some(msg),
            }
            if draft.error.is_some() {
                draft.phase = Phase::Stale;
            }
        }
        let project = &self.state.projects[self.state.current];
        let Some(run) = project
            .team_view(editor.room)
            .filter(|run| run.parent == draft.parent && editor.room == draft.review.launch.room)
        else {
            self.notice = Some("Selecione a rodada de origem para retomar.".into());
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Revisar retomada").font(style::title_font(24.)));
            ui.weak(&run.name);
            if ui.small_button("Consumo e limites").clicked() {
                self.teams.efficiency.open_limits(
                    self.state.team_limits,
                    &draft.review.launch.team.steps,
                    Some((self.state.current, editor.room, run.parent)),
                );
            }
        });
        let launch = &mut draft.review.launch;
        let manual = self.resume_needs_confirmation(run, launch);
        if manual {
            let mut confirmed = launch.manual_quota.is_some();
            ui.weak("Sem medição atual. Consulte a cota em Consumo e limites ou confirme a liberação no perfil local.");
            if ui
                .checkbox(
                    &mut confirmed,
                    "Conferi que a cota voltou para os perfis desta retomada",
                )
                .changed()
            {
                launch.manual_quota = confirmed.then(std::time::Instant::now);
            }
        } else {
            launch.manual_quota = None;
        }
        let allowed = self
            .repeat_budget(run, history::Kind::Resume)
            .and_then(|_| self.check_profiles(launch));
        if let Err(reason) = &allowed {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        }
        let ready = allowed.is_ok() && (!manual || launch.manual_quota.is_some());
        ui.label(&run.goal);
        ui.add_space(6.);
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong("Pasta da execução original");
            ui.add(egui::Label::new(draft.review.launch.repeat_folder().display()).wrap());
            match &draft.phase {
                Phase::Inspecting | Phase::Confirming(_,_) => {
                    ui.horizontal(|ui| {ui.spinner(); ui.weak("Conferindo versão local…");});
                }
                Phase::Ready(Some(s)) => {
                    ui.monospace(format!("Git  {}  ·  {}",s.head.chars().take(12).collect::<String>(),s.fingerprint)).on_hover_text(&s.head);
                }
                Phase::Ready(None) => {
                    ui.colored_label(ui.visuals().warn_fg_color,"Sem Git. Confira os arquivos manualmente antes de retomar.");
                }
                Phase::Stale => {ui.weak("Verificação interrompida");}
            }
            ui.label("Confira as alterações que já estão na pasta. Etapas interrompidas podem ter executado parte do trabalho.");
        });
        ui.add_space(9.);
        ui.add_enabled_ui(!matches!(draft.phase, Phase::Confirming(_, _)), |ui| {
            draft.review.show(ui, run, project, &self.memory, 0);
        });
        if !run.previous.is_empty() {
            ui.weak("O motivo da correção anterior está em Correções anteriores. Se ainda for necessário, inclua o trecho na etapa responsável.");
        }
        let grant = draft.review.needs_trust(self);
        if grant {
            ui.label(claude_trust::DESCRIPTION);
        }
        ui.add_space(10.);
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            let label = if grant {
                "Confiar e confirmar retomada"
            } else {
                "Confirmar retomada"
            };
            if style::primary(
                ui,
                label,
                ready && matches!(draft.phase, Phase::Ready(_)) && self.scan.is_none(),
            )
            .clicked()
                && let Phase::Ready(stamp) = &draft.phase
            {
                draft.phase = Phase::Confirming(stamp.clone(), grant);
                ui.ctx().request_repaint();
            }
            cancel = ui.button("Voltar sem enviar").clicked();
        });
        if let Some(error) = &draft.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if !cancel {
            editor.resume = Some(draft);
        }
    }
}
