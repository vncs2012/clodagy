use super::*;
use crate::team::{knowledge, room::Speaker};

pub(super) fn show(
    ui: &mut Ui,
    item: &Receipt,
    i: usize,
    live: Option<&mut Launch>,
    actions: &mut Actions,
) {
    ui.weak("Execução da CLI · concluída");
    if let Some(stamp) = &item.candidate {
        ui.monospace(format!(
            "{}  ·  {}",
            stamp.head.chars().take(10).collect::<String>(),
            stamp.fingerprint.chars().take(15).collect::<String>()
        ))
        .on_hover_text(format!("{}\n{}", stamp.head, stamp.fingerprint));
    } else {
        ui.weak("Sem Git · aceite manual");
    }
    if let Some(v) = &item.verdict {
        ui.add_space(4.);
        let source = if v.manual {
            "Decisão manual"
        } else {
            "Parecer do agente"
        };
        let outcome = if v.approved {
            "favorável"
        } else {
            "desfavorável"
        };
        ui.strong(format!("{source} · {outcome}"));
        egui::ScrollArea::vertical()
            .id_salt(("verdict", item.task))
            .max_height(105.)
            .show(ui, |ui| {
                ui.add(egui::Label::new(&v.evidence).wrap().selectable(true));
            });
    } else {
        ui.label("O agente não apresentou um parecer válido. Confira a conversa antes de decidir.");
    }
    if let Some(v) = &item.validation {
        let status = match v.code {
            Some(code) => format!("saída {code} · {} ms", v.elapsed_ms.unwrap_or_default()),
            None if v.error.is_some() => "falha".to_owned(),
            None if item.state == State::AwaitingVerdict => "na fila ou em execução".to_owned(),
            None => "sem resultado".to_owned(),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Validação local · {status}"));
            if ui.link("Abrir validação").clicked() {
                actions.open = Some(v.task);
            }
        });
    }
    if let Some(recipe) = &item.validation_recipe {
        let label = if item.validation.is_some() {
            "Comando"
        } else {
            "Receita não executada"
        };
        egui::CollapsingHeader::new(format!("{label} · {}", recipe.name))
            .id_salt(("command", item.task))
            .show(ui, |ui| {
                ui.label(format!(
                    "Pasta relativa · {}",
                    if recipe.folder.is_empty() {
                        "."
                    } else {
                        &recipe.folder
                    }
                ));
                ui.add(
                    egui::Label::new(RichText::new(&recipe.command).monospace())
                        .wrap()
                        .selectable(true),
                );
            });
    }
    if let Some(error) = &item.error {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    if item.state != State::AwaitingVerdict || acceptance::checking(item) {
        return;
    }
    let Some(live) = live else {
        return;
    };
    ui.add_space(6.);
    let evidence = &mut live.decisions[i];
    ui.add(
        TextEdit::multiline(evidence)
            .id_salt(("manual-verdict", item.task))
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .char_limit(MAX_TEXT)
            .hint_text("Registre a evidência da sua decisão"),
    );
    let enabled = actions.can_approve && !evidence.trim().is_empty();
    ui.horizontal_wrapped(|ui| {
        if style::primary(ui, "Aprovar", enabled).clicked() {
            actions.decision = Some((i, true));
        }
        if ui
            .add_enabled(enabled, egui::Button::new("Reprovar"))
            .clicked()
        {
            actions.decision = Some((i, false));
        }
    });
}

