mod table;

use super::*;
use crate::chat::{Message, SubagentResult};
use egui::{Align, Color32, Layout, Rect, UiBuilder, pos2, vec2};
use std::{ops::Range, sync::Mutex};

pub(super) fn status_color(ui: &egui::Ui, state: State) -> Color32 {
    let light = !ui.visuals().dark_mode;
    match state {
        State::Running | State::Starting => style::accent(light),
        State::Done => {
            if light {
                Color32::from_rgb(32, 112, 82)
            } else {
                Color32::from_rgb(121, 202, 164)
            }
        }
        State::Failed => ui.visuals().error_fg_color,
        State::Decision => ui.visuals().warn_fg_color,
        _ => style::muted(light),
    }
}
pub(super) fn column(ui: &mut egui::Ui, right_gutter: f32, draw: impl FnOnce(&mut egui::Ui)) {
    let available = ui.available_width();
    let pad = if available < 450. { 5. } else { 16. };
    let width = (available - pad * 2.).clamp(1., 768.);
    let spare = (available - width).max(0.);
    let left = ((spare + right_gutter) / 2.).min((spare - pad).max(0.));
    let origin = ui.available_rect_before_wrap().min + vec2(left, 0.);
    let bounds = Rect::from_min_size(origin, vec2(width, 0.));
    let mut column = ui.new_child(
        UiBuilder::new()
            .max_rect(bounds)
            .layout(Layout::top_down(Align::Min)),
    );
    // A widget can expand its layout past the requested width. Keep its painting
    // and interaction inside the conversation, and reserve only the column's width.
    column.shrink_clip_rect(Rect::from_x_y_ranges(
        bounds.x_range(),
        ui.clip_rect().y_range(),
    ));
    column.set_min_width(width);
    column.spacing_mut().item_spacing.x = 7.;
    draw(&mut column);
    ui.advance_cursor_after_rect(Rect::from_min_max(
        origin,
        pos2(bounds.right(), column.min_rect().bottom()),
    ));
}
pub(super) fn symbol(state: State) -> &'static str {
    match state {
        State::Starting | State::Running => "●",
        State::Done => "OK",
        State::Failed => "×",
        State::Decision => "!",
        State::Waiting => "○",
        State::Unknown => "?",
        State::Stopped => "■",
    }
}
pub(super) fn badge(ui: &mut egui::Ui, state: State, label: &str) {
    let color = status_color(ui, state);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(13., 16.), egui::Sense::hover());
        let center = rect.center();
        let stroke = egui::Stroke::new(1.7, color);
        let point = |x, y| center + vec2(x, y);
        let painter = ui.painter();
        match state {
            State::Done => {
                painter.line_segment([point(-5., 0.), point(-2., 3.)], stroke);
                painter.line_segment([point(-2., 3.), point(5., -4.)], stroke);
            }
            State::Waiting => {
                painter.circle_stroke(center, 5., stroke);
                painter.line_segment([point(0., -3.), center], stroke);
                painter.line_segment([center, point(3., 1.)], stroke);
            }
            State::Running | State::Starting => {
                painter.circle_filled(center, 4., color);
            }
            _ => {
                painter.text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    symbol(state),
                    egui::FontId::proportional(15.),
                    color,
                );
            }
        }
        ui.colored_label(color, label);
    });
}
pub(super) fn operation(ui: &mut egui::Ui, a: &Activity) -> bool {
    let light = !ui.visuals().dark_mode;
    let width = ui.available_width();
    let (r, response) = ui.allocate_exact_size(vec2(width, 28.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("{} · {} · {}", a.kind, a.detail, a.state.label()),
        )
    });
    let painter = ui.painter_at(r);
    let fg = style::muted(light);
    if response.hovered() || response.has_focus() {
        painter.rect_filled(r, 6., style::rail(light));
    }
    let y = r.center().y;
    painter.circle_filled(egui::pos2(r.min.x + 7., y), 3., status_color(ui, a.state));
    let category = painter.text(
        egui::pos2(r.min.x + 18., y),
        egui::Align2::LEFT_CENTER,
        a.kind,
        egui::FontId::proportional(12.),
        fg,
    );
    let state = painter.text(
        egui::pos2(r.max.x - 6., y),
        egui::Align2::RIGHT_CENTER,
        a.state.label(),
        egui::FontId::proportional(12.),
        status_color(ui, a.state),
    );
    let clip = egui::Rect::from_min_max(
        egui::pos2(category.max.x + 10., r.min.y),
        egui::pos2(state.min.x - 6., r.max.y),
    );
    if clip.is_positive() {
        painter.with_clip_rect(clip).text(
            egui::pos2(clip.min.x, y),
            egui::Align2::LEFT_CENTER,
            &a.detail,
            egui::FontId::monospace(12.),
            ui.visuals().text_color(),
        );
    }
    let open = ui.id().with(("operation", &a.id));
    let mut expanded = ui.data(|d| d.get_temp::<bool>(open)).unwrap_or(false);
    if response.clicked() {
        expanded = !expanded;
        ui.data_mut(|d| d.insert_temp(open, expanded));
    }
    if expanded {
        ui.add(
            egui::Label::new(RichText::new(&a.detail).monospace())
                .wrap()
                .selectable(true),
        );
    }
    expanded
}
pub(in crate::ui) fn answer(
    ui: &mut egui::Ui,
    cache: &mut egui_commonmark::CommonMarkCache,
    text: &str,
) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let id = ui.auto_id_with("markdown-layout");
    let mut draw = |ui: &mut egui::Ui, range: &Range<usize>| {
        let block = text[range.clone()].trim();
        if block.is_empty() {
            return;
        }
        let width = ui.available_width().max(1.);
        // Keep wider Markdown inside its own viewport so it can be scrolled
        // without changing the width of the surrounding transcript.
        egui::ScrollArea::horizontal()
            .id_salt((id, range.start))
            .max_width(width)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if block.contains('|') && table::show(ui, cache, block, width) {
                    return;
                }
                // CommonMark's bundled light syntax palette has very pale
                // strings. Only fenced code gets a dark editor surface.
                if block.starts_with("```") || block.starts_with("~~~") {
                    if !ui.visuals().dark_mode {
                        *ui.visuals_mut() = ui.ctx().style_of(egui::Theme::Dark).visuals.clone();
                    }
                    ui.visuals_mut().extreme_bg_color = egui::Color32::from_rgb(8, 9, 12);
                }
                let viewer = egui_commonmark::CommonMarkViewer::new()
                    .default_width(Some(width as usize))
                    .max_image_width(Some(width as usize))
                    .explicit_image_uri_scheme(true);
                crate::ui::source::links::draw(ui, cache, viewer, block);
            });
    };
    let split = text.contains('|') || text.contains("```") || text.contains("~~~");
    if !split && text.len() < 4096 {
        draw(ui, &(0..text.len()));
        return;
    }

    let layout = ui.ctx().memory_mut(|memory| {
        memory
            .caches
            .cache::<MarkdownLayouts>()
            .get((id, text, split))
    });
    if let Some(layout) = layout {
        for (range, height) in &mut *layout.lock().unwrap() {
            if let Some(measured) = visible_row(
                ui,
                *height,
                estimated_height(ui, range.len(), 16.),
                false,
                |ui| draw(ui, range),
            ) {
                *height = Some(measured);
            }
        }
    } else {
        // Very fragmented inputs use the ordinary renderer without retaining a
        // measurement for every table or fenced block.
        for range in markdown_ranges(text) {
            draw(ui, &range);
        }
    }
}

