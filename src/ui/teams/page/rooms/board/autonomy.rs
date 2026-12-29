use super::{Action, Card, RichText, Ui, egui, style};
use crate::{
    chat::models::effort_label,
    team::autonomy::{Item, MAX_CARDS, eligible},
    ui::{
        claude_trust,
        teams::autonomy::{FlowValidation, Preview, Status},
    },
};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Dialog {
    pub(super) preview: Arc<Preview>,
    choices: Vec<Choice>,
    filtered: bool,
    excluded: Vec<u64>,
    tokens: String,
    validation_step: Option<usize>,
    validation_recipe: Option<usize>,
}

#[derive(Clone)]
struct Choice {
    selected: bool,
    member: usize,
}

pub(super) enum DialogAction {
    Start(Vec<Item>, u64, Option<FlowValidation>),
    Close,
}

// Keep the reviewed order and role suggestions. Filtering can only remove candidates.
fn scope_batch(items: &mut Vec<Item>, visible: &[&Card]) -> Result<Vec<u64>, String> {
    items.retain(|item| visible.iter().any(|card| **card == item.card));
    if items.is_empty() {
        return Err("Nenhum cartão apto nos filtros atuais. Limpe os filtros ou confira os responsáveis em A fazer.".into());
    }
    Ok(visible
        .iter()
        .filter(|card| {
            card.status == super::Status::Todo && !items.iter().any(|item| item.card.id == card.id)
        })
        .map(|card| card.id)
        .collect())
}

