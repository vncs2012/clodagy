use super::*;
use crate::team::Receipt;
use crate::team::board::{
    Card, ColumnMode, MAX_CARDS, MAX_DETAILS, MAX_TITLE, Rules, Schedule, Status, Strategy,
};

mod autonomy;
mod filters;
mod import;
mod models;

const STATUSES: [Status; 5] = [
    Status::Todo,
    Status::Doing,
    Status::Blocked,
    Status::Review,
    Status::Done,
];

const BOARD_LANES: [BoardLane; 4] = [
    BoardLane::Todo,
    BoardLane::Doing,
    BoardLane::Decision,
    BoardLane::Done,
];
const DECISION_DROP_HINT: &str = "Solte para bloquear";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoardLane {
    Todo,
    Doing,
    Decision,
    Done,
}

impl BoardLane {
    fn label(self) -> &'static str {
        match self {
            Self::Todo => "A fazer",
            Self::Doing => "Em andamento",
            Self::Decision => "Sua decisão",
            Self::Done => "Concluído",
        }
    }

    fn contains(self, status: Status) -> bool {
        match self {
            Self::Todo => status == Status::Todo,
            Self::Doing => status == Status::Doing,
            Self::Decision => matches!(status, Status::Blocked | Status::Review),
            Self::Done => status == Status::Done,
        }
    }

    fn drop_status(self) -> Status {
        match self {
            Self::Todo => Status::Todo,
            Self::Doing => Status::Doing,
            // Review is reserved for cards that completed validation. A manual
            // drop into this grouped lane records an explicit user block.
            Self::Decision => Status::Blocked,
            Self::Done => Status::Done,
        }
    }
}

fn decision_status_label(status: Status) -> Option<&'static str> {
    match status {
        Status::Blocked => Some("Bloqueado"),
        Status::Review => Some("Revisão"),
        _ => None,
    }
}

#[derive(Clone, Default)]
struct BoardUi {
    dialog: Option<CardDialog>,
    models: Option<models::Dialog>,
    autonomy: Option<autonomy::Dialog>,
    import: Option<import::Dialog>,
    error: Option<String>,
    notice: Option<String>,
    evidence: Option<u64>,
    confirm: Option<column::Request>,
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
    after: String,
    areas: String,
}