fn markdown_ranges(text: &str) -> impl Iterator<Item = Range<usize>> {
    crate::markdown::horizontal_blocks(text)
        .chain(std::iter::once(text.len()..text.len()))
        .scan(0, |previous, range| {
            let between = *previous..range.start;
            *previous = range.end;
            Some([between, range])
        })
        .flatten()
        .filter(|range| !text[range.clone()].trim().is_empty())
}

type MarkdownLayout = Option<Arc<Mutex<Vec<(Range<usize>, Option<f32>)>>>>;
type MarkdownLayouts = egui::cache::FrameCache<MarkdownLayout, MarkdownLayoutComputer>;

#[derive(Default)]
struct MarkdownLayoutComputer;

impl egui::cache::ComputerMut<(egui::Id, &str, bool), MarkdownLayout> for MarkdownLayoutComputer {
    fn compute(&mut self, (_, text, split): (egui::Id, &str, bool)) -> MarkdownLayout {
        const MAX_SECTIONS: usize = 512;
        let sections = if split {
            markdown_ranges(text)
                .take(MAX_SECTIONS + 1)
                .map(|range| (range, None))
                .collect::<Vec<_>>()
        } else {
            vec![(0..text.len(), None)]
        };
        (sections.len() <= MAX_SECTIONS).then(|| Arc::new(Mutex::new(sections)))
    }
}

