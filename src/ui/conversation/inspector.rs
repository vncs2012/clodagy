use super::*;
use crate::chat::activity::{ChildEntry, Speaker};
use crate::ui::delegation::{Worker, has_proposal};
use std::collections::HashSet;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Attention,
    Results,
}
impl Filter {
    fn accepts(self, state: State, has_result: bool) -> bool {
        match self {
            Self::All => true,
            Self::Attention => matches!(state, State::Decision | State::Failed | State::Unknown),
            Self::Results => has_result || state == State::Done,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Selection {
    Native(String),
    Task(u64),
}

fn follow(ui: &egui::Ui, c: &mut Conversation, member: Option<Selection>) {
    c.inspected_member = member;
    c.review = Some(Tab::Team);
    ui.ctx().request_repaint();
}

pub(super) fn button(ui: &mut egui::Ui, c: &mut Conversation, workers: &[Worker<'_>]) {
    let visible = c.review == Some(Tab::Team);
    let active = c.children.iter().filter(|m| m.state.active()).count()
        + workers.iter().filter(|w| w.state.active()).count();
    let decisions = c
        .children
        .iter()
        .filter(|m| m.state == State::Decision)
        .count()
        + workers
            .iter()
            .filter(|w| w.state == State::Decision)
            .count();
    let count = c.children.len() + workers.len();
    let label = match (decisions, active, count) {
        (1, _, _) => "Subagentes · 1 decisão".into(),
        (n, _, _) if n > 1 => format!("Subagentes · {n} decisões"),
        (_, 1, _) => "Subagentes · 1 ativo".into(),
        (_, n, _) if n > 1 => format!("Subagentes · {n} ativos"),
        (_, _, 0) => String::from("Subagentes"),
        _ => format!("Subagentes · {count}"),
    };
    let light = !ui.visuals().dark_mode;
    let color = if decisions > 0 {
        ui.visuals().warn_fg_color
    } else if active > 0 {
        if light {
            egui::Color32::from_rgb(45, 94, 148)
        } else {
            egui::Color32::from_rgb(143, 189, 235)
        }
    } else {
        style::muted(light)
    };
    let badge = decisions.max(active);
    let width = if badge > 0 { 52. } else { 32. };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 32.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, visible, &label)
    });
    let p = ui.painter_at(rect);
    if visible || response.hovered() {
        p.rect_filled(rect, 8., ui.visuals().selection.bg_fill);
    }
    if response.has_focus() {
        p.rect_stroke(
            rect,
            8.,
            (1., style::focus_line(light)),
            egui::StrokeKind::Inside,
        );
    }
    style::draw_icon(
        &p,
        rect.left_center() + egui::vec2(16., 0.),
        style::Icon::Subagents,
        color,
    );
    if badge > 0 {
        let text = if badge > 99 {
            "99+".to_owned()
        } else {
            badge.to_string()
        };
        p.text(
            rect.right_center() - egui::vec2(12., 0.),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(12.),
            color,
        );
    }
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(&label)
        .clicked()
    {
        c.review = (!visible).then_some(Tab::Team);
        ui.ctx().request_repaint();
    }
}

pub(super) fn running_names(ui: &mut egui::Ui, c: &mut Conversation, workers: &[Worker<'_>]) {
    if let Some(w) = workers
        .iter()
        .find(|w| w.state.active() || w.state == State::Decision)
    {
        ui.horizontal(|ui| {
            style::cli_icon(ui, w.family, w.caption);
            if ui
                .small_button(format!("{} · {}", w.caption, w.status))
                .clicked()
            {
                follow(ui, c, Some(Selection::Task(w.task)));
            }
        });
        return;
    }
    let mut active = c.children.iter().filter(|m| m.state.active());
    let Some(first) = active.next() else { return };
    let member = Selection::Native(first.id.clone());
    let mut label = first.title().to_owned();
    if let Some(second) = active.next() {
        label.push_str("   ·   ");
        label.push_str(second.title());
    }
    let more = active.count();
    if more > 0 {
        label.push_str(&format!("   +{more}"));
    }
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 18.),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            style::cli_icon(ui, first.source, first.source);
            let text = RichText::new(&label)
                .small()
                .color(style::accent(!ui.visuals().dark_mode));
            if ui
                .add(
                    egui::Label::new(text)
                        .truncate()
                        .sense(egui::Sense::click()),
                )
                .on_hover_text(&label)
                .clicked()
            {
                follow(ui, c, Some(member));
            }
        },
    );
}

