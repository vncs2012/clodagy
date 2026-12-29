//! Project execution overview. Selection never opens or starts a session.
mod activity;
mod decision;
mod graph;
pub(super) mod native;

use super::*;
use crate::{team::Receipt, ui::style::Icon, workspace::Meta};
use egui::{Align, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use std::collections::HashSet;

pub(super) fn preview(ui: &mut Ui, team: &Template, selected: &mut usize) {
    let mut items = team.steps.iter().map(Receipt::from).collect::<Vec<_>>();
    for (s, r) in team.steps.iter().zip(&mut items) {
        r.executor = s
            .model
            .as_ref()
            .map_or_else(|| s.agent.clone(), |m| m.name.clone());
    }
    preview_items(ui, &items, selected, graph::View::Template);
}

pub(super) fn documented_preview(
    ui: &mut Ui,
    stages: &[crate::team::skill::workflow::Stage],
    selected: &mut usize,
) {
    let items: Vec<_> = stages
        .iter()
        .enumerate()
        .map(|(i, stage)| {
            Receipt::from(&Step {
                role: stage.title.clone(),
                agent: "Etapa documentada".into(),
                after: i.checked_sub(1).into_iter().collect(),
                ..Step::default()
            })
        })
        .collect();
    preview_items(ui, &items, selected, graph::View::Documented);
}

fn preview_items(ui: &mut Ui, items: &[Receipt], selected: &mut usize, view: graph::View<'_>) {
    let stages = items
        .iter()
        .map(|item| Stage {
            item,
            task: None,
            decision: false,
        })
        .collect::<Vec<_>>();
    let mut actions = Actions::default();
    graph::show(ui, &stages, *selected, &mut actions, view);
    if let Some(index) = actions.select {
        *selected = index;
    }
}

struct Stage<'a> {
    item: &'a Receipt,
    task: Option<&'a Meta>,
    decision: bool,
}

impl Stage<'_> {
    fn state(&self) -> State {
        self.item.state
    }
    fn label(&self) -> &'static str {
        if self.decision {
            "Sua decisão"
        } else if acceptance::checking(self.item) {
            if self.item.validation.is_some() {
                "Validando"
            } else {
                "Verificando versão"
            }
        } else if self.state() == State::Done && self.item.requires_verdict {
            "Aprovada"
        } else if self.item.pause.is_some() {
            "Em pausa"
        } else if self.state() == State::Blocked {
            "Bloqueada"
        } else {
            self.state().label()
        }
    }
    fn color(&self, ui: &Ui) -> Color32 {
        if self.decision {
            ui.visuals().warn_fg_color
        } else {
            state_color(ui, self.state())
        }
    }
    fn id(&self) -> Option<u64> {
        self.task.and(self.item.task)
    }
}

fn focus(stages: &[Stage<'_>], chosen: Option<usize>) -> usize {
    chosen
        .filter(|&i| i < stages.len())
        .or_else(|| stages.iter().position(|s| s.decision))
        .or_else(|| {
            stages
                .iter()
                .position(|s| s.state() == State::AwaitingApproval)
        })
        .or_else(|| {
            stages
                .iter()
                .position(|s| s.state() == State::AwaitingVerdict && !acceptance::checking(s.item))
        })
        .or_else(|| {
            stages.iter().position(|s| {
                matches!(s.state(), State::Rejected | State::Failed) || s.item.error.is_some()
            })
        })
        .or_else(|| stages.iter().position(|s| acceptance::checking(s.item)))
        .or_else(|| stages.iter().position(|s| s.state() == State::Running))
        .or_else(|| stages.iter().position(|s| s.state() == State::Interrupted))
        .unwrap_or_else(|| stages.len().saturating_sub(1))
}

fn heading(ui: &mut Ui, title: &str, icon: Icon) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(18.), Sense::hover());
    style::draw_icon(
        ui.painter(),
        r.center(),
        icon,
        style::muted(!ui.visuals().dark_mode),
    );
    ui.label(RichText::new(title).font(style::title_font(16.)));
}

