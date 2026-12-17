//! Pinned tasks render bounded summaries of state the app already holds.
use super::{App, Group, Pending, TaskStatus, attention_color, style};
use crate::{
    chat::{History, activity::Activity},
    team::{Run, State as TeamState, room::Room},
    ui::{
        conversation::Conversation,
        teams::{DecisionKind, TeamDecision},
    },
    workspace::{DashboardMosaic, Meta, MosaicLayout, Project},
};
use eframe::egui::{self, Label, RichText, Ui};

const ROW_HEIGHT: f32 = 34.;
const EXCERPT_LIMIT: usize = 300;

#[derive(Default)]
pub(super) struct Picker {
    slot: usize,
    project: Option<usize>,
    query: String,
    focus: bool,
}

enum Action {
    Choose(usize),
    Unpin(usize),
    OpenTask(u64),
    OpenRoom(usize, u64),
    OpenApproval(u64, u64),
    OpenTeamDecision(TeamDecision),
}

impl App {
    pub(super) fn dashboard_mosaic(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let layout = &mut self.state.dashboard_mosaic.layout;
            self.dirty |= ui
                .selectable_value(layout, MosaicLayout::Two, "2 tarefas")
                .changed();
            self.dirty |= ui
                .selectable_value(layout, MosaicLayout::Four, "4 tarefas")
                .changed();
        });
        ui.add_space(8.);
        let visible = self.state.dashboard_mosaic.visible();
        let columns = if ui.available_width() >= 660. { 2 } else { 1 };
        let mut action = None;
        for (row, pins) in visible.chunks(columns).enumerate() {
            ui.columns(columns, |uis| {
                for (column, (ui, &pin)) in uis.iter_mut().zip(pins).enumerate() {
                    let slot = row * columns + column;
                    if let Some(chosen) = ui
                        .push_id(("mosaic-card", slot), |ui| {
                            style::settings_card(ui)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.set_min_height(140.);
                                    let Some(id) = pin else {
                                        return empty_card(ui, slot, false);
                                    };
                                    let Some((index, project, task)) =
                                        find_task(&self.state.projects, id)
                                    else {
                                        return empty_card(ui, slot, true);
                                    };
                                    self.dashboard_task_card(ui, index, project, id, task, slot)
                                })
                                .inner
                        })
                        .inner
                    {
                        action = Some(chosen);
                    }
                }
            });
            ui.add_space(8.);
        }

        match action {
            Some(Action::Choose(slot)) => {
                self.dashboard.mosaic_picker = Some(Picker {
                    slot,
                    focus: true,
                    ..Default::default()
                });
            }
            Some(Action::Unpin(slot)) => {
                self.dirty |= self.state.dashboard_mosaic.place(slot, None)
            }
            Some(Action::OpenTask(id)) => self.open_inbox_task(id),
            Some(Action::OpenRoom(index, id)) => self.open_dashboard_room(index, id),
            Some(Action::OpenApproval(id, approval)) => {
                self.open_inbox_task(id);
                if !self
                    .chats
                    .get_mut(&id)
                    .is_some_and(|chat| chat.reveal_approval(approval))
                {
                    self.notice = Some("Este pedido já saiu das pendências.".into());
                }
            }
            Some(Action::OpenTeamDecision(decision)) => self.open_team_decision(&decision),
            None => {}
        }

        if let Some(picker) = &mut self.dashboard.mosaic_picker
            && let Some(result) =
                picker.show(ui.ctx(), &self.state.projects, &self.state.dashboard_mosaic)
        {
            if let Some(id) = result {
                self.dirty |= self.state.dashboard_mosaic.place(picker.slot, Some(id));
            }
            self.dashboard.mosaic_picker = None;
        }
    }

    fn dashboard_task_card(
        &self,
        ui: &mut Ui,
        index: usize,
        project: &Project,
        id: u64,
        task: &Meta,
        slot: usize,
    ) -> Option<Action> {
        let chat = self.chats.get(&id);
        let current = TaskStatus::observe(id, task, chat, &self.sessions, &self.persistence);
        let approval = chat.and_then(Conversation::dashboard_approval);
        let room = task.team_chat.as_ref();
        let run = room
            .and_then(|room| room.run.as_ref())
            .or_else(|| project.team_run.as_ref().filter(|run| run.parent == id));
        let team_decisions = self
            .team_decisions_ref()
            .iter()
            .filter(|decision| decision.project == index && includes_task(decision, project, id));
        let needs_decision = approval.is_some() || team_decisions.clone().next().is_some();

        let title = RichText::new(&task.name).font(style::title_font(18.));
        ui.add(Label::new(title).truncate())
            .on_hover_text(&task.name);
        let project_name = project.name();
        let profile =
            room.map_or_else(|| current.profile(id, task), |room| room.team.name.as_str());
        ui.add(Label::new(RichText::new(format!("{project_name} · {profile}")).weak()).truncate())
            .on_hover_text(format!("{}\n{profile}", project.dir.display()));

        let (status, pending, running) = card_status(task, current, room, run, needs_decision);
        let color = if let Some(kind) = pending {
            attention_color(ui, kind)
        } else if running {
            style::accent(!ui.visuals().dark_mode)
        } else {
            ui.visuals().weak_text_color()
        };
        ui.add(Label::new(RichText::new(status).strong().color(color)).truncate())
            .on_hover_text(status);
        ui.add_space(3.);
        ui.separator();

        let active = chat.and_then(|chat| {
            chat.dashboard_activity()
                .rev()
                .find(|event| event.state.active())
        });
        let work = run
            .filter(|run| run.active())
            .map(|run| {
                running_role(run).map_or_else(
                    || snippet(&run.goal, false),
                    |role| format!("Equipe · {role}"),
                )
            })
            .or_else(|| active.map(event_summary))
            .or_else(|| {
                task.chat
                    .as_ref()
                    .filter(|_| chat.is_some_and(|chat| chat.busy))
                    .and_then(last_request)
                    .map(|s| snippet(s, false))
            });
        let recent = self
            .dashboard_recent(id, task, chat, room, active)
            .filter(|(_, text)| Some(text) != work.as_ref());
        let has_work = work.is_some();
        if let Some(work) = work {
            ui.weak("Trabalho atual");
            bounded_text(ui, work, 2);
        }

        let mut action = None;
        if let Some((approval, description)) = approval {
            ui.add_space(3.);
            ui.colored_label(color, RichText::new("Aprovação da CLI").strong());
            bounded_text(ui, snippet(description, false), 2);
            if ui.button("Abrir aprovação").clicked() {
                action = Some(Action::OpenApproval(id, approval));
            }
        }
        for decision in team_decisions {
            let kind = match decision.kind {
                DecisionKind::Plan => "Plano da equipe",
                DecisionKind::Release(_) => "Liberação de etapa",
                DecisionKind::Verdict(_) => "Parecer de revisão",
            };
            let title = if matches!(decision.kind, DecisionKind::Plan) {
                kind.to_owned()
            } else {
                format!("{kind} · {}", decision.role)
            };
            ui.add_space(3.);
            ui.colored_label(color, RichText::new(&title).strong());
            if ui.button("Abrir decisão").on_hover_text(title).clicked() {
                action = Some(Action::OpenTeamDecision(decision.clone()));
            }
        }

        ui.add_space(3.);
        if let Some((label, text)) = recent {
            ui.add(Label::new(RichText::new(&label).weak()).truncate())
                .on_hover_text(label);
            bounded_text(ui, text, 3);
        } else if !has_work {
            ui.weak("Nenhum evento registrado");
        }
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            if ui.add(style::secondary("Abrir tarefa")).clicked() {
                action = Some(if room.is_some() {
                    Action::OpenRoom(index, id)
                } else {
                    Action::OpenTask(id)
                });
            }
            if ui
                .button("Trocar")
                .on_hover_text("Fixar outra tarefa neste espaço")
                .clicked()
            {
                action = Some(Action::Choose(slot));
            }
            if ui
                .button("Desafixar")
                .on_hover_text("Remover tarefa do mosaico")
                .clicked()
            {
                action = Some(Action::Unpin(slot));
            }
        });
        action
    }

    fn dashboard_recent(
        &self,
        id: u64,
        task: &Meta,
        chat: Option<&Conversation>,
        room: Option<&Room>,
        active: Option<&Activity>,
    ) -> Option<(String, String)> {
        if let Some(stream) = chat.and_then(Conversation::dashboard_stream) {
            return Some(("Resposta em andamento".into(), snippet(stream, true)));
        }
        if let Some(event) = chat.and_then(|chat| chat.dashboard_activity().next_back())
            && Some(event) != active
        {
            return Some(("Última atividade".into(), event_summary(event)));
        }
        if let Some(post) = room.and_then(|room| room.posts.back()) {
            return Some((
                format!("Última mensagem · {}", post.name),
                snippet(&post.text, true),
            ));
        }
        if let Some(history) = &task.chat {
            if let Some(status) = history.status.as_deref() {
                return Some(("Último evento".into(), snippet(status, true)));
            }
            if let Some(message) = history.messages.last() {
                return Some((
                    format!("Última mensagem · {}", message.author),
                    if message.text.trim().is_empty() && !message.attachments.is_empty() {
                        "Mensagem com anexo".into()
                    } else {
                        snippet(&message.text, true)
                    },
                ));
            }
            if let Some(result) = history.subagent_results.back() {
                return Some((
                    format!("Relatório · {}", result.name),
                    snippet(&result.summary, true),
                ));
            }
        }
        let (active_run, _) = task.active_run(id);
        self.sessions.get(&active_run).map(|session| {
            (
                "Último evento do terminal".into(),
                snippet(&session.status().label(), false),
            )
        })
    }
}

