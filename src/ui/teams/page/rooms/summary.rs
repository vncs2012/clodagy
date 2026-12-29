use super::*;
use crate::team::board::Status as CardStatus;

#[derive(Clone, Copy)]
enum Route {
    Conversation,
    Flow(Option<usize>),
    Activity,
    Board,
    Inbox(u64),
    Prepare,
    Member(usize),
}

fn decision_step(run: &Run) -> Option<usize> {
    run.steps.iter().position(|step| {
        step.state == State::AwaitingApproval
            || (step.state == State::AwaitingVerdict && !super::super::acceptance::checking(step))
    })
}

fn step_columns(width: f32, count: usize) -> usize {
    (((width + 10.) / 164.).floor() as usize)
        .min(5)
        .min(count)
        .max(1)
}

fn step_card(
    ui: &mut Ui,
    width: f32,
    index: usize,
    role: &str,
    state: Option<State>,
    profile: &str,
    needs_permission: bool,
) -> bool {
    use egui::{Align2, FontId, Sense, StrokeKind, vec2};
    let light = !ui.visuals().dark_mode;
    let muted = style::muted(light);
    let decision = needs_permission
        || matches!(
            state,
            Some(State::AwaitingApproval | State::AwaitingVerdict)
        );
    let color = if needs_permission {
        ui.visuals().warn_fg_color
    } else {
        state.map_or(muted, |s| state_color(ui, s))
    };
    let status = match state {
        _ if needs_permission => "Sua decisão",
        Some(State::AwaitingApproval) => "A liberar",
        Some(State::AwaitingVerdict) => "Em avaliação",
        Some(State::Blocked) => "Bloqueada",
        Some(s) => s.label(),
        None => profile,
    };
    let full = format!(
        "{:02} · {role} · {}",
        index + 1,
        match state {
            _ if needs_permission => "Revisar pedido de autorização",
            Some(s) => s.label(),
            None => profile,
        }
    );
    let (rect, response) = ui.allocate_exact_size(vec2(width, 99.), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &full)
    });
    let hover = response.hovered() || response.has_focus();
    let fill = style::surface(light);
    let border = if hover {
        style::accent(light)
    } else if decision {
        color
    } else {
        style::line(light)
    };
    let p = ui.painter_at(rect);
    p.rect(
        rect,
        9.,
        if decision {
            fill.lerp_to_gamma(color, 0.075)
        } else {
            fill
        },
        (if response.has_focus() { 2. } else { 1. }, border),
        StrokeKind::Inside,
    );
    let icon = match state {
        _ if needs_permission => style::Icon::Alert,
        Some(State::Done) => style::Icon::Check,
        Some(State::Failed | State::Blocked | State::Interrupted | State::Rejected) => {
            style::Icon::Alert
        }
        Some(State::Running) => style::Icon::Refresh,
        Some(State::Cancelled) => style::Icon::Close,
        None => style::Icon::Agents,
        _ => style::Icon::Clock,
    };
    style::draw_icon(&p, rect.min + vec2(20., 20.), icon, color);
    p.text(
        rect.right_top() + vec2(-12., 20.),
        Align2::RIGHT_CENTER,
        format!("{:02}", index + 1),
        FontId::monospace(12.),
        muted,
    );
    let name = egui::WidgetText::from(RichText::new(role).font(style::title_font(15.)))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (width - 24.).max(1.),
            egui::TextStyle::Button,
        );
    p.galley(rect.min + vec2(12., 39.), name, ui.visuals().text_color());
    let label = egui::WidgetText::from(
        RichText::new(status)
            .font(style::title_font(13.))
            .color(color),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        (width - 24.).max(1.),
        egui::TextStyle::Button,
    );
    p.galley(rect.left_bottom() + vec2(12., -30.), label, color);
    response
        .on_hover_text(full)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

