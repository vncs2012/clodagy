//! Keep the response bound to the displayed request, including during streaming.
use super::{Approval, RichText, egui, style};

pub(super) enum Intent {
    Inspect,
    Stop,
    Decide(String),
}

pub(super) fn show(
    ui: &mut egui::Ui,
    req: &Approval,
    count: usize,
    agent_caption: &str,
    compact: bool,
    sidebar: bool,
    busy: bool,
    draft: bool,
) -> Option<Intent> {
    let warn = ui.visuals().warn_fg_color;
    let light = !ui.visuals().dark_mode;
    let available_height = ui.available_height().max(1.);
    let body_height = if sidebar {
        (available_height - 320.).clamp(135., 420.)
    } else if compact {
        82.
    } else {
        184.
    };
    let choices_height = if sidebar {
        (available_height - body_height - 145.).clamp(132., 220.)
    } else if compact {
        68.
    } else {
        100.
    };
    let mut intent = None;
    egui::Frame::new()
        .fill(if sidebar {
            style::surface(light)
        } else {
            warn.gamma_multiply(0.07)
        })
        .stroke((1., warn.gamma_multiply(if sidebar { 0.3 } else { 0.45 })))
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(if sidebar { 13 } else { 12 }, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.;
            if sidebar {
                ui.set_min_height((available_height - 20.).max(1.));
            }
            let narrow = ui.available_width() < 380.;
            ui.horizontal(|ui| {
                let title = if count > 1 {
                    format!("Pedido 1 de {count}")
                } else if req.execution.is_some() {
                    "Executar comando?".into()
                } else {
                    "Sua decisão".into()
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if busy && style::icon_button(ui, style::Icon::Stop, "Interromper tarefa", false).clicked() {
                        intent = Some(Intent::Stop);
                    }
                    if ui.add(egui::Button::new(if narrow {"Detalhes"} else {"Ver pedido completo"}).frame(false))
                        .on_hover_text("Inspecionar os dados enviados pela CLI sem responder")
                        .clicked() {
                        intent = Some(Intent::Inspect);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(&title).font(style::title_font(16.)).color(warn)).truncate()).on_hover_text(title);
                        if draft && ui.available_width() >= 132. {
                            ui.weak("Rascunho preservado");
                        }
                    });
                });
            });
            let body = egui::ScrollArea::vertical()
                .id_salt(("request", req.remote_id))
                .min_scrolled_height(if sidebar { 0. } else { body_height })
                .max_height(body_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if let Some(cmd) = &req.execution {
                        style::eyebrow(ui, "COMANDO");
                        egui::Frame::new()
                            .fill(ui.visuals().extreme_bg_color)
                            .stroke((1., style::line(!ui.visuals().dark_mode)))
                            .inner_margin(egui::Margin::symmetric(9, 8))
                            .corner_radius(8)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&cmd.command).monospace().strong(),
                                    )
                                    .wrap()
                                    .selectable(true),
                                );
                            });
                        ui.add_space(2.);
                        style::eyebrow(ui, "PASTA DO PROJETO");
                        ui.add(
                            egui::Label::new(
                                RichText::new(&cmd.directory)
                                    .monospace()
                                    .color(style::muted(!ui.visuals().dark_mode)),
                            )
                            .wrap()
                            .selectable(true),
                        );
                        ui.small(format!("Origem · {}", cmd.source));
                        ui.small(format!("Perfil · {agent_caption}"));
                        if sidebar {
                        ui.add_space(7.);
                        egui::Frame::new()
                            .fill(warn.gamma_multiply(0.08))
                            .stroke((1., warn.gamma_multiply(0.22)))
                            .inner_margin(egui::Margin::symmetric(9, 7))
                            .corner_radius(8)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                style::eyebrow(ui, "ESCOPO DA DECISÃO");
                                ui.add(
                                    egui::Label::new(
                                        "“Permitir uma vez” vale para este comando nesta pasta. Uma nova execução exige outra decisão.",
                                    )
                                    .wrap(),
                                );
                            });
                        }
                    } else {
                        style::eyebrow(ui, "PERGUNTA DA CLI");
                        ui.add(egui::Label::new(&req.description).wrap().selectable(true));
                    }
                });
            if body.content_size.y > body.inner_rect.height() + 1. {
                ui.small("Role para ler todo o pedido antes de decidir.");
            }
            if sidebar {
                if draft {
                    ui.small("Seu rascunho fica salvo até você decidir.");
                }
                let decisions = 48. + req.choices.len().min(4) as f32 * 45.;
                ui.add_space((ui.available_height() - decisions).max(0.));
                ui.add_space(3.);
                ui.separator();
                ui.strong(if count > 1 {
                    "Escolha para este pedido"
                } else {
                    "Como responder"
                });
                // Keep decisions full width and outside the request scroll area.
                // This puts them at the base of the rail, clear of the command.
                egui::ScrollArea::vertical()
                    .id_salt(("choices", req.remote_id))
                    .max_height(choices_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 7.;
                        for (key, label) in &req.choices {
                            let width = ui.available_width();
                            let button = if label == "Permitir uma vez" {
                                egui::Button::new(
                                    RichText::new(label).strong().color(if light {
                                        egui::Color32::WHITE
                                    } else {
                                        style::rail(false)
                                    }),
                                )
                                .fill(style::accent(light))
                                .corner_radius(8)
                                .min_size(egui::vec2(width, 38.))
                            } else {
                                egui::Button::new(label)
                                    .wrap()
                                    .corner_radius(8)
                                    .min_size(egui::vec2(width, 36.))
                            };
                            if ui
                                .add_sized([width, 38.], button)
                                .on_hover_text(choice_hint(label))
                                .clicked()
                            {
                                intent = Some(Intent::Decide(key.clone()));
                            }
                        }
                    });
            } else {
                ui.add(
                    egui::Label::new(
                        RichText::new(if req.execution.is_some() {
                            "“Permitir uma vez” vale para este comando nesta pasta. Uma nova execução exige outra decisão."
                        } else {
                            "Confira a pergunta e as opções antes de responder à CLI."
                        })
                        .small()
                        .color(style::muted(!ui.visuals().dark_mode)),
                    )
                    .wrap(),
                );
                // ACP and CLI questions can have many choices and arbitrarily
                // long localized labels. Keep every option reachable.
                egui::ScrollArea::vertical()
                    .id_salt(("choices", req.remote_id))
                    .min_scrolled_height(choices_height)
                    .max_height(choices_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for (key, label) in &req.choices {
                                let button = egui::Button::new(label)
                                    .min_size(egui::vec2(0., 30.))
                                    .wrap();
                                let button = match label.as_str() {
                                    "Permitir uma vez" => button
                                        .stroke((1., style::accent(!ui.visuals().dark_mode))),
                                    "Cancelar pedido" => button.frame(false),
                                    _ => button,
                                };
                                if ui
                                    .add(button)
                                    .on_hover_text(choice_hint(label))
                                    .clicked()
                                {
                                    intent = Some(Intent::Decide(key.clone()));
                                }
                            }
                        });
                    });
            }
        });
    intent
}