fn render(
    ui: &mut egui::Ui,
    seq: usize,
    author: &str,
    text: &str,
    (activity, text_start): (&VecDeque<Row>, usize),
    cache: &mut egui_commonmark::CommonMarkCache,
    mut aside_context: Option<(u64, &mut Option<Action>)>,
) {
    let mut rows = activity.iter().filter(|r| r.anchor == seq).peekable();
    if text.is_empty() && rows.peek().is_none() {
        return;
    }
    ui.add_space(12.);
    ui.label(
        RichText::new(author)
            .font(style::title_font(14.))
            .color(style::muted(!ui.visuals().dark_mode)),
    );
    let mut previous = 0;
    while let Some(first) = rows.next() {
        let mut end = text
            .floor_char_boundary(first.offset.saturating_sub(text_start).min(text.len()))
            .max(previous);
        ui.push_id((seq, previous, "md"), |ui| {
            answer(ui, cache, &text[previous..end])
        });
        let mut group = vec![&first.item];
        while let Some(next) = rows.peek() {
            let next_end = text
                .floor_char_boundary(next.offset.saturating_sub(text_start).min(text.len()))
                .max(end);
            if !text[end..next_end].trim().is_empty() {
                break;
            }
            group.push(&rows.next().unwrap().item);
            end = next_end;
        }
        ui.push_id(seq, |ui| {
            activity_group(
                ui,
                &group,
                aside_context
                    .as_mut()
                    .map(|(id, action)| (*id, &mut **action)),
            )
        });
        previous = end;
    }
    ui.push_id((seq, previous, "answer"), |ui| {
        answer(ui, cache, &text[previous..])
    });
}

pub(super) fn activity_group(
    ui: &mut egui::Ui,
    group: &[&Activity],
    mut aside_context: Option<(u64, &mut Option<Action>)>,
) {
    let Some(first) = group.first() else { return };
    let failed = group.iter().filter(|a| a.state == State::Failed).count();
    let running = group.iter().filter(|a| a.state.active()).count();
    let extra = if failed > 0 {
        format!("  ·  {failed} com falha")
    } else if running > 0 {
        format!("  ·  {running} em execução")
    } else {
        String::new()
    };
    let count = group.len();
    let title = if count == 1 {
        format!("Atividade · {}{extra}", first.kind)
    } else {
        format!("{count} atividades{extra}")
    };
    let title_width = ui.available_width() - ui.spacing().indent - ui.spacing().button_padding.x;
    let label = egui::WidgetText::from(title.as_str()).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        title_width.max(1.),
        egui::TextStyle::Button,
    );
    let truncated = label.elided;
    let header = egui::CollapsingHeader::new(label)
        .id_salt(&first.id)
        .show(ui, |ui| {
            for item in group {
                if operation(ui, item)
                    && let Some((task, action)) = &mut aside_context
                {
                    aside::activity_button(ui, *task, action, item);
                }
            }
        });
    if truncated {
        header.header_response.on_hover_text(title);
    }
}

fn response_duration(milliseconds: u64) -> String {
    let seconds = milliseconds / 1000;
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, 0) => "< 1 s".into(),
        (0, 0, s) => format!("{s} s"),
        (0, m, 0) => format!("{m} min"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m:02} min"),
    }
}