fn result(ui: &mut egui::Ui, h: &History, c: &mut Conversation) {
    ui.label(RichText::new("Resultados").font(style::title_font(14.)));
    if jump_to_reply(ui, h, c) {
        return;
    }
    if !h.subagent_results.is_empty() {
        let count = h.subagent_results.len();
        ui.weak(if count == 1 {
            "1 resultado de subagente".to_owned()
        } else {
            format!("{count} resultados de subagentes")
        });
    } else {
        ui.weak("Ainda não há resultados");
    }
}

pub(super) fn jump_to_reply(ui: &mut egui::Ui, h: &History, c: &mut Conversation) -> bool {
    if let Some(index) = h
        .messages
        .iter()
        .rposition(|m| m.author != "Você" && !m.text.is_empty())
    {
        let label = if index + 1 == h.messages.len()
            && matches!(h.outcome, Some(Outcome::Interrupted | Outcome::Failed))
        {
            "Ver resposta parcial"
        } else {
            "Ver última resposta"
        };
        if ui
            .add(egui::Button::new(label).frame(false))
            .on_hover_text("Ir para a resposta na conversa")
            .clicked()
        {
            c.go_to_reply = Some(index + h.discarded);
            if c.compact_review {
                c.review = None;
                ui.ctx().request_repaint();
            }
        }
        true
    } else {
        false
    }
}

pub(super) fn delegate_button(
    ui: &mut egui::Ui,
    id: u64,
    h: &History,
    action: &mut Option<Action>,
) {
    let label = if has_proposal(h) {
        "Revisar proposta"
    } else {
        "+ Delegar"
    };
    if ui
        .add(egui::Button::new(label).min_size(egui::vec2(0., 26.)))
        .on_hover_text("Delegar uma subtarefa a um perfil de CLI instalado")
        .clicked()
    {
        *action = Some(Action::Delegate(id));
    }
}
fn worker_row(ui: &mut egui::Ui, w: &Worker<'_>) -> bool {
    member_row(ui, w.family, w.profile, w.name, w.status, w.state, 0)
}

fn native_row(ui: &mut egui::Ui, member: &Child, depth: usize) -> bool {
    let (name, subtitle) = member.display_labels();
    member_row(
        ui,
        member.source,
        name,
        subtitle,
        member.state.label(),
        member.state,
        depth,
    )
}

fn member_row(
    ui: &mut egui::Ui,
    family: &str,
    name: &str,
    subtitle: &str,
    status: &str,
    state: State,
    depth: usize,
) -> bool {
    ui.horizontal_top(|ui| {
        if depth != 0 {
            ui.add_space(9. * depth.min(3) as f32);
        }
        style::cli_icon(ui, family, name);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.spacing_mut().button_padding = egui::Vec2::ZERO;
            let mut clicked = ui
                .add(
                    egui::Button::new(RichText::new(name).strong())
                        .frame(false)
                        .truncate(),
                )
                .on_hover_text(name)
                .clicked();
            if !subtitle.is_empty() && name != subtitle {
                let mut summary = egui::text::LayoutJob::simple(
                    subtitle.to_owned(),
                    egui::TextStyle::Small.resolve(ui.style()),
                    ui.visuals().weak_text_color(),
                    ui.available_width(),
                );
                summary.wrap.max_rows = 2;
                clicked |= ui
                    .add(egui::Label::new(summary).wrap().sense(egui::Sense::click()))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(subtitle)
                    .clicked();
            }
            let status = RichText::new(status)
                .small()
                .color(view::status_color(ui, state));
            ui.add(egui::Label::new(status).truncate());
            clicked
        })
        .inner
    })
    .inner
}

