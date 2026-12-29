use super::*;
use egui::{Align, Color32, Frame, Layout, vec2};
pub(super) const MAX_DRAFT_CHARS: usize = 16_000;

fn tools_menu(
    ui: &mut egui::Ui,
    id: u64,
    c: &mut Conversation,
    available: bool,
    action: &mut Option<Action>,
) {
    ui.menu_button(RichText::new("+").size(23.), |ui| {
        if ui
            .add_enabled(
                c.follow_up.is_none() && c.attachments.can_add(),
                egui::Button::new("Anexar arquivo…"),
            )
            .clicked()
        {
            *action = Some(Action::PickAttachment(id));
            ui.close_menu();
        }
        if ui
            .add_enabled(
                available && !c.busy,
                egui::Button::new("Escolher skill    /"),
            )
            .clicked()
        {
            c.slash_search = false;
            c.skill_filter.clear();
            *action = Some(Action::Inspect(id, Query::Skills));
            ui.close_menu();
        }
        if ui
            .add_enabled(available, egui::Button::new("Limites de uso"))
            .clicked()
        {
            *action = Some(Action::Inspect(id, Query::Usage));
            ui.close_menu();
        }
    })
    .response
    .on_hover_text(
        "Anexos, skills e limites de uso · você também pode arrastar arquivos para a conversa",
    );
}

fn profile_menu(
    ui: &mut egui::Ui,
    h: &History,
    c: &mut Conversation,
    catalog: &Catalog,
    id: u64,
    width: f32,
    action: &mut Option<Action>,
) {
    let active = catalog.agents.iter().find(|a| a.id == h.agent);
    let family = active.map_or("", |a| a.family.as_str());
    let name = active
        .and_then(|a| a.profile.as_deref())
        .unwrap_or(&h.caption);
    let popup = ui.make_persistent_id(("chat-profiles", id));
    let open = !c.busy && ui.memory(|m| m.is_popup_open(popup));
    if c.busy && ui.memory(|m| m.is_popup_open(popup)) {
        ui.memory_mut(|m| m.close_popup());
    }
    let response = ui
        .add_enabled_ui(!c.busy, |ui| {
            let (rect, response) = ui.allocate_exact_size(vec2(width, 30.), egui::Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::ComboBox,
                    ui.is_enabled(),
                    open,
                    format!("Perfil de execução · {}", h.caption),
                )
            });
            let painter = ui.painter_at(rect);
            let light = !ui.visuals().dark_mode;
            if response.hovered() || open {
                painter.rect_filled(rect, 8., ui.visuals().selection.bg_fill);
            }
            if response.has_focus() {
                painter.rect_stroke(
                    rect,
                    8.,
                    (1., style::focus_line(light)),
                    egui::StrokeKind::Inside,
                );
            }
            let ink = ui.style().interact(&response).text_color();
            style::family_icon(
                &painter,
                egui::Rect::from_center_size(rect.left_center() + vec2(15., 0.), vec2(20., 20.)),
                family,
                light,
            );
            profile_text(
                ui,
                &painter,
                name,
                14.,
                rect.left_center() + vec2(30., -8.),
                rect.width() - 49.,
                ink,
            );
            draw_chevron(&painter, rect.right_center() - vec2(11., 0.), open, ink);
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("Perfil de execução · {}", h.caption))
        })
        .inner;
    if response.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    let height = (response.rect.top() - ui.ctx().screen_rect().top() - 58.).clamp(82., 325.);
    let selected = egui::popup::popup_above_or_below_widget(
        ui,
        popup,
        &response,
        egui::AboveOrBelow::Above,
        egui::popup::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_width(242.);
            ui.spacing_mut().item_spacing.y = 3.;
            ui.label(RichText::new("Perfil de execução").font(style::title_font(15.)));
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let mut selected = None;
                    for a in catalog
                        .agents
                        .iter()
                        .filter(|a| a.id == h.agent || destination(a, h))
                    {
                        if profile_option(ui, a, a.id == h.agent).clicked() {
                            selected = Some(a);
                        }
                    }
                    if selected.is_none()
                        && !catalog
                            .agents
                            .iter()
                            .any(|a| a.id == h.agent || destination(a, h))
                    {
                        ui.weak("Nenhum perfil compatível disponível.");
                    }
                    selected
                })
                .inner
        },
    )
    .flatten();
    if let Some(a) = selected {
        ui.memory_mut(|m| m.close_popup());
        if a.id != h.agent {
            if h.count() > 0 || h.limited_family.is_some() {
                c.open_transfer(Some(a.id.clone()));
            } else {
                *action = Some(Action::OpenChat(id, a.id.clone()));
            }
        }
        c.focus_draft = true;
    }
}

