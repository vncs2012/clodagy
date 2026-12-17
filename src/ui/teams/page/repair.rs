//! A correction is a new reviewed launch. Only the edited finding travels to
//! the chosen worker. Previous replies, release notes and approvals stay behind.
use super::*;
use crate::{
    team::{
        correction::{self, Attempt, MAX_REASON},
        history::{Kind, Reuse},
        limits::{Budget, Limits},
        room::Speaker,
    },
    ui::conversation::meter::number,
    workspace::Project,
};

pub(super) enum Offer {
    Start(usize),
    Stop(String),
}

pub(super) fn offer(run: &Run, failed: usize, limits: Limits) -> Option<Offer> {
    if run.info.distributed {
        return None;
    }
    if !correction::eligible(run, failed) {
        return None;
    }
    if let Err(reason) = Budget::next(run, Kind::Correction).allowed(limits) {
        return Some(Offer::Stop(format!(
            "{reason} Abra Consumo e limites para revisar."
        )));
    }
    let candidates = correction::developers(run, failed);
    let mut last_error = None;
    for developer in candidates {
        match correction::plan_with_limit(run, failed, developer, limits.correction_limit()) {
            Ok(_) => return Some(Offer::Start(developer)),
            Err(e) => last_error = Some(e),
        }
    }
    Some(Offer::Stop(last_error.unwrap_or_else(|| {
        if run.plan.is_empty() {
            "Esta execução não guardou o plano original. Prepare uma nova rodada.".into()
        } else {
            "Sem uma etapa de implementação elegível. Prepare uma nova rodada.".into()
        }
    })))
}

impl Offer {
    pub(super) fn show(&self, ui: &mut Ui) -> bool {
        ui.add_space(8.);
        match self {
            Self::Start(_) => style::primary(ui, "Pedir correção", true)
                .on_hover_text("Revisar o pedido e as novas verificações antes de enviar")
                .clicked(),
            Self::Stop(message) => {
                ui.colored_label(ui.visuals().warn_fg_color, message);
                false
            }
        }
    }
}

pub(super) struct Draft {
    parent: u64,
    failed: usize,
    developer: usize,
    source_tasks: Vec<Option<u64>>,
    attempt: usize,
    reason: String,
    review: Repeat,
    error: Option<String>,
}

impl Draft {
    fn current(&self, run: &Run, room: Option<u64>) -> bool {
        self.parent == run.parent
            && self.review.launch.room == room
            && !run.active()
            && self.attempt == run.previous.len() + 1
            && self
                .source_tasks
                .iter()
                .copied()
                .eq(run.steps.iter().map(|s| s.task))
            && run.steps.get(self.failed).is_some()
            && run.steps.get(self.developer).is_some()
    }
}

/// Common to supervised corrections and resuming interrupted work.
pub(super) struct Repeat {
    pub(super) launch: Launch,
    pub(super) indices: Vec<usize>,
    pub(super) selected: usize,
    pub(super) library: library::Library,
    pub(super) base_chars: usize,
}

impl Repeat {
    pub(super) fn needs_trust(&self, app: &App) -> bool {
        self.launch.needs_folder_trust(app)
    }
}

impl App {
    pub(super) fn prepare_repair(
        &self,
        room: Option<u64>,
        failed: usize,
        developer: usize,
    ) -> Result<Draft, String> {
        let index = self.state.current;
        let project = &self.state.projects[index];
        let run = project.team_view(room).ok_or("Rodada indisponível.")?;
        self.check_round_idle(run.parent, room)?;
        self.repeat_budget(run, Kind::Correction)?;
        let plan = correction::plan_with_limit(
            run,
            failed,
            developer,
            self.state.team_limits.correction_limit(),
        )?;
        let mut launch =
            self.prepare_team_in(index, run.parent, &plan.team, &run.goal, room.is_some())?;
        for (i, &source) in plan.indices.iter().enumerate() {
            launch.recipes[i].clone_from(&run.steps[source].validation_recipe);
        }
        let selected = plan
            .indices
            .iter()
            .position(|&source| source == developer)
            .ok_or("Responsável indisponível.")?;
        launch.inherit_destination(run, &plan.indices, Some(selected))?;
        let preview = Run::new(run.parent, &plan.team, &run.goal, false)?;
        let base_chars = (0..plan.indices.len())
            .map(|i| launch.prompt(&preview, i).chars().count())
            .sum();
        launch.correction = Some((selected, String::new()));
        Ok(Draft {
            parent: run.parent,
            failed,
            developer,
            review: Repeat {
                base_chars,
                selected,
                launch,
                indices: plan.indices,
                library: Default::default(),
            },
            attempt: run.previous.len() + 1,
            source_tasks: run.steps.iter().map(|s| s.task).collect(),
            reason: correction::reason(run, failed),
            error: None,
        })
    }