impl Dialog {
    pub(super) fn new(
        mut preview: Preview,
        visible: &[&Card],
        filtered: bool,
    ) -> Result<Self, String> {
        let excluded = scope_batch(&mut preview.items, visible)?;

        let initial = preview.max_cards.min(MAX_CARDS).min(3);
        let choices = preview
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| Choice {
                selected: index < initial,
                member: item.member,
            })
            .collect();
        Ok(Self {
            preview: Arc::new(preview),
            choices,
            filtered,
            excluded,
            tokens: "0".into(),
            validation_step: None,
            validation_recipe: None,
        })
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        room_id: u64,
        blocked: Option<&str>,
        error: Option<&str>,
    ) -> Option<DialogAction> {
        let mut action = None;
        let modal = style::modal(ctx, ("room-board-autonomy", room_id)).show(ctx, |ui| {
            style::dialog_width(ui, 620.);
            let title = if self.preview.flow { "Lote com validação" } else { "Autonomia supervisionada" };
            ui.label(RichText::new(title).font(style::title_font(22.)));
            ui.separator();
            let footer_space = if error.is_some() || blocked.is_some() {
                240.
            } else {
                190.
            };
            let height = (ui.ctx().screen_rect().height() - footer_space).clamp(70., 550.);
            ui.scope(|ui| {
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .max_height(height)
                    .show(ui, |ui| self.review(ui));
            });

            let items = self.selected_items();
            let tokens = self.token_limit();
            let needs_trust = self.preview.needs_trust(&items);
            if needs_trust {
                let description = if self.preview.flow {
                    "Ao iniciar, você autoriza o Claude Code a usar as novas worktrees deste lote. Ele pode carregar configurações e hooks dessas pastas."
                } else {
                    claude_trust::DESCRIPTION
                };
                ui.colored_label(ui.visuals().warn_fg_color, description);
            }
            if let Some(reason) = blocked {
                ui.colored_label(ui.visuals().warn_fg_color, reason);
            }
            if let Some(error) = error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }

            ui.separator();
            let max_cards = self.preview.max_cards.min(MAX_CARDS);
            ui.horizontal_wrapped(|ui| {
                let selected = items.len();
                let available = self.choices.len();
                let selected_suffix = if selected == 1 { "" } else { "s" };
                let available_suffix = if available == 1 { "" } else { "s" };
                ui.strong(format!(
                    "{selected} selecionado{selected_suffix} de {available} apto{available_suffix} · limite {max_cards}",
                ));
                if !items.is_empty() {
                    let ids: Vec<_> = items
                        .iter()
                        .map(|item| format!("#{}", item.card.id))
                        .collect();
                    ui.weak(ids.join(", "));
                }
            });
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 34.),
                egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
                |ui| {
                    let start_label = if needs_trust && self.preview.flow {
                        "Autorizar worktrees e iniciar lote"
                    } else if needs_trust {
                        "Confirmar pasta e iniciar lote"
                    } else {
                        "Iniciar lote"
                    };
                    let validation = self.validation();
                    let enabled = blocked.is_none() && !items.is_empty() && tokens.is_some()
                        && (!self.preview.flow || validation.is_some());
                    let start = style::primary(ui, start_label, enabled).clicked();
                    let cancel = ui.add(style::secondary("Cancelar")).clicked();
                    if start && let Some(tokens) = tokens {
                        action = Some(DialogAction::Start(items, tokens, validation));
                    } else if cancel {
                        action = Some(DialogAction::Close);
                    }
                },
            );
        });
        if modal.should_close() {
            return Some(DialogAction::Close);
        }
        action
    }

    fn review(&mut self, ui: &mut Ui) {
        let max_cards = self.preview.max_cards.min(MAX_CARDS);
        if self.preview.flow {
            ui.label("O lote executa os cartões selecionados em ordem, usando as etapas da equipe em uma worktree própria para cada cartão.");
            ui.label("As worktrees partem do commit base exibido. Alterações ainda não commitadas ficam fora.");
            ui.label("A implementação deve registrar as alterações em commit local e deixar a worktree limpa antes da validação.");
            if let Some(base) = &self.preview.base_commit {
                review_field(ui, "Commit base", base);
            }
            if self.preview.base_dirty {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "A pasta contém alterações locais que não serão incluídas nas worktrees.",
                );
            }
        } else {
            ui.label("O lote executa os cartões marcados na ordem abaixo, um por vez. Cada cartão inicia uma conversa nova, sem apoio, síntese, compartilhamento ou continuidade.");
        }
        ui.label("O lote para após um erro e não recomeça ao reabrir o Clodagy. Com teto ativo, o lote verifica o consumo entre turnos e para se atingir o teto ou se faltar a medição.");
        review_field(ui, "Pasta de trabalho", &self.preview.folder);
        egui::CollapsingHeader::new("Revisar configuração da equipe").show(ui, |ui| {
            review_field(ui, "Regras da equipe", &self.preview.team.constraints);
            review_field(ui, "Critérios de aceite", &self.preview.team.criteria);
            if self.preview.flow {
                for (index, step) in self.preview.team.steps.iter().enumerate() {
                    ui.separator();
                    ui.strong(&step.role);
                    ui.label(&self.preview.profiles[index]);
                    review_field(ui, "Instruções", &step.instruction);
                    let model = step
                        .model
                        .as_ref()
                        .map_or("Padrão do perfil", |model| &model.name);
                    review_field(ui, "Modelo", model);
                    if let Some(effort) = step.effort.as_deref() {
                        review_field(ui, "Esforço", effort_label(effort));
                    }
                }
            }
        });
        if self.preview.flow {
            ui.separator();
            ui.strong("Validação obrigatória");
            ui.label(
                "Escolha uma etapa com parecer e a receita que verificará a versão do cartão.",
            );
            if self.preview.validation_recipes.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, "Cadastre uma receita de validação em Receitas (Ctrl+Alt+L) antes de iniciar o lote.");
            }
            let caption = ui.label("Etapa com parecer");
            let selected = self
                .validation_step
                .and_then(|index| self.preview.team.steps.get(index))
                .map_or("Escolher etapa", |step| step.role.as_str());
            egui::ComboBox::from_id_salt("flow-validation-step")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (index, step) in self.preview.team.steps.iter().enumerate().skip(1) {
                        if step.requires_verdict {
                            ui.selectable_value(&mut self.validation_step, Some(index), &step.role);
                        }
                    }
                })
                .response
                .labelled_by(caption.id);
            if !self
                .preview
                .team
                .steps
                .iter()
                .skip(1)
                .any(|step| step.requires_verdict)
            {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Configure uma etapa posterior à implementação para exigir parecer.",
                );
            }
            let caption = ui.label("Receita de validação");
            let selected = self
                .validation_recipe
                .and_then(|index| self.preview.validation_recipes.get(index))
                .map_or("Escolher receita", |recipe| recipe.name.as_str());
            egui::ComboBox::from_id_salt("flow-validation-recipe")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (index, recipe) in self.preview.validation_recipes.iter().enumerate() {
                        ui.selectable_value(&mut self.validation_recipe, Some(index), &recipe.name);
                    }
                })
                .response
                .labelled_by(caption.id);
            if let Some(recipe) = self
                .validation_recipe
                .and_then(|index| self.preview.validation_recipes.get(index))
            {
                review_field(ui, "Comando", &recipe.command);
                review_field(ui, "Pasta relativa à worktree", &recipe.folder);
            }
        }

        ui.add_space(3.);
        ui.horizontal_wrapped(|ui| {
            let caption = ui.label("Teto de tokens do lote");
            ui.add(
                egui::TextEdit::singleline(&mut self.tokens)
                    .desired_width(124.)
                    .char_limit(25),
            )
            .labelled_by(caption.id);
        });
        if self.preview.token_limit == 0 {
            ui.weak("Use 0 para respeitar a configuração global, que está sem teto.");
        } else {
            ui.weak(format!(
                "Use 0 para aplicar o teto global de {} tokens.",
                self.preview.token_limit
            ));
        }
        if self.token_limit().is_none() {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Informe um número inteiro a partir de 0, dentro do teto global.",
            );
        }

        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong(if self.filtered {
                "A fazer · filtros do quadro"
            } else {
                "Cartões a fazer"
            });
            let limit = max_cards.min(self.choices.len());
            let label = if limit == self.choices.len() {
                "Marcar todos".to_owned()
            } else {
                format!("Marcar primeiros {limit}")
            };
            if ui.small_button(label).clicked() {
                for (index, choice) in self.choices.iter_mut().enumerate() {
                    choice.selected = index < limit;
                }
            }
            if ui.small_button("Desmarcar todos").clicked() {
                for choice in &mut self.choices {
                    choice.selected = false;
                }
            }
        });
        if !self.excluded.is_empty() {
            let ids = self
                .excluded
                .iter()
                .map(|id| format!("#{id}"))
                .collect::<Vec<_>>()
                .join(", ");
            ui.weak(format!("Fora do lote · {ids}. Confira os dados dos cartões e se os responsáveis podem executar este lote."));
        }
        let mut selected = self.choices.iter().filter(|choice| choice.selected).count();
        for (choice, item) in self.choices.iter_mut().zip(&self.preview.items) {
            ui.push_id(item.card.id, |ui| {
                if card_choice(ui, &self.preview, item, choice, selected < max_cards) {
                    if choice.selected {
                        selected += 1;
                    } else {
                        selected -= 1;
                    }
                }
            });
            ui.separator();
        }
    }

    fn selected_items(&self) -> Vec<Item> {
        self.choices
            .iter()
            .zip(&self.preview.items)
            .filter(|(choice, _)| choice.selected)
            .map(|(choice, item)| Item {
                card: item.card.clone(),
                member: choice.member,
            })
            .collect()
    }

    fn validation(&self) -> Option<FlowValidation> {
        if !self.preview.flow {
            return None;
        }
        let step = self.validation_step?;
        if step == 0 || !self.preview.team.steps.get(step)?.requires_verdict {
            return None;
        }
        Some(FlowValidation {
            step,
            recipe: self
                .preview
                .validation_recipes
                .get(self.validation_recipe?)?
                .clone(),
        })
    }

    fn token_limit(&self) -> Option<u64> {
        let tokens = self.tokens.trim().parse().ok()?;
        (self.preview.token_limit == 0 || tokens <= self.preview.token_limit).then_some(tokens)
    }
}