fn dot(ui: &Ui, center: Pos2, s: &Stage<'_>) {
    let color = s.color(ui);
    let p = ui.painter();
    p.circle_filled(center, 10., color.gamma_multiply(0.14));
    let stroke = Stroke::new(1.6, color);
    let line = |a, b| {
        p.line_segment([center + a, center + b], stroke);
    };
    match s.state() {
        State::Done => {
            line(vec2(-4., 0.), vec2(-1., 3.));
            line(vec2(-1., 3.), vec2(4.6, -3.));
        }
        State::Rejected | State::Failed | State::Cancelled => {
            line(vec2(-3., -3.), vec2(3., 3.));
            line(vec2(3., -3.), vec2(-3., 3.));
        }
        State::Running if !s.decision => {
            p.circle_filled(center, 4., color);
        }
        State::Running | State::AwaitingApproval | State::AwaitingVerdict => {
            line(vec2(0., -5.), vec2(0., 1.));
            p.circle_filled(center + vec2(0., 4.), 1., color);
        }
        State::Waiting => {
            p.circle_stroke(center, 5., stroke);
            line(vec2(0., -3.), vec2(0., 0.));
            line(vec2(0., 0.), vec2(2., 1.));
        }
        State::Blocked | State::Interrupted => {
            line(vec2(-2., -4.), vec2(-2., 4.));
            line(vec2(2., -4.), vec2(2., 4.));
        }
    }
}

fn text(ui: &Ui, at: Pos2, width: f32, value: &str, font: FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(value.to_owned(), font, color);
    job.wrap.max_width = width.max(1.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    ui.painter()
        .galley(at - vec2(0., galley.size().y * 0.5), galley, color);
}

fn panel(ui: &Ui) -> egui::Frame {
    let light = !ui.visuals().dark_mode;
    egui::Frame::new()
        .fill(style::rail(light))
        .stroke(Stroke::new(1., style::line(light)))
        .corner_radius(11)
}

#[derive(Default)]
struct Actions {
    timeline: Option<timeline::Action>,
    activity: bool,
    open: Option<u64>,
    git_history: Option<(u64, bool)>,
    cancel: bool,
    select: Option<usize>,
    approve: Option<usize>,
    release_error: Option<&'static str>,
    decision: Option<(usize, bool)>,
    can_approve: bool,
    repair: Option<repair::Offer>,
    request_repair: bool,
    limits: bool,
    interrupt: Option<u64>,
    open_subagents: Option<(u64, Option<String>)>,
    transfer_profile: Option<u64>,
}

fn integration_actions(ui: &mut Ui, stages: &[Stage<'_>], actions: &mut Actions) {
    if stages.iter().any(|stage| stage.state() != State::Done) {
        return;
    }
    let mut shown = HashSet::new();
    for stage in stages.iter().filter(|stage| stage.item.combined) {
        if let Some(tree) = &stage.item.checkout
            && let Some(task) = stage.id()
            && stage.task.and_then(|meta| meta.worktree.as_ref()) == Some(tree)
            && shown.insert(&tree.dir)
        {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(style::secondary("Revisar integração"))
                    .on_hover_text(tree.dir.display().to_string())
                    .clicked()
                {
                    actions.git_history = Some((task, true));
                }
                ui.weak(&tree.branch);
            });
        }
    }
}

