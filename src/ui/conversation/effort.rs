//! Compact effort control anchored to the composer.
use super::*;
use crate::chat::models::{Model, effort_label};
use egui::{Color32, Stroke, vec2};

fn level_at(model: &Model, position: usize) -> Option<&str> {
    position
        .checked_sub(1)
        .and_then(|i| model.efforts.get(i))
        .map(String::as_str)
}

fn slider(
    ui: &mut egui::Ui,
    model: &Model,
    position: &mut usize,
    focus: &mut bool,
) -> egui::Response {
    let last = model.efforts.len();
    let light = !ui.visuals().dark_mode;
    let ink = if light {
        Color32::from_gray(50)
    } else {
        style::accent(false)
    };
    let track = if light {
        Color32::from_gray(217)
    } else {
        ui.visuals().widgets.hovered.bg_fill
    };
    let (rect, mut response) = ui.allocate_exact_size(
        vec2(ui.available_width(), 34.),
        egui::Sense::click_and_drag(),
    );
    if *focus && !ui.is_sizing_pass() && ui.is_enabled() {
        response.request_focus();
        *focus = !ui.memory(|m| m.had_focus_last_frame(response.id));
        if *focus {
            ui.ctx().request_repaint();
        }
    }
    let stops = rect.x_range().shrink(13.);
    let nearest = |x| egui::remap_clamp(x, stops, 0.0..=last as f32).round() as usize;
    let old = *position;
    if (response.clicked() || response.is_pointer_button_down_on() || response.drag_stopped())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        response.request_focus();
        *position = nearest(pointer.x);
    }
    if response.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            )
        });
        ui.input_mut(|i| {
            use egui::{Key, Modifiers};
            if i.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                *position = position.saturating_sub(1);
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowRight) {
                *position = (*position + 1).min(last);
            }
            if i.consume_key(Modifiers::NONE, Key::Home) {
                *position = 0;
            }
            if i.consume_key(Modifiers::NONE, Key::End) {
                *position = last;
            }
        });
    }
    if *position != old {
        response.mark_changed();
    }
    let x = |n| egui::lerp(stops, n as f32 / last as f32);
    let center = egui::pos2(x(*position), rect.center().y);
    let rail = egui::Rect::from_center_size(rect.center(), vec2(rect.width(), 21.));
    let p = ui.painter();
    p.rect_filled(rail, 11., track);
    let fill = egui::Rect::from_min_max(
        rail.min,
        egui::pos2((center.x + 10.5).min(rail.right()), rail.bottom()),
    );
    p.rect_filled(fill, 11., ink);
    if stops.span() >= last as f32 * 6. {
        for n in (*position + 1)..=last {
            p.circle_filled(egui::pos2(x(n), center.y), 1.8, style::muted(light));
        }
    }
    p.circle_filled(center, 13., ink);
    if response.has_focus() {
        p.circle_stroke(center, 14.5, Stroke::new(1., style::muted(light)));
    }
    let title = level_at(model, *position).map_or("Automático", effort_label);
    response.widget_info(|| {
        egui::WidgetInfo::slider(
            ui.is_enabled(),
            *position as f64,
            format!("Esforço de raciocínio · {title}"),
        )
    });
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_ui_at_pointer(|ui| {
            let hover = ui
                .ctx()
                .pointer_hover_pos()
                .map_or(*position, |p| nearest(p.x));
            ui.label(level_at(model, hover).map_or("Automático", effort_label));
        })
}

pub(super) fn show(
    ui: &mut egui::Ui,
    id: u64,
    h: &History,
    result: Option<&Result<Vec<Model>, String>>,
    focus: &mut bool,
) -> Option<Action> {
    let list = result.and_then(|r| r.as_ref().ok());
    let model = list.and_then(|list| {
        list.iter()
            .find(|m| h.model.as_ref().map_or(m.current, |s| s.id == m.id))
    });
    let name = model.or(h.model.as_ref()).map_or("Padrão do perfil", |m| {
        m.family_name.as_deref().unwrap_or(&m.name)
    });
    let saved = h.effort.as_deref();
    let title = saved.map_or("Automático", effort_label);
    let muted = style::muted(!ui.visuals().dark_mode);
    let mut action = None;
    let width = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 1.;
        let (icon, _) = ui.allocate_exact_size(vec2(32., 32.), egui::Sense::hover());
        style::draw_icon(ui.painter(), icon.center(), style::Icon::Effort, muted);
        ui.allocate_ui_with_layout(
            vec2((width - 66.).max(20.), 38.),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                ui.add(
                    egui::Label::new(RichText::new(title).font(style::title_font(16.))).truncate(),
                );
                let model_button = ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{name}  ›")).size(13.).color(muted),
                        )
                        .frame(false)
                        .truncate(),
                    )
                    .on_hover_text(format!("Escolher modelo · {}", h.caption));
                if model_button.clicked() {
                    action = Some(Action::Inspect(id, Query::Models));
                }
            },
        );
        if ui
            .add_enabled_ui(saved.is_some(), |ui| {
                style::icon_button(
                    ui,
                    style::Icon::Refresh,
                    "Restaurar esforço automático",
                    false,
                )
            })
            .inner
            .clicked()
        {
            action = Some(Action::SetEffort(id, None));
        }
    });
    ui.add_space(4.);
    if let Some(m) = model.filter(|m| !m.efforts.is_empty()) {
        let index = m.efforts.iter().position(|v| Some(v.as_str()) == saved);
        let mut position = index.map_or(0, |i| i + 1);
        if saved.is_some() && index.is_none() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "O nível salvo saiu do catálogo. Escolha outro ou restaure o automático.",
            );
        }
        let response = slider(ui, m, &mut position, focus);
        if response.changed() || (response.clicked() && saved.is_some() && index.is_none()) {
            action = Some(Action::SetEffort(
                id,
                level_at(m, position).map(str::to_owned),
            ));
        }
    } else {
        match result {
            None => {
                ui.weak("Consultando a CLI…");
            }
            Some(result) => {
                match result {
                    Err(error) => {
                        ui.colored_label(ui.visuals().warn_fg_color, error);
                    }
                    Ok(_) => {
                        ui.weak("A CLI não informou níveis para este modelo.");
                    }
                }
                if ui.button("Consultar novamente").clicked() {
                    action = Some(Action::Inspect(id, Query::Effort));
                }
            }
        }
    }
    action
}
