use super::*;
use crate::team::board::{Card, MAX_CARDS, MAX_DETAILS, MAX_TITLE, Status};

mod autonomy;

const STATUSES: [Status; 4] = [Status::Todo, Status::Doing, Status::Blocked, Status::Done];

#[derive(Clone, Default)]
struct BoardUi {
    dialog: Option<CardDialog>,
    autonomy: Option<autonomy::Dialog>,
    error: Option<String>,
}

#[derive(Clone)]
enum CardDialog {
    Edit(CardForm),
    Delete(u64),
}

#[derive(Clone)]
struct CardForm {
    id: Option<u64>,
    title: String,
    details: String,
    member: Option<usize>,
    focus_title: bool,
}

impl CardForm {
    fn new(card: Option<&Card>) -> Self {
        Self {
            id: card.map(|card| card.id),
            title: card.map_or_else(String::new, |card| card.title.clone()),
            details: card.map_or_else(String::new, |card| card.details.clone()),
            member: card.and_then(|card| card.member),
            focus_title: true,
        }
    }
}

enum Action {
    New,
    Edit(u64),
    Delete(u64),
    Move(u64, Status),
    Prepare(u64),
    Open(u64),
    Autonomy,
    StopAutonomy,
    DismissAutonomy,
}

enum DialogAction {
    Confirm,
    Close,
}

impl App {
    pub(super) fn room_board(&mut self, ui: &mut Ui, e: &mut Editor, id: u64) {
        let index = self.state.current;
        let Some(room) = self.room_data(index, id) else {
            return;
        };
        let blocked = self.team_message_blocked(index, id);
        let batch = self.autonomy_status(id);
        let active_batch = batch.as_ref().is_some_and(|batch| batch.result.is_none());
        let native = room.team.runs_skill();
        let autonomy_blocked = blocked
            .or(active_batch.then_some("Aguarde o lote atual."))
            .or(native.then_some("Os cartões da skill precisam de revisão individual."));
        let key = egui::Id::new(("room-board", id));
        let mut state = ui.data(|data| data.get_temp::<BoardUi>(key).unwrap_or_default());
        let mut action = None;
        ui.add_space(9.);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Quadro da sala").font(style::title_font(21.)));
            ui.weak(format!("{} de {MAX_CARDS} cartões", room.board.cards.len()));
            if style::primary(
                ui,
                "+ Novo cartão",
                blocked.is_none() && room.board.cards.len() < MAX_CARDS,
            )
            .on_disabled_hover_text(blocked.unwrap_or("O quadro atingiu o limite de cartões."))
            .clicked()
            {
                action = Some(Action::New);
            }
            if ui
                .add_enabled(autonomy_blocked.is_none(), style::secondary("Autonomia"))
                .on_hover_text("Revisar um lote de cartões a fazer")
                .on_disabled_hover_text(autonomy_blocked.unwrap_or_default())
                .clicked()
            {
                action = Some(Action::Autonomy);
            }
        });
        if native {
            ui.weak("Use Preparar rodada no cartão para revisar o pedido da skill antes de iniciar. Lotes automáticos exigem papéis independentes.");
        }
        if let Some(reason) = blocked
            && !active_batch
        {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        }
        if state.dialog.is_none()
            && state.autonomy.is_none()
            && let Some(error) = &state.error
        {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.add_space(8.);
        if let Some(batch) = &batch {
            action = autonomy::show_status(ui, batch).or(action);
            ui.add_space(8.);
        }

        let project = &self.state.projects[index];
        let mut show_column = |ui: &mut Ui, status| {
            board_column(ui, room, status, |ui, card| {
                let task = card.last_task.filter(|task| {
                    project
                        .sessions
                        .get(task)
                        .is_some_and(|meta| meta.parent_task == Some(id) && meta.chat.is_some())
                });
                if let Some(change) = board_card(ui, room, card, blocked.is_none(), task) {
                    action = Some(change);
                }
            });
        };
        let columns = if ui.available_width() >= 860. {
            4
        } else if ui.available_width() >= 440. {
            2
        } else {
            1
        };
        for row in STATUSES.chunks(columns) {
            if columns == 1 {
                show_column(ui, row[0]);
            } else {
                ui.columns(columns, |uis| {
                    for (ui, &status) in uis.iter_mut().zip(row) {
                        show_column(ui, status);
                    }
                });
            }
            ui.add_space(8.);
        }

        if let Some(action) = action {
            state.error = None;
            match action {
                Action::New => {
                    let mut form = CardForm::new(None);
                    if native && room.team.steps.len() == 1 {
                        form.member = Some(0);
                    }
                    state.dialog = Some(CardDialog::Edit(form));
                }
                Action::Edit(card) => {
                    state.dialog = room
                        .board
                        .get(card)
                        .map(|card| CardDialog::Edit(CardForm::new(Some(card))));
                }
                Action::Delete(card) => state.dialog = Some(CardDialog::Delete(card)),
                Action::Move(card, status) => {
                    let room = self.room_data_mut(index, id).unwrap();
                    match room.board.set_status(card, status) {
                        Ok(()) => self.dirty = true,
                        Err(error) => state.error = Some(error),
                    }
                }
                Action::Prepare(card) => match self.propose_card(id, card) {
                    Ok(()) => {
                        e.tab = Tab::Chat;
                        e.workspace.agent = None;
                        e.error = None;
                    }
                    Err(error) => state.error = Some(error),
                },
                Action::Open(task) => self.open_inbox_task(task),
                Action::Autonomy => match self.autonomy_preview(id) {
                    Ok(preview) => state.autonomy = Some(autonomy::Dialog::new(preview)),
                    Err(error) => state.error = Some(error),
                },
                Action::StopAutonomy => self.stop_autonomy(id),
                Action::DismissAutonomy => self.dismiss_autonomy(id),
            }
        }

        if let Some(dialog) = &mut state.dialog {
            let room = self.room_data(index, id).unwrap();
            match card_dialog(ui.ctx(), id, room, dialog, blocked, state.error.as_deref()) {
                Some(DialogAction::Confirm) => {
                    let room = self.room_data_mut(index, id).unwrap();
                    let result = match dialog {
                        CardDialog::Edit(form) => match form.id {
                            Some(card) => room.board.update(
                                &room.team,
                                card,
                                &form.title,
                                &form.details,
                                form.member,
                            ),
                            None => room
                                .board
                                .create(&room.team, &form.title, &form.details, form.member)
                                .map(|_| ()),
                        },
                        CardDialog::Delete(card) => room.board.remove(*card),
                    };
                    match result {
                        Ok(()) => {
                            self.dirty = true;
                            state = BoardUi::default();
                        }
                        Err(error) => state.error = Some(error),
                    }
                }
                Some(DialogAction::Close) => state = BoardUi::default(),
                None => {}
            }
        }
        if let Some(dialog) = &mut state.autonomy {
            match dialog.show(ui.ctx(), id, autonomy_blocked, state.error.as_deref()) {
                Some(autonomy::DialogAction::Start(items, tokens)) => {
                    match self.start_autonomy(id, &dialog.preview, items, tokens) {
                        Ok(()) => state = BoardUi::default(),
                        Err(error) => state.error = Some(error),
                    }
                }
                Some(autonomy::DialogAction::Close) => state = BoardUi::default(),
                None => {}
            }
        }
        ui.data_mut(|data| {
            if state.dialog.is_none() && state.autonomy.is_none() && state.error.is_none() {
                data.remove::<BoardUi>(key);
            } else {
                data.insert_temp(key, state);
            }
        });
    }
}