impl Picker {
    // None keeps the picker open, Some(None) closes it without changing the pin.
    fn show(
        &mut self,
        ctx: &egui::Context,
        projects: &[Project],
        mosaic: &DashboardMosaic,
    ) -> Option<Option<u64>> {
        let mut result = None;
        let Some(&current) = mosaic.visible().get(self.slot) else {
            return Some(None);
        };
        if self.project.is_some_and(|index| index >= projects.len()) {
            self.project = None;
        }
        let modal = style::modal(ctx, "mosaic-picker").show(ctx, |ui| {
            style::dialog_width(ui, 460.);
            ui.label(
                RichText::new(if current.is_some() {
                    "Trocar tarefa fixada"
                } else {
                    "Fixar tarefa"
                })
                .font(style::title_font(22.)),
            );
            ui.add_space(6.);
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .desired_width(ui.available_width())
                    .hint_text("Buscar por tarefa ou projeto"),
            );
            let first = std::mem::take(&mut self.focus);
            if first {
                search.request_focus();
            }
            let width = ui.available_width().min(270.);
            let filter =
                style::project_filter(ui, "mosaic-project", width, projects, &mut self.project);
            let query = self.query.to_lowercase();
            let fields = query.split_whitespace().collect::<Vec<_>>();
            let rows = choices(projects, self.project, &fields);
            if rows.is_empty() {
                ui.add_space(4.);
                ui.weak("Nenhuma tarefa encontrada.");
                ui.add_space(4.);
            } else {
                let mut area = egui::ScrollArea::vertical()
                    .id_salt("mosaic-results")
                    .max_height((ctx.screen_rect().height() - 250.).clamp(80., 350.))
                    .auto_shrink([false, true]);
                if first || search.changed() || filter.changed() {
                    area = area.vertical_scroll_offset(0.);
                }
                area.show_rows(ui, ROW_HEIGHT, rows.len(), |ui, range| {
                    for (id, task, project) in &rows[range] {
                        let text = format!("{}  ·  {}", task.name, project.name());
                        let selected = Some(*id) == current;
                        if ui
                            .add_sized(
                                [ui.available_width(), ROW_HEIGHT],
                                egui::Button::new(text).selected(selected).truncate(),
                            )
                            .on_hover_text(format!("{}\n{}", task.name, project.dir.display()))
                            .clicked()
                        {
                            result = Some(Some(*id));
                        }
                    }
                });
            }

            style::dialog_actions(ui, |ui| {
                if ui.add(style::secondary("Cancelar")).clicked() {
                    result = Some(None);
                }
            });
        });
        result.or_else(|| modal.should_close().then_some(None))
    }
}

