//! Project task navigation. Only the user's explicit choice settles a task.
use super::{conversation::Conversation, pane::Action, style};
use crate::{
    chat::activity::State,
    session::{Session, Status},
    workspace::Meta,
};
use eframe::egui::{self, Align2, Color32, FontId, RichText, Stroke, vec2};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum Group {
    Decision,
    Running,
    Open,
    Finished,
}
impl Group {
    pub const ORDER: [Self; 4] = [Self::Decision, Self::Running, Self::Open, Self::Finished];
    pub fn title(self) -> &'static str {
        match self {
            Self::Decision => "Sua decisão",
            Self::Running => "Em execução",
            Self::Open => "Em aberto",
            Self::Finished => "Finalizadas",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Pending {
    Decision,
    Failure,
    Review,
}

#[derive(Clone, Copy)]
pub(super) struct TaskStatus {
    pub group: Group,
    terminal: Option<u64>,
    pub(super) label: &'static str,
    state: State,
    // A live terminal and a completed or failed turn can coexist.
    turn: Option<State>,
    pub(super) failed_terminal: Option<u64>,
}
impl TaskStatus {
    #[cfg(test)]
    pub fn open() -> Self {
        Self::new(Group::Open, "Em aberto", State::Waiting)
    }
    fn new(group: Group, label: &'static str, state: State) -> Self {
        Self {
            group,
            terminal: None,
            label,
            state,
            turn: None,
            failed_terminal: None,
        }
    }
    pub fn observe(
        id: u64,
        meta: &Meta,
        chat: Option<&Conversation>,
        sessions: &HashMap<u64, Session>,
        persistence: &super::persistence::Terminals,
    ) -> Self {
        let mut state = Self::classify(
            meta,
            chat,
            meta.runs(id)
                .filter_map(|(k, _)| sessions.get(&k).map(|s| (k, s.status()))),
        );
        if matches!(state.group, Group::Open | Group::Finished)
            && let Some((&run, _)) = meta
                .persistent
                .iter()
                .find(|(_, key)| persistence.pid(key).is_some())
        {
            state.group = Group::Running;
            state.state = State::Running;
            state.label = "Em execução · terminal desconectado";
            state.terminal = Some(run);
        } else if state.label == "Terminal persistente · desconectado"
            && meta.persistent.values().all(|key| persistence.ended(key))
        {
            state.label = "Terminal persistente encerrado";
            state.state = State::Stopped;
        }
        state
    }
    fn classify(
        meta: &Meta,
        chat: Option<&Conversation>,
        terminals: impl Iterator<Item = (u64, Status)>,
    ) -> Self {
        let turn = meta
            .chat
            .as_ref()
            .map(|h| chat.map_or_else(|| Conversation::saved_status(h), |c| c.status(h)));
        let mut live = None;
        let mut failed = None;
        let mut exited = false;
        for (id, status) in terminals {
            let (label, state) = match status {
                Status::Starting => ("Iniciando terminal", State::Starting),
                Status::Live(_) => ("Terminal ativo", State::Running),
                Status::Stopping => ("Encerrando terminal", State::Stopped),
                Status::Ended(0) => {
                    exited = true;
                    continue;
                }
                Status::Ended(_) | Status::Failed(_) => {
                    failed.get_or_insert(id);
                    continue;
                }
            };
            live.get_or_insert((id, label, state));
        }
        let mut status = match (turn, live) {
            (Some((label, State::Decision)), _) => {
                Self::new(Group::Decision, label, State::Decision)
            }
            (Some((label, state)), _) if chat.is_some_and(|c| c.busy) => {
                Self::new(Group::Running, label, state)
            }
            (Some(_), _) if chat.is_some_and(Conversation::has_active_child) => {
                Self::new(Group::Running, "Subagente ativo", State::Running)
            }
            (_, Some((id, label, state))) => Self {
                terminal: Some(id),
                ..Self::new(Group::Running, label, state)
            },
            _ if meta.finished => Self::new(Group::Finished, "Finalizada por você", State::Done),
            _ if failed.is_some() && !matches!(turn, Some((_, State::Failed))) => Self {
                terminal: failed,
                ..Self::new(Group::Open, "Falha no terminal", State::Failed)
            },
            (Some((label, state)), _) => Self::new(Group::Open, label, state),
            (None, _) if !meta.persistent.is_empty() => Self::new(
                Group::Open,
                "Terminal persistente · desconectado",
                State::Waiting,
            ),
            (None, _) if exited => Self::new(Group::Open, "Terminal encerrado", State::Stopped),
            (None, _) => Self::new(Group::Open, "Sem processo", State::Waiting),
        };
        status.turn = turn.map(|(_, state)| state);
        if status.turn != Some(State::Failed) {
            status.failed_terminal = failed;
        }
        status
    }

    pub(super) fn pending(self, unread: bool) -> Option<Pending> {
        match self.group {
            Group::Decision => Some(Pending::Decision),
            Group::Finished => None,
            _ if self.turn == Some(State::Failed) || self.failed_terminal.is_some() => {
                Some(Pending::Failure)
            }
            _ if unread && self.turn == Some(State::Done) => Some(Pending::Review),
            _ => None,
        }
    }

    pub fn profile(self, id: u64, meta: &Meta) -> &str {
        if let Some(run) = self.terminal
            && let Some((_, agent)) = meta.runs(id).find(|(k, _)| *k == run)
        {
            return &agent.tool;
        }
        meta.chat
            .as_ref()
            .map_or(&meta.active_run(id).1.tool, |h| &h.caption)
    }

    pub(super) fn turn_done(self) -> bool {
        self.turn == Some(State::Done) && self.group != Group::Running
    }

    pub fn finish_action(self) -> Option<bool> {
        match self.group {
            Group::Open => Some(true),
            Group::Finished => Some(false),
            Group::Decision | Group::Running => None,
        }
    }

    pub fn menu(self, ui: &mut egui::Ui, id: u64) -> Option<Action> {
        let finished = self.group == Group::Finished;
        let button = if finished {
            "Reabrir tarefa"
        } else {
            "Finalizar tarefa"
        };
        if ui
            .add_enabled_ui(self.finish_action().is_some(), |ui| {
                let icon = if finished {
                    style::Icon::Restore
                } else {
                    style::Icon::Check
                };
                style::list_row(ui, button, Some(icon), false)
            })
            .inner
            .on_disabled_hover_text("Disponível quando a execução terminar.")
            .on_hover_text(if finished {
                "Voltar para Em aberto."
            } else {
                "Mover para Finalizadas e guardar a conversa."
            })
            .clicked()
        {
            ui.close_menu();
            Some(Action::SetFinished(id, !finished))
        } else {
            None
        }
    }
}

pub(super) fn header(ui: &mut egui::Ui, group: Group, count: usize, reveal: bool) -> bool {
    let key = ui.make_persistent_id(group);
    let collapsed = ui.data(|d| d.get_temp::<bool>(key).unwrap_or(false));
    if reveal && collapsed {
        ui.data_mut(|d| d.insert_temp(key, false));
    }
    let open = reveal || !collapsed;
    let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), 27.), egui::Sense::click());
    res.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::CollapsingHeader,
            count > 0,
            open,
            format!("{} ({count})", group.title()),
        )
    });
    let p = ui.painter();
    let light = !ui.visuals().dark_mode;
    let muted = style::muted(light);
    if res.hovered() && count > 0 {
        p.rect_filled(r, 5., style::surface(light));
    }
    if res.has_focus() {
        p.rect_stroke(r, 5., (1., muted), egui::StrokeKind::Inside);
    }
    let c = r.left_center() + vec2(8., 0.);
    let points = if open {
        [vec2(-3., -1.5), vec2(0., 1.5), vec2(3., -1.5)]
    } else {
        [vec2(-1.5, -3.), vec2(1.5, 0.), vec2(-1.5, 3.)]
    };
    p.add(egui::Shape::line(
        points.map(|v| c + v).to_vec(),
        (1.2, muted),
    ));
    p.text(
        r.left_center() + vec2(20., 0.),
        Align2::LEFT_CENTER,
        group.title(),
        style::title_font(13.),
        muted,
    );
    p.text(
        r.right_center() - vec2(9., 0.),
        Align2::RIGHT_CENTER,
        count,
        FontId::proportional(12.),
        muted,
    );
    if count > 0
        && res
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    {
        ui.data_mut(|d| d.insert_temp(key, open));
        return !open;
    }
    open
}