pub(super) fn summary(
    ui: &mut egui::Ui,
    h: &History,
    c: &mut Conversation,
    id: u64,
    workers: &[Worker<'_>],
    action: &mut Option<Action>,
) {
    let light = !ui.visuals().dark_mode;
    egui::Frame::new()
        .fill(style::surface(light))
        .stroke((1., style::line(light)))
        .corner_radius(15)
        .inner_margin(egui::Margin::symmetric(15, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(1.));
            ui.spacing_mut().item_spacing.y = 3.;
            result(ui, h, c);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Subagentes").font(style::title_font(14.)));
                delegate_button(ui, id, h, action);
            });
            let mut ordered = workers.iter().rev().collect::<Vec<_>>();
            ordered.sort_by_key(|w| match w.state {
                State::Decision | State::Failed => 0,
                State::Starting | State::Running => 1,
                _ => 2,
            });
            for w in ordered.iter().take(3) {
                if worker_row(ui, w) {
                    follow(ui, c, Some(Selection::Task(w.task)));
                }
            }
            if !c.children.is_empty() || !workers.is_empty() {
                // Keep attention and active work visible before completed entries.
                let children = &c.children;
                let priority = |m: &Child| m.state == State::Decision || m.state == State::Failed;
                let mut selected = None;
                for child in children
                    .iter()
                    .filter(|m| priority(m))
                    .chain(children.iter().filter(|m| !priority(m) && m.state.active()))
                    .chain(
                        children
                            .iter()
                            .rev()
                            .filter(|m| !priority(m) && !m.state.active()),
                    )
                    .take(3usize.saturating_sub(workers.len()))
                {
                    if native_row(ui, child, 0) {
                        selected = Some(Selection::Native(child.id.clone()));
                    }
                }
                let total = children.len() + workers.len();
                let label = if total > 3 {
                    format!("Ver todos ({total})")
                } else {
                    "Ver detalhes".to_owned()
                };
                if ui.small_button(label).clicked() {
                    c.filter = Filter::All;
                    follow(ui, c, None);
                } else if selected.is_some() {
                    follow(ui, c, selected);
                }
            }
        });
}
pub(super) fn body(
    ui: &mut egui::Ui,
    h: &History,
    c: &mut Conversation,
    panel: &Panel<'_>,
    action: &mut Option<Action>,
) {
    let selected = c.inspected_member.clone();
    let native = match &selected {
        Some(Selection::Native(id)) => c.children.iter().find(|m| &m.id == id),
        _ => None,
    };
    let task = match &selected {
        Some(Selection::Task(id)) => panel.workers.iter().find(|w| w.task == *id),
        _ => None,
    };
    if native.is_none() && task.is_none() {
        c.inspected_member = None;
        egui::ScrollArea::vertical()
            .id_salt(("team-list", panel.id))
            .auto_shrink([false, false])
            .show(ui, |ui| overview(ui, h, c, panel, action));
        return;
    }

    if ui.button("‹ Voltar ao inspetor").clicked() {
        c.inspected_member = None;
        ui.ctx().request_repaint();
        return;
    }

    if let Some(member) = native {
        let (name, subtitle) = member.display_labels();
        member_header(
            ui,
            name,
            member.source,
            subtitle,
            member.state,
            member.state.label(),
        );
        let parent = member
            .parent
            .as_deref()
            .and_then(|id| c.children.iter().find(|m| m.id == id));
        let parent = parent.map_or(h.caption.as_str(), Child::title);
        native_meta(ui, member, parent);
        ui.separator();
        let blocked = c.native_input_blocked(member);
        let draft = c.native_composers.entry(member.id.clone()).or_default();
        let relay = member.source == "claude";
        egui::TopBottomPanel::bottom(ui.make_persistent_id(("native-composer", &member.id)))
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin {
                top: 8,
                ..Default::default()
            }))
            .show_inside(ui, |ui| {
                let wait = if draft.sending {
                    Some("Aguardando confirmação do envio…")
                } else {
                    blocked
                };
                let (_, send) =
                    side_composer(ui, &mut draft.text, wait, draft.sending, relay, false);
                match &draft.receipt {
                    Some(Ok(receipt)) => {
                        ui.weak(*receipt);
                    }
                    Some(Err(error)) => composer_error(ui, error),
                    None => {}
                }
                if send {
                    *action = Some(Action::SendToNative(panel.id, member.id.clone()));
                }
            });
        egui::ScrollArea::vertical()
            .id_salt(("team-native", &member.id))
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| native_detail(ui, member, &mut c.markdown));
    }
    if let Some(worker) = task {
        member_header(
            ui,
            worker.name,
            worker.family,
            worker.caption,
            worker.state,
            worker.status,
        );
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Abrir conversa").clicked() {
                *action = Some(Action::VisitTask(worker.task));
            }
            if worker.is_aside
                && worker.has_result
                && ui.small_button("Inserir sugestão no rascunho").clicked()
            {
                *action = Some(Action::ReturnResult(worker.task));
            }
        });
        ui.separator();
        if let Some(output) = &worker.output {
            egui::TopBottomPanel::bottom(ui.make_persistent_id(("worker-composer", worker.task)))
                .show_separator_line(false)
                .frame(egui::Frame::new().inner_margin(egui::Margin {
                    top: 8,
                    ..Default::default()
                }))
                .show_inside(ui, |ui| {
                    let mut draft = output.draft.clone();
                    let (changed, send) = side_composer(
                        ui,
                        &mut draft,
                        output.input_blocked,
                        false,
                        false,
                        worker.is_aside,
                    );
                    if let Some(issue) = &output.input_issue {
                        composer_error(ui, issue);
                    }
                    if changed || send {
                        *action = Some(Action::ComposeWorker {
                            parent: panel.id,
                            task: worker.task,
                            text: draft,
                            send,
                        });
                    }
                });
        }
        egui::ScrollArea::vertical()
            .id_salt(("team-task", worker.task))
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| worker_detail(ui, worker, &mut c.markdown, action));
    }
}