fn empty_card(ui: &mut Ui, slot: usize, missing: bool) -> Option<Action> {
    ui.label(
        RichText::new(if missing {
            "Tarefa indisponível"
        } else {
            "Espaço livre"
        })
        .font(style::title_font(18.)),
    );
    if missing {
        ui.add_space(4.);
        ui.weak("A tarefa fixada foi removida do espaço de trabalho.");
    }
    ui.add_space(7.);
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        if ui
            .add(style::secondary(if missing {
                "Trocar tarefa"
            } else {
                "Fixar tarefa"
            }))
            .clicked()
        {
            action = Some(Action::Choose(slot));
        }
        if missing && ui.button("Desafixar").clicked() {
            action = Some(Action::Unpin(slot));
        }
    });
    action
}

fn find_task(projects: &[Project], id: u64) -> Option<(usize, &Project, &Meta)> {
    projects
        .iter()
        .enumerate()
        .find_map(|(index, project)| project.sessions.get(&id).map(|task| (index, project, task)))
}

fn choices<'a>(
    projects: &'a [Project],
    selected: Option<usize>,
    fields: &[&str],
) -> Vec<(u64, &'a Meta, &'a Project)> {
    let mut rows = Vec::new();
    for (index, project) in projects.iter().enumerate() {
        if selected.is_some_and(|selected| selected != index) {
            continue;
        }
        let lower_project = project.name().to_lowercase();
        for (&id, task) in project.sessions.iter().rev() {
            if !fields.is_empty() {
                let lower_task = task.name.to_lowercase();
                if !fields
                    .iter()
                    .all(|word| lower_task.contains(word) || lower_project.contains(word))
                {
                    continue;
                }
            }
            rows.push((id, task, project));
        }
    }
    rows
}