fn profile_option(ui: &mut egui::Ui, agent: &Agent, selected: bool) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 46.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            selected,
            agent.caption(),
        )
    });
    let p = ui.painter_at(rect);
    let light = !ui.visuals().dark_mode;
    if selected || response.hovered() {
        p.rect_filled(
            rect,
            8.,
            if selected {
                ui.visuals().selection.bg_fill
            } else {
                style::surface(light)
            },
        );
    }
    if response.has_focus() {
        p.rect_stroke(
            rect,
            8.,
            (1., style::focus_line(light)),
            egui::StrokeKind::Inside,
        );
    }
    style::family_icon(
        &p,
        egui::Rect::from_center_size(rect.left_center() + vec2(22., 0.), vec2(26., 26.)),
        &agent.family,
        light,
    );
    let width = rect.width() - 74.;
    let label = agent.profile.as_deref().unwrap_or(&agent.name);
    let description = if agent.profile.is_some() {
        agent.name.as_str()
    } else {
        agent.profile_label()
    };
    profile_text(
        ui,
        &p,
        label,
        14.,
        rect.min + vec2(43., 5.),
        width,
        ui.visuals().text_color(),
    );
    profile_text(
        ui,
        &p,
        description,
        12.,
        rect.min + vec2(43., 25.),
        width,
        style::muted(light),
    );
    if selected {
        style::draw_icon(
            &p,
            rect.right_center() - vec2(15., 0.),
            style::Icon::Check,
            style::muted(light),
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(agent.caption())
}

fn profile_text(
    ui: &egui::Ui,
    painter: &egui::Painter,
    label: &str,
    size: f32,
    pos: egui::Pos2,
    width: f32,
    ink: Color32,
) {
    let galley = egui::WidgetText::from(RichText::new(label).size(size).color(ink)).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        width.max(1.),
        egui::TextStyle::Body,
    );
    painter.galley(pos, galley, ink);
}

fn draft(
    ui: &mut egui::Ui,
    id: u64,
    c: &mut Conversation,
    focus: bool,
    available: bool,
    action: &mut Option<Action>,
) -> bool {
    let composer = egui::Id::new(("composer", id));
    let was_focused = ui.memory(|memory| memory.has_focus(composer));
    let typed_slash = available
        && !c.busy
        && !c.skills_open
        && c.draft.is_empty()
        && ui.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e,egui::Event::Text(s) if s.starts_with('/')))
                && !i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)))
        });
    let edit = egui::ScrollArea::vertical()
        .id_salt(("draft-scroll", id))
        .max_height(88.)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut c.draft)
                    .id(composer)
                    .desired_width(f32::INFINITY)
                    .desired_rows(1)
                    .frame(false)
                    .char_limit(MAX_DRAFT_CHARS)
                    .hint_text(
                        RichText::new("Escreva uma mensagem…")
                            .color(style::muted(!ui.visuals().dark_mode)),
                    ),
            )
        })
        .inner;
    c.draft_changed |= edit.changed();
    let restore = std::mem::take(&mut c.focus_draft);
    if focus || restore {
        edit.request_focus();
    }
    if typed_slash
        && edit.has_focus()
        && edit.changed()
        && let Some(filter) = c.draft.strip_prefix('/')
    {
        c.skill_filter = filter.to_owned();
        c.slash_search = true;
        *action = Some(Action::Inspect(id, Query::Skills));
    }
    if was_focused && edit.has_focus() && ui.is_enabled() {
        if ui.input(|input| c.clipboard_shortcut.fallback_requested(&input.events))
            && !c.attachments.importing()
        {
            *action = Some(Action::PasteClipboard(id));
        }
    } else {
        c.clipboard_shortcut = ClipboardShortcut::default();
    }
    edit.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter))
}