fn row(ui: &mut Ui, i: usize, s: &Stage<'_>, active: bool, actions: &mut Actions) {
    let width = ui.available_width();
    let light = !ui.visuals().dark_mode;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 64.), Sense::hover());
    let mut select = rect;
    let open = s.id().map(|id| {
        select.max.x -= 42.;
        let r = Rect::from_center_size(rect.right_center() - vec2(21., 0.), Vec2::splat(32.));
        let response = ui
            .interact(r, ui.id().with(("open", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Abrir conversa");
        if response.clicked() {
            actions.open = Some(id);
        }
        (r, response)
    });
    let item = ui
        .interact(select, ui.id().with(("stage", i)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "{}\n{}\n{}",
            s.item.role,
            s.item.executor,
            dependencies(&s.item.after)
        ));
    item.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            active,
            &s.item.role,
        )
    });
    if item.clicked() {
        actions.select = Some(i);
    }
    if item.double_clicked() {
        actions.open = s.id();
    }
    let p = ui.painter();
    if active || item.hovered() || item.has_focus() {
        let fill = if active {
            ui.visuals().selection.bg_fill
        } else {
            style::surface(light)
        };
        p.rect_filled(rect.shrink2(vec2(0., 1.)), 7, fill);
        if active {
            p.rect_filled(
                Rect::from_center_size(rect.left_center() + vec2(1.5, 0.), vec2(3., 32.)),
                2,
                style::accent(light),
            );
        }
    }
    let start = rect.left_center();
    text(
        ui,
        start + vec2(13., 0.),
        23.,
        &format!("{:02}", i + 1),
        FontId::monospace(12.),
        style::muted(light),
    );
    let end = select.right() - 9.;
    let status =
        ui.painter()
            .layout_no_wrap(s.label().to_owned(), FontId::proportional(13.), s.color(ui));
    let x = end - status.size().x;
    dot(ui, pos2(x - 16., rect.center().y), s);
    p.galley(
        pos2(x, rect.center().y - status.size().y / 2.),
        status,
        s.color(ui),
    );
    let name_x = start.x + 43.;
    text(
        ui,
        pos2(name_x, start.y - 11.),
        x - name_x - 33.,
        &s.item.role,
        style::title_font(16.),
        ui.visuals().strong_text_color(),
    );
    let executor = s
        .item
        .executor
        .split("  ·  ")
        .take(2)
        .collect::<Vec<_>>()
        .join("  ·  ");
    text(
        ui,
        pos2(name_x, start.y + 11.),
        x - name_x - 32.,
        &executor,
        FontId::proportional(13.),
        style::muted(light),
    );
    if let Some((r, res)) = open {
        if res.hovered() || res.has_focus() {
            p.rect_filled(r, 6, style::line(light));
        }
        style::draw_icon(
            p,
            r.center(),
            Icon::Chat,
            if active {
                style::accent(light)
            } else {
                style::muted(light)
            },
        );
    }
}