impl CardForm {
    fn new(card: Option<&Card>) -> Self {
        Self {
            id: card.map(|card| card.id),
            title: card.map_or_else(String::new, |card| card.title.clone()),
            details: card.map_or_else(String::new, |card| card.details.clone()),
            member: card.and_then(|card| card.member),
            focus_title: true,
            after: card
                .map(|c| {
                    c.rules
                        .after
                        .iter()
                        .map(|id| format!("#{id}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default(),
            areas: card.map(|c| c.rules.areas.clone()).unwrap_or_default(),
        }
    }
}

enum Action {
    Configure(ColumnMode, Schedule),
    Dequeue(u64),
    Focus(u64),
    Models(Option<u64>),
    New,
    Import,
    Edit(u64),
    Delete(u64),
    Move(u64, Status),
    Prepare(u64),
    Open(u64),
    Evidence(u64),
    Integrate(u64),
    Autonomy,
    FlowBatch,
    StopAutonomy,
    DismissAutonomy,
}

enum DialogAction {
    Confirm,
    Close,
}

fn mode_caption(mode: ColumnMode) -> &'static str {
    match mode {
        ColumnMode::Automatic => "Arraste automático · cota",
        ColumnMode::Confirm => "Arraste com confirmação",
        ColumnMode::Manual => "Arraste manual",
    }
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
        let unlocked = blocked.is_none() && !active_batch && room.board.active.is_none();
        let queue = self
            .teams
            .queue
            .get(&id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let preparing = self.teams.preparing.get(&id).map(|p| p.request.card.id);
        let scheduling = native && (room.board.column_running || preparing.is_some());
        let can_add = scheduling && !active_batch && room.board.mode != ColumnMode::Manual;
        let autonomy_blocked = blocked.or(active_batch.then_some("Aguarde o lote atual."));
        let key = egui::Id::new(("room-board", id));
        let mut state = ui.data(|data| data.get_temp::<BoardUi>(key).unwrap_or_default());
        let filter_key = key.with("filters");
        let mut filters = ui.data(|data| {
            data.get_temp::<filters::Filters>(filter_key)
                .unwrap_or_default()
        });
        let mut action = None;
        let can_change_mode = unlocked && queue.is_empty() && preparing.is_none();
        let mut mode = room.board.mode;
        let mut schedule = room.board.schedule;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            ui.label(RichText::new("Quadro").font(style::title_font(20.)));
            ui.weak(format!("{}/{MAX_CARDS}", room.board.cards.len()))
                .on_hover_text("Cartões nesta sala e limite do quadro");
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
                .add_enabled(
                    blocked.is_none() && room.board.cards.len() < MAX_CARDS,
                    style::secondary("Importar issues"),
                )
                .on_disabled_hover_text(blocked.unwrap_or("O quadro atingiu o limite de cartões."))
                .clicked()
            {
                action = Some(Action::Import);
            }
            if !native {
                if ui
                    .add_enabled(
                        autonomy_blocked.is_none(),
                        style::secondary("Lote com validação"),
                    )
                    .on_hover_text("Revisar cartões em A fazer com todas as etapas da equipe, worktrees e receita de validação")
                    .on_disabled_hover_text(autonomy_blocked.unwrap_or_default())
                    .clicked()
                {
                    action = Some(Action::FlowBatch);
                }
                if ui
                    .add_enabled(autonomy_blocked.is_none(), style::secondary("Autonomia"))
                    .on_hover_text("Executar um cartão por vez, com um papel independente para cada um. Confira a prévia antes de iniciar.")
                    .on_disabled_hover_text(autonomy_blocked.unwrap_or_default())
                    .clicked()
                {
                    action = Some(Action::Autonomy);
                }
            }
            if ui
                .selectable_label(
                    filters.expanded,
                    if filters.active() { "Filtros · ativos" } else { "Filtros" },
                )
                .on_hover_text("Buscar cartões, filtrar por responsável e alternar detalhes")
                .clicked()
            {
                filters.expanded = !filters.expanded;
            }
            let popup = ui.make_persistent_id(("board-configuration", id));
            let trigger = ui
                .button(mode_caption(mode))
                .on_hover_text("Modo de arraste, execução por sala e modelos");
            if trigger.clicked() {
                ui.memory_mut(|memory| memory.toggle_popup(popup));
            }
            egui::popup::popup_below_widget(
                ui,
                popup,
                &trigger,
                egui::popup::PopupCloseBehavior::CloseOnClickOutside,
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("board-configuration-scroll", id))
                        .max_height((ui.ctx().screen_rect().height() - 110.).max(125.))
                        .show(ui, |ui| {
                            ui.set_min_width(350.);
                            ui.set_max_width(390.);
                            ui.strong("Ao mover para Em andamento");
                            ui.add_enabled_ui(can_change_mode, |ui| {
                                if ui
                                    .selectable_value(
                                        &mut mode,
                                        ColumnMode::Automatic,
                                        "Automático · inicia a equipe e pode usar cota",
                                    )
                                    .clicked()
                                {
                                    ui.memory_mut(|memory| memory.close_popup());
                                }
                                if ui
                                    .selectable_value(
                                        &mut mode,
                                        ColumnMode::Confirm,
                                        "Com confirmação · revisar antes de iniciar",
                                    )
                                    .clicked()
                                {
                                    ui.memory_mut(|memory| memory.close_popup());
                                }
                                if ui
                                    .selectable_value(
                                        &mut mode,
                                        ColumnMode::Manual,
                                        "Manual · só mudar a coluna",
                                    )
                                    .clicked()
                                {
                                    ui.memory_mut(|memory| memory.close_popup());
                                }
                            })
                            .response
                            .on_disabled_hover_text(
                                "Aguarde a execução, o preparo e a fila antes de mudar o modo.",
                            );
                            ui.weak(match mode {
                                ColumnMode::Automatic => {
                                    "Arrastar para Em andamento envia o cartão à equipe. Cada conversa pode consumir cota."
                                }
                                ColumnMode::Confirm => {
                                    "O quadro mostra a pasta, os papéis e as permissões antes de iniciar."
                                }
                                ColumnMode::Manual => {
                                    "O arraste só muda a coluna. Use Preparar rodada para revisar o pedido."
                                }
                            });

                            if native {
                                ui.separator();
                                ui.strong("Execução por sala");
                                let running =
                                    usize::from(room.board.column_running) + room.parallel.len();
                                ui.weak(format!(
                                    "{} · {running} de {} execuções em uso",
                                    schedule.name(),
                                    schedule.capacity()
                                ));
                                ui.add_enabled_ui(
                                    unlocked && queue.is_empty() && preparing.is_none(),
                                    |ui| {
                                        ui.selectable_value(
                                            &mut schedule.strategy,
                                            Strategy::Smart,
                                            "Inteligente · evitar conflitos",
                                        );
                                        ui.selectable_value(
                                            &mut schedule.strategy,
                                            Strategy::Sequential,
                                            "Sequencial · um por vez",
                                        );
                                        ui.selectable_value(
                                            &mut schedule.strategy,
                                            Strategy::Parallel,
                                            "Paralelo · ignorar áreas em comum",
                                        );
                                        ui.horizontal(|ui| {
                                            ui.label("Limite");
                                            ui.add_enabled_ui(
                                                schedule.strategy != Strategy::Sequential,
                                                |ui| {
                                                    for limit in 1..=3 {
                                                        ui.selectable_value(
                                                            &mut schedule.limit,
                                                            limit,
                                                            limit.to_string(),
                                                        );
                                                    }
                                                },
                                            );
                                        });
                                    },
                                )
                                .response
                                .on_disabled_hover_text(
                                    "Aguarde as execuções, remova os pedidos da fila e tente novamente.",
                                );
                                ui.weak("Dependências exigem conclusão. O modo inteligente verifica áreas, arquivos, issues e títulos em comum. Sem Git, um por vez.");
                                if ui
                                    .add_enabled(
                                        unlocked,
                                        egui::Button::new("Perfil e modelo do orquestrador…")
                                            .small(),
                                    )
                                    .clicked()
                                {
                                    action = Some(Action::Models(None));
                                    ui.memory_mut(|memory| memory.close_popup());
                                }
                                if !queue.is_empty() {
                                    ui.separator();
                                    ui.strong(format!("Fila automática · {}", queue.len()));
                                    ui.weak("Fechar o Clodagy cancela os pedidos em espera.");
                                    for item in queue {
                                        let card = &item.card;
                                        ui.separator();
                                        ui.add(
                                            egui::Label::new(format!(
                                                "#{} · {}",
                                                card.id, card.title
                                            ))
                                            .truncate(),
                                        );
                                        ui.weak(self.waiting_column(index, id, card).unwrap_or_else(
                                            || "Aguarda preparo".into(),
                                        ));
                                        if ui.small_button("Retirar da fila").clicked() {
                                            action = Some(Action::Dequeue(card.id));
                                            ui.memory_mut(|memory| memory.close_popup());
                                        }
                                    }
                                } else {
                                    ui.weak("Fila vazia. O limite vale até fechar o Clodagy.");
                                }
                            } else if ui
                                .add_enabled(
                                    unlocked,
                                    egui::Button::new("Modelos e esforço por papel…").small(),
                                )
                                .clicked()
                            {
                                action = Some(Action::Models(None));
                                ui.memory_mut(|memory| memory.close_popup());
                            }
                        });
                },
            );
            if action.is_none() && (mode != room.board.mode || schedule != room.board.schedule) {
                action = Some(Action::Configure(mode, schedule));
            }
        });
        if let Some(reason) = blocked
            && !scheduling
            && !active_batch
        {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        }
        if state.dialog.is_none()
            && state.autonomy.is_none()
            && state.import.is_none()
            && let Some(error) = &state.error
        {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if let Some(notice) = &state.notice {
            ui.label(notice);
        }
        ui.add_space(6.);
        if let Some(batch) = &batch {
            action = autonomy::show_status(ui, batch).or(action);
            ui.add_space(8.);
        }

        let project = &self.state.projects[index];
        if filters.expanded {
            filters.show(ui, &room.team);
        }

        let visible = filters.visible(room);
        let filtered = filters.active();
        let todo = visible
            .iter()
            .filter(|card| card.status == Status::Todo)
            .count();
        if filtered {
            ui.weak(format!(
                "Exibindo {} de {} cartões · {todo} em A fazer. Os filtros também valem para novos lotes.",
                visible.len(), room.board.cards.len()
            ));
        }
        ui.add_space(5.);
        let view = CardView {
            room_id: id,
            can_add,
            unlocked,
            compact: filters.compact,
        };
        let queued = |card: &Card| queue.iter().position(|r| r.card.id == card.id);
        let shown_status = |card: &Card| {
            if queued(card).is_some() || preparing == Some(card.id) {
                Status::Doing
            } else {
                card.status
            }
        };
        let mut show_card = |ui: &mut Ui, card: &Card| {
            let pending = if preparing == Some(card.id) {
                Some((false, "Preparando…".to_owned()))
            } else {
                queued(card).map(|n| {
                    let reason = self
                        .waiting_column(index, id, card)
                        .unwrap_or_else(|| "Aguarda preparo".into());
                    (true, format!("Fila {} · {reason}", n + 1))
                })
            };
            let run = if room.board.active == Some(card.id) {
                room.run.as_ref()
            } else {
                room.parallel.get(&card.id)
            };
            let task = run
                .and_then(|r| r.steps.iter().find_map(|s| s.owner_task()))
                .or(card.last_task)
                .filter(|task| {
                    project
                        .sessions
                        .get(task)
                        .is_some_and(|meta| meta.parent_task == Some(id) && meta.chat.is_some())
                });
            let integration_task = card.review.as_ref().and_then(|review| {
                review
                    .steps
                    .iter()
                    .filter_map(|step| step.task)
                    .find(|task| {
                        project
                            .sessions
                            .get(task)
                            .and_then(|meta| meta.worktree.as_ref())
                            .is_some_and(|tree| {
                                tree.dir == std::path::Path::new(&review.worktree)
                                    && tree.branch == review.branch
                                    && tree.base_commit.as_deref() == Some(review.base.as_str())
                            })
                    })
            });
            if let Some(change) = view.show(ui, room, card, task, integration_task, pending) {
                action = Some(change);
            }
        };

        if visible.is_empty() {
            if filtered {
                ui.strong("Nenhum cartão corresponde aos filtros.");
            } else {
                ui.strong("Comece com um cartão em A fazer");
                ui.weak("Crie um cartão ou importe issues. Atribua um papel para preparar uma rodada ou use Autonomia para receber sugestões.");
            }
        } else {
            let width = ui.available_width().max(850.);
            if width > ui.available_width() {
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            }
            let height = (ui.available_height() - 46.).max(165.);
            let mut dropped = None;
            egui::ScrollArea::horizontal()
                .id_salt(key.with("columns"))
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.columns(BOARD_LANES.len(), |columns| {
                        for (ui, lane) in columns.iter_mut().zip(BOARD_LANES) {
                            let cards = visible
                                .iter()
                                .copied()
                                .filter(|card| lane.contains(shown_status(card)));
                            let response = ui
                                .with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                    ui.spacing_mut().scroll = egui::style::ScrollStyle::floating();
                                    board_lane(
                                        ui,
                                        lane,
                                        cards,
                                        height,
                                        room.board.mode,
                                        &mut show_card,
                                    )
                                })
                                .inner;
                            let may_drop = unlocked || (can_add && lane == BoardLane::Doing);
                            if may_drop
                                && let Some(drag) = response.dnd_hover_payload::<CardDrag>()
                                && drag.room == id
                                && room.board.active != Some(drag.card)
                                && visible.iter().any(|card| {
                                    card.id == drag.card && !lane.contains(shown_status(card))
                                })
                            {
                                ui.painter().rect_stroke(
                                    response.rect,
                                    10.,
                                    (2., style::accent(!ui.visuals().dark_mode)),
                                    egui::StrokeKind::Inside,
                                );
                                if response.dnd_release_payload::<CardDrag>().is_some() {
                                    dropped = Some(Action::Move(drag.card, lane.drop_status()));
                                }
                            }
                        }
                    });
                });
            action = dropped.or(action);
        }

        action = agent_lane(ui, room).or(action);

        if let Some(action) = action {
            state.error = None;
            state.notice = None;
            match action {
                Action::Configure(mode, schedule) => {
                    let board = &mut self.room_data_mut(index, id).unwrap().board;
                    board.mode = mode;
                    board.schedule = schedule;
                    self.dirty = true;
                }
                Action::Dequeue(card) => self.remove_queued(id, card),
                Action::Focus(card) => {
                    if self.focus_column(id, card) {
                        self.dirty = true;
                    }
                }
                Action::Models(card) => {
                    state.models = models::Dialog::new(room, card);
                }
                Action::New => {
                    let mut form = CardForm::new(None);
                    if native && room.team.steps.len() == 1 {
                        form.member = Some(0);
                    }
                    state.dialog = Some(CardDialog::Edit(form));
                }
                Action::Import => state.import = Some(import::Dialog::default()),
                Action::Edit(card) => {
                    state.dialog = room
                        .board
                        .get(card)
                        .map(|card| CardDialog::Edit(CardForm::new(Some(card))));
                }
                Action::Delete(card) => state.dialog = Some(CardDialog::Delete(card)),
                Action::Move(card, Status::Doing) if room.board.mode != ColumnMode::Manual => {
                    match self.start_column(ui.ctx(), id, card, None) {
                        Ok(confirm) => state.confirm = confirm,
                        Err(error) => state.error = Some(error),
                    }
                }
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
                Action::Evidence(card) => state.evidence = Some(card),
                Action::Integrate(task) => self.open_git_history(task, true, ui.ctx()),
                Action::Autonomy | Action::FlowBatch => {
                    let preview = if matches!(action, Action::FlowBatch) {
                        self.autonomy_flow_preview(id)
                    } else {
                        self.autonomy_preview(id)
                    };
                    match preview
                        .and_then(|preview| autonomy::Dialog::new(preview, &visible, filtered))
                    {
                        Ok(dialog) => state.autonomy = Some(dialog),
                        Err(error) => state.error = Some(error),
                    }
                }
                Action::StopAutonomy => self.stop_autonomy(id),
                Action::DismissAutonomy => self.dismiss_autonomy(id),
            }
        }

        if let Some(dialog) = &mut state.models {
            let (event, grant) = dialog.show(ui.ctx(), id, self, &mut e.picker, unlocked);
            if let Some(folder) = grant {
                self.claude_trusted.insert(folder);
            }
            match event {
                Some(DialogAction::Confirm) => {
                    let room = self.room_data_mut(index, id).unwrap();
                    match room.board.set_models(dialog.card, dialog.choices.clone()) {
                        Ok(()) => self.dirty = true,
                        Err(reason) => state.error = Some(reason),
                    }
                    state.models = None;
                }
                Some(DialogAction::Close) => state.models = None,
                None => {}
            }
        }
        if let Some(request) = &state.confirm {
            match column_confirmation(ui.ctx(), id, request) {
                Some(DialogAction::Confirm) => {
                    if let Err(reason) =
                        self.start_column(ui.ctx(), id, request.card.id, Some(request))
                    {
                        state.error = Some(reason);
                    }
                    state.confirm = None;
                }
                Some(DialogAction::Close) => state.confirm = None,
                None => {}
            }
        }
        if let Some(dialog) = &mut state.dialog {
            let room = self.room_data(index, id).unwrap();
            match card_dialog(ui.ctx(), id, room, dialog, blocked, state.error.as_deref()) {
                Some(DialogAction::Confirm) => {
                    let room = self.room_data_mut(index, id).unwrap();
                    let result = match dialog {
                        CardDialog::Edit(form) => {
                            Rules::parse(&room.board, form.id, &form.after, &form.areas).and_then(
                                |rules| {
                                    let id = match form.id {
                                        Some(id) => {
                                            room.board.update(
                                                &room.team,
                                                id,
                                                &form.title,
                                                &form.details,
                                                form.member,
                                            )?;
                                            id
                                        }
                                        None => room.board.create(
                                            &room.team,
                                            &form.title,
                                            &form.details,
                                            form.member,
                                        )?,
                                    };
                                    room.board
                                        .cards
                                        .iter_mut()
                                        .find(|c| c.id == id)
                                        .unwrap()
                                        .rules = rules;
                                    Ok(())
                                },
                            )
                        }
                        CardDialog::Delete(card) => room.board.remove(*card),
                    };
                    match result {
                        Ok(()) => {
                            self.dirty = true;
                            if matches!(dialog, CardDialog::Edit(form) if form.id.is_none()) {
                                filters.clear();
                            }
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
                Some(autonomy::DialogAction::Start(items, tokens, validation)) => {
                    match self.start_autonomy(
                        ui.ctx(),
                        id,
                        &dialog.preview,
                        items,
                        tokens,
                        validation,
                    ) {
                        Ok(()) => state = BoardUi::default(),
                        Err(error) => state.error = Some(error),
                    }
                }
                Some(autonomy::DialogAction::Close) => state = BoardUi::default(),
                None => {}
            }
        }
        if let Some(dialog) = &mut state.import {
            let room = self.room_data(index, id).unwrap();
            match dialog.show(
                ui.ctx(),
                id,
                &room.board,
                &mut e.fields,
                blocked,
                state.error.as_deref(),
            ) {
                Some(import::Action::Confirm(issues)) => {
                    let room = self.room_data_mut(index, id).unwrap();
                    match room.board.import_issues(&room.team, &issues) {
                        Ok(()) => {
                            self.dirty = true;
                            filters.clear();
                            state = BoardUi {
                                notice: Some(if issues.len() == 1 {
                                    "1 issue importada para A fazer.".into()
                                } else {
                                    format!("{} issues importadas para A fazer.", issues.len())
                                }),
                                ..BoardUi::default()
                            };
                        }
                        Err(error) => state.error = Some(error),
                    }
                }
                Some(import::Action::Close) => state = BoardUi::default(),
                None => {}
            }
        }
        if let Some(card_id) = state.evidence {
            let room = self.room_data(index, id).unwrap();
            if let Some(card) = room.board.get(card_id) {
                match evidence_dialog(ui.ctx(), id, card) {
                    EvidenceAction::Approve => {
                        match self
                            .room_data_mut(index, id)
                            .unwrap()
                            .board
                            .approve_report(card_id)
                        {
                            Ok(()) => self.dirty = true,
                            Err(error) => state.error = Some(error),
                        }
                        state.evidence = None;
                    }
                    EvidenceAction::Close => state.evidence = None,
                    EvidenceAction::Open(task) => {
                        state.evidence = None;
                        self.open_inbox_task(task);
                    }
                    EvidenceAction::Stay => {}
                }
            } else {
                state.evidence = None;
            }
        }
        ui.data_mut(|data| {
            data.insert_temp(filter_key, filters);
            if state.dialog.is_none()
                && state.autonomy.is_none()
                && state.import.is_none()
                && state.error.is_none()
                && state.notice.is_none()
                && state.evidence.is_none()
                && state.confirm.is_none()
                && state.models.is_none()
            {
                data.remove::<BoardUi>(key);
            } else {
                data.insert_temp(key, state);
            }
        });
    }
}

struct CardDrag {
    room: u64,
    card: u64,
}

fn board_lane<'a>(
    ui: &mut Ui,
    lane: BoardLane,
    cards: impl Iterator<Item = &'a Card> + Clone,
    height: f32,
    mode: ColumnMode,
    mut show_card: impl FnMut(&mut Ui, &Card),
) -> egui::Response {
    let light = !ui.visuals().dark_mode;
    let color = match lane {
        BoardLane::Todo => style::muted(light),
        BoardLane::Doing => style::accent(light),
        BoardLane::Decision => ui.visuals().warn_fg_color,
        BoardLane::Done => state_color(ui, State::Done),
    };
    let count = cards.clone().count();
    egui::Frame::new()
        .fill(style::rail(light))
        .inner_margin(8)
        .corner_radius(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(height - 16.);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.;
                let (dot, _) = ui.allocate_exact_size(egui::Vec2::splat(8.), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4., color);
                if lane == BoardLane::Decision {
                    let dragging = egui::DragAndDrop::has_payload_of_type::<CardDrag>(ui.ctx());
                    let title = if dragging {
                        RichText::new(DECISION_DROP_HINT).color(color)
                    } else {
                        RichText::new(lane.label())
                    };
                    ui.label(title.strong()).on_hover_text(
                        "Arraste para bloquear um cartão. As revisões chegam aqui após a validação.",
                    );
                } else {
                    ui.strong(lane.label());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(count.to_string()).color(color).strong());
                });
            });
            ui.add_space(4.);
            if count == 0 {
                let hint = match lane {
                    BoardLane::Todo => "Adicione um cartão para começar",
                    BoardLane::Doing => match mode {
                        ColumnMode::Automatic => "Solte aqui para iniciar",
                        ColumnMode::Confirm => "Solte aqui para confirmar",
                        ColumnMode::Manual => "Sem cartões em andamento",
                    },
                    BoardLane::Decision => "Sem itens que aguardem sua decisão",
                    BoardLane::Done => "Nenhum cartão concluído ainda",
                };
                ui.add(egui::Label::new(RichText::new(hint).small().weak()).wrap());
            } else {
                egui::ScrollArea::vertical()
                    .id_salt(("board-lane", lane.label()))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for card in cards {
                            ui.push_id(card.id, |ui| show_card(ui, card));
                            ui.add_space(4.);
                        }
                    });
            }
        })
        .response
}