pub(super) const ROW_HEIGHT: f32 = 43.;

pub(super) fn row(
    ui: &mut egui::Ui,
    title: &str,
    profile: &str,
    status: TaskStatus,
    selected: bool,
    saved: bool,
    unread: bool,
) -> egui::Response {
    let (r, res) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return res;
    }
    let review = status.pending(unread) == Some(Pending::Review);
    let label = if review && status.group != Group::Running {
        "Para revisar"
    } else if saved && status.group == Group::Open && status.state != State::Failed {
        "Histórico salvo"
    } else {
        status.label
    };
    let concurrent_failure =
        status.group == Group::Running && status.pending(false) == Some(Pending::Failure);
    let description = if concurrent_failure {
        format!("Falha · {label} · {profile}")
    } else if review && status.group == Group::Running {
        format!("Para revisar · {label} · {profile}")
    } else {
        format!("{label} · {profile}")
    };
    res.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            selected,
            format!("{title}. {description}"),
        )
    });
    let p = ui.painter_at(r);
    let light = !ui.visuals().dark_mode;
    let muted = style::muted(light);
    if selected || res.hovered() {
        p.rect_filled(
            r,
            7.,
            if selected {
                ui.visuals().selection.bg_fill
            } else {
                style::surface(light)
            },
        );
    }
    if selected {
        p.rect_filled(
            egui::Rect::from_min_max(r.min + vec2(0., 7.), r.left_bottom() + vec2(3., -7.)),
            2.,
            style::accent(light),
        );
    }
    if res.has_focus() {
        p.rect_stroke(r, 7., (2., style::accent(light)), egui::StrokeKind::Inside);
    }
    let center = r.min + vec2(12., 14.);
    match status.group {
        Group::Decision => {
            let stroke = Stroke::new(1.35, ui.visuals().warn_fg_color);
            p.circle_stroke(center, 5.75, stroke);
            for offset in [-1.6, 1.6] {
                p.line_segment(
                    [center + vec2(offset, -2.), center + vec2(offset, 2.)],
                    stroke,
                );
            }
        }
        Group::Running => {
            p.circle_filled(
                center,
                3.5,
                if concurrent_failure {
                    ui.visuals().error_fg_color
                } else if light {
                    Color32::from_rgb(31, 93, 146)
                } else {
                    Color32::from_rgb(138, 188, 232)
                },
            );
        }
        Group::Finished => {
            p.add(egui::Shape::line(
                vec![
                    center + vec2(-4., 0.),
                    center + vec2(-1., 3.),
                    center + vec2(4., -3.),
                ],
                (1.6, muted),
            ));
        }
        Group::Open => {
            p.circle_stroke(
                center,
                3.2,
                Stroke::new(
                    1.25,
                    if status.state == State::Failed {
                        ui.visuals().error_fg_color
                    } else {
                        muted
                    },
                ),
            );
        }
    }
    for (s, size, y, color) in [
        (
            title,
            14.,
            3.,
            if selected {
                style::accent(light)
            } else {
                ui.visuals().text_color()
            },
        ),
        (
            description.as_str(),
            12.,
            23.,
            if status.group == Group::Decision {
                ui.visuals().warn_fg_color
            } else {
                muted
            },
        ),
    ] {
        let galley = egui::WidgetText::from(RichText::new(s).size(size).color(color)).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (r.width() - 30.).max(1.),
            egui::TextStyle::Body,
        );
        p.galley(r.min + vec2(23., y), galley, color);
    }
    res.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{title}\n{description}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Outcome;

    #[test]
    fn only_the_manual_flag_settles_an_idle_task() {
        // A workspace from before the introduction of manual completion.
        let mut task: Meta = serde_json::from_value(serde_json::json!({
            "name": "Auditoria", "agent":"codex", "tool":"Codex CLI",
            "chat":{"agent":"codex","caption":"Codex CLI","outcome":"Completed","messages":[]}
        }))
        .unwrap();
        let group = |m: &Meta| TaskStatus::classify(m, None, std::iter::empty()).group;
        for outcome in [
            Some(Outcome::Completed),
            Some(Outcome::Interrupted),
            Some(Outcome::Failed),
            None,
        ] {
            task.chat.as_mut().unwrap().outcome = outcome;
            assert_eq!(group(&task), Group::Open);
        }
        task.finished = true;
        let restored: Meta = serde_json::from_slice(&serde_json::to_vec(&task).unwrap()).unwrap();
        assert_eq!(group(&restored), Group::Finished);
        let mut busy = Conversation::default();
        busy.busy = true;
        assert_eq!(
            TaskStatus::classify(&restored, Some(&busy), std::iter::empty()).group,
            Group::Running
        );
    }

    #[test]
    fn a_live_terminal_in_any_pane_counts_and_a_process_exit_does_not_settle_the_task() {
        let task = Meta::new(
            "Relatório".into(),
            crate::workspace::AgentRun {
                agent: "local".into(),
                tool: "Terminal".into(),
            },
        );
        let result = |states: Vec<Status>| TaskStatus::classify(&task, None, (1..).zip(states));
        assert_eq!(
            result(vec![Status::Ended(0), Status::Live(12)]).group,
            Group::Running
        );
        assert_eq!(result(vec![Status::Starting]).group, Group::Running);
        assert_eq!(result(vec![Status::Stopping]).group, Group::Running);
        assert_eq!(result(vec![Status::Ended(0)]).group, Group::Open);
        assert_eq!(
            result(vec![Status::Failed("falha".into()), Status::Ended(0)]).state,
            State::Failed
        );
    }

    #[test]
    fn pending_turn_and_terminal_lifecycle_are_independent() {
        let mut task: Meta = serde_json::from_value(serde_json::json!({
            "name": "Teste", "agent":"codex", "tool":"Codex CLI",
            "chat":{"agent":"codex","caption":"Codex CLI","outcome":"Failed","messages":[]}
        }))
        .unwrap();
        let observe = |m: &Meta| TaskStatus::classify(m, None, [(1, Status::Live(3))].into_iter());
        let failure = observe(&task);
        assert_eq!(failure.group, Group::Running);
        assert_eq!(failure.finish_action(), None);
        assert_eq!(failure.pending(false), Some(Pending::Failure));
        task.chat.as_mut().unwrap().outcome = Some(Outcome::Completed);
        assert_eq!(observe(&task).pending(false), None);
        assert_eq!(observe(&task).pending(true), Some(Pending::Review));
        let mixed = TaskStatus::classify(
            &task,
            None,
            [(1, Status::Live(3)), (2, Status::Ended(1))].into_iter(),
        );
        assert_eq!(mixed.pending(true), Some(Pending::Failure));
        assert_eq!(mixed.failed_terminal, Some(2));
        assert_eq!(mixed.finish_action(), None);
        task.finished = true;
        assert_eq!(
            TaskStatus::classify(&task, None, [(1, Status::Ended(1))].into_iter()).pending(true),
            None
        );
    }
}
