use super::*;
use crate::chat::models::Model;

#[derive(Default)]
pub(super) struct Picker {
    pub open: bool,
    pub effort: bool,
    pub model_anchor: Option<egui::Rect>,
    pub effort_anchor: Option<egui::Rect>,
    from_effort: bool,
    pub result: Option<Result<Vec<Model>, String>>,
    pub filter: String,
    pub focus: bool,
    pub cursor: Option<usize>,
}

fn detail(model: Option<&Model>) -> Option<&str> {
    model.filter(|m| m.name != m.id).map(|m| m.id.as_str())
}

fn option(
    ui: &mut egui::Ui,
    title: &str,
    detail: Option<&str>,
    checked: bool,
    highlighted: bool,
) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(
        egui::vec2(
            ui.available_width(),
            if detail.is_some() { 45. } else { 31. },
        ),
        egui::Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, checked, title)
    });
    let light = !ui.visuals().dark_mode;
    let p = ui.painter_at(r);
    if response.hovered() || response.has_focus() || highlighted {
        p.rect_filled(r, 6., ui.visuals().selection.bg_fill);
    }
    if response.has_focus() {
        p.rect_stroke(r, 6., (1., style::muted(light)), egui::StrokeKind::Inside);
    }
    let paint = |s: &str, size, top, color| {
        let galley = egui::WidgetText::from(RichText::new(s).size(size).color(color)).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (r.width() - 38.).max(8.),
            egui::TextStyle::Body,
        );
        p.galley(egui::pos2(r.left() + 8., top), galley, color);
    };
    paint(title, 14.5, r.top() + 6., ui.visuals().text_color());
    if let Some(detail) = detail {
        paint(detail, 12., r.top() + 24., style::muted(light));
    }
    if checked {
        let c = r.right_center() - egui::vec2(13., 0.);
        p.add(egui::Shape::line(
            vec![
                c + egui::vec2(-4., 0.),
                c + egui::vec2(-1., 3.),
                c + egui::vec2(5., -4.),
            ],
            (1.8, ui.visuals().strong_text_color()),
        ));
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn show(
    ctx: &egui::Context,
    id: u64,
    h: &History,
    picker: &mut Picker,
    focus_draft: &mut bool,
    action: &mut Option<Action>,
) {
    let effort = picker.effort;
    let anchor = if effort || picker.from_effort {
        picker.effort_anchor
    } else {
        picker.model_anchor
    };
    let Some(anchor) = anchor else { return };
    let screen = ctx.screen_rect().shrink(6.);
    let above = anchor.top() - screen.top() >= screen.bottom() - anchor.bottom();
    let (pivot, pos, space) = if above {
        (
            egui::Align2::RIGHT_BOTTOM,
            anchor.right_top() - egui::vec2(0., 7.),
            anchor.top() - screen.top(),
        )
    } else {
        (
            egui::Align2::RIGHT_TOP,
            anchor.right_bottom() + egui::vec2(0., 7.),
            screen.bottom() - anchor.bottom(),
        )
    };
    let key = egui::Id::new(("choose-model", id, effort));
    let area = egui::Area::new(key)
        .kind(egui::UiKind::Modal)
        .order(egui::Order::Foreground)
        .sense(egui::Sense::hover())
        .pivot(pivot)
        .fixed_pos(pos)
        .constrain_to(screen);
    let frame = egui::Frame::popup(&ctx.style())
        .corner_radius(13)
        .inner_margin(10);
    let previous_size = ctx.memory(|m| m.area_rect(key).map(|r| r.size()));
    let modal = egui::Modal::new(key)
        .area(area)
        .frame(frame)
        .backdrop_color(egui::Color32::TRANSPARENT)
        .show(ctx, |ui| {
            ui.set_width(
                (screen.width() - 24.)
                    .min(if effort { 264. } else { 322. })
                    .max(100.),
            );
            ui.spacing_mut().item_spacing.y = 3.;
            let muted = style::muted(!ui.visuals().dark_mode);
            if effort {
                return super::effort::show(ui, id, h, picker.result.as_ref(), &mut picker.focus);
            }
            let list = picker.result.as_ref().and_then(|v| v.as_ref().ok());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Modelo").font(style::title_font(18.)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(picker.result.is_some(), |ui| {
                            style::icon_button(
                                ui,
                                style::Icon::Refresh,
                                "Consultar novamente",
                                false,
                            )
                        })
                        .inner
                        .clicked()
                    {
                        *action = Some(Action::Inspect(id, Query::Models));
                    }
                });
            });
            ui.add(egui::Label::new(RichText::new(&h.caption).color(muted).size(13.)).truncate())
                .on_hover_text(&h.caption);
            ui.add_space(3.);
            let mut movement: isize = 0;
            let mut confirm = false;
            let input_id = key.with("search");
            if picker.focus && !ui.is_sizing_pass() && ui.is_enabled() {
                ui.memory_mut(|m| m.request_focus(input_id));
            }
            let search_active = ui.memory(|m| m.has_focus(input_id));
            if search_active {
                ui.input_mut(|i| {
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                        movement = 1;
                    }
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                        movement = -1;
                    }
                    confirm = i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                });
            }
            let field = ui.add(
                egui::TextEdit::singleline(&mut picker.filter)
                    .id(input_id)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(8, 6))
                    .hint_text(RichText::new("Buscar por nome ou identificador").color(muted)),
            );
            if field.changed() {
                picker.cursor = Some(0);
            }
            if picker.focus && !ui.is_sizing_pass() && ui.is_enabled() {
                field.request_focus();
                picker.focus = !ui.memory(|m| m.had_focus_last_frame(input_id));
                if picker.focus {
                    ctx.request_repaint();
                }
            }
            ui.separator();
            let filter = picker.filter.trim().to_lowercase();
            let mut rows: Vec<Option<&Model>> = Vec::new();
            if filter.is_empty() {
                rows.push(None);
            }
            if let Some(list) = list {
                rows.extend(
                    list.iter()
                        .filter(|m| {
                            m.id.to_lowercase().contains(&filter)
                                || m.name.to_lowercase().contains(&filter)
                        })
                        .map(Some),
                );
            }
            let current =
                |row: &Option<&Model>| row.map(|m| &m.id) == h.model.as_ref().map(|m| &m.id);

            let initial = picker.cursor.is_none() && list.is_some();
            let cursor = picker
                .cursor
                .unwrap_or_else(|| rows.iter().position(current).unwrap_or(0))
                .saturating_add_signed(movement)
                .min(rows.len().saturating_sub(1));
            if list.is_some() || movement != 0 {
                picker.cursor = Some(cursor);
            }
            let mut chosen = None;
            let limit = (space - 130.).clamp(54., 320.);
            let content_height = rows
                .iter()
                .map(|item| if detail(*item).is_some() { 45. } else { 31. })
                .sum::<f32>()
                + rows.len().saturating_sub(1) as f32 * ui.spacing().item_spacing.y;
            egui::ScrollArea::vertical()
                .id_salt(key.with("list"))
                .auto_shrink([false, true])
                .min_scrolled_height(content_height.min(limit))
                .max_height(limit)
                .show(ui, |ui| {
                    for (index, item) in rows.iter().enumerate() {
                        let marked = search_active && cursor == index;
                        let row = option(
                            ui,
                            item.map_or("Padrão do perfil", |m| m.name.as_str()),
                            detail(*item),
                            current(item),
                            marked,
                        );
                        if marked && (movement != 0 || initial) {
                            row.scroll_to_me(None);
                        }
                        if row.clicked() || (marked && confirm) {
                            chosen = Some(Action::SetModel(id, item.cloned(), picker.from_effort));
                        }
                    }
                    match &picker.result {
                        None => {
                            ui.weak("Consultando a CLI…");
                        }
                        Some(Err(e)) => {
                            ui.colored_label(ui.visuals().warn_fg_color, e);
                        }
                        Some(Ok(list)) if list.is_empty() => {
                            ui.weak("A CLI não informou modelos para este perfil.");
                        }
                        Some(Ok(_)) if rows.is_empty() => {
                            ui.weak("Nenhum modelo encontrado.");
                        }
                        _ => {}
                    }
                });
            chosen
        });
    // A bottom-pivoted area uses the previous measured size to place its contents.
    // Reposition it in the same frame when the CLI reply or search changes the list.
    if previous_size != Some(modal.response.rect.size()) {
        ctx.request_discard("reposicionar a lista do compositor");
    }
    if let Some(choice) = modal.inner {
        if effort {
            picker.from_effort = matches!(choice, Action::Inspect(_, Query::Models));
        } else {
            picker.open = false;
            *focus_draft = !picker.from_effort;
            picker.from_effort = false;
        }
        *action = Some(choice);
    } else if modal.should_close() {
        if picker.from_effort && !modal.backdrop_response.clicked() {
            *action = Some(Action::Inspect(id, Query::Effort));
        } else {
            picker.open = false;
            *focus_draft = true;
        }
        picker.from_effort = false;
    }
}