fn role_activity<'a>(room: &'a Room, role: &str) -> Option<(&'a Receipt, &'a Card)> {
    let mut matches = Vec::new();
    if let (Some(card_id), Some(run)) = (room.board.active, room.run.as_ref())
        && let (Some(card), Some(receipt)) = (
            room.board.get(card_id),
            run.steps.iter().find(|receipt| receipt.role == role),
        )
    {
        matches.push((receipt, card));
    }
    for (&card_id, run) in &room.parallel {
        if let (Some(card), Some(receipt)) = (
            room.board.get(card_id),
            run.steps.iter().find(|receipt| receipt.role == role),
        ) {
            matches.push((receipt, card));
        }
    }
    matches
        .into_iter()
        .max_by_key(|(receipt, _)| match receipt.state {
            State::Running => 6,
            State::AwaitingApproval | State::AwaitingVerdict => 5,
            State::Failed | State::Interrupted | State::Blocked | State::Rejected => 4,
            State::Waiting => 3,
            State::Done => 1,
            State::Cancelled => 0,
        })
}

fn agent_lane(ui: &mut Ui, room: &Room) -> Option<Action> {
    if room.team.steps.is_empty() {
        return None;
    }
    let mut action = None;
    let live = room.board.active.is_some() || !room.parallel.is_empty();
    ui.add_space(5.);
    ui.horizontal(|ui| {
        ui.strong("Agentes");
        if !live {
            ui.weak("Aguardando rodada");
        }
        ui.separator();
        egui::ScrollArea::horizontal()
            .id_salt("board-agent-activity")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for step in &room.team.steps {
                        if let Some((receipt, card)) = role_activity(room, &step.role) {
                            let color = state_color(ui, receipt.state);
                            let label = format!(
                                "{} · {} · #{} · {}",
                                step.role,
                                receipt.state.label(),
                                card.id,
                                card.title
                            );
                            let response = ui
                                .add_enabled_ui(receipt.owner_task().is_some(), |ui| {
                                    ui.add_sized(
                                        egui::vec2(250., 28.),
                                        egui::Button::new(RichText::new(label).color(color))
                                            .small()
                                            .truncate(),
                                    )
                                })
                                .inner;
                            let executor = if receipt.executor.is_empty() {
                                String::new()
                            } else {
                                format!("\nExecutor · {}", receipt.executor)
                            };
                            if response
                                .on_hover_text(format!(
                                    "{} · {} · #{} · {}{}\nAbrir conversa da etapa",
                                    step.role,
                                    receipt.state.label(),
                                    card.id,
                                    card.title,
                                    executor
                                ))
                                .clicked()
                                && let Some(task) = receipt.owner_task()
                            {
                                action = Some(Action::Open(task));
                            }
                        } else {
                            let label = if live {
                                format!("{} · aguardando", step.role)
                            } else {
                                step.role.clone()
                            };
                            let muted = style::muted(!ui.visuals().dark_mode);
                            let (dot, _) =
                                ui.allocate_exact_size(egui::Vec2::splat(8.), egui::Sense::hover());
                            ui.painter().circle_stroke(dot.center(), 3., (1., muted));
                            ui.label(RichText::new(label).color(muted))
                                .on_hover_text(format!("{} · aguardando uma rodada", step.role));
                            ui.add_space(10.);
                        }
                    }
                });
            });
    });
    action
}