fn details(
    ui: &mut Ui,
    stages: &[Stage<'_>],
    index: usize,
    actions: &mut Actions,
    mut handoff: Option<(&mut Launch, &Run)>,
    current: Option<&crate::ui::conversation::Conversation>,
    trusted: &mut HashSet<Folder>,
) {
    let s = &stages[index];
    let chat = s.task.and_then(|m| m.chat.as_ref());
    panel(ui).inner_margin(16).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            style::eyebrow(ui, &format!("ETAPA {:02}", index + 1));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(s.label()).size(13.).color(s.color(ui)));
            });
        });
        ui.label(RichText::new(&s.item.role).font(style::title_font(21.)));
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            if let Some(h) = chat {
                let family = crate::agents::KNOWN
                    .iter()
                    .find(|(id, _)| h.agent.starts_with(id))
                    .map_or(&*h.agent, |a| a.0);
                style::cli_icon(ui, family, &h.caption);
            }
            ui.label(RichText::new(&s.item.executor).size(13.).weak());
        });
        checkout_label(ui, s.item);
        if s.item.checkpoint.is_some()
            && let Some(task) = s.id()
            && ui.small_button("Ver checkpoint").clicked()
        {
            actions.git_history = Some((task, false));
        }
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            if s.item.after.is_empty() {
                ui.weak(if s.item.requires_approval {
                    "Início após liberação"
                } else {
                    "Início imediato"
                });
            } else {
                ui.weak("Depende de");
                for (n, &i) in s.item.after.iter().enumerate() {
                    if n > 0 {
                        ui.weak("·");
                    }
                    if let Some(dep) = stages.get(i)
                        && ui.link(&dep.item.role).clicked()
                    {
                        actions.select = Some(i);
                    }
                }
            }
        });
        ui.add_space(6.);
        ui.separator();
        ui.add_space(6.);
        // The header already shows the gate. Leave room for its note and action.
        let reviewing = s.state() == State::AwaitingApproval
            && handoff
                .as_ref()
                .is_some_and(|(live, _)| live.room.is_some());
        if s.item.requires_verdict
            && (s.item.verdict.is_some() || s.state() == State::AwaitingVerdict)
        {
            decision::show(
                ui,
                s.item,
                index,
                handoff.as_mut().map(|(live, _)| &mut **live),
                actions,
            );
        } else if !reviewing {
            let assignment = handoff
                .as_ref()
                .filter(|_| s.state() == State::Running && !s.decision)
                .map(|(live, _)| live.team.steps[index].instruction.trim())
                .map(|instruction| {
                    instruction
                        .rsplit_once(crate::team::routing::ASSIGNMENT)
                        .map_or(instruction, |(_, task)| task)
                });
            let answer = chat
                .filter(|h| s.state() == State::Done && h.discarded == 0)
                .and_then(|h| h.messages.get(1))
                .map(|m| m.text.as_str());
            let status = chat.and_then(|h| h.status.as_deref());
            let summary = if let Some(reason) = s.item.error.as_deref() {
                reason
            } else if s.decision {
                "O agente precisa da sua aprovação para continuar."
            } else if s.state() == State::AwaitingApproval {
                "A etapa está pronta para iniciar com sua liberação."
            } else if s.state() == State::Blocked {
                "Uma dependência não terminou com sucesso."
            } else if s.state() == State::Cancelled {
                "A etapa foi cancelada antes de começar."
            } else if s.state() == State::Interrupted {
                "A execução foi interrompida. A etapa não será reenviada automaticamente."
            } else if s.state() == State::Waiting {
                "Aguardando a conclusão das etapas anteriores."
            } else if s.state() == State::Running {
                assignment.unwrap_or("Acompanhe a atividade do agente na conversa.")
            } else if let Some(answer) = answer {
                answer
            } else {
                status.unwrap_or("Nenhuma resposta disponível para esta etapa.")
            };
            style::eyebrow(
                ui,
                if answer.is_some() && !s.decision {
                    "RESPOSTA DA ETAPA"
                } else if assignment.is_some() {
                    "TAREFA ATUAL"
                } else {
                    "SITUAÇÃO"
                },
            );
            ui.add_space(3.);
            egui::ScrollArea::vertical()
                .id_salt(("stage-summary", index, s.id()))
                .max_height(142.)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(excerpt(summary, 1800))
                            .wrap()
                            .selectable(true),
                    );
                });
        }
        if let Some(offer) = &actions.repair {
            actions.request_repair = offer.show(ui);
        }
        if let Some(task) = s.id() {
            activity::inspect(ui, task, s, current, actions);
        }
        if s.state() == State::AwaitingApproval {
            if !reviewing {
                ui.add_space(13.);
            }
            let mut valid = !s.item.combined || s.item.checkout.is_some();
            if let Some((live, run)) = handoff.as_mut()
                && (live.team.skill_path.is_some()
                    || live.room.is_some()
                    || live.correction.is_some())
            {
                ui.label("Contexto só para esta etapa (opcional)");
                ui.add(
                    TextEdit::multiline(&mut live.notes[index])
                        .id_salt(("release-note", run.parent, index))
                        .desired_width(f32::INFINITY)
                        .desired_rows(2)
                        .char_limit(MAX_TEXT)
                        .hint_text("Ex. SHA do candidato, caminho do roteiro ou evidências"),
                );
                if s.item.omit_dependency_results {
                    ui.weak("Revisão independente. O relato do desenvolvedor não será anexado.");
                }
                if live.prompt(run, index).len() > crate::chat::MAX_PROMPT_BYTES {
                    valid = false;
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        "Reduza o contexto. O pedido completo ultrapassa 64 kB.",
                    );
                }
            }
            let mut untrusted = None;
            if s.item.combined
                && let Some(tree) = &s.item.checkout
                && let Some((live, _)) = handoff.as_ref()
                && live.profiles[index].family == "claude"
            {
                match live.step_folder(index) {
                    Ok(folder) if live.step_tree(index) == Some(tree) => {
                        if !trusted.contains(folder) {
                            ui.add(egui::Label::new(claude_trust::DESCRIPTION).wrap());
                            untrusted = Some((folder, tree));
                        }
                    }
                    _ => {
                        valid = false;
                        ui.weak(claude_trust::CHANGED);
                    }
                }
            }
            let label = if untrusted.is_some() {
                "Confiar e liberar etapa"
            } else {
                "Liberar etapa"
            };
            if style::primary(ui, label, actions.can_approve && valid).clicked() {
                if let Some((folder, tree)) = untrusted {
                    if Folder::resolve(&tree.dir).as_ref().ok() != Some(folder) {
                        actions.release_error = Some(claude_trust::CHANGED);
                        return;
                    }
                    trusted.insert(folder.clone());
                }
                actions.approve = Some(index);
            }
        } else if let Some(id) = s.id() {
            ui.add_space(13.);
            if ui
                .add_sized(
                    [ui.available_width(), 34.],
                    style::secondary(if s.decision {
                        "Revisar pedido"
                    } else {
                        "Abrir conversa"
                    }),
                )
                .clicked()
            {
                actions.open = Some(id);
            }
        }
    });
}