pub(super) fn insert_paste(
    ctx: &egui::Context,
    id: egui::Id,
    draft: &mut String,
    text: &str,
    limit: usize,
) {
    use egui::{
        TextBuffer,
        text::{CCursor, CCursorRange},
    };
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let count = draft.chars().count();
    let selected = state
        .cursor
        .char_range()
        .unwrap_or_else(|| CCursorRange::one(CCursor::new(count)));
    let [mut start, end] = selected.sorted();
    start.index = start.index.min(count);
    let mut undo = state.undoer();
    undo.add_undo(&(selected, draft.clone()));
    draft.delete_char_range(start.index..end.index.min(count));
    draft.insert_text_at(&mut start, text, limit);
    let cursor = CCursorRange::one(start);
    undo.add_undo(&(cursor, draft.clone()));
    state.set_undoer(undo);
    state.cursor.set_char_range(Some(cursor));
    state.store(ctx, id);
}

fn draw_chevron(p: &egui::Painter, center: egui::Pos2, open: bool, color: Color32) {
    let dy = if open { 1.4 } else { -1.4 };
    p.add(egui::Shape::line(
        vec![
            center + vec2(-3., dy),
            center - vec2(0., dy),
            center + vec2(3., dy),
        ],
        (1.2, color),
    ));
}

fn skill_chip(ui: &mut egui::Ui, name: &str) -> bool {
    let light = !ui.visuals().dark_mode;
    let ink = if light {
        Color32::from_rgb(33, 92, 73)
    } else {
        Color32::from_rgb(174, 218, 192)
    };
    let fill = if light {
        Color32::from_rgb(209, 223, 221)
    } else {
        Color32::from_rgb(41, 52, 46)
    };
    let galley = egui::WidgetText::from(RichText::new(format!("/{name}")).size(13.).color(ink))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (ui.available_width() - 40.).max(12.),
            egui::TextStyle::Button,
        );
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 1.;
        Frame::new()
            .fill(fill)
            .corner_radius(7)
            .inner_margin(egui::Margin::symmetric(5, 1))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(galley).selectable(false))
                        .on_hover_text(name);
                    ui.add(
                        egui::Button::new(RichText::new("×").color(ink))
                            .frame(false)
                            .min_size(vec2(23., 22.)),
                    )
                    .on_hover_text(format!("Remover a skill {name}"))
                    .clicked()
                })
                .inner
            })
            .inner
    })
    .inner
}

fn picker_button(
    ui: &mut egui::Ui,
    icon: style::Icon,
    label: &str,
    hint: &str,
    max_width: f32,
    open: bool,
) -> egui::Response {
    let galley = egui::WidgetText::from(label).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        (max_width - 44.).max(8.),
        egui::TextStyle::Button,
    );
    let width = (galley.size().x + 44.).min(max_width).max(30.);
    let (r, response) = ui.allocate_exact_size(vec2(width, 30.), egui::Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), hint));
    let p = ui.painter_at(r);
    let vis = ui.style().interact_selectable(&response, open);
    if open || response.hovered() || response.has_focus() {
        p.rect_filled(r, 7., vis.weak_bg_fill);
    }
    if response.has_focus() {
        p.rect_stroke(r, 7., vis.fg_stroke, egui::StrokeKind::Inside);
    }
    let fg = vis.text_color();
    style::draw_icon(&p, r.left_center() + vec2(11., 0.), icon, fg);
    p.galley(
        r.left_center() + vec2(24., -galley.size().y / 2.),
        galley,
        fg,
    );
    let chevron = r.right_center() - vec2(9., 0.);
    draw_chevron(&p, chevron, open, fg);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hint)
}