fn side_composer(
    ui: &mut egui::Ui,
    text: &mut String,
    blocked: Option<&str>,
    lock_edit: bool,
    relay: bool,
    is_aside: bool,
) -> (bool, bool) {
    style::settings_card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let edit = ui.add_enabled(!lock_edit, egui::TextEdit::multiline(text)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .char_limit(crate::chat::MAX_PROMPT_BYTES)
            .hint_text(if is_aside { "Mensagem na conversa lateral" } else { "Mensagem para o subagente" }));
        let too_long = text.len() > crate::chat::MAX_PROMPT_BYTES;
        let ready = blocked.is_none() && !text.trim().is_empty() && !too_long;
        let enter = edit.has_focus() && ready
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
        let send = ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 34.),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                if relay {
                    style::primary(ui, "Encaminhar pelo Claude", ready)
                        .on_hover_text("O Claude principal recebe um pedido para encaminhar a mensagem · Ctrl+Enter")
                } else {
                    ui.add_enabled_ui(ready, |ui| {
                        let hint = if is_aside { "Enviar à conversa lateral · Ctrl+Enter" } else { "Enviar ao subagente · Ctrl+Enter" };
                        style::icon_button(ui, style::Icon::Send, hint, false)
                    }).inner
                }.clicked()
            },
        ).inner;
        if too_long {
            composer_error(ui, "A mensagem excede 64 kB.");
        } else if let Some(reason) = blocked {
            ui.label(RichText::new(reason).small().weak());
        }
        (edit.changed(), ready && (send || enter))
    }).inner
}

fn composer_error(ui: &mut egui::Ui, error: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(error)
                .small()
                .color(ui.visuals().error_fg_color),
        )
        .truncate(),
    )
    .on_hover_text(error);
}

fn member_header(
    ui: &mut egui::Ui,
    name: &str,
    family: &str,
    subtitle: &str,
    state: State,
    status: &str,
) {
    ui.add_space(5.);
    ui.horizontal_top(|ui| {
        style::cli_icon(
            ui,
            family,
            if subtitle.is_empty() { name } else { subtitle },
        );
        ui.add(egui::Label::new(RichText::new(name).font(style::title_font(18.))).wrap());
    });
    view::badge(ui, state, status);
    if !subtitle.is_empty() && name != subtitle {
        ui.add(egui::Label::new(RichText::new(subtitle).small().weak()).wrap());
    }
    ui.add_space(5.);
}

fn overview(
    ui: &mut egui::Ui,
    h: &History,
    c: &mut Conversation,
    panel: &Panel<'_>,
    action: &mut Option<Action>,
) {
    ui.horizontal_wrapped(|ui| {
        delegate_button(ui, panel.id, h, action);
        if panel.allows_aside() {
            aside::open_button(ui, panel.id, action);
        }
    });
    if c.children.is_empty() && panel.workers.is_empty() {
        ui.weak("Nenhuma delegação nesta conversa.");
    } else {
        ui.horizontal_wrapped(|ui| {
            for (filter, label) in [
                (Filter::All, "Todos"),
                (Filter::Attention, "Atenção"),
                (Filter::Results, "Resultados"),
            ] {
                ui.selectable_value(&mut c.filter, filter, label);
            }
        });
        ui.add_space(4.);
        let mut selected = None;
        let mut shown = false;
        for worker in panel
            .workers
            .iter()
            .rev()
            .filter(|w| c.filter.accepts(w.state, w.has_result))
        {
            shown = true;
            if worker_row(ui, worker) {
                selected = Some(Selection::Task(worker.task));
            }
        }
        for (member, depth) in native_members(&c.children, c.filter) {
            shown = true;
            if native_row(ui, member, depth) {
                selected = Some(Selection::Native(member.id.clone()));
            }
        }
        if !shown {
            ui.weak("Nenhum subagente neste filtro.");
        }
        if selected.is_some() {
            follow(ui, c, selected);
        }
    }
    ui.separator();
    result(ui, h, c);
    if !c.activity.is_empty() {
        ui.collapsing("Eventos recentes", |ui| {
            for row in c.activity.iter().rev() {
                if view::operation(ui, &row.item) && panel.allows_aside() {
                    aside::activity_button(ui, panel.id, action, &row.item);
                }
            }
        });
    }
    ui.collapsing("Detalhes da conexão", |ui| {
        ui.add(egui::Label::new(&h.caption).wrap());
        let (label, state) = c.status(h);
        view::badge(ui, state, label);
        ui.add(egui::Label::new(panel.dir.display().to_string()).wrap());
        if let Some(pid) = c.pid {
            ui.label(format!("CLI conectada · PID {pid}"));
        } else {
            ui.label("Sem conexão ativa");
        }
        if let Some(details) = &h.memory_read {
            ui.small(details);
        }
        ui.small(format!(
            "{} eventos recentes nesta conversa",
            c.activity.len()
        ));
    });
}

