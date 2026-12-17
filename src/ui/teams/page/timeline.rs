use crate::ui::{App, conversation, pane, source};
use crate::{
    chat::display_time,
    team::State,
    ui::style::{self, Icon},
};
use eframe::egui::{self, Color32, RichText, Ui};
use egui_commonmark::CommonMarkCache;
use std::{collections::HashMap, ops::Range};

#[derive(Clone, Copy, Hash)]
pub(super) enum Author {
    User,
    Coordinator,
    Member,
    Notice,
}

pub(super) struct Entry {
    pub author: Author,
    pub name: String,
    pub text: String,
    pub attachments: Vec<crate::chat::attachment::Attachment>,
    pub task: Option<u64>,
    pub state: Option<State>,
    pub time: Option<i64>,
}

pub(super) enum Action {
    Open(u64),
    Source(u64, source::Request),
}

impl Action {
    pub(super) fn apply(self, app: &mut App, ctx: &egui::Context) {
        match self {
            Self::Open(id) => app.open_inbox_task(id),
            Self::Source(id, reference) => app.act(pane::Action::OpenSource(id, reference), ctx),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    Paginated,
    Conversation,
    Report,
}

const PAGE_SIZE: usize = 32;

#[derive(Clone, Copy)]
struct Page {
    first: egui::Id,
    count: usize,
}

fn page_range(keys: &[egui::Id], page: Option<Page>) -> Range<usize> {
    let Some(page) = page else {
        return keys.len().saturating_sub(PAGE_SIZE)..keys.len();
    };
    // Appends leave the older page anchored to the same message. If history
    // retention removed that message, start at the oldest entry still saved.
    let start = keys.iter().position(|key| *key == page.first).unwrap_or(0);
    start..(start + page.count).min(keys.len())
}

fn entry_keys(entries: &[Entry]) -> Vec<egui::Id> {
    let mut occurrences = HashMap::new();
    entries
        .iter()
        .map(|entry| {
            let key = egui::Id::new((
                entry.author,
                &entry.name,
                entry.task,
                entry.time,
                &entry.text,
            ));
            let occurrence = occurrences.entry(key).or_insert(0usize);
            let id = key.with(*occurrence);
            *occurrence += 1;
            id
        })
        .collect()
}

fn page_controls(ui: &mut Ui, keys: &[egui::Id], page: &mut Option<Page>) -> Range<usize> {
    let range = page_range(keys, *page);
    let latest = page_range(keys, None);
    if keys.len() > PAGE_SIZE || (page.is_some() && !keys.is_empty()) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(range.start > 0, egui::Button::new("Anteriores").small())
                .clicked()
            {
                let first = range.start.saturating_sub(PAGE_SIZE);
                *page = Some(Page {
                    first: keys[first],
                    count: range.start - first,
                });
            }
            if ui
                .add_enabled(page.is_some(), egui::Button::new("Mais recentes").small())
                .clicked()
            {
                *page = (range.end < latest.start).then(|| Page {
                    first: keys[range.end],
                    count: (latest.start - range.end).min(PAGE_SIZE),
                });
            }
            let range = page_range(keys, *page);
            ui.weak(format!(
                "{}–{} de {}",
                range.start + 1,
                range.end,
                keys.len()
            ))
            .on_hover_text("Mensagens nesta página");
        });
    } else {
        *page = None;
    }
    page_range(keys, *page)
}

pub(super) fn show(
    ui: &mut Ui,
    room: u64,
    entries: &[Entry],
    height: f32,
    cache: &mut CommonMarkCache,
    view: View,
) -> Option<Action> {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height.max(0.)),
        egui::Sense::hover(),
    );
    if !ui.is_rect_visible(rect) {
        return None;
    }
    let mut history = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("team-timeline", room))
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    history.set_clip_rect(ui.clip_rect().intersect(rect));
    let keys = entry_keys(entries);
    let mut page = None;
    let range = if view == View::Paginated {
        let id = history.make_persistent_id("page");
        let saved = history.data(|data| data.get_temp::<Page>(id));
        page = saved;
        let range = page_controls(&mut history, &keys, &mut page);
        history.data_mut(|data| {
            if let Some(page) = page {
                data.insert_temp(id, page);
            } else if saved.is_some() {
                data.remove::<Page>(id);
            }
        });
        range
    } else {
        0..entries.len()
    };
    let mut scroll = egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .min_scrolled_height(0.)
        // Live conversations follow new messages. Older pages and finished
        // reports open at the top and keep their own scroll position.
        .stick_to_bottom(view != View::Report && page.is_none())
        .drag_to_scroll(false);
    if let Some(page) = page {
        scroll = scroll.id_salt(("older", page.first));
    }
    scroll
        .show(&mut history, |ui| {
            if entries.is_empty() {
                empty(ui);
                return None;
            }
            ui.spacing_mut().item_spacing.y = 7.;
            ui.add_space(2.);
            let mut open = None;
            for (entry, key) in entries[range.clone()].iter().zip(&keys[range]) {
                let result = ui.push_id(key, |ui| message(ui, entry, cache)).inner;
                let source = source::links::take_request(ui.ctx())
                    .map(|reference| Action::Source(entry.task.unwrap_or(room), reference));
                open = source.or(result).or(open);
            }
            ui.add_space(2.);
            open
        })
        .inner
}