fn card_menu(ui: &mut Ui, card: &Card) -> Option<Action> {
    let mut action = None;
    let popup = ui.make_persistent_id("card-actions");
    let open = ui.memory(|memory| memory.is_popup_open(popup));
    let trigger = style::icon_button(
        ui,
        style::Icon::More,
        "Editar, mover ou excluir cartão",
        open,
    );
    if trigger.clicked() {
        ui.memory_mut(|memory| memory.toggle_popup(popup));
    }
    let side = if ui.ctx().screen_rect().bottom() - trigger.rect.bottom() < 220. {
        egui::AboveOrBelow::Above
    } else {
        egui::AboveOrBelow::Below
    };
    egui::popup::popup_above_or_below_widget(
        ui,
        popup,
        &trigger,
        side,
        egui::popup::PopupCloseBehavior::CloseOnClick,
        |ui| {
            ui.set_min_width(152.);
            if ui
                .add_enabled(card.status != Status::Review, egui::Button::new("Editar"))
                .on_disabled_hover_text("Mova o cartão para A fazer antes de editar.")
                .clicked()
            {
                action = Some(Action::Edit(card.id));
            }
            if !matches!(card.status, Status::Review | Status::Done)
                && ui.button("Modelo do cartão…").clicked()
            {
                action = Some(Action::Models(Some(card.id)));
            }
            ui.separator();
            ui.weak("Mover para");
            for option in STATUSES {
                if !(card.status == Status::Review && option == Status::Done)
                    && option != Status::Review
                    && option != card.status
                    && ui.button(option.label()).clicked()
                {
                    action = Some(Action::Move(card.id, option));
                }
            }
            ui.separator();
            if ui.button("Excluir…").clicked() {
                action = Some(Action::Delete(card.id));
            }
        },
    );
    action
}

