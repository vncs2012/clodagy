use super::*;
use egui::{Align, Color32, FontId, Layout, StrokeKind, text::LayoutJob, vec2};

const ROW_HEIGHT: f32 = 66.;
const ROW_GAP: f32 = 3.;

pub(super) fn show(ctx: &egui::Context, id: u64, conversation: &mut Conversation, claude: bool) {
    let modal = style::modal(ctx, ("skills", id)).show(ctx, |ui| {
        style::dialog_width(ui, 512.);
        ui.horizontal(|ui| {
            let title = if claude {
                "Skills e comandos"
            } else {
                "Escolher skill"
            };
            style::dialog_title(ui, title, style::Icon::Search);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if style::icon_button(ui, style::Icon::Close, "Fechar", false).clicked() {
                    conversation.skills_open = false;
                }
            });
        });
        ui.add_space(4.);

        let (movement, confirm, reset) = search_field(ui, id, conversation);
        let query = conversation.skill_filter.trim().to_lowercase();
        let matches: Vec<_> = conversation
            .skills
            .iter()
            .filter(|skill| {
                query.is_empty()
                    || skill.name.to_lowercase().contains(&query)
                    || skill.description.to_lowercase().contains(&query)
            })
            .collect();
        conversation.skill_index = conversation
            .skill_index
            .saturating_add_signed(movement)
            .min(matches.len().saturating_sub(1));
        let empty_message = if conversation.skills.is_empty() {
            conversation
                .diagnostic
                .as_deref()
                .filter(|_| !conversation.looked_up)
                .unwrap_or("Nenhuma skill disponível para este perfil.")
        } else {
            "Nenhuma skill corresponde à busca."
        };

        let choice = results(
            ui,
            &matches,
            conversation.skill_index,
            reset,
            movement != 0,
            conversation.lookup_query == Some(Query::Skills),
            empty_message,
        );
        ui.separator();
        ui.weak("↑ ↓  Navegar    ·    Enter  Selecionar    ·    Esc  Voltar");

        let confirmed = matches
            .get(conversation.skill_index)
            .copied()
            .filter(|_| confirm);
        if let Some(selected) = choice.or(confirmed) {
            conversation.selected = Some(selected.clone());
            conversation.skills_open = false;
            if conversation.slash_search {
                conversation.set_draft(String::new());
                conversation.slash_search = false;
            }
        }
    });
    if modal.should_close() {
        conversation.skills_open = false;
    }
    if !conversation.skills_open {
        if conversation.slash_search {
            conversation.set_draft(format!("/{}", conversation.skill_filter));
            conversation.slash_search = false;
        }
        conversation.skill_filter.clear();
        conversation.focus_draft = true;
    }
}

fn search_field(
    ui: &mut egui::Ui,
    id: u64,
    conversation: &mut Conversation,
) -> (isize, bool, bool) {
    let filter_id = egui::Id::new(("skill-filter", id));
    let requesting_focus = conversation.skill_focus && !ui.is_sizing_pass() && ui.is_enabled();
    let opening = requesting_focus && !ui.memory(|memory| memory.has_focus(filter_id));
    if requesting_focus {
        ui.memory_mut(|memory| memory.request_focus(filter_id));
    }
    let (movement, confirm) = if ui.memory(|memory| memory.has_focus(filter_id)) {
        ui.input_mut(|input| {
            let down = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
            let up = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
            let enter = input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            (isize::from(down) - isize::from(up), enter)
        })
    } else {
        (0, false)
    };
    let field = ui.add(
        egui::TextEdit::singleline(&mut conversation.skill_filter)
            .id(filter_id)
            .desired_width(f32::INFINITY)
            .hint_text("Buscar por nome ou descrição")
            .margin(egui::Margin::symmetric(11, 9)),
    );
    field.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::TextEdit,
            true,
            "Buscar por nome ou descrição",
        )
    });
    if requesting_focus {
        field.request_focus();
        conversation.skill_focus = !ui.memory(|memory| memory.had_focus_last_frame(filter_id));
        if conversation.skill_focus {
            ui.ctx().request_repaint();
        }
    }
    let reset = field.changed() || opening;
    if reset {
        conversation.skill_index = 0;
    }
    (movement, confirm, reset)
}

