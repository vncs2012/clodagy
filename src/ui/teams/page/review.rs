use super::*;
use crate::{recipe::Kind, workspace::Project};

#[derive(Default)]
pub(in crate::ui::teams) struct ReviewOptions {
    pub(super) sync: machines::Preparation,
    open: bool,
    target: usize,
    library: library::Library,
}

pub(super) fn rules(ui: &mut Ui, team: &mut Template, fields: &mut FormFields) {
    for (title, hint, content) in [
        (
            "Regras e restrições",
            "O que fica fora do escopo?",
            &mut team.constraints,
        ),
        (
            "Critérios de aceite",
            "Como verificar o resultado?",
            &mut team.criteria,
        ),
    ] {
        fields.edit(
            ui,
            RichText::new(title).strong(),
            content,
            hint,
            2,
            MAX_TEXT,
        );
    }
    ui.weak("As instruções valem para todos os agentes e preservam as permissões das CLIs.");
}

pub(super) fn options(
    ui: &mut Ui,
    live: &mut Launch,
    project: &Project,
    selected: Option<&mut usize>,
    memory: &crate::chat::memory::Memory,
    fields: &mut FormFields,
) -> bool {
    machines::review(ui, live, project);
    let mut limits = false;
    let team = &mut live.team;
    let count = team.steps.iter().filter(|s| s.requires_verdict).count();
    ui.horizontal_wrapped(|ui| {
        if selected.is_none() {
            ui.heading(&team.name);
        }
        ui.toggle_value(&mut live.review.open, "Regras, evidências e conhecimento")
            .on_hover_text("Veja as sugestões de memória e revise as referências de cada etapa.");
        live.parallel.toggle(ui);
        limits = ui.button("Consumo e limites").clicked();
        if count > 0 {
            ui.weak(if count == 1 {
                "1 parecer exigido".into()
            } else {
                format!("{count} pareceres exigidos")
            });
        }
        if !team.constraints.trim().is_empty() || !team.criteria.trim().is_empty() {
            ui.weak("Com instruções comuns");
        }
        live.coordination
            .controls(ui, team, &live.parallel, &live.machines);
    });
    live.coordination
        .settings(ui, team, &live.parallel, &live.machines);
    if live.review.open && !team.steps.is_empty() {
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.weak("Ajustes exclusivos desta execução");
            ui.push_id(("review-rules", live.mobile_id), |ui| {
                rules(ui, team, fields)
            });
            ui.separator();
            let target = selected.unwrap_or(&mut live.review.target);
            *target = (*target).min(team.steps.len() - 1);
            ui.horizontal_wrapped(|ui| {
                ui.strong("Etapa");
                egui::ComboBox::from_id_salt("acceptance-target")
                    .selected_text(&team.steps[*target].role)
                    .show_ui(ui, |ui| {
                        for (i, step) in team.steps.iter().enumerate() {
                            ui.selectable_value(target, i, format!("{}  {}", i + 1, step.role));
                        }
                    });
                ui.checkbox(&mut team.steps[*target].requires_verdict, "Exigir parecer");
            });
            let i = *target;
            let step = &team.steps[i];
            if step.requires_verdict {
                ui.weak("Sem parecer válido ou sem Git, a aprovação exige sua decisão.");
                let choices = project
                    .recipes
                    .iter()
                    .filter(|r| r.kind == Kind::Validation);
                if choices.clone().next().is_some() && !project.standalone {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Validação local após parecer favorável");
                        egui::ComboBox::from_id_salt(("evidence-recipe", i))
                            .selected_text(
                                live.recipes[i]
                                    .as_ref()
                                    .map_or("Sem receita", |r| r.name.as_str()),
                            )
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut live.recipes[i], None, "Sem receita");
                                for r in choices {
                                    ui.selectable_value(
                                        &mut live.recipes[i],
                                        Some(r.clone()),
                                        &r.name,
                                    );
                                }
                            });
                    });
                } else {
                    ui.weak("Salve uma receita no projeto para validar com um comando.");
                }
            } else {
                live.recipes[i] = None;
            }
            ui.push_id(("library", i), |ui| {
                library::browse(
                    ui,
                    &mut live.review.library,
                    project,
                    &mut live.references[i],
                    library::ReviewContext {
                        team: &team.name,
                        role: &step.role,
                        goal: &live.goal,
                        instruction: &step.instruction,
                    },
                    memory,
                );
            });
        });
    }
    for (i, s) in team.steps.iter().enumerate() {
        if let Some(r) = &live.recipes[i] {
            ui.strong(format!(
                "{} · {} será executada na fila após aprovação, com Git",
                s.role, r.name
            ));
            match live.parallel.folder(i, &live.folder) {
                Ok(folder) => {
                    ui.monospace(format!(
                        "{}  $ {}",
                        folder.path().join(&r.folder).display(),
                        r.command
                    ));
                }
                Err(_) if live.parallel.join(i).is_some() => {
                    ui.weak("A receita será executada na worktree conjunta.");
                    ui.monospace(&r.command);
                }
                Err(reason) => {
                    ui.colored_label(ui.visuals().warn_fg_color, reason);
                    ui.monospace(&r.command);
                }
            }
        }
        if !live.references[i].is_empty() {
            ui.label(format!(
                "Referência para {} · {} caracteres",
                s.role,
                live.references[i].chars().count()
            ));
        }
    }
    limits
}