fn empty(ui: &mut Ui) {
    let light = !ui.visuals().dark_mode;
    let width = ui.available_width().min(340.);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 0.),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.add_space(18.);
            icon(ui, Icon::Subagents, style::accent(light));
            ui.label(RichText::new("Converse com o orquestrador").font(style::title_font(18.)));
            ui.allocate_ui_with_layout(
                egui::vec2(width, 0.),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.set_width(width);
                    ui.add(egui::Label::new(
                        RichText::new("Escreva seu pedido abaixo. O orquestrador coordena o trabalho da equipe nesta conversa.")
                            .small()
                            .color(style::muted(light)),
                    ).wrap());
                },
            );
        },
    );
}

fn icon(ui: &mut Ui, glyph: Icon, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(26., 26.), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, 7, color.gamma_multiply(0.12));
        style::draw_icon(ui.painter(), rect.center(), glyph, color);
    }
}

fn message(ui: &mut Ui, entry: &Entry, cache: &mut CommonMarkCache) -> Option<Action> {
    let light = !ui.visuals().dark_mode;
    let accent = style::accent(light);
    let muted = style::muted(light);
    let (glyph, color, fallback) = match entry.author {
        Author::User => (Icon::Edit, accent, "Você"),
        Author::Coordinator => (Icon::Subagents, accent, "Orquestrador"),
        Author::Member => (Icon::Agents, muted, "Agente"),
        Author::Notice => (Icon::Subagents, muted, "Equipe"),
    };
    let fill = match entry.author {
        Author::User => style::surface(light).lerp_to_gamma(accent, 0.08),
        Author::Notice => Color32::TRANSPARENT,
        _ => style::surface(light),
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = egui::vec2(8., 4.);
            ui.horizontal_top(|ui| {
                icon(ui, glyph, color);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    let name = if entry.name.trim().is_empty() {
                        fallback
                    } else {
                        &entry.name
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(name)
                                .font(style::title_font(14.))
                                .color(color),
                        );
                        if let Some(state) = entry.state {
                            let tone = match state {
                                State::Running => accent,
                                State::Failed | State::Rejected => ui.visuals().error_fg_color,
                                State::AwaitingApproval
                                | State::AwaitingVerdict
                                | State::Interrupted
                                | State::Blocked => ui.visuals().warn_fg_color,
                                _ => muted,
                            };
                            ui.label(RichText::new(state.label()).small().color(tone));
                        }
                        if let Some((time, date)) = display_time(entry.time) {
                            ui.label(RichText::new(time).small().color(muted))
                                .on_hover_text(date);
                        }
                        if !entry.text.is_empty()
                            && ui
                                .small_button("Copiar")
                                .on_hover_text("Copiar mensagem inteira")
                                .clicked()
                        {
                            ui.ctx().copy_text(entry.text.clone());
                        }
                    });
                    let body_id = ui.make_persistent_id("expanded");
                    let mut expanded = ui
                        .data(|data| data.get_temp::<bool>(body_id))
                        .unwrap_or(true);
                    let preview = preview(&entry.text);
                    let long = preview.len() < entry.text.len();
                    let mut open = None;
                    if long || entry.task.is_some() {
                        ui.horizontal_wrapped(|ui| {
                            if long
                                && ui
                                    .small_button(if expanded {
                                        "Recolher mensagem"
                                    } else {
                                        "Expandir mensagem"
                                    })
                                    .clicked()
                            {
                                expanded = !expanded;
                                ui.data_mut(|data| data.insert_temp(body_id, expanded));
                            }
                            if let Some(task) = entry.task
                                && ui.small_button("Abrir conversa").clicked()
                            {
                                open = Some(Action::Open(task));
                            }
                        });
                    }
                    if !entry.text.is_empty() {
                        let body = if expanded {
                            entry.text.as_str()
                        } else {
                            preview
                        };
                        let response =
                            if matches!(entry.author, Author::Member | Author::Coordinator) {
                                ui.scope(|ui| conversation::answer(ui, cache, body))
                                    .response
                            } else {
                                ui.add(egui::Label::new(body).wrap().selectable(true))
                            };
                        response.context_menu(|ui| {
                            if ui.button("Copiar mensagem").clicked() {
                                ui.ctx().copy_text(entry.text.clone());
                                ui.close_menu();
                            }
                        });
                    }
                    conversation::sent_attachments(ui, &entry.attachments);
                    open
                })
                .inner
            })
            .inner
        })
        .inner
}