fn choice_hint(label: &str) -> &str {
    match label {
        "Permitir uma vez" => "Autorizar somente esta solicitação.",
        "Recusar" => "Negar este pedido e devolver a decisão ao agente.",
        "Cancelar pedido" => {
            "Enviar o cancelamento do pedido à CLI. Para encerrar o processo, use Interromper tarefa."
        }
        _ => label,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_command_keeps_decisions_in_view_even_with_multiline_input() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        style::install(&ctx);
        let req = Approval {
            id: serde_json::json!(1),
            remote_id: 1,
            execution: Some(Box::new(crate::chat::ApprovalCommand {
                source: "Triagem".into(),
                directory: "/tmp/Oficina".into(),
                command: "printf 'ação'\n".repeat(100),
            })),
            description: String::new(),
            detail: String::new(),
            choices: ["Permitir uma vez", "Recusar", "Cancelar pedido"]
                .map(|label| (label.to_owned(), label.to_owned()))
                .into(),
        };
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480., 270.));
        let frame = || {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(show(ui, &req, 1, "Codex CLI", true, false, true, true).is_none());
                    });
                },
            )
        };
        frame();
        let output = frame();
        for label in [
            "Ver pedido completo",
            "Permitir uma vez",
            "Recusar",
            "Cancelar pedido",
            "Role para ler todo o pedido antes de decidir.",
        ] {
            assert!(
                output.shapes.iter().any(|shape| {
                    let egui::Shape::Text(text) = &shape.shape else {
                        return false;
                    };
                    let bounds = egui::Rect::from_min_size(text.pos, text.galley.size());
                    text.galley.text() == label
                        && screen.intersect(shape.clip_rect).contains_rect(bounds)
                }),
                "controle fora da área útil: {label}"
            );
        }
    }

    #[test]
    fn inline_decisions_stay_reachable_at_compact_and_notebook_sizes() {
        for (size, compact) in [
            (egui::vec2(320., 430.), true),
            (egui::vec2(500., 430.), true),
            (egui::vec2(1130., 740.), false),
        ] {
            let ctx = egui::Context::default();
            style::load_fonts(&ctx);
            style::install(&ctx);
            let req = Approval {
                id: serde_json::json!(7),
                remote_id: 7,
                execution: Some(Box::new(crate::chat::ApprovalCommand {
                    source: "Agente principal".into(),
                    directory: "/projetos/Oficina".into(),
                    command: "cargo test".into(),
                })),
                description: String::new(),
                detail: String::new(),
                choices: ["Permitir uma vez", "Recusar", "Cancelar pedido"]
                    .map(|label| (label.to_owned(), label.to_owned()))
                    .into(),
            };
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::Key {
                        key: egui::Key::Enter,
                        physical_key: Some(egui::Key::Enter),
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(
                            show(ui, &req, 1, "Codex CLI", compact, false, true, true).is_none()
                        );
                    });
                },
            );

            for label in ["Permitir uma vez", "Recusar", "Cancelar pedido"] {
                assert!(
                    output.shapes.iter().any(|shape| {
                        let egui::Shape::Text(text) = &shape.shape else {
                            return false;
                        };
                        let bounds = egui::Rect::from_min_size(text.pos, text.galley.size());
                        text.galley.text() == label
                            && screen.intersect(shape.clip_rect).contains_rect(bounds)
                    }),
                    "{label} is clipped at {} × {}",
                    size.x,
                    size.y
                );
            }
        }
    }

    #[test]
    fn execution_request_names_the_scope_before_the_decision() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        style::install(&ctx);
        let req = Approval {
            id: serde_json::json!(2),
            remote_id: 2,
            execution: Some(Box::new(crate::chat::ApprovalCommand {
                source: "Validação".into(),
                directory: "/projetos/Oficina".into(),
                command: "cargo test".into(),
            })),
            description: String::new(),
            detail: String::new(),
            choices: vec![("allow".into(), "Permitir uma vez".into())],
        };
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(620., 720.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(show(ui, &req, 1, "Codex CLI", false, false, false, false).is_none());
                });
            },
        );
        let rendered = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>();
        for label in [
            "COMANDO",
            "cargo test",
            "PASTA DO PROJETO",
            "/projetos/Oficina",
            "“Permitir uma vez” vale para este comando nesta pasta. Uma nova execução exige outra decisão.",
            "Permitir uma vez",
        ] {
            assert!(rendered.iter().any(|text| text == label), "{label}");
        }
    }

    #[test]
    fn sidebar_stacks_all_decisions_below_the_scrolling_request_and_preserves_draft() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        style::install(&ctx);
        let req = Approval {
            id: serde_json::json!(3),
            remote_id: 3,
            execution: Some(Box::new(crate::chat::ApprovalCommand {
                source: "Agente principal".into(),
                directory: "/projetos/Oficina".into(),
                command:
                    "python3 -m unittest test_clientes.Busca.test_busca_sem_distinguir_maiusculas"
                        .into(),
            })),
            description: String::new(),
            detail: String::new(),
            choices: ["Permitir uma vez", "Recusar", "Cancelar pedido"]
                .map(|label| (label.to_owned(), label.to_owned()))
                .into(),
        };
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(430., 680.));
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(show(ui, &req, 1, "Codex CLI", false, true, true, true).is_none());
                });
            },
        );
        let top = |label: &str| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos.y),
                _ => None,
            })
        };
        let command = top("COMANDO").expect("command remains readable");
        let allow = top("Permitir uma vez").expect("allow is visible");
        let decline = top("Recusar").expect("decline is visible");
        let cancel = top("Cancelar pedido").expect("cancel is visible");
        assert!(allow > command && decline > allow && cancel > decline);
        assert!(top("Perfil · Codex CLI").is_some());
        assert!(top("Seu rascunho fica salvo até você decidir.").is_some());
        for label in ["Permitir uma vez", "Recusar", "Cancelar pedido"] {
            let visible = output.shapes.iter().any(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return false;
                };
                text.galley.text() == label
                    && screen
                        .intersect(shape.clip_rect)
                        .contains_rect(egui::Rect::from_min_size(text.pos, text.galley.size()))
            });
            assert!(visible, "choice is clipped: {label}");
        }
    }
}