fn reply_footer(
    ui: &mut egui::Ui,
    text: &str,
    message: Option<&Message>,
    aside_context: Option<(u64, &mut Option<Action>, &str)>,
) {
    if text.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        if style::icon_button(ui, style::Icon::Copy, "Copiar resposta em Markdown", false).clicked()
        {
            ui.ctx().copy_text(text.to_owned());
        }
        if let Some(message) = message
            && let Some((time, date)) = message.sent_time()
        {
            let mut caption = time.clone();
            let mut hint = format!("Resposta registrada em {date} às {time}");
            if let Some(milliseconds) = message.reply_duration_ms {
                let duration = response_duration(milliseconds);
                caption.push_str(&format!(" · {duration}"));
                hint.push_str(&format!("\nTempo de resposta · {duration}"));
            }
            ui.label(
                RichText::new(caption)
                    .small()
                    .color(style::muted(!ui.visuals().dark_mode)),
            )
            .on_hover_text(hint);
        }
        if let Some((task, action, author)) = aside_context {
            aside::message_button(ui, task, action, author, text);
        }
    });
}

fn user_message(
    ui: &mut egui::Ui,
    cache: &mut egui_commonmark::CommonMarkCache,
    message: &Message,
) {
    sent_bubble(
        ui,
        cache,
        &message.text,
        message.sent_at,
        &message.attachments,
    );
}

pub(in crate::ui) fn sent_attachments(
    ui: &mut egui::Ui,
    attachments: &[crate::chat::attachment::Attachment],
) {
    if !attachments.is_empty() {
        ui.horizontal_wrapped(|ui| {
            use crate::ui::attachment_image;
            let thumbnail_width = ui.available_width().clamp(56., 148.);
            for file in attachments {
                if attachment_image::supports(file) {
                    attachment_image::thumbnail(ui, file, vec2(thumbnail_width, 90.));
                } else if ui
                    .add(
                        egui::Button::new(RichText::new(&file.name).small())
                            .truncate()
                            .corner_radius(7),
                    )
                    .on_hover_text(format!("Copiar caminho de {}", file.name))
                    .clicked()
                {
                    ui.ctx().copy_text(file.path.display().to_string());
                }
            }
        });
    }
}

pub(super) fn sent_bubble(
    ui: &mut egui::Ui,
    cache: &mut egui_commonmark::CommonMarkCache,
    text: &str,
    sent_at: Option<i64>,
    attachments: &[crate::chat::attachment::Attachment],
) {
    let light = !ui.visuals().dark_mode;
    ui.add_space(10.);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 0.),
        Layout::right_to_left(Align::TOP),
        |ui| {
            egui::Frame::new()
                .fill(style::surface(light))
                .corner_radius(17)
                .inner_margin(12)
                .show(ui, |ui| {
                    ui.set_max_width((ui.available_width() * 0.83).max(65.));
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        if !text.is_empty() {
                            crate::ui::source::links::draw_plain(ui, cache, text);
                        }
                        sent_attachments(ui, attachments);
                    });
                });
        },
    );
    if let Some((time, date)) = crate::chat::display_time(sent_at) {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 0.),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.add_space(11.);
                let hint = format!("Enviada em {date} às {time}");
                ui.label(RichText::new(time).small().color(style::muted(light)))
                    .on_hover_text(hint);
            },
        );
    }
}

pub(super) fn worker_transcript(
    ui: &mut egui::Ui,
    output: &WorkerOutput<'_>,
    cache: &mut egui_commonmark::CommonMarkCache,
) {
    let h = output.history;
    let start_key = ui.make_persistent_id("worker-first-message");
    let mut first = ui
        .data_mut(|data| {
            *data.get_temp_mut_or_insert_with(start_key, || h.count().saturating_sub(16))
        })
        .max(h.discarded);
    if first > h.discarded && ui.small_button("Carregar mensagens anteriores").clicked() {
        first = first.saturating_sub(16).max(h.discarded);
        ui.data_mut(|data| data.insert_temp(start_key, first));
    }
    // The inspector remembers pagination per worker, but keeps measurements
    // only for the worker currently being viewed.
    let layout_key = egui::Id::new("worker-timeline-layout");
    let (owner, mut timeline) = ui
        .data_mut(|data| data.remove_temp::<(Option<egui::Id>, Timeline)>(layout_key))
        .unwrap_or_default();
    if owner != Some(start_key) {
        timeline = Timeline::default();
    }
    timeline.saved(ui, h, (first, None), &output.activity, cache, None);
    timeline.live(ui, h.count(), output.text.len(), &output.activity, |ui| {
        render(
            ui,
            h.count(),
            &h.caption,
            &output.text,
            (&output.activity, output.text_start),
            cache,
            None,
        );
    });
    ui.data_mut(|data| data.insert_temp(layout_key, (Some(start_key), timeline)));
}