struct CardView {
    can_add: bool,
    room_id: u64,
    unlocked: bool,
    compact: bool,
}

impl CardView {
    fn show(
        &self,
        ui: &mut Ui,
        room: &Room,
        card: &Card,
        task: Option<u64>,
        integration_task: Option<u64>,
        pending: Option<(bool, String)>,
    ) -> Option<Action> {
        let owner = card.member.and_then(|i| room.team.steps.get(i));
        let secondary = room.parallel.get(&card.id);
        let run = secondary.or(room.run.as_ref());
        let active = room.board.active == Some(card.id) || secondary.is_some();
        let editable = self.unlocked && !active && pending.is_none();
        let draggable = editable
            || (self.can_add
                && !active
                && pending.is_none()
                && matches!(card.status, Status::Todo | Status::Blocked));
        let accent = style::accent(!ui.visuals().dark_mode);
        let review = if ui.visuals().dark_mode {
            egui::Color32::from_rgb(196, 168, 252)
        } else {
            egui::Color32::from_rgb(103, 65, 158)
        };
        let mut frame = style::settings_card(ui).inner_margin(8).corner_radius(8);
        if active {
            frame = frame.stroke((1.5, accent));
        } else if card.status == Status::Blocked {
            frame = frame.stroke((1., ui.visuals().warn_fg_color));
        } else if card.status == Status::Review {
            frame = frame.stroke((1., review));
        }
        let mut action = None;
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let short = ui.ctx().screen_rect().height() < 500.;
            if short {
                ui.spacing_mut().item_spacing.y = 3.;
            }
            let owner_name = owner.map_or("Sem papel", |step| &step.role);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.label(RichText::new(format!("#{}", card.id)).small().weak());
                if let Some(label) = decision_status_label(card.status) {
                    let color = if card.status == Status::Blocked {
                        ui.visuals().warn_fg_color
                    } else {
                        review
                    };
                    ui.label(RichText::new(label).small().color(color));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if editable {
                        action = card_menu(ui, card);
                    } else if draggable && ui.small_button("Iniciar").clicked() {
                        action = Some(Action::Move(card.id, Status::Doing));
                    }
                    let color = if owner.is_some() {
                        accent
                    } else {
                        style::muted(!ui.visuals().dark_mode)
                    };
                    ui.add(
                        egui::Label::new(RichText::new(owner_name).small().color(color)).truncate(),
                    )
                    .on_hover_text(owner_name);
                });
            });
            if let Some((_, label)) = &pending {
                ui.label(RichText::new(label).small().color(accent));
            }
            if active {
                let status = if room.board.column_running && room.pending {
                    "Preparando…"
                } else if run
                    .is_some_and(|r| r.steps.iter().any(|s| s.state == State::AwaitingApproval))
                {
                    "Liberar no Fluxo"
                } else if run.is_some_and(|r| {
                    r.steps
                        .iter()
                        .any(|s| s.state == State::AwaitingVerdict && !acceptance::checking(s))
                }) {
                    "Parecer manual no Fluxo"
                } else if room.board.column_running
                    && run.is_some_and(|r| r.info.kind == crate::team::history::Kind::Correction)
                {
                    "Em correção"
                } else if run.is_some_and(|r| r.steps.iter().all(|s| s.state == State::Waiting)) {
                    "Aguarda execução"
                } else {
                    "Em execução"
                };
                ui.label(RichText::new(status).small().color(accent));
                if room.board.column_running
                    && !room.pending
                    && let Some(step) =
                        run.and_then(|run| run.steps.iter().find(|s| s.state == State::Running))
                {
                    ui.add(egui::Label::new(RichText::new(&step.role).small()).truncate())
                        .on_hover_text(&step.role);
                }
            }
            let title = |ui: &mut Ui| {
                ui.add(
                    egui::Label::new(RichText::new(&card.title).strong())
                        .wrap()
                        .selectable(false),
                )
            };
            let header = if draggable {
                ui.dnd_drag_source(
                    ui.make_persistent_id("drag-title"),
                    CardDrag {
                        room: self.room_id,
                        card: card.id,
                    },
                    title,
                )
                .response
            } else {
                title(ui)
            };
            header.on_hover_ui(|ui| {
                if !card.details.is_empty() {
                    ui.label(&card.details);
                }
                if !card.rules.areas.is_empty() {
                    ui.weak(format!("Áreas · {}", card.rules.areas));
                }
                if !card.rules.after.is_empty() {
                    ui.weak(format!(
                        "Depende de {}",
                        card.rules
                            .after
                            .iter()
                            .map(|n| format!("#{n}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                if draggable {
                    ui.weak(match room.board.mode {
                        ColumnMode::Automatic => {
                            "Arraste para Em andamento para iniciar a equipe. Pode consumir cota."
                        }
                        ColumnMode::Confirm => "Arraste para Em andamento para revisar o pedido.",
                        ColumnMode::Manual => "Arraste o título para mudar de coluna.",
                    });
                }
            });
            if let Some(source) = &card.source
                && let Some((label, url)) = source.link()
            {
                ui.hyperlink_to(RichText::new(label).small(), &url)
                    .on_hover_text(&url);
                if !self.compact && !source.labels.is_empty() {
                    let labels = source.labels.join(", ");
                    ui.add(egui::Label::new(RichText::new(&labels).small().weak()).truncate())
                        .on_hover_text(labels);
                }
            }
            if !self.compact && !card.details.is_empty() {
                let mut details = egui::text::LayoutJob::simple(
                    card.details.clone(),
                    egui::TextStyle::Small.resolve(ui.style()),
                    style::muted(!ui.visuals().dark_mode),
                    ui.available_width(),
                );
                details.wrap.max_rows = if short { 2 } else { 3 };
                ui.add(egui::Label::new(details).wrap())
                    .on_hover_text(&card.details);
            }
            ui.add_space(2.);
            if let Some((cancel, _)) = pending {
                if cancel && ui.small_button("Retirar da fila").clicked() {
                    action = Some(Action::Dequeue(card.id));
                }
                return;
            }
            if secondary.is_some()
                && ui
                    .small_button("Focar execução")
                    .on_hover_text("Mostrar esta execução nas abas Fluxo e Atividade")
                    .clicked()
            {
                action = Some(Action::Focus(card.id));
            }
            if card.status == Status::Blocked
                && let Some(reason) = &card.flow_failure
            {
                ui.add(
                    egui::Label::new(
                        RichText::new(reason)
                            .small()
                            .color(ui.visuals().warn_fg_color),
                    )
                    .truncate(),
                )
                .on_hover_text(reason);
            }
            if card.report.is_some() && ui.small_button("Ver relatório").clicked() {
                action = Some(Action::Evidence(card.id));
            }
            if card.review.is_some() || card.flow_failure.is_some() {
                let label = if card.review.is_some() {
                    "Ver evidências"
                } else {
                    "Ver bloqueio"
                };
                if ui.small_button(label).clicked() {
                    action = Some(Action::Evidence(card.id));
                }
            }
            if card.status == Status::Review
                && let Some(task) = integration_task
                && ui
                    .add_enabled(
                        self.unlocked,
                        egui::Button::new("Revisar integração").small(),
                    )
                    .clicked()
            {
                action = Some(Action::Integrate(task));
            }
            if !matches!(card.status, Status::Done | Status::Review)
                && !active
                && (owner.is_none() || !room.team.runs_skill() || room.team.steps.len() == 1)
            {
                if owner.is_some() {
                    let prepare = ui.scope(|ui| {
                        let mut button = egui::Button::new("Preparar rodada").small();
                        if short {
                            ui.spacing_mut().button_padding.x = 4.;
                            button = button.min_size(egui::vec2(ui.available_width(), 28.));
                        }
                        ui.add_enabled(editable && room.board.active.is_none(), button)
                    });
                    if prepare
                        .inner
                        .on_hover_text("Revisar uma rodada para este cartão")
                        .on_disabled_hover_text("Aguarde a rodada atual.")
                        .clicked()
                    {
                        action = Some(Action::Prepare(card.id));
                    }
                } else if card.status != Status::Review
                    && ui
                        .add_enabled(editable, egui::Button::new("Atribuir papel").small())
                        .clicked()
                {
                    action = Some(Action::Edit(card.id));
                }
            }
            if active
                && !room.pending
                && let Some(run) = run
            {
                for (step, receipt) in run
                    .plan
                    .iter()
                    .zip(&run.steps)
                    .filter(|(_, r)| r.state == State::Running)
                {
                    let text = models::caption(&step.into());
                    ui.add(egui::Label::new(RichText::new(text).small().color(accent)).truncate())
                        .on_hover_text(format!("{} · {}", step.role, receipt.executor));
                }
            }
            if let Some(task) = task
                && ui.small_button("Abrir conversa").clicked()
            {
                action = Some(Action::Open(task));
            }
        });
        action
    }
}