    pub(super) fn check_round_idle(&self, parent: u64, room: Option<u64>) -> Result<(), String> {
        if self.state.projects[self.state.current]
            .sessions
            .get(&parent)
            .is_some_and(|m| m.team_finished())
        {
            return Err("Reabra a equipe para continuar.".into());
        }
        if self.teams.pending.contains_key(&parent)
            || self.teams.live.contains_key(&parent)
            || self.chats.get(&parent).is_some_and(|c| c.busy)
            || room.is_some_and(|id| {
                id != parent
                    || self
                        .room_data(self.state.current, id)
                        .is_none_or(|r| r.pending)
            })
        {
            return Err("Aguarde o fim da rodada ou descarte o plano pendente.".into());
        }
        Ok(())
    }

    pub(super) fn checked_repeat(
        &self,
        old: &Run,
        review: &Repeat,
        room: Option<u64>,
        grant: bool,
    ) -> Result<Launch, String> {
        let index = self.state.current;
        let project = &self.state.projects[index];
        let preview = &review.launch;
        let mut live =
            self.prepare_team_in(index, old.parent, &preview.team, &old.goal, room.is_some())?;
        if !old.info.location.is_empty()
            && old.info.location != live.folder.confirmation(old.parent, "equipes")
        {
            return Err("A pasta de origem mudou. Prepare uma nova execução.".into());
        }
        if live.profiles != preview.profiles || live.folder != preview.folder {
            return Err("A pasta ou o perfil mudou. Volte e revise a rodada.".into());
        }
        live.inherit_destination(
            old,
            &review.indices,
            preview.correction.as_ref().map(|(i, _)| *i),
        )?;
        live.coordination
            .enabled
            .clone_from(&preview.coordination.enabled);
        if live.reuse != preview.reuse {
            return Err("A pasta da etapa mudou. Revise a rodada.".into());
        }
        if review.needs_trust(self) && !grant {
            return Err(claude_trust::REQUIRED.into());
        }
        for (i, &source) in review.indices.iter().enumerate() {
            let recipe = &old.steps[source].validation_recipe;
            if recipe != &preview.recipes[i]
                || recipe
                    .as_ref()
                    .is_some_and(|r| !project.recipes.contains(r))
            {
                return Err("Uma receita mudou ou saiu do projeto. Prepare outra rodada e revise as validações.".into());
            }
            if let Some(r) = recipe {
                r.directory(live.repeat_folder().path())?;
            }
        }
        live.manual_quota = preview.manual_quota;
        self.check_profiles(&live)?;
        live.recipes.clone_from(&preview.recipes);
        live.references.clone_from(&preview.references);
        Ok(live)
    }