fn native_members(children: &[Child], filter: Filter) -> Vec<(&Child, usize)> {
    fn visit<'a>(
        member: &'a Child,
        children: &'a [Child],
        depth: usize,
        seen: &mut HashSet<&'a str>,
        order: &mut Vec<(&'a Child, usize)>,
    ) {
        if seen.insert(&member.id) {
            order.push((member, depth));
            for child in children
                .iter()
                .filter(|child| child.parent.as_deref() == Some(&member.id))
            {
                visit(child, children, depth + 1, seen, order);
            }
        }
    }
    if filter != Filter::All {
        return children
            .iter()
            .filter(|c| filter.accepts(c.state, !c.summary().is_empty()))
            .map(|c| (c, 0))
            .collect();
    }
    let roots = children.iter().filter(|member| {
        !member
            .parent
            .as_ref()
            .is_some_and(|id| children.iter().any(|c| &c.id == id))
    });
    let mut seen = HashSet::new();
    let mut order = Vec::new();
    for member in roots.chain(children) {
        visit(member, children, 0, &mut seen, &mut order);
    }
    order
}

fn native_meta(ui: &mut egui::Ui, member: &Child, parent: &str) {
    let elapsed = member
        .ended
        .unwrap_or_else(std::time::Instant::now)
        .saturating_duration_since(member.started)
        .as_secs();
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("Delegado por {parent}"))
                .small()
                .weak(),
        );
        ui.label(
            RichText::new(format!("· {} min {:02} s", elapsed / 60, elapsed % 60))
                .small()
                .weak(),
        )
        .on_hover_text("Tempo observado desde o início da execução");
    });
    if member.ended.is_none() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
    }
}

fn native_detail(ui: &mut egui::Ui, member: &Child, cache: &mut egui_commonmark::CommonMarkCache) {
    let has_message = member
        .transcript
        .iter()
        .any(|entry| matches!(entry, ChildEntry::Message(_)));
    let has_sender = member.transcript.iter().any(
        |entry| matches!(entry, ChildEntry::Message(message) if message.speaker == Speaker::Sender),
    );
    if !has_sender && !member.task.is_empty() && member.task != member.title() {
        view::sent_bubble(ui, cache, &member.task, None, &[]);
    }
    if !has_message
        && member.summary().is_empty()
        && member.preview.is_empty()
        && member.state.active()
    {
        ui.add_space(8.);
        ui.weak("Aguardando mensagens do subagente.");
    }
    let mut entries = member.transcript.iter().peekable();
    let mut has_tool = false;
    while let Some(entry) = entries.next() {
        match entry {
            ChildEntry::Message(message) if message.speaker == Speaker::Sender => {
                view::sent_bubble(ui, cache, &message.text, message.sent_at, &[]);
            }
            ChildEntry::Message(message) => {
                let author = if message.speaker == Speaker::Progress {
                    "Atualização"
                } else {
                    member.title()
                };
                native_message(ui, cache, author, &message.text, message.sent_at);
            }
            ChildEntry::Tool(tool) => {
                let mut group = vec![tool];
                while let Some(ChildEntry::Tool(next)) =
                    entries.next_if(|e| matches!(e, ChildEntry::Tool(_)))
                {
                    group.push(next);
                }
                has_tool = true;
                view::activity_group(ui, &group, None);
            }
        }
    }
    if !has_tool && !member.reported_activity.is_empty() {
        ui.collapsing("Atividade informada", |ui| {
            ui.add(
                egui::Label::new(&member.reported_activity)
                    .wrap()
                    .selectable(true),
            );
        });
    }
    if !member.preview.is_empty() {
        native_message(ui, cache, member.title(), &member.preview, None);
    }
    let summary = member.summary().trim();
    if !summary.is_empty() && !member.transcript.iter().any(|entry| {
        matches!(entry, ChildEntry::Message(m) if m.speaker != Speaker::Sender && m.text.starts_with(summary))
    }) {
        let title = if member.state == State::Failed { "Falha informada" } else { "Resultado informado" };
        native_message(ui, cache, title, crate::chat::activity::display_summary(summary), None);
    }
}