impl App {
    pub(super) fn room_summary(&mut self, ui: &mut Ui, e: &mut Editor, id: u64) {
        let index = self.state.current;
        let project = &self.state.projects[index];
        let room = e
            .room
            .and_then(|room_id| project.sessions.get(&room_id)?.team_chat.as_ref());
        let run = project.team_view(e.room);
        let pending_plan =
            e.room.is_some() && matches!(self.teams.pending.get(&id), Some(Pending::Review(_)));
        let needs_permission = |task: &u64| {
            self.chats
                .get(task)
                .is_some_and(|chat| chat.approval_description().is_some())
        };
        let approval = if e.room.is_some() && needs_permission(&id) {
            Some((id, "Orquestrador"))
        } else {
            run.and_then(|run| {
                run.steps.iter().find_map(|step| {
                    step.task
                        .filter(needs_permission)
                        .map(|task| (task, step.role.as_str()))
                })
            })
        };
        let decision = run.and_then(decision_step);
        let blocked_card = room.and_then(|room| {
            room.board
                .cards
                .iter()
                .find(|card| card.status == CardStatus::Blocked)
        });
        let closed = project
            .sessions
            .get(&id)
            .is_some_and(|meta| meta.team_finished());
        let light = !ui.visuals().dark_mode;
        let accent = style::accent(light);
        let attention = ui.visuals().warn_fg_color;
        let muted = style::muted(light);
        let status = run.map(|run| self.conversation_status(run));
        let (kind, ink, headline, description, caption, destination) = if pending_plan {
            (
                "Sua decisão",
                attention,
                "Conferir a distribuição da rodada".into(),
                "Revise os papéis e as permissões antes de iniciar.",
                "Revisar plano",
                Route::Conversation,
            )
        } else if let Some((task, role)) = approval {
            (
                "Sua decisão",
                attention,
                format!("{role} pediu autorização"),
                "Confira a ação solicitada, a pasta e o alcance da permissão.",
                "Revisar pedido",
                Route::Inbox(task),
            )
        } else if let Some((i, step)) = decision.and_then(|i| Some((i, run?.steps.get(i)?))) {
            let verdict = step.state == State::AwaitingVerdict;
            let action = if verdict {
                "Avaliar a entrega"
            } else {
                "Liberar a etapa"
            };
            (
                "Sua decisão",
                attention,
                format!("{action} de {}?", step.role),
                if verdict {
                    "Confira o resultado antes de dar seu parecer."
                } else {
                    "Confira o objetivo e o que este agente poderá fazer."
                },
                "Revisar etapa",
                Route::Flow(Some(i)),
            )
        } else if let Some(card) = blocked_card {
            (
                "Cartão bloqueado",
                attention,
                format!("#{}  {}", card.id, card.title),
                card.flow_failure
                    .as_deref()
                    .filter(|r| !r.is_empty())
                    .unwrap_or("Confira as dependências e o estado do cartão no quadro."),
                "Abrir quadro",
                Route::Board,
            )
        } else if let Some((label, state)) = status {
            let active = run.is_some_and(Run::active);
            (
                "Rodada",
                state_color(ui, state),
                label.to_owned(),
                if active {
                    "Acompanhe os agentes e as dependências de cada etapa."
                } else {
                    "Confira as operações registradas nesta rodada."
                },
                if active { "Ver fluxo" } else { "Ver atividade" },
                if active {
                    Route::Flow(None)
                } else {
                    Route::Activity
                },
            )
        } else if closed {
            (
                "Sala",
                muted,
                "Equipe finalizada".into(),
                "O histórico continua disponível para consulta.",
                "Ver conversa",
                Route::Conversation,
            )
        } else if room.is_some_and(|r| r.pending) {
            (
                "Planejamento",
                accent,
                "Preparando a distribuição".into(),
                "Acompanhe a resposta do orquestrador na conversa.",
                "Ver conversa",
                Route::Conversation,
            )
        } else {
            (
                "Primeira rodada",
                accent,
                "O que a equipe vai fazer?".into(),
                "Escreva o objetivo na conversa e confira o plano antes de iniciar.",
                "Preparar rodada",
                Route::Prepare,
            )
        };
        let mut route = None;
        ui.add_space(8.);
        if room.is_some()
            && let Some(run) = run
            && !run.goal.is_empty()
        {
            ui.add(egui::Label::new(excerpt(&run.goal, 220)).wrap())
                .on_hover_text(&run.goal);
            ui.add_space(6.);
        }
        let callout = style::settings_card(ui)
            .inner_margin(egui::Margin::symmetric(20, 17))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let wide = ui.available_width() >= 570.;
                let column = ui.available_width() - if wide { 180. } else { 0. };
                let mut action = |ui: &mut Ui| {
                    if style::primary(ui, caption, true).clicked() {
                        route = Some(destination);
                    }
                };
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(column, 0.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(column);
                            ui.label(RichText::new(kind).font(style::title_font(14.)).color(ink));
                            ui.label(
                                RichText::new(excerpt(&headline, 140)).font(style::title_font(20.)),
                            )
                            .on_hover_text(&headline);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(excerpt(description, 200)).color(muted),
                                )
                                .wrap(),
                            )
                            .on_hover_text(description);
                        },
                    );
                    if wide {
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            &mut action,
                        );
                    }
                });
                if !wide {
                    action(ui);
                }
            });
        let stripe = callout.response.rect;
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                stripe.min + egui::vec2(1., 13.),
                stripe.left_bottom() + egui::vec2(4., -13.),
            ),
            2.,
            ink,
        );

        let step_count = run.map_or_else(
            || room.map_or(0, |r| r.team.steps.len()),
            |run| run.steps.len(),
        );
        if step_count > 0 {
            ui.add_space(18.);
            ui.horizontal_wrapped(|ui| {
                let heading = if run.is_some() {
                    "Etapas da rodada"
                } else {
                    "Papéis da equipe"
                };
                ui.label(RichText::new(heading).font(style::title_font(18.)));
                if run.is_some() && ui.link("Ver fluxo").clicked() {
                    route = Some(Route::Flow(None));
                }
            });
            ui.add_space(3.);
            let gap = 10.;
            let columns = step_columns(ui.available_width(), step_count);
            let width = (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;
            for from in (0..step_count).step_by(columns) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for i in from..(from + columns).min(step_count) {
                        let receipt = run.and_then(|r| r.steps.get(i));
                        let step = run
                            .and_then(|r| r.plan.get(i))
                            .or_else(|| room?.team.steps.get(i));
                        let role = step.map_or_else(
                            || receipt.map_or("", |s| s.role.as_str()),
                            |s| s.role.as_str(),
                        );
                        let profile = if receipt.is_none() {
                            step.and_then(|s| self.catalog.agents.iter().find(|a| a.id == s.agent))
                                .map(Agent::caption)
                        } else {
                            None
                        };
                        let request = receipt.and_then(|s| s.task).filter(needs_permission);
                        if step_card(
                            ui,
                            width,
                            i,
                            role,
                            receipt.map(|s| s.state),
                            profile.as_deref().unwrap_or("Perfil indisponível"),
                            request.is_some(),
                        ) {
                            route = Some(if let Some(task) = request {
                                Route::Inbox(task)
                            } else if receipt.is_some() {
                                Route::Flow(Some(i))
                            } else {
                                Route::Member(i)
                            });
                        }
                    }
                });
            }
        }
        if let Some(card) = blocked_card
            && !matches!(destination, Route::Board)
        {
            ui.add_space(12.);
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(attention, "Cartão bloqueado");
                if ui
                    .link(format!("#{}  {}", card.id, excerpt(&card.title, 90)))
                    .on_hover_text(&card.title)
                    .clicked()
                {
                    route = Some(Route::Board);
                }
            });
        }
        if let Some(room) = room {
            ui.add_space(18.);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Últimas mensagens").font(style::title_font(18.)));
                if ui.link("Ver conversa").clicked() {
                    route = Some(Route::Conversation);
                }
            });
            ui.separator();
            if room.posts.is_empty() {
                ui.weak("As mensagens da sala aparecerão aqui.");
            }
            for post in room.posts.iter().rev().take(3) {
                ui.horizontal(|ui| {
                    let name_width = (ui.available_width() * 0.24).min(180.);
                    ui.allocate_ui_with_layout(
                        egui::vec2(name_width, 29.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&post.name).font(style::title_font(14.)),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&post.name);
                        },
                    );
                    ui.add(
                        egui::Label::new(RichText::new(excerpt(&post.text, 180)).color(muted))
                            .truncate(),
                    )
                    .on_hover_text(&post.text);
                });
                ui.separator();
            }
        }
        match route {
            Some(Route::Member(i)) => {
                e.tab = Tab::Chat;
                e.workspace.agent = Some(workspace::Member::Role(i));
                e.workspace.groups_open = false;
                e.error = None;
            }
            Some(Route::Conversation) => {
                e.tab = Tab::Chat;
                e.workspace.agent = None;
            }
            Some(Route::Flow(step)) => {
                e.tab = Tab::Flow;
                e.workspace.agent = None;
                e.focus_step = step;
            }
            Some(Route::Activity) => {
                e.tab = Tab::Activity;
                e.workspace.agent = None;
            }
            Some(Route::Board) => {
                e.tab = Tab::Board;
                e.workspace.agent = None;
            }
            Some(Route::Inbox(task)) => self.open_inbox_task(task),
            Some(Route::Prepare) if e.room.is_some() => self.prepare_room_round(e, id),
            Some(Route::Prepare) => self.new_project_run(e),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{Step, Template};

    #[test]
    fn stage_grid_keeps_five_roles_together_on_a_notebook() {
        assert_eq!(step_columns(1050., 5), 5);
        assert_eq!(step_columns(840., 9), 5);
        assert_eq!(step_columns(435., 5), 2);
        assert_eq!(step_columns(120., 5), 1);
        assert_eq!(step_columns(1150., 3), 3);
    }

    #[test]
    fn summary_finds_only_live_decision_states() {
        let template = Template {
            name: "Equipe".into(),
            steps: vec![Step {
                role: "Implementação".into(),
                instruction: "Implemente".into(),
                agent: "codex".into(),
                requires_approval: true,
                ..Step::default()
            }],
            ..Template::default()
        };
        let mut run = Run::new(1, &template, "Corrigir", false).unwrap();
        assert_eq!(decision_step(&run), None);
        run.steps[0].state = State::AwaitingApproval;
        assert_eq!(decision_step(&run), Some(0));
        run.steps[0].state = State::Done;
        assert_eq!(decision_step(&run), None);
    }
}