    fn start_repair(
        &mut self,
        draft: &Draft,
        room: Option<u64>,
        grant: bool,
    ) -> Result<(), String> {
        let index = self.state.current;
        let project = &self.state.projects[index];
        let old = project
            .team_view(room)
            .filter(|run| draft.current(run, room))
            .ok_or("A rodada mudou. Revise a nova execução.")?;
        self.check_round_idle(old.parent, room)?;
        let budget = self.repeat_budget(old, Kind::Correction)?;
        let maximum = self.state.team_limits.correction_limit();
        let plan = correction::plan_with_limit(old, draft.failed, draft.developer, maximum)?;
        let preview = &draft.review.launch;
        if plan.indices != draft.review.indices
            || plan.team != preview.team
            || preview.goal != old.goal
        {
            return Err("O plano mudou. Volte e revise a rodada.".into());
        }
        let reason = draft.reason.trim();
        if reason.is_empty() || reason.chars().count() > MAX_REASON {
            return Err(format!(
                "Descreva a correção em até {MAX_REASON} caracteres."
            ));
        }
        let mut live = self.checked_repeat(old, &draft.review, room, grant)?;
        let dev = plan
            .indices
            .iter()
            .position(|&n| n == draft.developer)
            .ok_or("Responsável indisponível.")?;
        live.correction = Some((dev, reason.to_owned()));
        let mut next = live.receipt(old.parent, false)?;
        next.info.kind = Kind::Correction;
        next.info.card_title.clone_from(&old.info.card_title);
        next.info.reuse = Some(Reuse::omitted(old, &plan.indices));
        next.info.budget = budget;
        next.previous.clone_from(&old.previous);
        next.previous.push(Attempt {
            steps: old.steps.clone(),
            failed: draft.failed,
            developer: draft.developer,
            reason: reason.to_owned(),
        });
        let message = format!(
            "Correção {} de {maximum} · Responsável por corrigir a falha de {} → {}. A rodada exige novos pareceres.",
            draft.attempt, old.steps[draft.failed].role, old.steps[draft.developer].role
        );
        // All fallible checks precede replacing the receipt or granting any access.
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
            chat.add(Speaker::Notice, &message);
            crate::team::history::replace(&mut chat.run, &mut chat.history, next);
        } else {
            crate::team::history::replace(&mut project.team_run, &mut project.team_history, next);
        }
        meta.finished = false;
        if grant {
            self.claude_trusted.extend(live.claude_folders().cloned());
        }
        self.teams.live.insert(draft.parent, live);
        self.dirty = true;
        Ok(())
    }

    pub(super) fn repair_panel(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let Some(mut draft) = editor.repair.take() else {
            return;
        };
        let project = &self.state.projects[self.state.current];
        let Some(run) = project
            .team_view(editor.room)
            .filter(|run| draft.current(run, editor.room))
        else {
            self.notice =
                Some("A rodada mudou. Abra o resultado atual para pedir uma correção.".into());
            return;
        };
        let mut developer = draft.developer;
        let grant = draft.review.needs_trust(self);
        let mut start = false;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            ui.heading("Revisar correção");
            ui.weak(format!(
                "Tentativa {} de {}   ·   {}",
                draft.attempt,
                self.state.team_limits.correction_limit(),
                run.name
            ));
            if ui.small_button("Consumo e limites").clicked() {
                self.teams.efficiency.open_limits(
                    self.state.team_limits,
                    &draft.review.launch.team.steps,
                    Some((self.state.current, editor.room, run.parent)),
                );
            }
        });
        let allowed = self
            .repeat_budget(run, Kind::Correction)
            .and_then(|_| self.check_profiles(&draft.review.launch));
        if let Err(reason) = &allowed {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        }
        ui.label(&run.goal);
        ui.weak(draft.review.launch.repeat_folder().display());
        ui.add_space(8.);
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{}  →", run.steps[draft.failed].role));
                egui::ComboBox::from_id_salt(("repair-worker", draft.parent))
                    .selected_text(&run.steps[draft.developer].role)
                    .show_ui(ui, |ui| {
                        for i in correction::developers(run, draft.failed) {
                            ui.selectable_value(
                                &mut developer,
                                i,
                                format!("{}  {}", i + 1, run.steps[i].role),
                            );
                        }
                    });
                ui.weak("Só o responsável recebe o motivo abaixo.");
            });
            ui.add(
                TextEdit::multiline(&mut draft.reason)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3)
                    .char_limit(MAX_REASON)
                    .hint_text("Informe a falha e como verificá-la"),
            );
            ui.weak(format!(
                "{} de {MAX_REASON} caracteres · Confira a evidência antes de enviar.",
                draft.reason.chars().count()
            ));
        });
        ui.add_space(6.);
        draft.review.show(
            ui,
            run,
            project,
            &self.memory,
            draft.reason.trim().chars().count(),
        );
        if grant {
            ui.label(claude_trust::DESCRIPTION);
        }
        if let Some(error) = &draft.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            let label = if grant {
                "Confiar e iniciar correção"
            } else {
                "Iniciar correção"
            };
            start = style::primary(
                ui,
                label,
                allowed.is_ok() && !draft.reason.trim().is_empty() && self.scan.is_none(),
            )
            .clicked();
            cancel = ui.button("Voltar sem enviar").clicked();
        });
        if cancel {
            return;
        }
        if developer != draft.developer {
            match self.prepare_repair(editor.room, draft.failed, developer) {
                Ok(mut new) => {
                    new.reason = draft.reason;
                    draft = new;
                }
                Err(e) => draft.error = Some(e),
            }
        } else if start {
            match self.start_repair(&draft, editor.room, grant) {
                Ok(()) => {
                    editor.focus_step = None;
                    editor.error = None;
                    editor.workspace.reset_selection();
                    editor.tab = rooms::Tab::Flow;
                    ui.ctx().request_repaint();
                    return;
                }
                Err(e) => draft.error = Some(e),
            }
        }
        editor.repair = Some(draft);
    }
}