fn subagent_result(
    ui: &mut egui::Ui,
    cache: &mut egui_commonmark::CommonMarkCache,
    index: usize,
    result: &SubagentResult,
) {
    let (title, state) = match result.outcome {
        Outcome::Completed => ("Subagente concluído", State::Done),
        Outcome::Failed => ("Subagente falhou", State::Failed),
        Outcome::Interrupted
            if result
                .details
                .as_ref()
                .is_some_and(|details| details.source != SubagentSource::Clodagy) =>
        {
            ("Subagente encerrado", State::Stopped)
        }
        Outcome::Interrupted => ("Subagente interrompido", State::Stopped),
    };
    let light = !ui.visuals().dark_mode;
    ui.add_space(8.);
    egui::Frame::new()
        .fill(style::surface(light))
        .corner_radius(10)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(title).strong().color(status_color(ui, state)));
                if let Some(details) = &result.details {
                    ui.weak(details.source.label());
                    if let Some(duration) = details.duration_ms {
                        ui.weak(response_duration(duration))
                            .on_hover_text("Tempo observado de execução");
                    }
                }
                if let Some((time, date)) = result.sent_time() {
                    ui.label(RichText::new(&time).small().color(style::muted(light)))
                        .on_hover_text(format!("Registrado em {date} às {time}"));
                }
            });
            ui.add(egui::Label::new(RichText::new(&result.name).strong()).wrap());
            if !result.summary.is_empty() {
                answer(
                    ui,
                    cache,
                    crate::chat::activity::display_summary(&result.summary),
                );
            }
            if let Some(details) = &result.details
                && (details.instruction.is_some()
                    || !details.operations.is_empty()
                    || details.last_reported_tool.is_some())
            {
                egui::CollapsingHeader::new("Detalhes da execução")
                    .id_salt(("subagent-result", result.anchor, index))
                    .show(ui, |ui| {
                        if let Some(instruction) = &details.instruction {
                            ui.strong("Instrução informada");
                            ui.add(egui::Label::new(instruction).wrap().selectable(true));
                        }
                        if !details.operations.is_empty() {
                            ui.strong("Operações recentes");
                            for operation in &details.operations {
                                ui.label(format!(
                                    "{} · {}",
                                    operation.kind.label(),
                                    operation.state.label()
                                ));
                            }
                        }
                        if let Some(tool) = details.last_reported_tool {
                            ui.weak(format!("Última ferramenta informada · {}", tool.label()));
                        }
                    });
            }
        });
    ui.add_space(8.);
}

#[derive(Clone, Default)]
pub(super) struct Timeline {
    messages: std::collections::BTreeMap<usize, f32>,
    results: Vec<(usize, Option<f32>)>,
    live: Option<(usize, f32)>,
}