enum EvidenceAction {
    Approve,
    Stay,
    Close,
    Open(u64),
}

fn evidence_dialog(ctx: &egui::Context, room_id: u64, card: &Card) -> EvidenceAction {
    if card.report.is_none() && card.review.is_none() && card.flow_failure.is_none() {
        return EvidenceAction::Close;
    }
    let mut action = EvidenceAction::Stay;
    let modal = style::modal(ctx, ("board-evidence", room_id, card.id)).show(ctx, |ui| {
        style::dialog_width(ui, 580.);
        let title = if card.report.is_some() {
            "Relatório da equipe"
        } else if card.review.is_some() {
            "Evidências do cartão"
        } else {
            "Motivo do bloqueio"
        };
        ui.label(RichText::new(title).font(style::title_font(20.)));
        ui.strong(&card.title);
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height((ctx.screen_rect().height() - 210.).clamp(100., 500.))
            .show(ui, |ui| {
                if let Some(error) = &card.flow_failure {
                    ui.colored_label(ui.visuals().warn_fg_color, error);
                    ui.separator();
                }
                if let Some(report) = &card.report {
                    ui.label(report);
                }
                let Some(review) = &card.review else { return };
                ui.label(format!("Pasta · {}", review.worktree));
                ui.label(format!("Branch · {}", review.branch));
                ui.label(format!("Base · {}", review.base));
                ui.label(format!("Commit candidato · {}", review.candidate.head));
                ui.label(format!(
                    "Identificação da versão · {}",
                    review.candidate.fingerprint
                ));
                ui.separator();
                for step in &review.steps {
                    ui.strong(format!("{} · {}", step.role, step.state));
                    if let Some(verdict) = &step.verdict {
                        ui.label(format!("Parecer · {verdict}"));
                    }
                    if let Some(validation) = &step.validation {
                        ui.label(format!("Validação · {validation}"));
                    }
                    if let Some(task) = step.task
                        && ui.small_button("Abrir conversa da etapa").clicked()
                    {
                        action = EvidenceAction::Open(task);
                    }
                    ui.separator();
                }
            });
        if card.report.is_some()
            && card.status == Status::Review
            && style::primary(ui, "Aprovar e concluir", true).clicked()
        {
            action = EvidenceAction::Approve;
        }
        if ui.add(style::secondary("Fechar")).clicked() {
            action = EvidenceAction::Close;
        }
    });
    if modal.should_close() {
        EvidenceAction::Close
    } else {
        action
    }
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
    if team.runs_skill() {
        ui.label("Depende de · números de cartões deste quadro");
        ui.add(
            TextEdit::singleline(&mut form.after)
                .desired_width(f32::INFINITY)
                .hint_text("Ex. #1, #3 · aguarda Concluído")
                .char_limit(320),
        );
        ui.label("Áreas · evite trabalho simultâneo no mesmo recurso");
        ui.add(
            TextEdit::singleline(&mut form.areas)
                .desired_width(f32::INFINITY)
                .hint_text("Ex. cadastro, faturamento")
                .char_limit(240),
        );
    }
}

