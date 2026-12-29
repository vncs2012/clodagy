use super::*;
use crate::ui::{preview, task_list::Group, usage::Usage};
use egui::{Align, Layout};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Tab {
    Changes,
    Team,
    Usage,
}

pub(super) fn select(ui: &egui::Ui, c: &mut Conversation, tab: Tab) {
    if c.review == Some(tab) {
        return;
    }
    if c.review.is_none() {
        c.expanded_review = false;
    }
    c.review = Some(tab);
    match tab {
        Tab::Changes => {
            c.changes.refresh();
            c.pull_request.refresh(ui.ctx());
        }
        Tab::Usage => {
            if let Some(link) = &mut c.link {
                let _ = link.send(Command::MeterDetails);
            }
        }
        Tab::Team => {}
    }
    ui.ctx().request_repaint();
}

pub(super) fn header(
    ui: &mut egui::Ui,
    h: &History,
    c: &mut Conversation,
    panel: &Panel<'_>,
    review_visible: bool,
    permission_visible: bool,
    action: &mut Option<Action>,
) {
    let width = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            menu::show(ui, h, c, panel, action);
            let terminal = if width >= 450. {
                ui.add(style::secondary("Terminal"))
            } else {
                style::icon_button(ui, style::Icon::Agents, "Terminal", false)
            };
            if terminal
                .on_hover_text("Abrir terminal na pasta da tarefa")
                .clicked()
            {
                *action = Some(Action::ChatTerminal(panel.id));
            }
            if !review_visible {
                inspector::button(ui, c, panel.workers);
                if !permission_visible {
                    let changes = if width >= 470. {
                        ui.add(style::secondary("Alterações"))
                    } else {
                        style::icon_button(ui, style::Icon::Diff, "Alterações", false)
                    };
                    if changes
                        .on_hover_text("Revisar a branch e as alterações locais")
                        .clicked()
                    {
                        select(ui, c, Tab::Changes);
                    }
                }
                if width >= 320.
                    && let Some(selected) =
                        preview::button(ui, panel.id, panel.preview_url, width < 650.)
                {
                    *action = Some(selected);
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(
                    egui::Label::new(RichText::new(panel.name).font(style::title_font(19.)))
                        .truncate(),
                )
                .on_hover_text(panel.name);
            });
        });
    });
    ui.horizontal(|ui| {
        if !review_visible && side_by_side(width) && !show_summary(h, c, panel.workers) {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                inspector::delegate_button(ui, panel.id, h, action);
                inspector::jump_to_reply(ui, h, c);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    location(ui, h, c, panel, width);
                });
            });
        } else {
            location(ui, h, c, panel, width);
        }
    });
    ui.separator();
}

fn location(ui: &mut egui::Ui, h: &History, c: &Conversation, panel: &Panel<'_>, width: f32) {
    let light = !ui.visuals().dark_mode;
    if width >= 410. {
        let (label, state) = if panel.task_status.group == Group::Finished {
            ("Finalizada", State::Done)
        } else {
            c.status(h)
        };
        view::badge(ui, state, label);
        ui.separator();
    }
    let path = panel.dir.display().to_string();
    let (kind, location, hint) = if let Some(tree) = panel.worktree {
        (
            "Pasta própria",
            tree.branch.as_str(),
            format!("Branch da tarefa: {}\n{path}", tree.branch),
        )
    } else if panel.standalone {
        ("Pasta local", path.as_str(), path.clone())
    } else {
        ("Pasta do projeto", path.as_str(), path.clone())
    };
    ui.label(RichText::new(kind).small().color(style::accent(light)))
        .on_hover_text(&path);
    ui.add(egui::Label::new(RichText::new(location).monospace().small().weak()).truncate())
        .on_hover_text(hint);
}