fn card_choice(
    ui: &mut Ui,
    preview: &Preview,
    item: &Item,
    choice: &mut Choice,
    can_select: bool,
) -> bool {
    let changed = ui
        .add_enabled(
            choice.selected || can_select,
            egui::Checkbox::new(
                &mut choice.selected,
                RichText::new(format!("#{} · {}", item.card.id, item.card.title)).strong(),
            ),
        )
        .on_disabled_hover_text("Desmarque um cartão para liberar uma vaga.")
        .changed();
    ui.indent("card-review", |ui| {
        if preview.flow {
            for &member in item
                .card
                .models
                .0
                .keys()
                .filter(|&&i| i < preview.team.steps.len())
            {
                ui.weak(format!(
                    "{} · {}",
                    preview.team.steps[member].role,
                    preview.card_profile(item, member)
                ));
            }
            egui::CollapsingHeader::new("Revisar cartão").show(ui, |ui| {
                review_field(ui, "Detalhes", &item.card.details);
            });
            return;
        }
        let role_text =
            |index: usize| format!("{} · {}", index + 1, preview.team.steps[index].role);
        if item.card.member.is_none() {
            ui.horizontal_wrapped(|ui| {
                let caption = ui.label("Papel sugerido");
                egui::ComboBox::from_id_salt("suggested-role")
                    .width(ui.available_width().min(300.))
                    .truncate()
                    .selected_text(role_text(choice.member))
                    .show_ui(ui, |ui| {
                        for (index, profile) in preview.profiles.iter().enumerate() {
                            if !profile.is_empty() && eligible(&preview.team, index) {
                                ui.selectable_value(&mut choice.member, index, role_text(index));
                            }
                        }
                    })
                    .response
                    .labelled_by(caption.id);
            });
        } else {
            ui.label(format!("Responsável · {}", role_text(choice.member)));
        }
        ui.weak(preview.card_profile(item, choice.member));
        egui::CollapsingHeader::new("Revisar cartão").show(ui, |ui| {
            review_field(ui, "Detalhes", &item.card.details);
            let configured = item.card.models.apply(&preview.team);
            let step = &configured.steps[choice.member];
            review_field(ui, "Instruções", &step.instruction);
            let model = step.model.as_ref().map_or_else(
                || "Padrão do perfil".into(),
                |model| {
                    if model.id == model.name {
                        model.name.clone()
                    } else {
                        format!("{} · {}", model.name, model.id)
                    }
                },
            );
            review_field(ui, "Modelo", &model);
            if let Some(effort) = step.effort.as_deref() {
                review_field(ui, "Esforço", effort_label(effort));
            }
        });
    });
    changed
}