fn board_column(
    ui: &mut Ui,
    room: &Room,
    status: Status,
    mut show_card: impl FnMut(&mut Ui, &Card),
) {
    let light = !ui.visuals().dark_mode;
    let color = state_color(
        ui,
        match status {
            Status::Todo => State::Waiting,
            Status::Doing => State::Running,
            Status::Blocked => State::Blocked,
            Status::Done => State::Done,
        },
    );
    let cards = room.board.cards.iter().filter(|card| card.status == status);
    let count = cards.clone().count();
    egui::Frame::new()
        .fill(style::rail(light))
        .inner_margin(8)
        .corner_radius(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::Vec2::splat(7.), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.5, color);
                ui.strong(status.label());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(count.to_string());
                });
            });
            ui.add_space(3.);
            if count == 0 {
                ui.weak("Sem cartões");
            }
            for card in cards {
                ui.push_id(card.id, |ui| show_card(ui, card));
            }
        });
}

fn board_card(
    ui: &mut Ui,
    room: &Room,
    card: &Card,
    unlocked: bool,
    task: Option<u64>,
) -> Option<Action> {
    let owner = card.member.and_then(|i| room.team.steps.get(i));
    let active = room.board.active == Some(card.id);
    let editable = unlocked && !active;
    let mut frame = style::settings_card(ui).inner_margin(8).corner_radius(8);
    if active {
        frame = frame.stroke((1., style::accent(!ui.visuals().dark_mode)));
    }
    let mut action = None;
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(&card.title).strong()).wrap());
        let owner_name = owner.map_or("Sem responsável", |step| &step.role);
        ui.add(egui::Label::new(RichText::new(owner_name).weak()).truncate())
            .on_hover_text(owner_name);
        if !card.details.is_empty() {
            let mut details = egui::text::LayoutJob::simple(
                card.details.clone(),
                egui::TextStyle::Small.resolve(ui.style()),
                ui.visuals().text_color(),
                ui.available_width(),
            );
            details.wrap.max_rows = 3;
            ui.add(egui::Label::new(details).wrap())
                .on_hover_text(&card.details);
        }
        ui.add_space(3.);
        ui.horizontal(|ui| {
            let mut status = card.status;
            ui.add_enabled_ui(editable, |ui| {
                egui::ComboBox::from_id_salt("card-status")
                    .width(ui.available_width())
                    .selected_text(card.status.label())
                    .show_ui(ui, |ui| {
                        for option in STATUSES {
                            ui.selectable_value(&mut status, option, option.label());
                        }
                    })
                    .response
                    .on_hover_text("Mover para outra coluna");
            });
            if status != card.status {
                action = Some(Action::Move(card.id, status));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(editable, egui::Button::new("Editar").small())
                .clicked()
            {
                action = Some(Action::Edit(card.id));
            }
            if ui
                .add_enabled(editable, egui::Button::new("Excluir").small())
                .clicked()
            {
                action = Some(Action::Delete(card.id));
            }
        });
        let can_prepare =
            owner.is_some() && (!room.team.runs_skill() || room.team.steps.len() == 1);
        if can_prepare || task.is_some() {
            ui.horizontal_wrapped(|ui| {
                if can_prepare
                    && ui
                        .add_enabled(
                            editable && room.board.active.is_none() && card.status != Status::Done,
                            egui::Button::new("Preparar rodada").small(),
                        )
                        .on_hover_text("Revisar uma rodada para este cartão")
                        .on_disabled_hover_text(if card.status == Status::Done {
                            "Mova o cartão para outra coluna para reabrir."
                        } else {
                            "Aguarde a rodada atual."
                        })
                        .clicked()
                {
                    action = Some(Action::Prepare(card.id));
                }
                if let Some(task) = task
                    && ui.small_button("Abrir conversa").clicked()
                {
                    action = Some(Action::Open(task));
                }
            });
        }
    });
    action
}

