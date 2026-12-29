//! History is read-only. Only the live flow presents decisions and resume actions.
use super::*;
use crate::{
    chat::usage::local_time,
    team::{
        Receipt,
        history::{self, Kind},
    },
    workspace::Project,
};

struct Row<'a> {
    parent: u64,
    name: &'a str,
    goal: &'a str,
    kind: Kind,
    time: Option<i64>,
    steps: &'a [Receipt],
    reuse: Option<&'a [history::Reuse]>,
    constraints: &'a str,
    criteria: &'a str,
}

impl App {
    pub(super) fn round_history(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let project = &self.state.projects[self.state.current];
        let history = match editor.room {
            Some(id) => self
                .room_data(self.state.current, id)
                .map_or(&[][..], |room| room.history.as_slice()),
            None => &project.team_history,
        };
        let current = project.team_view(editor.room);
        let mut open = None;
        ui.horizontal_wrapped(|ui| {
            if editor.show_history && ui.button("‹  Voltar").clicked() {
                editor.show_history = false;
            }
            style::section_title(ui, style::Icon::Clock, "Histórico de rodadas");
            ui.weak(match history.len() {
                0 if current.is_none() => String::new(),
                0 => "Primeira rodada".into(),
                1 => "1 anterior".into(),
                n => format!("{n} anteriores"),
            });
        });
        if current.is_none() && history.is_empty() {
            ui.add_space(8.);
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong("Nenhuma rodada registrada");
                ui.weak("Cada rodada reúne o objetivo, os resultados das etapas e as conversas dos agentes.");
                ui.add_space(8.);
                if style::primary(ui, "Voltar à conversa", true).clicked() {
                    editor.show_history = false;
                    editor.workspace.agent = None;
                    editor.tab = rooms::Tab::Chat;
                }
            });
            return;
        }
        if let Some(run) = current {
            ui.add_space(6.);
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    style::section_title(ui, style::Icon::Workspace, "Última rodada");
                    let (text, state) = history::status(&run.steps);
                    ui.colored_label(state_color(ui, state), text);
                    if ui.button("Ver fluxo").clicked() {
                        editor.show_history = false;
                        editor.show_run = editor.room.is_none();
                        editor.workspace.reset_selection();
                        editor.tab = rooms::Tab::Flow;
                    }
                });
                let row = Row {
                    parent: run.parent,
                    name: &run.name,
                    goal: &run.goal,
                    kind: run.info.kind,
                    time: run.info.started_at,
                    steps: &run.steps,
                    reuse: run.info.reuse.as_deref(),
                    constraints: &run.constraints,
                    criteria: &run.criteria,
                };
                row.summary(ui);
                egui::CollapsingHeader::new("Etapas e evidências")
                    .id_salt(("latest", run.parent))
                    .show(ui, |ui| {
                        open = row.details(ui, project);
                    });
            });
        }
        ui.add_space(10.);
        if history.is_empty() {
            ui.weak("Ao iniciar outra rodada, a anterior aparecerá aqui com seus resultados e conversas.");
        } else {
            ui.strong("Rodadas anteriores");
            ui.weak(format!(
                "Até {} registros locais. Abrir uma conversa não envia mensagens.",
                history::LIMIT
            ));
        }
        for (index, entry) in history.iter().enumerate().rev() {
            let row = Row {
                parent: entry.parent,
                name: &entry.name,
                goal: &entry.goal,
                kind: entry.kind,
                time: entry.started_at,
                steps: &entry.steps,
                reuse: entry.reuse.as_deref(),
                constraints: &entry.constraints,
                criteria: &entry.criteria,
            };
            ui.add_space(6.);
            let id = (
                "past-round",
                editor.room,
                index,
                entry.started_at,
                entry.parent,
            );
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (label, state) = history::status(row.steps);
                ui.horizontal_wrapped(|ui| {
                    style::eyebrow(ui, "RODADA ANTERIOR");
                    ui.colored_label(state_color(ui, state), label);
                });
                row.summary(ui);
                if !entry.discussion.is_empty() {
                    egui::CollapsingHeader::new(format!(
                        "Comentários · {}",
                        entry.discussion.comments.len()
                    ))
                    .id_salt(("comments", id))
                    .show(ui, |ui| rooms::comments(ui, &entry.discussion));
                }
                egui::CollapsingHeader::new("Etapas e evidências")
                    .id_salt(id)
                    .default_open(index + 1 == history.len())
                    .show(ui, |ui| {
                        if let Some(task) = row.details(ui, project) {
                            open = Some(task);
                        }
                    });
            });
        }
        if let Some(id) = open {
            self.open_inbox_task(id);
        }
    }
}