fn includes_task(decision: &TeamDecision, project: &Project, id: u64) -> bool {
    if id == decision.parent {
        return true;
    }
    let (DecisionKind::Release(step) | DecisionKind::Verdict(step)) = decision.kind else {
        return false;
    };
    project
        .team_view(decision.room)
        .filter(|run| run.parent == decision.parent)
        .and_then(|run| run.steps.get(step))
        .and_then(|step| step.task)
        == Some(id)
}

fn running_role(run: &Run) -> Option<&str> {
    run.steps
        .iter()
        .find(|step| step.state == TeamState::Running)
        .map(|step| step.role.as_str())
}

fn last_request(history: &History) -> Option<&str> {
    history
        .messages
        .iter()
        .rev()
        .take(6)
        .find(|message| message.author == "Você")
        .map(|message| message.text.as_str())
        .filter(|text| !text.trim().is_empty())
}

fn card_status(
    task: &Meta,
    status: TaskStatus,
    room: Option<&Room>,
    run: Option<&Run>,
    needs_decision: bool,
) -> (&'static str, Option<Pending>, bool) {
    let running = status.group == Group::Running;
    if needs_decision {
        ("Sua decisão", Some(Pending::Decision), running)
    } else if let Some(kind) = status.pending(task.needs_review) {
        let label = match (kind, running) {
            (Pending::Failure, true) => "Falha · Em execução",
            (Pending::Review, true) => "Para revisar · Em execução",
            (Pending::Review, false) => "Para revisar",
            _ => status.label,
        };
        (label, Some(kind), running)
    } else if room.is_some_and(|room| room.pending) {
        ("Orquestrando", None, true)
    } else if run.is_some_and(Run::active) {
        ("Equipe em execução", None, true)
    } else if !running && !task.finished && room.is_some() {
        (
            if run.is_some() {
                "Rodada encerrada"
            } else {
                "Conversa de equipe"
            },
            None,
            false,
        )
    } else {
        (status.label, None, running)
    }
}