fn preview(text: &str) -> &str {
    const MAX_BYTES: usize = 640;
    const MAX_LINES: usize = 6;
    let head = &text[..text.floor_char_boundary(text.len().min(MAX_BYTES))];
    head.match_indices('\n')
        .nth(MAX_LINES - 1)
        .map_or(head, |(end, _)| &head[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(text: String, task: Option<u64>) -> Entry {
        Entry {
            author: Author::Coordinator,
            name: "Orquestrador".into(),
            text,
            attachments: vec![],
            task,
            state: None,
            time: None,
        }
    }

    fn frame(
        ctx: &egui::Context,
        room: u64,
        entries: &[Entry],
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, Option<Action>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(700., 600.),
            )),
            events,
            ..Default::default()
        };
        let mut action = None;
        let mut cache = CommonMarkCache::default();
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                action = show(ui, room, entries, 540., &mut cache, View::Paginated);
            });
        });
        (output, action)
    }

    fn label(output: &egui::FullOutput, text: &str) -> Option<egui::Pos2> {
        output.shapes.iter().find_map(|shape| {
            if let egui::Shape::Text(label) = &shape.shape
                && label.galley.text().contains(text)
            {
                let center = label.pos + label.galley.size() / 2.;
                return shape.clip_rect.contains(center).then_some(center);
            }
            None
        })
    }

    fn click(
        ctx: &egui::Context,
        room: u64,
        entries: &[Entry],
        pos: egui::Pos2,
    ) -> (egui::FullOutput, Option<Action>) {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            ctx,
            room,
            entries,
            vec![egui::Event::PointerMoved(pos), button(true)],
        );
        frame(ctx, room, entries, vec![button(false)])
    }

    #[test]
    fn older_pages_hold_their_place_when_messages_arrive_and_when_views_switch() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        let mut entries: Vec<_> = (0..80)
            .map(|i| entry(format!("Registro {i:03}"), None))
            .collect();
        let (latest, _) = frame(&ctx, 17, &entries, vec![]);
        assert!(label(&latest, "49–80 de 80").is_some());
        let (older, _) = click(&ctx, 17, &entries, label(&latest, "Anteriores").unwrap());
        assert!(label(&older, "17–48 de 80").is_some());
        let (oldest, _) = click(&ctx, 17, &entries, label(&older, "Anteriores").unwrap());
        assert!(label(&oldest, "1–16 de 80").is_some());
        assert!(label(&oldest, "Registro 000").is_some());

        frame(
            &ctx,
            17,
            &entries,
            vec![
                egui::Event::PointerMoved(egui::pos2(300., 300.)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., -270.),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        // Allow egui's smooth scroll input to settle before switching tasks.
        for _ in 0..20 {
            frame(&ctx, 17, &entries, vec![]);
        }
        let (scrolled, _) = frame(&ctx, 17, &entries, vec![]);
        assert!(label(&scrolled, "Registro 000").is_none());
        let hold = label(&scrolled, "Registro 007").unwrap();

        entries.push(entry("Nova mensagem".into(), None));
        let (other, _) = frame(&ctx, 18, &entries, vec![]);
        assert!(label(&other, "50–81 de 81").is_some());
        let (restored, _) = frame(&ctx, 17, &entries, vec![]);
        assert!(label(&restored, "1–16 de 81").is_some());
        assert_eq!(label(&restored, "Registro 007"), Some(hold));
        let (newer, _) = click(
            &ctx,
            17,
            &entries,
            label(&restored, "Mais recentes").unwrap(),
        );
        assert!(label(&newer, "17–48 de 81").is_some());
    }

    #[test]
    fn expanded_markdown_keeps_file_links_in_their_own_task() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        let text = "Contexto.\n\n".repeat(7) + "Confira `src/stage.rs:14` para detalhes.";
        let entries = [
            entry("Primeira etapa".into(), Some(31)),
            entry(text, Some(32)),
        ];
        frame(&ctx, 17, &entries, vec![]);
        let (output, _) = frame(&ctx, 17, &entries, vec![]);
        assert!(label(&output, "Recolher mensagem").is_some());
        let pos = label(&output, "src/stage.rs:14").unwrap();
        let (_, action) = click(&ctx, 17, &entries, pos);
        assert!(matches!(action, Some(Action::Source(32, _))));
    }
}