impl Row<'_> {
    fn summary(&self, ui: &mut Ui) {
        let done = self.steps.iter().filter(|s| s.state == State::Done).count();
        ui.horizontal_wrapped(|ui| {
            ui.strong(self.name);
            ui.weak(self.kind.label());
            if let Some(time) = self.time.and_then(local_time) {
                ui.weak(time);
            }
            ui.weak(format!("{done} de {} concluídas", self.steps.len()));
        });
        ui.add(egui::Label::new(excerpt(self.goal, 220)).wrap())
            .on_hover_text(self.goal);
        if let Some(usage) = repair::worker_usage(self.steps) {
            ui.weak(usage);
        }
    }

    fn details(&self, ui: &mut Ui, project: &Project) -> Option<u64> {
        let mut open = None;
        if project.sessions.contains_key(&self.parent) && ui.link("Conversa principal").clicked() {
            open = Some(self.parent);
        }
        for (title, text) in [
            ("Objetivo", self.goal),
            ("Regras", self.constraints),
            ("Critérios de aceite", self.criteria),
        ] {
            if !text.trim().is_empty() && (title != "Objetivo" || text.len() > 220) {
                ui.strong(title);
                ui.add(egui::Label::new(text).wrap().selectable(true));
            }
        }
        if let Some(prior) = self.reuse.filter(|rows| !rows.is_empty()) {
            ui.separator();
            ui.strong("Etapas concluídas fora deste plano");
            ui.weak("Consumo da rodada anterior, usado como referência para a economia estimada.");
            for item in prior {
                let amount = item.tokens.map_or_else(
                    || "Sem medição".to_owned(),
                    |n| {
                        let partial = if item.partial { " (parcial)" } else { "" };
                        format!(
                            "{} tokens{partial}",
                            crate::ui::conversation::meter::number(n)
                        )
                    },
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label(&item.role);
                    ui.weak(&item.executor);
                    ui.strong(amount);
                });
            }
        }
        for (i, step) in self.steps.iter().enumerate() {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{:02}  {}", i + 1, step.role));
                ui.colored_label(state_color(ui, step.state), step.state.label());
                ui.weak(&step.executor);
                if let Some(id) = step.task
                    && project
                        .sessions
                        .get(&id)
                        .is_some_and(|m| m.parent_task == Some(self.parent))
                    && ui.link("Abrir conversa").clicked()
                {
                    open = Some(id);
                }
            });
            execution::checkout_label(ui, step);
            if let Some(v) = &step.verdict {
                let author = if v.manual { "Manual" } else { "Agente" };
                let decision = if v.approved {
                    "favorável"
                } else {
                    "desfavorável"
                };
                ui.add(
                    egui::Label::new(format!("{author} · Parecer {decision} · {}", v.evidence))
                        .wrap()
                        .selectable(true),
                );
            }
            if let Some(stamp) = &step.candidate {
                ui.monospace(format!(
                    "{}  ·  {}",
                    stamp.head.chars().take(12).collect::<String>(),
                    stamp.fingerprint
                ))
                .on_hover_text(&stamp.head);
            }
            if let Some(test) = &step.validation {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(test.code.map_or_else(
                        || "Validação sem resultado".into(),
                        |code| format!("Validação · saída {code}"),
                    ));
                    if project.sessions.contains_key(&test.task)
                        && ui.link("Abrir validação").clicked()
                    {
                        open = Some(test.task);
                    }
                });
            }
            if let Some(reason) = &step.error {
                ui.colored_label(ui.visuals().warn_fg_color, reason);
            }
        }
        open
    }
}