fn event_summary(event: &Activity) -> String {
    if event.detail.trim().is_empty() {
        format!("{} · {}", event.kind, event.state.label())
    } else {
        format!(
            "{} · {} · {}",
            event.kind,
            event.state.label(),
            snippet(&event.detail, false)
        )
    }
}

fn snippet(text: &str, tail: bool) -> String {
    if text.len() <= EXCERPT_LIMIT {
        text.trim().to_owned()
    } else if tail {
        let start = text.ceil_char_boundary(text.len() - EXCERPT_LIMIT);
        format!("…{}", text[start..].trim())
    } else {
        format!(
            "{}…",
            text[..text.floor_char_boundary(EXCERPT_LIMIT)].trim()
        )
    }
}

fn bounded_text(ui: &mut Ui, text: String, rows: usize) {
    let color = ui.visuals().text_color();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut job = egui::text::LayoutJob::simple(text, font, color, ui.available_width());
    job.wrap.max_rows = rows;
    ui.add(Label::new(job).wrap());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        team::{Step, Template},
        workspace::AgentRun,
    };

    fn task(name: &str) -> Meta {
        Meta::new(
            name.into(),
            AgentRun {
                agent: "codex".into(),
                tool: "Codex".into(),
            },
        )
    }

    #[test]
    fn picker_filters_name_and_project_without_reading_history() {
        let mut projects = [
            Project::new("/projetos/Sabiá".into()),
            Project::new("/projetos/Tucano".into()),
        ];
        projects[0].sessions.insert(5, task("Revisão da API"));
        projects[0].sessions.insert(6, task("Testes"));
        projects[1].sessions.insert(7, task("Revisão da API"));
        assert_eq!(
            choices(&projects, None, &["sabiá", "api"])
                .iter()
                .map(|row| row.0)
                .collect::<Vec<_>>(),
            [5]
        );
        assert_eq!(
            choices(&projects, Some(1), &["revisão"])
                .iter()
                .map(|row| row.0)
                .collect::<Vec<_>>(),
            [7]
        );
        assert!(choices(&projects, Some(1), &["sabiá"]).is_empty());
        assert_eq!(find_task(&projects, 7).unwrap().0, 1);
        assert!(find_task(&projects, 99).is_none());
    }

    #[test]
    fn team_decision_is_for_the_parent_and_the_exact_worker_step() {
        let mut project = Project::new("/projeto".into());
        let template = Template {
            name: "Equipe".into(),
            steps: vec![
                Step {
                    role: "Dev".into(),
                    agent: "codex".into(),
                    instruction: "Implementar".into(),
                    ..Default::default()
                },
                Step {
                    role: "QA".into(),
                    agent: "codex".into(),
                    instruction: "Testar".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut run = Run::new(5, &template, "Tarefa", false).unwrap();
        run.steps[0].task = Some(10);
        run.steps[1].task = Some(11);
        project.team_run = Some(run);
        let mut decision = TeamDecision {
            project: 0,
            parent: 5,
            room: None,
            kind: DecisionKind::Verdict(1),
            name: "Equipe".into(),
            goal: "Tarefa".into(),
            role: "QA".into(),
            waiting_since: None,
            blocked: 0,
        };
        assert!(includes_task(&decision, &project, 5));
        assert!(includes_task(&decision, &project, 11));
        assert!(!includes_task(&decision, &project, 10));
        decision.kind = DecisionKind::Plan;
        assert!(includes_task(&decision, &project, 5));
        assert!(!includes_task(&decision, &project, 11));
    }

    #[test]
    fn snippets_are_bounded_at_utf8_boundaries() {
        let text = format!("Marcar início {} marcar fim", "ção".repeat(120));
        let first = snippet(&text, false);
        let last = snippet(&text, true);
        assert!(first.starts_with("Marcar início") && first.ends_with('…'));
        assert!(last.starts_with('…') && last.ends_with("marcar fim"));
        assert!(first.len() <= EXCERPT_LIMIT + '…'.len_utf8());
        assert!(last.len() <= EXCERPT_LIMIT + '…'.len_utf8());
    }
}