fn column_confirmation(
    ctx: &egui::Context,
    id: u64,
    request: &column::Request,
) -> Option<DialogAction> {
    let mut result = None;
    let modal=style::modal(ctx,("confirm-column",id)).show(ctx,|ui|{
        style::dialog_width(ui,540.);
        ui.label(RichText::new(format!("Iniciar cartão #{}?",request.card.id)).font(style::title_font(20.)));
        egui::ScrollArea::vertical().max_height((ctx.screen_rect().height()-210.).max(120.)).show(ui,|ui|{
            ui.label(request.card.goal());
            ui.separator();
            ui.strong(&request.roles);
            ui.label(request.folder.display());
            ui.weak("Até uma correção automática. Em Git, a equipe usa uma worktree do último commit. Sem Git, trabalha diretamente nesta pasta. Cada conversa pode consumir cota.");
            if request.trust {
                ui.label(claude_trust::DESCRIPTION);
                ui.strong("Esta autorização inclui as worktrees criadas pelo quadro desta sala até fechar o Clodagy.");
            }
        });
        ui.horizontal_wrapped(|ui|{
            if style::primary(ui,if request.trust {"Confiar e iniciar"} else {"Iniciar cartão"},true).clicked(){result=Some(DialogAction::Confirm);}
            if ui.add(style::secondary("Cancelar")).clicked(){result=Some(DialogAction::Close);}
        });
    });
    if modal.should_close() {
        Some(DialogAction::Close)
    } else {
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::Step;

    #[test]
    fn first_card_shows_the_whole_prepare_action_on_short_screens() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        style::install(&ctx);
        let mut room = Room::new(
            Template {
                steps: vec![Step {
                    role: "Triagem".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            "codex".into(),
        );
        room.board
            .create(
                &room.team,
                "Reproduzir a busca",
                "Buscar “ana” deve retornar Ana e ANA.",
                Some(0),
            )
            .unwrap();
        let card = CardView {
            can_add: false,
            room_id: 1,
            unlocked: true,
            compact: false,
        };
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            ctx.set_theme(theme);
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(500., 430.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        // Visible part of the first column below the toolbar and column title.
                        ui.scope(|ui| {
                            ui.set_width(148.);
                            let viewport =
                                egui::Rect::from_min_size(ui.cursor().min, egui::vec2(148., 147.));
                            ui.set_clip_rect(viewport);
                            card.show(ui, &room, &room.board.cards[0], None, None, None);
                        });
                    });
                },
            );
            let (text, clip) = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == "Preparar rodada" => {
                        Some((t, s.clip_rect))
                    }
                    _ => None,
                })
                .expect("prepare action in first visible card");
            assert_eq!(text.galley.rows.len(), 1);
            let button = egui::Rect::from_center_size(
                text.pos + text.galley.size() * 0.5,
                egui::vec2(text.galley.size().x + 8., 28.),
            );
            assert!(clip.contains_rect(button), "{button:?} outside {clip:?}");
        }
    }

    #[test]
    fn board_uses_four_lanes_and_distinguishes_decision_states() {
        assert_eq!(BOARD_LANES.len(), 4);
        assert_eq!(
            BOARD_LANES.map(BoardLane::label),
            ["A fazer", "Em andamento", "Sua decisão", "Concluído",]
        );
        assert!(BoardLane::Decision.contains(Status::Blocked));
        assert!(BoardLane::Decision.contains(Status::Review));
        assert!(!BoardLane::Decision.contains(Status::Doing));
        assert_eq!(BoardLane::Decision.drop_status(), Status::Blocked);
        assert_eq!(BoardLane::Doing.drop_status(), Status::Doing);
        assert_eq!(decision_status_label(Status::Blocked), Some("Bloqueado"));
        assert_eq!(decision_status_label(Status::Review), Some("Revisão"));
        assert_eq!(decision_status_label(Status::Doing), None);
        assert_eq!(DECISION_DROP_HINT, "Solte para bloquear");
    }

    #[test]
    fn automatic_drag_label_always_exposes_quota_risk() {
        assert!(mode_caption(ColumnMode::Automatic).contains("cota"));
        assert!(mode_caption(ColumnMode::Confirm).contains("confirmação"));
        assert!(mode_caption(ColumnMode::Manual).contains("manual"));
    }
}