impl App {
    pub(in crate::ui::teams) fn decide_step(
        &mut self,
        index: usize,
        room: Option<u64>,
        i: usize,
        approved: bool,
        mobile_evidence: Option<&str>,
    ) -> Result<(), String> {
        let p = self
            .state
            .projects
            .get_mut(index)
            .ok_or("Projeto indisponível.")?;
        let run = p.team_view_mut(room).ok_or("Rodada indisponível.")?;
        let live = self
            .teams
            .live
            .get(&run.parent)
            .filter(|live| live.room == room)
            .ok_or("Rodada encerrada.")?;
        let item = run.steps.get(i).ok_or("Etapa indisponível.")?;
        if acceptance::checking(item) {
            return Err("Aguarde a validação em andamento.".to_owned());
        }
        let outcome = if approved {
            "parecer favorável"
        } else {
            "reprovação"
        };
        let (source, evidence) = match mobile_evidence {
            Some(_) if !live.decisions[i].is_empty() => {
                return Err("Há uma decisão em edição no computador.".into());
            }
            Some(value) => ("pelo celular", value),
            None => ("por decisão manual", live.decisions[i].as_str()),
        };
        let note = format!("{} · {outcome} {source}. {}", item.role, evidence.trim());
        run.decide(i, approved, evidence)?;
        acceptance::hold_for_check(&mut run.steps[i]);
        if let Some(r) = room
            .and_then(|id| p.sessions.get_mut(&id))
            .and_then(|s| s.team_chat.as_mut())
        {
            r.add(Speaker::Notice, &note);
            if let Some(run) = r.run.take() {
                r.sync_states(&run);
                r.run = Some(run);
            }
        }
        self.dirty = true;
        Ok(())
    }

    pub(super) fn project_lessons(&mut self, ui: &mut Ui, task: u64, role: &str, team: &str) {
        let project = &mut self.state.projects[self.state.current];
        if project.standalone {
            return;
        }
        egui::CollapsingHeader::new(format!(
            "Aprendizados do projeto · {}",
            project.lessons.len()
        ))
        .id_salt(("lessons", task))
        .show(ui, |ui| {
            ui.label(format!("Registrar um aprendizado de {role} neste projeto"));
            ui.weak("Para reutilizar uma nota, escolha o trecho na revisão.");
            let id = ui.id().with(("lesson-draft", task));
            let scope_id = id.with(("lesson-scope", team, role));
            let mut restricted = ui
                .data_mut(|d| d.get_temp::<bool>(scope_id))
                .unwrap_or_default();
            let mut draft = ui
                .data_mut(|d| d.get_temp::<String>(id))
                .unwrap_or_default();
            if ui
                .add(
                    TextEdit::multiline(&mut draft)
                        .char_limit(2000)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text("O que mudou e como verificar"),
                )
                .changed()
            {
                ui.data_mut(|d| d.insert_temp(id, draft.clone()));
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !draft.trim().is_empty(),
                        egui::Button::new("Salvar aprendizado"),
                    )
                    .clicked()
                {
                    let scope = restricted.then_some(team);
                    match knowledge::remember(&mut project.lessons, task, role, &draft, scope) {
                        Ok(()) => {
                            ui.data_mut(|d| d.remove::<String>(id));
                            ui.data_mut(|d| d.remove::<bool>(scope_id));
                            restricted = false;
                            self.notice = Some("Aprendizado salvo no projeto.".into());
                            self.dirty = true;
                        }
                        Err(error) => self.notice = Some(error),
                    }
                }
                if ui
                    .checkbox(&mut restricted, format!("Restringir a {team} · {role}"))
                    .changed()
                {
                    ui.data_mut(|d| d.insert_temp(scope_id, restricted));
                }
            });
            let mut remove = None;
            egui::ScrollArea::vertical()
                .max_height(180.)
                .show(ui, |ui| {
                    for (i, lesson) in project.lessons.iter().enumerate().rev() {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(format!("{} · tarefa #{}", lesson.role, lesson.task));
                            if let Some(team) = &lesson.team {
                                ui.weak(format!("Restrita a {team} · {}", lesson.role));
                            }
                            ui.menu_button("Remover", |ui| {
                                if ui.button("Confirmar remoção da nota").clicked() {
                                    remove = Some(i);
                                    ui.close_menu();
                                }
                            });
                        });
                        ui.add(egui::Label::new(&lesson.text).wrap().selectable(true));
                    }
                });
            if let Some(i) = remove {
                project.lessons.remove(i);
                self.dirty = true;
            }
        });
    }
}