pub(super) fn history(ui: &mut Ui, run: &Run, project: &Project) -> Option<u64> {
    let current = worker_usage(&run.steps);
    if run.previous.is_empty() && current.is_none() {
        return None;
    }
    if let Some(summary) = current {
        ui.weak(format!("Agentes desta rodada · {summary}")).on_hover_text("Uso informado pela CLI ao terminar cada etapa, incluindo cache e saída. Planejamento, síntese e mensagens posteriores ficam fora.");
    } else if !run.active() {
        ui.weak("Agentes desta rodada · uso de tokens indisponível");
    }
    if run.previous.is_empty() {
        return None;
    }
    let mut open = None;
    egui::CollapsingHeader::new(format!("Correções anteriores · {}", run.previous.len()))
        .id_salt(("previous-attempts", run.parent))
        .show(ui, |ui| {
            for (i, attempt) in run.previous.iter().enumerate().rev() {
                let (Some(failed), Some(dev)) = (
                    attempt.steps.get(attempt.failed),
                    attempt.steps.get(attempt.developer),
                ) else {
                    continue;
                };
                ui.strong(format!(
                    "Correção {}   ·   {} → {}",
                    i + 1,
                    failed.role,
                    dev.role
                ));
                ui.add(egui::Label::new(&attempt.reason).wrap().selectable(true));
                ui.weak(
                    worker_usage(&attempt.steps)
                        .unwrap_or_else(|| "Rodada anterior · uso de tokens indisponível".into()),
                );
                for (n, s) in attempt.steps.iter().enumerate() {
                    ui.push_id((i, n), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(&s.role);
                            ui.colored_label(
                                state_color(ui, s.state),
                                if s.state == State::Blocked {
                                    "Bloqueada"
                                } else {
                                    s.state.label()
                                },
                            );
                            if let Some(id) = s.task.filter(|id| project.sessions.contains_key(id))
                                && ui.link("Conversa").clicked()
                            {
                                open = Some(id);
                            }
                            if let Some(v) = &s.validation {
                                ui.weak(v.code.map_or_else(
                                    || "Validação sem resultado".into(),
                                    |code| format!("Saída {code}"),
                                ));
                                if project.sessions.contains_key(&v.task)
                                    && ui.link("Validação").clicked()
                                {
                                    open = Some(v.task);
                                }
                            }
                        });
                        if let Some(candidate) = &s.candidate {
                            ui.monospace(format!("{} · {}", candidate.head, candidate.fingerprint));
                        }
                        if let Some(v) = &s.verdict {
                            ui.add(egui::Label::new(&v.evidence).wrap().selectable(true));
                        }
                        if let Some(error) = &s.error {
                            ui.weak(error);
                        }
                    });
                }
                ui.separator();
            }
        });
    open
}

/// Unknown usage is never counted as zero, even if only one CLI omitted it.
pub(super) fn worker_usage(steps: &[crate::team::Receipt]) -> Option<String> {
    let mut usage = crate::chat::meter::Total::default();
    let mut measured = 0;
    let mut started = 0;
    for item in steps.iter().filter(|s| s.started_task().is_some()) {
        started += 1;
        if let Some(total) = item.usage.filter(|t| t.tokens.is_some()) {
            usage.add(total);
            measured += 1;
        }
    }
    let tokens = usage.tokens?;
    let partial = if usage.partial || measured != started {
        " · parcial"
    } else {
        ""
    };
    let coverage = if started == 1 {
        "1 etapa medida".to_owned()
    } else {
        format!("{measured} de {started} etapas medidas")
    };
    Some(format!(
        "{} tokens · {coverage}{partial}",
        number(tokens.total())
    ))
}