impl Timeline {
    fn saved(
        &mut self,
        ui: &mut egui::Ui,
        history: &History,
        (first, target): (usize, Option<usize>),
        activity: &VecDeque<Row>,
        cache: &mut egui_commonmark::CommonMarkCache,
        mut aside_context: Option<(u64, &mut Option<Action>)>,
    ) -> Option<egui::Pos2> {
        if self
            .messages
            .first_key_value()
            .is_some_and(|(&seq, _)| seq < history.discarded)
        {
            self.messages = self.messages.split_off(&history.discarded);
        }
        self.results
            .resize(history.subagent_results.len(), (0, None));
        let mut results = history
            .subagent_results
            .iter()
            .enumerate()
            .filter(|(_, result)| result.anchor >= first)
            .peekable();
        let mut result_row = |ui: &mut egui::Ui,
                              cache: &mut egui_commonmark::CommonMarkCache,
                              index,
                              result: &SubagentResult| {
            let (anchor, height) = &mut self.results[index];
            if *anchor != result.anchor {
                *height = None;
                *anchor = result.anchor;
            }
            let estimate = estimated_height(ui, result.summary.len(), 84.);
            if let Some(measured) = visible_row(ui, *height, estimate, false, |ui| {
                ui.push_id(("subagent", result.anchor, index), |ui| {
                    subagent_result(ui, cache, index, result);
                });
            }) {
                *height = Some(measured);
            }
        };
        let mut target_position = None;
        for (index, message) in history
            .messages
            .iter()
            .enumerate()
            .skip(first - history.discarded)
        {
            let seq = history.discarded + index;
            while let Some((index, result)) = results.next_if(|(_, result)| result.anchor <= seq) {
                result_row(ui, cache, index, result);
            }
            let selected = target == Some(seq);
            if selected {
                target_position = Some(ui.cursor().min);
            }
            let estimate = estimated_height(
                ui,
                message.text.len(),
                54. + 90. * message.attachments.len() as f32,
            );
            if let Some(measured) = visible_row(
                ui,
                self.messages.get(&seq).copied(),
                estimate,
                selected,
                |ui| {
                    ui.push_id(seq, |ui| {
                        if message.author == "Você" {
                            user_message(ui, cache, message);
                        } else {
                            let visible = history.visible_message(message);
                            render(
                                ui,
                                seq,
                                &message.author,
                                &visible,
                                (activity, 0),
                                cache,
                                aside_context
                                    .as_mut()
                                    .map(|(task, action)| (*task, &mut **action)),
                            );
                            reply_footer(
                                ui,
                                &visible,
                                Some(message),
                                aside_context.as_mut().map(|(task, action)| {
                                    (*task, &mut **action, message.author.as_str())
                                }),
                            );
                        }
                    });
                },
            ) {
                self.messages.insert(seq, measured);
            }
        }
        for (index, result) in results {
            result_row(ui, cache, index, result);
        }
        target_position
    }

    fn live(
        &mut self,
        ui: &mut egui::Ui,
        seq: usize,
        text_len: usize,
        activity: &VecDeque<Row>,
        draw: impl FnOnce(&mut egui::Ui),
    ) {
        if text_len == 0 && !activity.iter().any(|row| row.anchor == seq) {
            self.live = None;
            return;
        }
        let height = self
            .live
            .filter(|&(live_seq, _)| live_seq == seq)
            .map(|(_, height)| height);
        if let Some(measured) =
            visible_row(ui, height, estimated_height(ui, text_len, 54.), false, draw)
        {
            self.live = Some((seq, measured));
        }
    }
}

fn estimated_height(ui: &egui::Ui, text_len: usize, base: f32) -> f32 {
    let bytes_per_line = (ui.available_width() / 7.).max(12.);
    base + (text_len as f32 / bytes_per_line).ceil() * 17.
}

fn visible_row(
    ui: &mut egui::Ui,
    measured: Option<f32>,
    estimate: f32,
    selected: bool,
    draw: impl FnOnce(&mut egui::Ui),
) -> Option<f32> {
    let height = measured.unwrap_or(estimate);
    let top = ui.cursor().top();
    let clip = ui.clip_rect();
    if !selected && (top >= clip.bottom() || top + height <= clip.top()) {
        // Measurements include egui's trailing item spacing.
        ui.advance_cursor_after_rect(Rect::from_min_size(
            ui.cursor().min,
            vec2(1., (height - ui.spacing().item_spacing.y).max(0.)),
        ));
        return None;
    }
    draw(ui);
    Some(ui.cursor().top() - top)
}

fn scroll_to_reply(ui: &egui::Ui, mut position: egui::Pos2) {
    // Place the row at the clipping edge so an estimated preceding row cannot
    // enter the viewport and change the target's position as the jump lands.
    position.y += ui.visuals().clip_rect_margin + ui.spacing().item_spacing.y + 1.;
    ui.scroll_to_rect(
        Rect::from_min_size(position, vec2(1., 1.)),
        Some(Align::TOP),
    );
}