pub(super) fn pickers(
    ui: &mut egui::Ui,
    id: u64,
    h: &History,
    c: &mut Conversation,
    width: f32,
    action: &mut Option<Action>,
) {
    // The right-to-left layout keeps both menus adjacent to Send at either pane size.
    let effort = h.effort.as_deref().map(crate::chat::models::effort_label);
    let e = picker_button(
        ui,
        style::Icon::Effort,
        effort.unwrap_or("Esforço"),
        &format!("Esforço de raciocínio · {}", effort.unwrap_or("Automático")),
        (width * 0.44).min(136.),
        c.models.open && c.models.effort,
    );
    c.models.effort_anchor = Some(e.rect);
    if e.clicked() {
        *action = Some(Action::Inspect(id, Query::Effort));
    }
    let label = h.model.as_ref().map_or("Modelo", |m| {
        if h.effort.is_some() {
            m.family_name.as_deref().unwrap_or(&m.name)
        } else {
            &m.name
        }
    });
    let m = picker_button(
        ui,
        style::Icon::Model,
        label,
        &format!(
            "Escolher modelo · {}",
            h.model
                .as_ref()
                .map_or("Padrão do perfil", |m| m.id.as_str())
        ),
        (width - e.rect.width() - ui.spacing().item_spacing.x).min(205.),
        c.models.open && !c.models.effort,
    );
    c.models.model_anchor = Some(m.rect);
    if m.clicked() {
        *action = Some(Action::Inspect(id, Query::Models));
    }
}

fn can_send(available: bool, ready: bool, importing: bool, waiting_for_permission: bool) -> bool {
    available && ready && !importing && !waiting_for_permission
}