pub(super) fn show(
    ui: &mut egui::Ui,
    h: &History,
    c: &mut Conversation,
    panel: &Panel<'_>,
    catalog: &Catalog,
    profile_usage: &mut HashMap<String, Usage>,
    action: &mut Option<Action>,
) {
    let mut close = ui.memory(|m| !m.any_popup_open() && m.top_modal_layer().is_none())
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let count = panel.workers.len() + c.children.len();
    let team = if count == 0 {
        "Equipe".into()
    } else {
        format!("Equipe {count}")
    };
    let compact = ui.available_width() < 355.;
    if ui.available_height() < 430. {
        ui.spacing_mut().item_spacing.y = 3.;
    }
    let has_pending_approval = !c.approvals.is_empty();
    let mut return_to_permission = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close |=
                style::icon_button(ui, style::Icon::Close, "Fechar painel (Esc)", false).clicked();
            ui.with_layout(
                Layout::left_to_right(Align::Center).with_main_wrap(true),
                |ui| {
                    if has_pending_approval
                        && ui
                            .button("Permissão")
                            .on_hover_text("Voltar ao pedido da CLI e responder")
                            .clicked()
                    {
                        return_to_permission = true;
                    }
                    for (tab, label) in [
                        (Tab::Changes, "Alterações"),
                        (Tab::Team, &team),
                        (Tab::Usage, "Uso"),
                    ] {
                        let active = c.review == Some(tab);
                        let response = ui.selectable_label(active, label);
                        if active {
                            ui.painter().hline(
                                response.rect.x_range(),
                                response.rect.bottom(),
                                (2., style::accent(!ui.visuals().dark_mode)),
                            );
                        }
                        if response.clicked() {
                            select(ui, c, tab);
                        }
                    }
                    if let Some(selected) =
                        preview::button(ui, panel.id, panel.preview_url, compact)
                    {
                        *action = Some(selected);
                    }
                },
            );
        });
    });
    ui.separator();
    if return_to_permission {
        c.review = None;
        c.expanded_review = false;
        ui.ctx().request_repaint();
        return;
    }
    if close {
        c.review = None;
        c.expanded_review = false;
        c.focus_draft = true;
        ui.ctx().request_repaint();
        return;
    }
    if c.compact_review {
        let can_split = side_by_side(ui.available_width());
        ui.horizontal(|ui| {
            let title = if c.approvals.is_empty() {
                "← Conversa"
            } else {
                "← Sua decisão"
            };
            if ui
                .button(title)
                .on_hover_text("Voltar à conversa (Esc)")
                .clicked()
            {
                c.review = None;
                c.expanded_review = false;
                c.focus_draft = true;
                ui.ctx().request_repaint();
            }
            if c.expanded_review && can_split && ui.button("Lado a lado").clicked() {
                c.expanded_review = false;
                ui.ctx().request_repaint();
            }
            ui.add(egui::Label::new(RichText::new(panel.name).strong()).truncate())
                .on_hover_text(panel.name);
        });
    }
    match c.review {
        Some(Tab::Changes) => {
            let mut body = |ui: &mut egui::Ui| {
                c.pull_request.row(ui, panel.pull_request_url, true);
                c.changes.show(
                    ui,
                    panel,
                    c.busy,
                    c.pull_request.base(),
                    c.pull_request.awaiting_linked_branch(),
                    h,
                    (!c.compact_review).then_some(&mut c.expanded_review),
                )
            };
            // A shared-file warning plus the repository picker can exceed the
            // height of a small dock. Keep the tabs and return action pinned.
            let selected = if ui.available_height() < 430. {
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                egui::ScrollArea::vertical()
                    .id_salt(("changes-body", panel.id))
                    .auto_shrink([false, false])
                    .show(ui, body)
                    .inner
            } else {
                body(ui)
            };
            if let Some(selected) = selected {
                *action = Some(selected);
            }
            if let Some(note) =
                c.changes
                    .comment
                    .show(ui, panel, c.pull_request.base(), c.changes.concurrent)
            {
                let result = c.append_to_draft(&note);
                c.changes.comment.finish(result);
                if result.is_ok() && c.compact_review {
                    c.review = None;
                    c.expanded_review = false;
                }
                ui.ctx().request_repaint();
            }
        }
        Some(Tab::Team) => inspector::body(ui, h, c, panel, action),
        Some(Tab::Usage) => meter::body(ui, h, c, panel, catalog, profile_usage),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_share_wide_chat_and_escape_restores_compact_chat() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        style::install(&ctx);
        let mut h = History::default();
        h.append("CLI".into(), "Resposta anterior".into());
        let mut c = Conversation {
            draft: "Rascunho em andamento".into(),
            review: Some(Tab::Changes),
            ..Default::default()
        };
        c.approvals.push_back(Approval {
            execution: None,
            id: serde_json::json!(5),
            remote_id: 5,
            description: "Pedido em andamento".into(),
            detail: "Detalhe".into(),
            choices: vec![("allow".into(), "Permitir uma vez".into())],
        });
        let frame = |c: &mut Conversation, width, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 850.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        panel(
                            ui,
                            &h,
                            c,
                            &Catalog::default(),
                            &mut HashMap::new(),
                            Panel {
                                id: 1,
                                task_status: crate::ui::task_list::TaskStatus::open(),
                                workers: &[],
                                ledger: &[],
                                parent: None,
                                name: "Revisão",
                                dir: std::path::Path::new("/nonexistent-clodagy-layout-test"),
                                standalone: false,
                                previous_dir: None,
                                worktree: None,
                                project_tasks: &Default::default(),
                                review_dir: None,
                                pull_request_url: None,
                                preview_url: None,
                                focus: false,
                                memory: None,
                            },
                            None,
                        );
                    });
                },
            )
        };
        let position = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos.x),
                _ => None,
            })
        };
        let _ = frame(&mut c, 1220., vec![]);
        let wide = frame(&mut c, 1220., vec![]);
        let review = position(&wide, "Escolher pasta").unwrap();
        for label in [
            "Resposta anterior",
            "Permitir uma vez",
            "Rascunho em andamento",
        ] {
            assert!(
                position(&wide, label).is_some_and(|x| x < review),
                "{label}"
            );
        }
        // The default CentralPanel takes eight points on either side.
        for (width, compact) in [(810., true), (812., false)] {
            let _ = frame(&mut c, width, vec![]);
            assert_eq!(c.compact_review, compact);
            assert_eq!(c.draft, "Rascunho em andamento");
        }
        c.expanded_review = true;
        let expanded = frame(&mut c, 1220., vec![]);
        assert!(position(&expanded, "Lado a lado").is_some());
        assert!(position(&expanded, "Permitir uma vez").is_none());
        let narrow = frame(&mut c, 520., vec![]);
        assert!(position(&narrow, "Escolher pasta").is_some());
        assert!(position(&narrow, "Permitir uma vez").is_none());
        let _ = frame(
            &mut c,
            520.,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let restored = frame(&mut c, 520., vec![]);
        assert_eq!(c.review, None);
        assert!(!c.expanded_review);
        assert!(position(&restored, "Permitir uma vez").is_some());
        assert_eq!(c.draft, "Rascunho em andamento");
        assert_eq!(c.approval_description(), Some("Pedido em andamento"));
    }
}