pub(super) fn transcript(
    ui: &mut egui::Ui,
    h: &History,
    c: &mut Conversation,
    task: Option<u64>,
    action: &mut Option<Action>,
) {
    let target = c.go_to_reply.take();
    let first = if h.messages.is_empty() {
        h.discarded
    } else {
        let first = c
            .first_visible_message
            .get_or_insert_with(|| h.count().saturating_sub(16).max(h.discarded));
        *first = (*first).max(h.discarded);
        if let Some(target) = target {
            *first = (*first).min(target).max(h.discarded);
        }
        if *first > h.discarded
            && ui
                .button(format!(
                    "Carregar anteriores · {} mensagens",
                    *first - h.discarded
                ))
                .clicked()
        {
            *first = first.saturating_sub(16).max(h.discarded);
        }
        *first
    };
    let target_position = c.timeline.saved(
        ui,
        h,
        (first, target),
        &c.activity,
        &mut c.markdown,
        task.map(|id| (id, &mut *action)),
    );
    c.timeline.live(
        ui,
        h.count(),
        c.text.len() + c.preview_text.len(),
        &c.activity,
        |ui| {
            let displayed = displayed_text(&c.text, &c.preview_text);
            render(
                ui,
                h.count(),
                &h.caption,
                &displayed,
                (&c.activity, 0),
                &mut c.markdown,
                task.map(|id| (id, &mut *action)),
            );
            reply_footer(
                ui,
                &c.text,
                None,
                task.map(|id| (id, &mut *action, h.caption.as_str())),
            );
        },
    );
    if let Some(position) = target_position {
        scroll_to_reply(ui, position);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_saved_timeline_measures_only_visible_messages_and_results() {
        let mut history = History::default();
        let mut activity = VecDeque::new();
        for seq in 0..100 {
            history.append("Codex".to_owned(), format!("## Resposta {seq:03}"));
            activity.push_back(Row {
                anchor: seq,
                offset: 0,
                item: Activity::new(&seq.to_string(), "Terminal", "cargo check", State::Done),
            });
            if seq % 2 == 0 {
                history.record_delegation_result(
                    "Revisor",
                    Outcome::Completed,
                    "Relatório salvo",
                    SubagentDetails::new(SubagentSource::Clodagy, None, None, std::iter::empty()),
                );
            }
        }
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        let mut timeline = Timeline::default();
        let mut markdown = egui_commonmark::CommonMarkCache::default();
        let mut frame = |target| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600., 320.))),
                ..Default::default()
            };
            ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().animated(false).show(ui, |ui| {
                        if let Some(position) = timeline.saved(
                            ui,
                            &history,
                            (history.discarded, target),
                            &activity,
                            &mut markdown,
                            None,
                        ) {
                            scroll_to_reply(ui, position);
                        }
                    });
                });
            })
        };
        let _ = frame(None);
        let _ = frame(Some(77));
        let output = frame(None);
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text == "Resposta 077"
                && shape.clip_rect.contains(text.pos + vec2(0., text.galley.size().y - 1.)))
        }));
        assert!(timeline.messages.contains_key(&77));
        assert!(timeline.messages.len() < 12);
        let measured_results = timeline
            .results
            .iter()
            .filter(|(_, height)| height.is_some());
        assert!((1..8).contains(&measured_results.count()));
    }

    #[test]
    fn markdown_sections_keep_nested_code_with_its_list() {
        let text = "- Item\n\n  ```sh\n  echo nested\n  ```\n\n\
                    ```sh\necho standalone\n```\n\n\
                    |A|B|\n|-|-|\n|1|2|\n\nFim";
        let sections: Vec<_> = markdown_ranges(text)
            .map(|range| text[range].trim())
            .collect();
        assert_eq!(sections.len(), 4);
        assert!(sections[0].contains("echo nested"));
        assert_eq!(sections[1], "```sh\necho standalone\n```");
        assert_eq!(sections[2], "|A|B|\n|-|-|\n|1|2|");
        assert_eq!(sections[3], "Fim");
    }
}