fn send_button(
    ui: &mut egui::Ui,
    id: u64,
    h: &History,
    c: &mut Conversation,
    available: bool,
    enter: bool,
    action: &mut Option<Action>,
) {
    // Keep send on the right throughout a turn. Never replace the widget
    // under the pointer with a stop action when the CLI starts streaming.
    if !c.busy || c.supports_follow_up() {
        let (ready, hint) = if c.busy {
            (
                c.can_follow_up()
                    && (!c.draft.trim().is_empty() || !c.attachments.files.is_empty()),
                if c.claude_waiting_for_child() && c.approvals.is_empty() {
                    "Enviar ao agente principal enquanto o subagente continua · Ctrl+Enter"
                } else if c.family == "claude" {
                    "Enviar assim que a ferramenta atual liberar o Claude · Ctrl+Enter"
                } else {
                    "Enviar ao turno em andamento · Ctrl+Enter"
                },
            )
        } else {
            (
                c.follow_up.is_none()
                    && (!c.draft.trim().is_empty()
                        || c.selected.is_some()
                        || !c.attachments.files.is_empty()),
                "Enviar mensagem · Ctrl+Enter",
            )
        };
        let waiting_for_permission = !c.approvals.is_empty();
        let ready = can_send(
            available,
            ready,
            c.attachments.importing(),
            waiting_for_permission,
        );
        let send = ui
            .add_enabled_ui(ready, |ui| {
                style::icon_button(
                    ui,
                    style::Icon::Send,
                    if waiting_for_permission {
                        "Responda ao pedido de permissão antes de enviar · Ctrl+Enter"
                    } else {
                        hint
                    },
                    false,
                )
            })
            .inner;
        if ready && (send.clicked() || enter) {
            *action = Some(if c.busy {
                Action::SendFollowUp(id, false)
            } else {
                Action::SendChat(id, h.agent.clone(), c.draft.clone())
            });
        }
    } else {
        ui.allocate_space(vec2(32., 32.));
    }
    if c.busy
        && ui
            .push_id(("stop-turn", id), |ui| {
                style::icon_button(ui, style::Icon::Stop, "Interromper tarefa", false)
            })
            .inner
            .clicked()
    {
        c.stop_confirm = true;
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    h: &History,
    c: &mut Conversation,
    catalog: &Catalog,
    panel: &Panel<'_>,
    right_gutter: f32,
    action: &mut Option<Action>,
) {
    let id = panel.id;
    let light = !ui.visuals().dark_mode;
    let available = catalog
        .agents
        .iter()
        .any(|a| a.id == h.agent && Adapter::for_agent(a).is_some());
    view::column(ui, right_gutter, |ui| {
        ui.visuals_mut().text_cursor.blink = false;
        // Preserve the position and visibility of the CLI permission controls.
        // The queue is paused until the user explicitly starts it again.
        if let Some(m) = &h.machine {
            let directory = h.file_sync.as_ref().map_or_else(
                || m.directory.clone(),
                |session| {
                    session
                        .directory(m)
                        .unwrap_or_else(|_| "Cópia Git indisponível".into())
                },
            );
            ui.strong(format!("SSH · {} · {}", m.label(), directory));
        } else if c.approvals.is_empty() {
            super::queue::show(ui, c, panel, available, action);
        }
        let focused = ui.memory(|m| m.has_focus(egui::Id::new(("composer", id))));
        let border = if focused {
            style::accent(light)
        } else {
            style::line(light)
        };
        Frame::new()
            .fill(style::surface(light))
            .stroke((1., border))
            .corner_radius(17)
            .inner_margin(egui::Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 5.;
                attachment_chips(ui, &mut c.attachments);
                if let Some(skill) = &c.selected
                    && skill_chip(ui, &skill.name)
                {
                    c.selected = None;
                }
                match &c.compaction {
                    ContextCompaction::Running { .. } => { ui.small("Compactando contexto…"); }
                    ContextCompaction::Finished(Ok(())) => { ui.small("Contexto compactado"); }
                    ContextCompaction::Finished(Err(reason)) => {
                        ui.colored_label(ui.visuals().warn_fg_color, format!("Falha na compactação · {reason}"));
                    }
                    ContextCompaction::Idle => {}
                }
                if let Some(message) = &c.follow_up {
                    ui.small(if message.accepted {
                        "Mensagem recebida pelo agente"
                    } else {
                        "Mensagem encaminhada · aguardando confirmação"
                    });
                } else if !c.approvals.is_empty() {
                    ui.small("Responda ao pedido de permissão antes de enviar uma nova mensagem.");
                } else if c.busy && !c.compacting() {
                    if c.supports_follow_up() {
                        ui.horizontal_wrapped(|ui| {
                            let waiting_for_child = c.claude_waiting_for_child() && c.approvals.is_empty();
                            ui.small(if waiting_for_child {
                                "Envie um recado enquanto o subagente trabalha"
                            } else {
                                "Mensagem durante a execução"
                            });
                            if available && c.family == "claude" && c.can_follow_up() && !waiting_for_child
                                && c.approvals.is_empty() && !c.attachments.importing()
                                && (!c.draft.trim().is_empty() || !c.attachments.files.is_empty())
                                && ui.small_button("Priorizar agora")
                                    .on_hover_text("Pede ao Claude que leia a mensagem agora. O turno pode ser interrompido se o trabalho não puder ir para o segundo plano.")
                                    .clicked()
                            {
                                *action = Some(Action::SendFollowUp(id, true));
                            }
                        });
                    } else {
                        ui.small("Rascunho para o próximo turno");
                    }
                }
                let enter = draft(ui, id, c, panel.focus, available, action);
                let width = ui.available_width();
                let two_buttons = c.busy;
                let stacked = width < if two_buttons { 500. } else { 464. };
                ui.add_space(2.);
                ui.spacing_mut().button_padding = vec2(5., 3.);
                ui.spacing_mut().item_spacing.x = 4.;
                ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                let model_controls = |ui: &mut egui::Ui, c: &mut Conversation, action: &mut Option<Action>| {
                    let remaining = ui.available_width();
                    let meter_width = (remaining * 0.25).clamp(76., 204.);
                    let picker_width = remaining - meter_width - super::meter::CONTEXT_WIDTH
                        - 2. * ui.spacing().item_spacing.x;
                    ui.add_enabled_ui(available && !c.busy, |ui| {
                        pickers(ui, id, h, c, picker_width.max(82.), action)
                    });
                    if super::meter::context_indicator(ui, h, c) {
                        *action = Some(Action::CompactContext(id));
                    }
                    super::meter::button(ui, h, c, panel.ledger);
                };
                ui.horizontal(|ui| {
                    if h.machine.is_none() { tools_menu(ui, id, c, available, action); }
                    let profile = if stacked {
                        (width - if two_buttons { 122. } else { 86. }).clamp(58., 170.)
                    } else {
                        (width * 0.34).min(155.)
                    };
                    if h.machine.is_none() { profile_menu(ui, h, c, catalog, id, profile, action); }
                    else { ui.weak("Somente texto"); }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        send_button(ui, id, h, c, available, enter, action);
                        if !stacked {
                            model_controls(ui, c, action);
                        }
                    });
                });
                if stacked {
                    ui.allocate_ui_with_layout(
                        vec2(width, 30.),
                        Layout::right_to_left(Align::Center),
                        |ui| model_controls(ui, c, action),
                    );
                }
            });
        ui.add_space(12.);
    });
}