fn review_field(ui: &mut Ui, label: &str, value: &str) {
    ui.strong(label);
    ui.add(
        egui::Label::new(if value.trim().is_empty() {
            "Não definido"
        } else {
            value
        })
        .wrap(),
    );
}

pub(super) fn show_status(ui: &mut Ui, status: &Status) -> Option<Action> {
    style::settings_card(ui)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let heading = if status.result.is_some() {
                    "Resultado do lote"
                } else {
                    "Lote em andamento"
                };
                ui.label(RichText::new(heading).font(style::title_font(17.)));
                ui.weak(format!(
                    "Concluídos · {} de {}",
                    status.completed, status.total
                ));
            });
            let usage = if status.limit == 0 {
                format!("{} tokens medidos", status.tokens)
            } else {
                format!(
                    "{} tokens medidos de {} permitidos",
                    status.tokens, status.limit
                )
            };
            if status.partial {
                ui.label(format!("{usage} · Medição incompleta"));
            } else {
                ui.label(usage);
            }
            if let Some(result) = &status.result {
                ui.label(result);
                return ui
                    .add(style::secondary("Fechar resultado"))
                    .clicked()
                    .then_some(Action::DismissAutonomy);
            }
            let progress = status.completed as f32 / status.total.max(1) as f32;
            ui.add(
                egui::ProgressBar::new(progress)
                    .desired_height(6.)
                    .fill(style::accent(!ui.visuals().dark_mode)),
            );
            if let Some(current) = &status.current {
                let phase = if status.waiting {
                    "Aguardando início"
                } else {
                    "Em execução"
                };
                ui.label(format!("{phase} · {current}"));
            }
            if status.stopping {
                ui.weak("O lote será encerrado assim que o cartão atual terminar.");
            } else if !status.next.is_empty() {
                egui::CollapsingHeader::new(format!("Próximos cartões ({})", status.next.len()))
                    .show(ui, |ui| {
                        for card in &status.next {
                            ui.label(card);
                        }
                    });
            }
            if status.next.is_empty() && !status.stopping && !status.waiting {
                return None;
            }
            let stop = if status.waiting {
                "Cancelar lote"
            } else {
                "Parar após este cartão"
            };
            ui.add_enabled(!status.stopping, style::secondary(stop))
                .clicked()
                .then_some(Action::StopAutonomy)
        })
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{Step, Template, autonomy, board::Board};

    #[test]
    fn filtering_only_removes_candidates_and_keeps_the_reviewed_order() {
        let team = Template {
            steps: vec![
                Step {
                    role: "Pesquisa".into(),
                    ..Default::default()
                },
                Step {
                    role: "Avaliação".into(),
                    requires_approval: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut board = Board::default();
        for (title, member) in [
            ("Oculto", 0),
            ("Primeiro", 0),
            ("Manual", 1),
            ("Segundo", 0),
        ] {
            board.create(&team, title, "", Some(member)).unwrap();
        }
        let visible = [&board.cards[3], &board.cards[2], &board.cards[1]];
        let mut items = autonomy::suggest_available(&team, &board, |_| true);
        let expected = items[1..].to_vec();
        assert_eq!(scope_batch(&mut items, &visible).unwrap(), [3]);
        assert_eq!(items, expected);
        let mut full_flow = autonomy::suggest_full_flow(&team, &board);
        assert!(scope_batch(&mut full_flow, &visible).unwrap().is_empty());
        assert_eq!(
            full_flow
                .iter()
                .map(|item| item.card.id)
                .collect::<Vec<_>>(),
            [2, 3, 4]
        );
        assert!(scope_batch(&mut items, &[&board.cards[2]]).is_err());
        assert!(items.is_empty());
    }
}
