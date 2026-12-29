//! Edit only the next board launches. The library, room chat and past receipts
//! keep their own profiles and session identities.
use super::*;
use crate::team::board::{ModelChoice, Models};

pub(super) fn caption(choice: &ModelChoice) -> String {
    let name = choice
        .model
        .as_ref()
        .map_or("Padrão do perfil", |m| m.name.as_str());
    let effort = choice.effort.as_deref().map_or("Automático", effort_label);
    format!("{name} · {effort}")
}

fn primary(team: &Template, card: Option<&Card>) -> usize {
    card.and_then(|c| c.member)
        .or_else(|| {
            team.steps
                .iter()
                .position(crate::team::correction::is_developer)
        })
        .unwrap_or(0)
}

#[derive(Clone)]
pub(super) struct Dialog {
    pub card: Option<u64>,
    pub choices: Models,
    role: usize,
}

impl Dialog {
    pub fn new(room: &Room, card: Option<u64>) -> Option<Self> {
        let current = match card {
            Some(id) => Some(room.board.get(id)?),
            None => None,
        };
        let role = primary(&room.team, current);
        room.team.steps.get(role)?;
        Some(Self {
            card,
            role,
            choices: current.map_or_else(|| room.board.models.clone(), |c| c.models.clone()),
        })
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        id: u64,
        app: &App,
        picker: &mut model_picker::Catalog,
        unlocked: bool,
    ) -> (Option<DialogAction>, Option<Folder>) {
        let project = &app.state.projects[app.state.current];
        let Some(meta) = project.sessions.get(&id) else {
            return (Some(DialogAction::Close), None);
        };
        let Some(room) = meta.team_chat.as_ref() else {
            return (Some(DialogAction::Close), None);
        };
        let mut grant = None;
        let mut action = None;
        let native = room.team.runs_skill();
        let modal = style::modal(ctx, ("board-models", id, self.card));
        let modal = modal.show(ctx, |ui| {
            style::dialog_width(ui, 510.);
            let title = match self.card {
                Some(card) => format!("Modelo do cartão #{card}"),
                None if native => "Orquestrador do quadro".into(),
                None => "Modelos do quadro".into(),
            };
            ui.label(RichText::new(title).font(style::title_font(20.)));
            if let Some(card) = self.card.and_then(|c| room.board.get(c)) {
                ui.add(egui::Label::new(&card.title).truncate());
            }
            ui.weak(if native {
                "Cada execução do cartão abre uma nova sessão da skill. Os subagentes seguem a configuração da skill."
            } else {
                "Defina o modelo por papel. Cada etapa usa o perfil configurado na equipe."
            });
            ui.add_space(5.);
            ui.separator();
            let mut valid = unlocked;
            let scroll = egui::ScrollArea::vertical()
                .max_height((ctx.screen_rect().height() - 245.).max(135.));
            scroll.show(ui, |ui| {
                ui.set_width(ui.available_width());
                if !native {
                    let layer = ui.layer_id();
                    ui.strong("Papel");
                    egui::ComboBox::from_id_salt("board-role")
                        .width(ui.available_width())
                        .selected_text(&room.team.steps[self.role].role)
                        .show_ui(ui, |ui| {
                            ui.ctx().set_sublayer(layer, ui.layer_id());
                            for (i, s) in room.team.steps.iter().enumerate() {
                                ui.selectable_value(
                                    &mut self.role,
                                    i,
                                    format!("{} · {}", i + 1, s.role),
                                );
                            }
                        });
                }
                let i = self.role;
                let step = &room.team.steps[i];
                let inherited = self
                    .card
                    .and_then(|_| room.board.models.0.get(&i))
                    .cloned()
                    .unwrap_or_else(|| step.into());
                let mut selection = self.choices.0.get(&i).unwrap_or(&inherited).clone();
                let initial = selection.clone();
                let layer = ui.layer_id();
                let profile = |id: &str| {
                    app.catalog
                        .agents
                        .iter()
                        .find(|a| a.id == id && Adapter::for_agent(a).is_some())
                };
                let name = profile(&selection.agent).map_or_else(
                    || format!("{} · indisponível", selection.agent),
                    Agent::caption,
                );
                ui.strong("Perfil local");
                if native {
                    egui::ComboBox::from_id_salt("board-agent")
                        .width(ui.available_width())
                        .truncate()
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            ui.ctx().set_sublayer(layer, ui.layer_id());
                            for agent in app.catalog.agents.iter().filter(|a| {
                                Adapter::for_agent(a).is_some() && !a.interactive_only()
                            }) {
                                ui.selectable_value(
                                    &mut selection.agent,
                                    agent.id.clone(),
                                    agent.caption(),
                                );
                            }
                        });
                    if selection.agent != initial.agent {
                        selection.model = None;
                        selection.effort = None;
                    }
                } else {
                    ui.label(name);
                }
                let source = profile(&selection.agent).map(|agent| {
                    model_picker::Source::new(
                        agent,
                        &app.catalog.path,
                        meta.directory(&project.dir),
                        &app.claude_trusted,
                    )
                });
                if source.is_none() {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "Perfil indisponível. Confira os agentes locais.",
                    );
                    valid = false;
                }
                grant = picker.show(
                    ui,
                    ("board-model", id, self.card, i),
                    source,
                    &mut selection.model,
                    &mut selection.effort,
                );
                if initial != selection {
                    self.choices.0.insert(i, selection);
                }
                ui.add_space(6.);

                ui.weak(format!(
                    "Padrão {} · {}",
                    if self.card.is_some() {
                        "do quadro"
                    } else {
                        "da equipe"
                    },
                    caption(&inherited)
                ));
                let pinned = self.choices.0.contains_key(&i);
                ui.horizontal_wrapped(|ui| {
                    if pinned {
                        if ui
                            .small_button(if self.card.is_some() {
                                "Usar padrão do quadro"
                            } else {
                                "Usar padrão da equipe"
                            })
                            .clicked()
                        {
                            self.choices.0.remove(&i);
                        }
                    } else if self.card.is_some()
                        && ui
                            .small_button("Fixar neste cartão")
                            .on_hover_text("Manter esta escolha mesmo se o quadro mudar.")
                            .clicked()
                    {
                        self.choices.0.insert(i, inherited);
                    } else if self.card.is_none() {
                        ui.weak("Herdado da equipe");
                    }
                });
                if !native && !self.choices.is_empty() {
                    ui.separator();
                    for (&index, choice) in &self.choices.0 {
                        if let Some(step) = room.team.steps.get(index) {
                            ui.label(format!("{} · {}", step.role, caption(choice)));
                        }
                    }
                }
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if style::primary(
                    ui,
                    if self.card.is_some() {
                        "Salvar no cartão"
                    } else {
                        "Salvar no quadro"
                    },
                    valid,
                )
                .clicked()
                {
                    action = Some(DialogAction::Confirm);
                }
                if ui.add(style::secondary("Cancelar")).clicked() {
                    action = Some(DialogAction::Close);
                }
            });
        });
        if modal.should_close() {
            action = Some(DialogAction::Close)
        }
        (action, grant)
    }
}