impl Repeat {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        run: &Run,
        project: &Project,
        memory: &crate::chat::memory::Memory,
        extra_reason: usize,
    ) {
        ui.strong("Etapas da nova rodada");
        ui.weak("Cada etapa começa em uma conversa nova, sem reenviar o histórico e os anexos anteriores.");
        for (i, (step, agent)) in self
            .launch
            .team
            .steps
            .iter()
            .zip(&self.launch.profiles)
            .enumerate()
        {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(self.selected == i, format!("{:02}   {}", i + 1, step.role))
                    .clicked()
                {
                    self.selected = i;
                }
                ui.weak(executor(step, agent));
                let mut on = self.launch.coordination.checkpoint(&self.launch.team, &self.launch.parallel, i);
                if ui.checkbox(&mut on, "Checkpoint").on_hover_text("Salva os arquivos rastreados antes do envio. Se falhar, a etapa não inicia.").changed() {
                    self.launch.coordination.enabled[i] = Some(on);
                }
                if !step.after.is_empty() || !step.requires_approval {
                    ui.weak(dependencies(&step.after));
                }
                if step.requires_approval {
                    ui.label("Liberação manual");
                }
                if step.requires_verdict {
                    ui.label("Novo parecer");
                }
                if step.omit_dependency_results {
                    ui.label("Revisão independente");
                }
                if !self.launch.references[i].is_empty() {
                    ui.label("Trecho anexado");
                }
            });
            if let Some(r) = &self.launch.recipes[i] {
                ui.strong(format!("Receita após parecer favorável · {}", r.name));
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{}  $ {}",
                            self.launch.repeat_folder().path().join(&r.folder).display(),
                            r.command
                        ))
                        .monospace(),
                    )
                    .wrap(),
                );
            }
        }
        let skipped = run
            .steps
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.indices.contains(i))
            .map(|(_, s)| s.role.as_str())
            .collect::<Vec<_>>();
        if !skipped.is_empty() {
            let mut label = format!("Sem repetir · {}", skipped.join(" · "));
            let prior = Reuse::omitted(run, &self.indices);
            let mut tokens = prior.iter().filter_map(|s| s.tokens).peekable();
            if tokens.peek().is_some() {
                let total = tokens.fold(0u64, u64::saturating_add);
                let partial = prior.iter().any(|s| s.tokens.is_none() || s.partial);
                label.push_str(&format!(
                    "  ·  {} tokens na rodada anterior{}",
                    number(total),
                    if partial { " (parcial)" } else { "" }
                ));
            }
            ui.weak(label).on_hover_text("Referência das etapas concluídas que ficaram fora do novo plano. O consumo de uma repetição poderia ser diferente.");
        }
        let i = self.selected;
        let step = &self.launch.team.steps[i];
        egui::CollapsingHeader::new(format!("Instruções e conhecimento · {}", step.role))
            .id_salt(("repair-source", run.parent, i, run.info.started_at))
            .show(ui, |ui| {
                for (title, text) in [
                    ("Regras", &run.constraints),
                    ("Critérios de aceite", &run.criteria),
                    ("Instrução", &step.instruction),
                ] {
                    if !text.trim().is_empty() {
                        ui.strong(title);
                        egui::ScrollArea::vertical()
                            .id_salt(("repair-instruction", i, title))
                            .max_height(140.)
                            .show(ui, |ui| {
                                ui.add(egui::Label::new(text).wrap().selectable(true));
                            });
                    }
                }
                library::browse(
                    ui,
                    &mut self.library,
                    project,
                    &mut self.launch.references[i],
                    library::ReviewContext {
                        team: &self.launch.team.name,
                        role: &step.role,
                        goal: &self.launch.goal,
                        instruction: &step.instruction,
                    },
                    memory,
                );
            });
        let extra_chars: usize = (0..self.indices.len())
            .map(|i| self.launch.context(i).chars().count())
            .sum();
        let volume = self.base_chars + extra_chars + extra_reason;
        ui.horizontal_wrapped(|ui|{
            let count = if self.indices.len()==1 { "1 pedido".into() } else { format!("Até {} pedidos",self.indices.len()) };
            ui.strong(format!("{count} · {} caracteres preparados",number(volume as u64)))
                .on_hover_text("Soma dos textos preparados pelo Clodagy para as etapas listadas. Notas adicionadas ao liberar uma etapa e contexto próprio da CLI podem aumentar o envio.");
            ui.weak("O uso em tokens depende da CLI.");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chat::meter::{Tokens, Total},
        team::Receipt,
    };

    #[test]
    fn missing_worker_usage_is_distinct_from_zero_and_excludes_unstarted_tasks() {
        let mut steps = vec![Receipt::from(&Step::default()); 3];
        steps[0].task = Some(1);
        assert!(worker_usage(&steps).is_none());
        steps[0].usage = Some(Total {
            tokens: Some(Tokens {
                input: 1200,
                cache_read: 55,
                output: 21,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(
            worker_usage(&steps).unwrap(),
            "1.276 tokens · 1 etapa medida"
        );
        steps[1].task = Some(2);
        assert!(
            worker_usage(&steps)
                .unwrap()
                .contains("1 de 2 etapas medidas · parcial")
        );
        steps[1].usage = Some(Total {
            tokens: Some(Tokens::default()),
            ..Default::default()
        });
        assert!(
            worker_usage(&steps)
                .unwrap()
                .contains("2 de 2 etapas medidas")
        );
    }
}