pub(super) fn checkout_label(ui: &mut Ui, step: &Receipt) {
    if let Some(tree) = &step.checkout {
        let kind = if step.combined {
            "Worktree conjunta"
        } else if step.checkout_writer {
            "Pasta própria"
        } else {
            "Versão em revisão"
        };
        ui.add(
            egui::Label::new(format!("{kind} · {}", tree.branch))
                .wrap()
                .selectable(true),
        );
        ui.add(
            egui::Label::new(
                RichText::new(tree.dir.display().to_string())
                    .size(12.)
                    .weak(),
            )
            .wrap()
            .selectable(true),
        );
    } else if step.combined && matches!(step.state, State::Waiting | State::AwaitingApproval) {
        ui.weak("Worktree conjunta em preparação");
    }
    if let Some(record) = &step.checkpoint {
        ui.weak("Checkpoint automático salvo")
            .on_hover_text(&record.label);
    } else if step.auto_checkpoint {
        ui.weak(
            if matches!(step.state, State::Waiting | State::AwaitingApproval) {
                "Checkpoint automático antes de iniciar"
            } else {
                "Checkpoint automático indisponível"
            },
        );
    }
}

impl App {
    pub(super) fn team_activity(&mut self, ui: &mut Ui, editor: &mut Editor) {
        self.execution_view(ui, editor, true);
    }
    pub(super) fn room_receipt(&mut self, ui: &mut Ui, editor: &mut Editor) {
        self.execution_view(ui, editor, false);
    }
    fn execution_view(&mut self, ui: &mut Ui, editor: &mut Editor, activity: bool) {
        let project = &self.state.projects[self.state.current];
        let Some(run) = project.team_view(editor.room) else {
            return;
        };
        let stages: Vec<_> = run
            .steps
            .iter()
            .map(|item| Stage {
                item,
                task: item.task.and_then(|id| project.sessions.get(&id)),
                decision: item.state == State::Running
                    && item
                        .task
                        .and_then(|id| self.chats.get(&id))
                        .is_some_and(|c| c.approval_description().is_some()),
            })
            .collect();
        let mut a = Actions {
            activity,
            can_approve: self.teams.live.contains_key(&run.parent) && self.scan.is_none(),
            ..Actions::default()
        };
        let selected = focus(&stages, editor.focus_step);
        a.repair = repair::offer(run, selected, self.state.team_limits);
        let width = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            ui.strong(if activity {
                "Atividade da rodada"
            } else {
                "Fluxo da rodada"
            });
            ui.add(egui::Label::new(excerpt(&run.goal, 130)).wrap())
                .on_hover_text(&run.goal);
            a.limits = ui.small_button("Consumo e limites").clicked();
            if run.steps.iter().any(Receipt::can_cancel)
                && ui.button("Cancelar pendentes").clicked()
            {
                a.cancel = true;
            }
        });
        ui.add_space(10.);
        if a.limits {
            self.teams.efficiency.open_limits(
                self.state.team_limits,
                &run.plan,
                Some((self.state.current, editor.room, run.parent)),
            );
        }
        let limits = self.state.team_limits;
        if limits.concurrent > 0 || limits.tokens > 0 || limits.rounds > 0 {
            let budget = crate::team::limits::Budget::total(run);
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!(
                    "Rodada {} · {}",
                    budget.rounds,
                    budget.usage_label()
                ));
                if limits.concurrent != 0 {
                    ui.weak(format!(
                        "Agentes em execução · {}/{}",
                        acceptance::running_workers(&self.state.projects),
                        limits.concurrent
                    ));
                }
            });
        }
        if run.info.sequential {
            ui.weak("Em sequência · uma etapa por vez na pasta principal");
        }
        integration_actions(ui, &stages, &mut a);
        if let Some(parent) = project.sessions.get(&run.parent) {
            editor
                .overlap
                .show(ui, run, parent.directory(&project.dir), &mut a.select);
        }
        if !run.active()
            && run
                .steps
                .iter()
                .any(|s| matches!(s.state, State::Interrupted | State::Failed))
        {
            let mut resume = false;
            ui.horizontal_wrapped(|ui| {
                if run.info.location.is_empty() {
                    ui.weak("Sem registro da pasta original. Inicie uma nova rodada para habilitar a retomada.");
                } else {
                    let allowed = self.repeat_budget(run,crate::team::history::Kind::Resume);
                    resume = style::primary(ui, "Retomar rodada", self.scan.is_none() && allowed.is_ok()).clicked();
                    if let Err(reason) = allowed {
                        ui.colored_label(ui.visuals().warn_fg_color,format!("{reason} Confira Consumo e limites."));
                    } else if run.steps.iter().any(|s| s.pause.is_some()) {
                        ui.weak("Revise os limites e as etapas interrompidas. Nenhum reenvio é automático.");
                    } else {
                        ui.weak("Revise as etapas interrompidas ou com falha antes de continuar.");
                    }
                }
            });
            if resume {
                match self.prepare_resume(editor.room) {
                    Ok(draft) => {
                        editor.resume = Some(draft);
                        editor.error = None;
                    }
                    Err(error) => self.notice = Some(error),
                }
                ui.ctx().request_repaint();
                return;
            }
            ui.add_space(6.);
        }
        let mut handoff = self.teams.live.get_mut(&run.parent).map(|live| (live, run));
        let current = stages
            .get(selected)
            .and_then(Stage::id)
            .and_then(|id| self.chats.get(&id));
        if !activity
            && let Some(entry) = run
                .plan
                .first()
                .and_then(|step| step.skill_entry.as_deref())
            && let [stage] = stages.as_slice()
        {
            native::show(
                ui,
                run.parent,
                entry,
                stage,
                current,
                &mut editor.workspace.markdown,
                &mut a,
            );
            egui::CollapsingHeader::new("Sessão do orquestrador")
                .id_salt(("native-receipt", run.parent))
                .open((stage.state() == State::AwaitingApproval || stage.decision).then_some(true))
                .show(ui, |ui| {
                    details(
                        ui,
                        &stages,
                        selected,
                        &mut a,
                        handoff.take(),
                        current,
                        &mut self.claude_trusted,
                    );
                });
        } else {
            let narrow = width < 790.;
            let wide_flow = !activity && stages.len() > 1 && width >= 820.;
            if !activity && stages.len() > 1 && !wide_flow {
                if width >= 670. {
                    graph::show(ui, &stages, selected, &mut a, graph::View::Run);
                } else {
                    egui::CollapsingHeader::new("Fluxo de execução")
                        .id_salt(("flow", run.parent))
                        .show(ui, |ui| {
                            graph::show(ui, &stages, selected, &mut a, graph::View::Run)
                        });
                }
                ui.add_space(12.);
            }
            if wide_flow {
                let detail_width = (width * 0.36).clamp(320., 420.);
                let graph_width = (width - detail_width - 16.).max(470.);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.;
                    ui.allocate_ui_with_layout(
                        vec2(graph_width, 0.),
                        egui::Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(graph_width);
                            graph::show(ui, &stages, selected, &mut a, graph::View::Run);
                        },
                    );
                    ui.allocate_ui_with_layout(
                        vec2(detail_width, 0.),
                        egui::Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(detail_width);
                            details(
                                ui,
                                &stages,
                                selected,
                                &mut a,
                                handoff.take(),
                                current,
                                &mut self.claude_trusted,
                            );
                        },
                    );
                });
                egui::CollapsingHeader::new(format!("Todas as etapas · {}", stages.len()))
                    .id_salt(("flow-stage-list", run.parent))
                    .show(ui, |ui| {
                        ui.weak("Selecione uma etapa ou abra sua conversa.");
                        ui.spacing_mut().item_spacing.y = 2.;
                        for (i, stage) in stages.iter().enumerate() {
                            row(ui, i, stage, selected == i, &mut a);
                        }
                    });
            } else {
                let master = if narrow {
                    width
                } else {
                    (width * 0.58).round()
                };
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.;
                    ui.allocate_ui_with_layout(
                        vec2(master, 0.),
                        egui::Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(master);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.;
                                heading(
                                    ui,
                                    if activity { "Agentes" } else { "Etapas" },
                                    Icon::Subagents,
                                );
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    let n =
                                        stages.iter().filter(|s| s.state() == State::Done).count();
                                    ui.label(
                                        RichText::new(format!(
                                            "{n} de {} concluídas",
                                            stages.len()
                                        ))
                                        .size(13.)
                                        .weak(),
                                    );
                                });
                            });
                            ui.add_space(5.);
                            ui.spacing_mut().item_spacing.y = 2.;
                            for (i, s) in stages.iter().enumerate() {
                                row(ui, i, s, selected == i, &mut a);
                                if activity {
                                    activity::latest(
                                        ui,
                                        s,
                                        s.id().and_then(|id| self.chats.get(&id)),
                                    );
                                }
                                if narrow && selected == i {
                                    details(
                                        ui,
                                        &stages,
                                        selected,
                                        &mut a,
                                        handoff.take(),
                                        current,
                                        &mut self.claude_trusted,
                                    );
                                    ui.add_space(6.);
                                }
                            }
                        },
                    );
                    if !narrow && !stages.is_empty() {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.;
                            details(
                                ui,
                                &stages,
                                selected,
                                &mut a,
                                handoff.take(),
                                current,
                                &mut self.claude_trusted,
                            );
                        });
                    }
                });
            }
        }
        ui.add_space(10.);
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(15.), Sense::hover());
            style::draw_icon(
                ui.painter(),
                r.center(),
                Icon::SplitRight,
                style::muted(!ui.visuals().dark_mode),
            );
            let skill = run.plan.iter().find_map(|step| step.skill_entry.as_deref());
            let label = if skill.is_some() {
                "Papéis, encaminhamentos e scripts definidos pelo SKILL.md."
            } else if run.share && run.steps.iter().any(|step| step.omit_dependency_results) {
                "Respostas compartilhadas com dependentes diretos, exceto a revisão independente."
            } else if run.share {
                "Respostas compartilhadas com dependentes diretos."
            } else {
                "Respostas das etapas anteriores não são compartilhadas."
            };
            let response = ui.label(RichText::new(label).size(13.).weak());
            if let Some(path) = skill {
                response.on_hover_text(path.display().to_string());
            }
        });
        if !run.constraints.trim().is_empty() || !run.criteria.trim().is_empty() {
            egui::CollapsingHeader::new("Regras e critérios desta rodada")
                .id_salt(("rules", run.parent))
                .show(ui, |ui| {
                    for (title, text) in [
                        ("Regras e restrições", &run.constraints),
                        ("Critérios de aceite", &run.criteria),
                    ] {
                        if !text.trim().is_empty() {
                            ui.strong(title);
                            ui.label(text);
                        }
                    }
                });
        }
        if let Some(task) = repair::history(ui, run, project) {
            a.open = Some(task);
        }
        let completed = stages.get(selected).and_then(|s| {
            if matches!(
                s.state(),
                State::Running | State::Waiting | State::AwaitingApproval
            ) {
                None
            } else {
                s.id().map(|task| (task, s.item.role.clone()))
            }
        });
        if let Some((task, role)) = completed {
            let team = run.name.clone();
            self.project_lessons(ui, task, &role, &team);
        }
        if a.request_repair
            && let Some(repair::Offer::Start(developer)) = a.repair
        {
            match self.prepare_repair(editor.room, selected, developer) {
                Ok(draft) => {
                    editor.repair = Some(draft);
                    editor.error = None;
                }
                Err(error) => self.notice = Some(error),
            }
            ui.ctx().request_repaint();
        }
        if let Some((i, approved)) = a.decision {
            match self.decide_step(self.state.current, editor.room, i, approved, None) {
                Ok(()) => editor.focus_step = None,
                Err(error) => self.notice = Some(error),
            }
            ui.ctx().request_repaint();
        }
        ui.add_space(16.);
        if let Some(i) = a.select {
            editor.focus_step = Some(i);
            ui.ctx().request_repaint();
        }
        if a.cancel {
            self.state.projects[self.state.current]
                .team_view_mut(editor.room)
                .unwrap()
                .cancel_waiting();
            self.dirty = true;
            ui.ctx().request_repaint();
        }
        if let Some(i) = a.approve
            && self.state.projects[self.state.current]
                .team_view_mut(editor.room)
                .unwrap()
                .approve(i)
        {
            editor.focus_step = None;
            self.dirty = true;
            ui.ctx().request_repaint();
        }
        if let Some(error) = a.release_error {
            self.notice = Some(error.into());
        }
        if let Some(id) = a.interrupt {
            self.act(crate::ui::pane::Action::CancelChat(id), ui.ctx());
        }
        self.team_conversation_actions(&mut a, ui.ctx());
        if let Some((id, integrate)) = a.git_history {
            self.open_git_history(id, integrate, ui.ctx());
        }
    }

    fn team_conversation_actions(&mut self, a: &mut Actions, ctx: &egui::Context) {
        if let Some(action) = a.timeline.take() {
            action.apply(self, ctx);
        }
        if let Some(id) = a.open.take() {
            self.open_inbox_task(id);
        }
        if let Some((id, member)) = a.open_subagents.take() {
            self.open_inbox_task(id);
            self.chats.entry(id).or_default().show_team_children(member);
        }
        if let Some(id) = a.transfer_profile.take() {
            self.open_inbox_task(id);
            self.chats.entry(id).or_default().open_transfer(None);
        }
    }
}