fn results<'a>(
    ui: &mut egui::Ui,
    matches: &[&'a Skill],
    current: usize,
    reset: bool,
    keyboard_moved: bool,
    loading: bool,
    empty_message: &str,
) -> Option<&'a Skill> {
    let pitch = ROW_HEIGHT + ROW_GAP;
    let visible_rows = ((ui.ctx().screen_rect().height() - 223.) / pitch)
        .floor()
        .clamp(2., 5.);
    let height = visible_rows * pitch - ROW_GAP;
    let mut selected = None;
    style::settings_card(ui)
        .inner_margin(egui::Margin::symmetric(8, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.strong("Resultados");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let count = matches.len();
                    if loading {
                        ui.spinner();
                    } else {
                        ui.small(count.to_string());
                    }
                });
            });
            ui.separator();
            ui.spacing_mut().item_spacing.y = ROW_GAP;

            let salt = "skill-results";
            let mut list = egui::ScrollArea::vertical()
                .id_salt(salt)
                .min_scrolled_height(height)
                .max_height(height)
                .auto_shrink([false, false]);
            if reset {
                list = list.vertical_scroll_offset(0.);
            } else if keyboard_moved {
                let id = ui.make_persistent_id(egui::Id::new(salt));
                let offset =
                    egui::scroll_area::State::load(ui.ctx(), id).map_or(0., |state| state.offset.y);
                let top = current as f32 * pitch;
                list = list
                    .vertical_scroll_offset(offset.clamp((top + ROW_HEIGHT - height).max(0.), top));
            }
            list.show_rows(ui, ROW_HEIGHT, matches.len(), |ui, rows| {
                if matches.is_empty() {
                    ui.add_space(13.);
                    ui.label(if loading {
                        "Consultando a CLI local…"
                    } else {
                        empty_message
                    });
                }
                for index in rows {
                    let skill = matches[index];
                    if ui
                        .push_id(index, |ui| skill_row(ui, skill, index == current))
                        .inner
                        .clicked()
                    {
                        selected = Some(skill);
                    }
                }
            });
        });
    selected
}

fn skill_row(ui: &mut egui::Ui, skill: &Skill, marked: bool) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            marked,
            format!("{} · {}", skill.name, skill.description),
        )
    });
    let light = !ui.visuals().dark_mode;
    let muted = style::muted(light);
    let p = ui.painter_at(rect);
    if marked || response.hovered() {
        let fill = if marked {
            ui.visuals().selection.bg_fill
        } else {
            style::surface(light)
        };
        p.rect_filled(rect, 8., fill);
    }
    if marked || response.has_focus() {
        let color = if response.has_focus() {
            style::focus_line(light)
        } else {
            style::line(light)
        };
        p.rect_stroke(rect, 8., (1., color), StrokeKind::Inside);
    }
    let icon = egui::Rect::from_min_size(rect.min + vec2(9., 10.), vec2(28., 28.));
    p.rect_filled(
        icon,
        7.,
        if light {
            style::rail(true)
        } else {
            Color32::from_gray(48)
        },
    );
    style::draw_icon(&p, icon.center(), style::Icon::Effort, muted);

    let text_start = rect.min + vec2(47., 7.);
    let width = (rect.width() - 80.).max(1.);
    let paint = |text: &str, size, color, pos, max_lines, title| {
        let font = if title {
            style::title_font(size)
        } else {
            FontId::proportional(size)
        };
        let mut job = LayoutJob::simple(text.to_owned(), font, color, width);
        job.wrap.max_rows = max_lines;
        job.wrap.break_anywhere = title;
        let galley = ui.fonts(|fonts| fonts.layout_job(job));
        p.galley(pos, galley, color);
    };
    paint(
        &skill.name,
        14.5,
        ui.visuals().text_color(),
        text_start,
        1,
        true,
    );
    if !skill.description.is_empty() {
        paint(
            &skill.description,
            13.,
            muted,
            text_start + vec2(0., 21.),
            2,
            false,
        );
    }
    if marked {
        let c = rect.right_center() - vec2(15., 0.);
        let stroke = egui::Stroke::new(1.3, muted);
        p.add(egui::Shape::line(
            vec![c + vec2(5., -4.), c + vec2(5., 2.), c + vec2(-5., 2.)],
            stroke,
        ));
        p.add(egui::Shape::line(
            vec![c + vec2(-1., -2.), c + vec2(-5., 2.), c + vec2(-1., 6.)],
            stroke,
        ));
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_ui(|ui| {
            ui.set_max_width(420.);
            ui.strong(&skill.name);
            if !skill.description.is_empty() {
                ui.label(&skill.description);
            }
        })
}
