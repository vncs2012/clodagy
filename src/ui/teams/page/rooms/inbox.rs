//! Room-scoped navigation. The original review surfaces retain all authorization checks.
use super::*;
use crate::team::board::Status;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetKey {
    Step(DecisionKind),
    Permission(u64),
    Card(u64),
}

pub(super) struct Entry<'a> {
    key: TargetKey,
    kind: &'static str,
    title: &'a str,
    detail: &'a str,
    reason_title: &'static str,
    blocked: usize,
}

fn selected(entries: &[Entry<'_>], saved: Option<TargetKey>) -> Option<TargetKey> {
    saved
        .filter(|key| entries.iter().any(|entry| entry.key == *key))
        .or_else(|| entries.first().map(|entry| entry.key))
}

fn decision_note(key: TargetKey) -> Option<&'static str> {
    match key {
        TargetKey::Step(DecisionKind::Plan) => Some("A rodada aguarda sua revisão para iniciar."),
        TargetKey::Step(DecisionKind::Release(_)) => {
            Some("A etapa aguarda liberação antes de começar.")
        }
        TargetKey::Step(DecisionKind::Verdict(_)) => {
            Some("A etapa terminou e aguarda seu parecer.")
        }
        TargetKey::Permission(_) | TargetKey::Card(_) => None,
    }
}

fn queue_list_height(screen_height: f32, wide: bool, available_height: f32) -> f32 {
    if wide {
        available_height.max(220.)
    } else {
        (screen_height * 0.27).clamp(110., 176.)
    }
}

fn card_reason_title(
    status: Status,
    has_failure: bool,
    has_report: bool,
    has_review: bool,
) -> &'static str {
    if has_failure {
        "Motivo registrado"
    } else if has_report {
        "Resultado da equipe"
    } else if status == Status::Blocked {
        "Motivo do bloqueio"
    } else if has_review {
        "Resumo da entrega"
    } else {
        "Detalhes do cartão"
    }
}