fn native_message(
    ui: &mut egui::Ui,
    cache: &mut egui_commonmark::CommonMarkCache,
    author: &str,
    text: &str,
    sent_at: Option<i64>,
) {
    ui.add_space(10.);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(author).small().strong());
        if let Some((time, date)) = crate::chat::display_time(sent_at) {
            ui.label(RichText::new(&time).small().weak())
                .on_hover_text(format!("Registrada em {date} às {time}"));
        }
    });
    view::answer(ui, cache, text);
}

fn worker_detail(
    ui: &mut egui::Ui,
    worker: &Worker<'_>,
    cache: &mut egui_commonmark::CommonMarkCache,
    action: &mut Option<Action>,
) {
    let Some(output) = &worker.output else { return };
    if let Some(approval) = &output.approval {
        ui.colored_label(ui.visuals().warn_fg_color, "Sua decisão");
        ui.add(egui::Label::new(approval).wrap());
    }
    if output.history.messages.is_empty() && output.text.is_empty() && output.activity.is_empty() {
        ui.add_space(8.);
        ui.weak("Aguardando mensagens da conversa.");
    }
    view::worker_transcript(ui, output, cache);
    if let Some(reference) = crate::ui::source::links::take_request(ui.ctx()) {
        *action = Some(Action::OpenSource(worker.task, reference));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::activity::Children;
    use serde_json::json;

    #[test]
    fn summary_shows_last_reply_and_prioritizes_children_in_a_bounded_card() {
        let mut h = History::default();
        h.append("CLI".into(), "Primeira resposta".into());
        h.append("Você".into(), "Segunda pergunta".into());
        let mut children = Children::default();
        let mut c = Conversation::default();
        for (name, profile, state) in [
            ("Antiga", "bugnaldo-anterior", State::Done),
            ("Recente", "bugnaldo-senior", State::Done),
            ("Leitura", "bugnaldo-dev", State::Running),
            ("Aprovação", "bugnaldo-tester", State::Decision),
        ] {
            let event = json!({"type":"system","subtype":"task_started","task_type":"local_agent",
                "task_id":name,"subagent_type":profile,"description":name});
            let mut child = children.claude(&event).unwrap();
            child.state = state;
            c.children.push(child);
        }
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(260.);
                let start = ui.cursor().top();
                summary(ui, &h, &mut c, 1, &[], &mut None);
                let height = ui.cursor().top() - start;
                assert!(height < 250., "altura do cartão: {height}");
            });
        });
        let labels = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(shape) => Some(shape.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(labels.contains(&"Ver última resposta"));
        assert!(labels.contains(&"Ver todos (4)"));
        let shown: Vec<_> = labels
            .into_iter()
            .filter(|s| {
                s.starts_with("bugnaldo-")
                    || ["Antiga", "Recente", "Leitura", "Aprovação"].contains(s)
            })
            .collect();
        assert_eq!(
            shown,
            [
                "bugnaldo-tester",
                "Aprovação",
                "bugnaldo-dev",
                "Leitura",
                "bugnaldo-senior",
                "Recente"
            ]
        );
    }

    #[test]
    fn two_workers_with_the_same_role_have_distinct_compact_titles() {
        let mut children = Children::default();
        let mut c = Conversation::default();
        for (id, task) in [("chat", "Ler chat.json"), ("pty", "Ler terminal.json")] {
            let started = json!({"type":"system","subtype":"task_started","task_type":"local_agent",
                "task_id":id, "subagent_type":"Explore","description":task});
            let child = children.claude(&started).unwrap();
            assert_eq!(child.title(), task);
            c.children.push(child);
        }
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(500., 500.),
            )),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let y = ui.cursor().top();
                running_names(ui, &mut c, &[]);
                assert!(ui.cursor().top() - y < 35.);
            });
        });
    }
}