fn card_dialog(
    ctx: &egui::Context,
    room_id: u64,
    room: &Room,
    dialog: &mut CardDialog,
    blocked: Option<&str>,
    error: Option<&str>,
) -> Option<DialogAction> {
    let mut action = None;
    let modal = style::modal(ctx, ("room-board-card", room_id)).show(ctx, |ui| {
        style::dialog_width(ui, 480.);
        let (title, label, editable) = match dialog {
            CardDialog::Edit(form) if form.id.is_none() => (
                "Novo cartão",
                "Criar cartão",
                room.board.cards.len() < MAX_CARDS,
            ),
            CardDialog::Edit(form) => (
                "Editar cartão",
                "Salvar alterações",
                room.board.active != form.id,
            ),
            CardDialog::Delete(id) => (
                "Excluir cartão",
                "Excluir cartão",
                room.board.active != Some(*id),
            ),
        };
        ui.label(RichText::new(title).font(style::title_font(20.)));
        ui.add_space(5.);
        let editable = editable && blocked.is_none();
        let valid = match dialog {
            CardDialog::Edit(form) => {
                ui.add_enabled_ui(editable, |ui| card_fields(ui, &room.team, form));
                !form.title.trim().is_empty()
            }
            CardDialog::Delete(card) => {
                let Some(card) = room.board.get(*card) else {
                    action = Some(DialogAction::Close);
                    return;
                };
                ui.label(format!("Excluir «{}» do quadro?", card.title));
                true
            }
        };
        if let Some(reason) = blocked {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        }
        if let Some(error) = error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            let confirmed = match dialog {
                CardDialog::Delete(_) => ui
                    .add_enabled_ui(editable, |ui| style::destructive(ui, label))
                    .inner
                    .clicked(),
                CardDialog::Edit(_) => style::primary(ui, label, editable && valid).clicked(),
            };
            let cancelled = ui.add(style::secondary("Cancelar")).clicked();
            if confirmed {
                action = Some(DialogAction::Confirm);
            } else if cancelled {
                action = Some(DialogAction::Close);
            }
        });
    });
    if modal.should_close() {
        return Some(DialogAction::Close);
    }
    action
}

fn card_fields(ui: &mut Ui, team: &Template, form: &mut CardForm) {
    let title = ui.label("Título");
    let input = ui
        .add(
            TextEdit::singleline(&mut form.title)
                .desired_width(f32::INFINITY)
                .char_limit(MAX_TITLE),
        )
        .labelled_by(title.id);
    if form.focus_title && ui.is_enabled() {
        input.request_focus();
        form.focus_title = false;
    }
    let details = ui.label("Detalhes");
    egui::ScrollArea::vertical()
        .max_height(126.)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.add(
                TextEdit::multiline(&mut form.details)
                    .desired_width(f32::INFINITY)
                    .desired_rows(4)
                    .char_limit(MAX_DETAILS),
            )
            .labelled_by(details.id);
        });
    let responsible = ui.label("Responsável");
    egui::ComboBox::from_id_salt("board-owner")
        .width(ui.available_width())
        .truncate()
        .selected_text(
            form.member
                .and_then(|i| team.steps.get(i))
                .map_or("Sem responsável", |step| &step.role),
        )
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut form.member, None, "Sem responsável");
            for (index, step) in team.steps.iter().enumerate() {
                ui.selectable_value(&mut form.member, Some(index), &step.role);
            }
        })
        .response
        .labelled_by(responsible.id);
}