pub(super) fn attachment_chips(ui: &mut egui::Ui, draft: &mut files::Draft) {
    if !draft.files.is_empty() {
        use crate::ui::attachment_image;
        let mut remove = None;
        let mut attachments = |ui: &mut egui::Ui| {
            ui.horizontal_wrapped(|ui| {
                let thumbnail_width = ui.available_width().clamp(56., 132.);
                for (index, file) in draft.files.iter().enumerate() {
                    let file = file.attachment();
                    ui.push_id(index, |ui| {
                        if attachment_image::supports(file) {
                            ui.vertical(|ui| {
                                attachment_image::thumbnail(ui, file, vec2(thumbnail_width, 78.));
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [thumbnail_width - 24., 18.],
                                        egui::Label::new(RichText::new(&file.name).small())
                                            .truncate(),
                                    )
                                    .on_hover_text(&file.name);
                                    if ui
                                        .small_button("×")
                                        .on_hover_text(format!("Remover anexo {}", file.name))
                                        .clicked()
                                    {
                                        remove = Some(index);
                                    }
                                });
                            });
                        } else {
                            let label = RichText::new(format!("{}  ×", file.name)).small();
                            if ui
                                .add(egui::Button::new(label).truncate().corner_radius(7))
                                .on_hover_text(format!("Remover anexo {}", file.name))
                                .clicked()
                            {
                                remove = Some(index);
                            }
                        }
                    });
                }
            });
        };
        if draft
            .files
            .iter()
            .any(|file| attachment_image::supports(file.attachment()))
        {
            egui::ScrollArea::vertical()
                .id_salt("anexos-do-rascunho")
                .min_scrolled_height(108.)
                .max_height(112.)
                .auto_shrink([false, true])
                .show(ui, &mut attachments);
        } else {
            attachments(ui);
        }
        if let Some(index) = remove {
            draft.files.remove(index);
        }
    }
    if draft.importing() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.small("Preparando anexos…");
        });
    } else if let Some(error) = &draft.error {
        ui.colored_label(ui.visuals().warn_fg_color, error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_permission_blocks_send_without_discarding_the_draft() {
        assert!(!can_send(true, true, false, true));
        assert!(can_send(true, true, false, false));
        assert!(!can_send(true, true, true, false));
    }

    #[test]
    fn clipboard_shortcut_distinguishes_plain_v_text_paste_and_images() {
        let key = |pressed| egui::Event::Key {
            key: egui::Key::V,
            physical_key: Some(egui::Key::V),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut shortcut = ClipboardShortcut::default();
        assert!(!shortcut.fallback_requested(&[key(true)]));
        assert!(!shortcut.fallback_requested(&[key(false)]));
        assert!(!shortcut.fallback_requested(&[egui::Event::Paste("texto".into())]));
        assert!(!shortcut.fallback_requested(&[key(false)]));
        assert!(shortcut.fallback_requested(&[key(false)]));
    }
}