impl App {
    pub(super) fn room_queue(&self, id: u64, room: Option<u64>) -> Vec<Entry<'_>> {
        let mut items = Vec::new();
        let index = self.state.current;
        let project = &self.state.projects[index];
        for d in self.team_decisions_ref().iter().filter(|d| {
            d.project == index && d.parent == id && d.room == room && self.decision_current(d)
        }) {
            items.push(Entry {
                key: TargetKey::Step(d.kind),
                kind: match d.kind {
                    DecisionKind::Plan => "Plano da rodada",
                    DecisionKind::Release(_) => "Liberar etapa",
                    DecisionKind::Verdict(_) => "Avaliar parecer",
                },
                title: &d.role,
                detail: &d.goal,
                reason_title: match d.kind {
                    DecisionKind::Plan => "Objetivo proposto",
                    DecisionKind::Release(_) | DecisionKind::Verdict(_) => "Objetivo da rodada",
                },
                blocked: d.blocked,
            });
        }
        let mut permission = |task, title| {
            if let Some(detail) = self
                .chats
                .get(&task)
                .and_then(|chat| chat.approval_description())
                && !items.iter().any(|e| e.key == TargetKey::Permission(task))
            {
                items.push(Entry {
                    key: TargetKey::Permission(task),
                    kind: "Permissão da CLI",
                    title,
                    detail,
                    reason_title: "Ação solicitada",
                    blocked: 0,
                });
            }
        };
        if room.is_some() {
            permission(id, "Orquestrador");
        }
        if let Some(run) = project.team_view(room).filter(|run| run.parent == id) {
            for step in &run.steps {
                if let Some(task) = step.task {
                    permission(task, step.role.as_str());
                }
            }
        }
        if let Some(room) = room.and_then(|id| self.room_data(index, id)) {
            for card in &room.board.cards {
                if matches!(card.status, Status::Review | Status::Blocked) {
                    items.push(Entry {
                        key: TargetKey::Card(card.id),
                        kind: if card.status == Status::Blocked {
                            "Bloqueio"
                        } else if card.review.is_some() {
                            "Revisão Git"
                        } else {
                            "Revisar entrega"
                        },
                        title: &card.title,
                        detail: card
                            .flow_failure
                            .as_deref()
                            .or(card.report.as_deref())
                            .unwrap_or(&card.details),
                        reason_title: card_reason_title(
                            card.status,
                            card.flow_failure.is_some(),
                            card.report.is_some(),
                            card.review.is_some(),
                        ),
                        blocked: 0,
                    });
                }
            }
        }
        items
    }

    pub(super) fn room_decisions(&mut self, ui: &mut Ui, e: &mut Editor, id: u64) {
        let index = self.state.current;
        let entries = self.room_queue(id, e.room);
        let key = egui::Id::new(("room-decisions", index, id, e.room));
        let Some(mut selection) = selected(&entries, ui.data(|data| data.get_temp(key))) else {
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Tudo em dia");
                ui.label("Planos, permissões, bloqueios e revisões desta sala aparecerão aqui.");
                if ui.button("Ver histórico").clicked() {
                    e.tab = Tab::History;
                }
            });
            return;
        };
        let wide = ui.available_width() >= 675.;
        let list_width = if wide {
            (ui.available_width() * 0.32).clamp(220., 320.)
        } else {
            ui.available_width()
        };
        let mut go = false;
        let mut integrate = None;
        let mut history = false;
        let mut draw = |ui: &mut Ui| {
            ui.vertical(|ui| {
                ui.set_width(list_width);
                style::settings_card(ui).show(ui, |ui| {
                    ui.set_width((list_width - 32.).max(110.));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("Minha fila · {}", entries.len()))
                                .font(style::title_font(18.)),
                        );
                        history = ui.small_button("Histórico").clicked();
                    });
                    ui.add_space(7.);
                    egui::ScrollArea::vertical()
                        .id_salt(key)
                        .max_height(queue_list_height(
                            ui.ctx().screen_rect().height(),
                            wide,
                            ui.available_height(),
                        ))
                        .show(ui, |ui| {
                            for item in &entries {
                                let active = selection == item.key;
                                let accent = style::accent(!ui.visuals().dark_mode);
                                let frame = egui::Frame::new()
                                    .inner_margin(10.)
                                    .corner_radius(8.)
                                    .fill(if active {
                                        accent.gamma_multiply(0.12)
                                    } else {
                                        ui.visuals().faint_bg_color
                                    });
                                let rect = frame
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.colored_label(
                                            if active {
                                                accent
                                            } else {
                                                ui.visuals().warn_fg_color
                                            },
                                            item.kind,
                                        );
                                        ui.add(
                                            egui::Label::new(RichText::new(item.title).strong())
                                                .truncate(),
                                        );
                                        let summary =
                                            decision_note(item.key).unwrap_or(item.detail);
                                        if !summary.is_empty() {
                                            let mut summary = egui::text::LayoutJob::simple(
                                                summary.to_owned(),
                                                egui::FontId::proportional(12.),
                                                style::muted(!ui.visuals().dark_mode),
                                                ui.available_width(),
                                            );
                                            summary.wrap.max_rows = 2;
                                            summary.wrap.break_anywhere = true;
                                            ui.add(egui::Label::new(summary).wrap());
                                        }
                                    })
                                    .response
                                    .rect;
                                if ui
                                    .interact(
                                        rect,
                                        key.with(format!("{:?}", item.key)),
                                        egui::Sense::click(),
                                    )
                                    .on_hover_text(item.title)
                                    .clicked()
                                {
                                    selection = item.key;
                                }
                                ui.add_space(5.);
                            }
                        });
                });
            });
            let Some(item) = entries.iter().find(|entry| entry.key == selection) else {
                return;
            };
            ui.vertical(|ui| {
                style::settings_card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 6.;
                    ui.colored_label(style::accent(!ui.visuals().dark_mode), item.kind);
                    ui.label(RichText::new(item.title).font(style::title_font(22.)));
                    if let Some(note) = decision_note(selection) {
                        let light = !ui.visuals().dark_mode;
                        egui::Frame::new()
                            .fill(ui.visuals().warn_fg_color.gamma_multiply(0.10))
                            .stroke((1., style::line(light)))
                            .inner_margin(10.)
                            .corner_radius(8.)
                            .show(ui, |ui| {
                                ui.colored_label(ui.visuals().warn_fg_color, note);
                            });
                    }
                    if !item.detail.is_empty() {
                        style::eyebrow(ui, item.reason_title);
                        let light = !ui.visuals().dark_mode;
                        let fill = if item.kind == "Bloqueio" {
                            ui.visuals().warn_fg_color.gamma_multiply(0.10)
                        } else {
                            style::accent(light).gamma_multiply(0.08)
                        };
                        egui::Frame::new()
                            .fill(fill)
                            .stroke((1., style::line(light)))
                            .inner_margin(10.)
                            .corner_radius(8.)
                            .show(ui, |ui| {
                                ui.add(egui::Label::new(item.detail).wrap().selectable(true));
                            });
                    }
                    if matches!(
                        selection,
                        TargetKey::Step(DecisionKind::Release(_) | DecisionKind::Verdict(_))
                    ) && item.blocked > 0
                    {
                        let noun = if item.blocked == 1 {
                            "etapa aguarda"
                        } else {
                            "etapas aguardam"
                        };
                        ui.weak(format!("{} {noun} esta decisão.", item.blocked));
                    }
                    ui.add_space(10.);
                    ui.separator();
                    let project = &self.state.projects[index];
                    let caption = match selection {
                        TargetKey::Step(DecisionKind::Plan) => "Revisar plano",
                        TargetKey::Step(DecisionKind::Release(i) | DecisionKind::Verdict(i)) => {
                            if let Some(run) = project.team_view(e.room)
                                && let Some(step) = run.steps.get(i)
                            {
                                ui.strong("Contexto da etapa");
                                ui.colored_label(state_color(ui, step.state), step.state.label());
                                if !step.executor.is_empty() {
                                    ui.label(format!("Executor · {}", step.executor));
                                }
                                if !step.after.is_empty() {
                                    ui.strong("Dependências");
                                    for dep in step.after.iter().filter_map(|&n| run.steps.get(n)) {
                                        ui.colored_label(
                                            state_color(ui, dep.state),
                                            format!("{} · {}", dep.role, dep.state.label()),
                                        );
                                    }
                                }
                                if !run.criteria.is_empty() {
                                    ui.strong("Critérios de aceite");
                                    ui.add(egui::Label::new(&run.criteria).wrap().selectable(true));
                                }
                                if let Some(v) = &step.verdict {
                                    ui.strong(if v.approved {
                                        "Parecer favorável"
                                    } else {
                                        "Parecer desfavorável"
                                    });
                                    ui.label(&v.evidence);
                                }
                                if let Some(v) = &step.validation {
                                    let outcome = match v.code {
                                        Some(0) => "passou · saída 0".to_owned(),
                                        Some(code) => format!("falhou · saída {code}"),
                                        None if v.error.is_some() => "falhou".to_owned(),
                                        None => "sem código de saída".to_owned(),
                                    };
                                    ui.colored_label(
                                        if v.code.is_some_and(|code| code != 0) || v.error.is_some()
                                        {
                                            ui.visuals().warn_fg_color
                                        } else {
                                            style::accent(!ui.visuals().dark_mode)
                                        },
                                        format!("Validação local · {outcome}"),
                                    );
                                    if let Some(error) = &v.error {
                                        ui.add(egui::Label::new(error).wrap().selectable(true));
                                    }
                                }
                            }
                            "Abrir decisão no fluxo"
                        }
                        TargetKey::Permission(_) => "Conferir pedido da CLI",
                        TargetKey::Card(card_id) => {
                            if let Some(room) = self.room_data(index, id)
                                && let Some(card) =
                                    room.board.cards.iter().find(|c| c.id == card_id)
                                && let Some(review) = &card.review
                            {
                                ui.strong(format!("Cartão #{card_id} · Evidências"));
                                ui.monospace(&review.branch);
                                for step in &review.steps {
                                    ui.label(format!("{} · {}", step.role, step.state));
                                    for detail in
                                        [&step.verdict, &step.validation].into_iter().flatten()
                                    {
                                        ui.weak(detail);
                                    }
                                }
                                if card.status == Status::Review
                                    && card.flow_failure.is_none()
                                    && let Some(task) =
                                        review.steps.iter().filter_map(|s| s.task).find(|task| {
                                            project
                                                .sessions
                                                .get(task)
                                                .and_then(|meta| meta.worktree.as_ref())
                                                .is_some_and(|tree| {
                                                    tree.dir == Path::new(&review.worktree)
                                                        && tree.branch == review.branch
                                                        && tree.base_commit.as_deref()
                                                            == Some(review.base.as_str())
                                                })
                                        })
                                {
                                    self.card_preview(ui, task, &mut e.workspace.git_preview);
                                    let enabled = self.team_message_blocked(index, id).is_none()
                                        && room.board.active.is_none()
                                        && !self
                                            .autonomy_status(id)
                                            .is_some_and(|b| b.result.is_none());
                                    ui.weak("Confira as alterações antes de confirmar a integração local.");
                                    ui.horizontal_wrapped(|ui| {
                                        if style::primary(ui, "Revisar integração", enabled).clicked() {
                                            integrate = Some(task);
                                        }
                                        go = ui.add(style::secondary("Abrir quadro")).clicked();
                                    });
                                    return;
                                }
                            }
                            "Abrir quadro"
                        }
                    };
                    ui.add_space(12.);
                    go = if matches!(selection, TargetKey::Card(_)) {
                        ui.add(style::secondary(caption)).clicked()
                    } else {
                        style::primary(ui, caption, true).clicked()
                    };
                });
            });
        };
        if wide {
            ui.horizontal_top(&mut draw);
        } else {
            draw(ui);
        }
        ui.data_mut(|data| data.insert_temp(key, selection));
        if history {
            e.tab = Tab::History;
        }
        if let Some(task) = integrate {
            self.open_git_history(task, true, ui.ctx());
        }
        if go {
            match selection {
                TargetKey::Step(DecisionKind::Plan) => e.tab = Tab::Chat,
                TargetKey::Step(DecisionKind::Release(i) | DecisionKind::Verdict(i)) => {
                    e.focus_step = Some(i);
                    e.tab = Tab::Flow;
                }
                TargetKey::Permission(task) => self.open_inbox_task(task),
                TargetKey::Card(_) => e.tab = Tab::Board,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_follows_identity_and_drops_resolved_requests() {
        let card = TargetKey::Card(7);
        let permission = TargetKey::Permission(7);
        let entries = [permission, card].map(|key| Entry {
            key,
            kind: "",
            title: "",
            detail: "",
            reason_title: "",
            blocked: 0,
        });
        assert_eq!(selected(&entries, Some(card)), Some(card));
        assert_eq!(selected(&entries[..1], Some(card)), Some(permission));
        assert_eq!(selected(&[], Some(permission)), None);
    }

    #[test]
    fn decision_reasons_name_the_action_before_evidence() {
        assert_eq!(
            decision_note(TargetKey::Step(DecisionKind::Plan)),
            Some("A rodada aguarda sua revisão para iniciar.")
        );
        assert_eq!(
            decision_note(TargetKey::Step(DecisionKind::Release(2))),
            Some("A etapa aguarda liberação antes de começar.")
        );
        assert_eq!(
            decision_note(TargetKey::Step(DecisionKind::Verdict(2))),
            Some("A etapa terminou e aguarda seu parecer.")
        );
        assert_eq!(decision_note(TargetKey::Card(7)), None);
    }

    #[test]
    fn queue_keeps_room_for_details_on_short_screens() {
        assert!((queue_list_height(430., false, 300.) - 116.1).abs() < 0.1);
        assert_eq!(queue_list_height(740., false, 300.), 176.);
        assert_eq!(queue_list_height(940., true, 360.), 360.);
    }

    #[test]
    fn card_reason_prefers_a_failure_or_report_before_generic_details() {
        assert_eq!(
            card_reason_title(Status::Blocked, true, true, true),
            "Motivo registrado"
        );
        assert_eq!(
            card_reason_title(Status::Blocked, false, true, false),
            "Resultado da equipe"
        );
        assert_eq!(
            card_reason_title(Status::Review, false, false, true),
            "Resumo da entrega"
        );
        assert_eq!(
            card_reason_title(Status::Blocked, false, false, false),
            "Motivo do bloqueio"
        );
    }
}
