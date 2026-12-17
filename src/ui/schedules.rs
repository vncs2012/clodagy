//! Schedule setup, explicit run authorization and recent activity.
mod form;

use super::{App, claude_trust, style};
use crate::{
    agents::Catalog,
    schedule::{self, MAX_SCHEDULES, Permission, Recurrence, Schedule, Target},
    workspace::Project,
};
use eframe::egui::{self, RichText, Ui};
use form::Form;
use std::path::Path;

const DAYS: [&str; 7] = [
    "Domingo",
    "Segunda-feira",
    "Terça-feira",
    "Quarta-feira",
    "Quinta-feira",
    "Sexta-feira",
    "Sábado",
];

#[derive(Default)]
pub(super) struct Schedules {
    dialog: Option<Dialog>,
    error: Option<String>,
}

impl Schedules {
    pub(super) fn reviewing(&self, id: u64) -> bool {
        match self.dialog.as_ref() {
            Some(Dialog::Edit(form)) => form.id == id,
            Some(Dialog::Review { id: reviewing, .. }) => *reviewing == id,
            None => false,
        }
    }
}

enum Dialog {
    Edit(Box<Form>),
    Review {
        id: u64,
        action: Decision,
        error: Option<String>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Decision {
    Run,
    Arm,
    Delete,
}

enum Click {
    Edit,
    Review(Decision),
    Pause(bool),
    Skip,
    Open(u64),
}

impl App {
    pub(super) fn schedules_page(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Agendamentos").font(style::title_font(21.)));
            if style::primary(
                ui,
                "Novo agendamento",
                self.state.schedules.len() < MAX_SCHEDULES,
            )
            .on_disabled_hover_text(format!("Limite de {MAX_SCHEDULES} agendamentos."))
            .clicked()
            {
                let project = self
                    .state
                    .projects
                    .get(self.state.current)
                    .filter(|project| !project.standalone)
                    .map(|project| project.dir.clone());
                self.schedules.dialog = Some(Dialog::Edit(Box::new(Form::new(
                    None,
                    project,
                    &self.catalog,
                ))));
                self.schedules.error = None;
            }
        });
        ui.label("Programe tarefas ou equipes para rodar enquanto o Clodagy estiver aberto.");
        show_error(ui, &self.schedules.error);
        ui.add_space(8.);

        if self.state.schedules.is_empty() {
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong("Nenhum agendamento");
                ui.label("Crie um agendamento para escolher o que executar, quando e com qual permissão.");
            });
        }

        let now = schedule::now();
        let mut chosen = None;
        for item in &self.state.schedules {
            let clicked = ui
                .push_id(item.id, |ui| self.schedule_card(ui, item, now))
                .inner;
            if let Some(click) = clicked {
                chosen = Some((item.id, click));
            }
            ui.add_space(7.);
        }
        if let Some((id, click)) = chosen {
            self.schedule_handle_click(id, click);
        }
        self.schedule_dialog(ui.ctx());
    }

    fn schedule_card(&self, ui: &mut Ui, item: &Schedule, now: i64) -> Option<Click> {
        let mut click = None;
        let armed = self.schedule_armed(item.id);
        let busy = self.schedule_busy(item.id);
        let due = !item.paused && item.next_at.is_some_and(|at| at <= now);
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&item.name).font(style::title_font(17.)));
                if item.paused {
                    ui.weak("Pausado");
                } else if busy {
                    ui.strong("Em execução");
                } else if due {
                    ui.colored_label(ui.visuals().warn_fg_color, "Aguardando confirmação");
                } else if item.next_at.is_none() {
                    ui.weak("Sem próximo horário");
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(target_name(&item.target, &self.catalog));
                ui.weak("·");
                ui.label(project_name(item.project.as_deref(), &self.state.projects))
                    .on_hover_text(item.project.as_deref().map_or_else(
                        || "Cada disparo usa uma nova conversa sem projeto.".into(),
                        |directory| directory.display().to_string(),
                    ));
                ui.weak("·");
                ui.label(recurrence_name(item.recurrence));
            });
            ui.horizontal_wrapped(|ui| {
                if due {
                    ui.label(format!(
                        "Horário pendente · {}",
                        schedule::format_local(item.next_at.unwrap_or_default())
                    ));
                } else if let Some(at) = item.next_at.filter(|_| !item.paused) {
                    ui.label(format!("Próxima execução · {}", schedule::format_local(at)));
                }
                match item.permission {
                    Permission::Confirm => {
                        ui.weak("Pedir confirmação");
                    }
                    Permission::Automatic if armed => {
                        ui.weak("Execução automática autorizada nesta sessão");
                    }
                    Permission::Automatic if !item.paused && item.next_at.is_some() => {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            "Execução automática precisa ser ativada nesta sessão",
                        );
                    }
                    Permission::Automatic => {}
                }
            });
            ui.add_space(4.);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(if due {
                            "Revisar execução pendente"
                        } else {
                            "Executar agora"
                        }),
                    )
                    .clicked()
                {
                    click = Some(Click::Review(Decision::Run));
                }
                if due
                    && ui
                        .add_enabled(!busy, egui::Button::new("Pular pendência"))
                        .clicked()
                {
                    click = Some(Click::Skip);
                }
                if item.permission == Permission::Automatic
                    && !armed
                    && !item.paused
                    && item.next_at.is_some()
                    && !due
                    && ui
                        .add_enabled(!busy, egui::Button::new("Ativar automático"))
                        .clicked()
                {
                    click = Some(Click::Review(Decision::Arm));
                }
                if ui.add_enabled(!busy, egui::Button::new("Editar")).clicked() {
                    click = Some(Click::Edit);
                }
                if (item.paused || item.next_at.is_some())
                    && ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(if item.paused { "Retomar" } else { "Pausar" }),
                        )
                        .clicked()
                {
                    click = Some(Click::Pause(!item.paused));
                }
                if ui
                    .add_enabled(!busy, egui::Button::new("Remover"))
                    .clicked()
                {
                    click = Some(Click::Review(Decision::Delete));
                }
            });
            if !item.history.is_empty() {
                egui::CollapsingHeader::new(format!(
                    "Últimas execuções · {}",
                    item.history[0].status
                ))
                .id_salt("schedule-history")
                .show(ui, |ui| {
                    for run in item.history.iter().take(schedule::MAX_HISTORY) {
                        ui.horizontal_wrapped(|ui| {
                            let date = schedule::format_local(run.at);
                            let task = run.task.filter(|task| {
                                self.state
                                    .projects
                                    .iter()
                                    .any(|p| p.sessions.contains_key(task))
                            });
                            if let Some(task) = task {
                                if ui.link(date).on_hover_text("Abrir conversa").clicked() {
                                    click = Some(Click::Open(task));
                                }
                            } else {
                                ui.label(date);
                            }
                            ui.label(&run.status);
                        });
                    }
                });
            }
        });
        click
    }

    fn schedule_handle_click(&mut self, id: u64, click: Click) {
        self.schedules.error = None;
        match click {
            Click::Edit => {
                if let Some(item) = self.state.schedules.iter().find(|item| item.id == id) {
                    self.schedules.dialog = Some(Dialog::Edit(Box::new(Form::new(
                        Some(item),
                        None,
                        &self.catalog,
                    ))));
                }
            }
            Click::Review(action) => {
                self.schedules.dialog = Some(Dialog::Review {
                    id,
                    action,
                    error: None,
                });
            }
            Click::Pause(pause) => self.schedules.error = self.schedule_pause(id, pause).err(),
            Click::Skip => self.schedules.error = self.schedule_skip(id).err(),
            Click::Open(task) => self.schedule_open(task),
        }
    }

    fn schedule_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.schedules.dialog.take() else {
            return;
        };
        let keep_open = match &mut dialog {
            Dialog::Edit(form) => self.schedule_edit_dialog(ctx, form),
            Dialog::Review { id, action, error } => {
                self.schedule_review_dialog(ctx, *id, *action, error)
            }
        };
        if keep_open {
            self.schedules.dialog = Some(dialog);
        }
    }

    fn schedule_edit_dialog(&mut self, ctx: &egui::Context, form: &mut Form) -> bool {
        let item = self.state.schedules.iter().find(|item| item.id == form.id);
        if form.id != 0 && item.is_none() {
            return false;
        }
        let reviewed = form
            .review
            .then(|| form.build(item, &self.catalog, &self.state.projects));
        let schedule = reviewed.as_ref().and_then(|result| result.as_ref().ok());
        let automatic =
            schedule.is_some_and(|item| item.permission == Permission::Automatic && !item.paused);
        let trust = automatic && schedule.is_some_and(|item| self.schedule_needs_trust(item));
        let title = if form.review {
            "Revisar agendamento"
        } else if form.id == 0 {
            "Novo agendamento"
        } else {
            "Editar agendamento"
        };
        let mut cancel = false;
        let mut back = false;
        let mut advance = false;
        let modal = style::modal(ctx, ("schedule-editor", form.review)).show(ctx, |ui| {
            style::dialog_width(ui, 545.);
            ui.label(RichText::new(title).font(style::title_font(20.)));
            review_scroll(ui, |ui| {
                if let Some(schedule) = schedule {
                    self.schedule_summary(ui, schedule);
                    if automatic {
                        ui.add_space(4.);
                        ui.label("O Clodagy poderá iniciar esta tarefa sozinho enquanto estiver aberto. Ela poderá consumir créditos e usar as permissões dos perfis selecionados.");
                    } else if schedule.permission == Permission::Confirm {
                        ui.label("Cada ocorrência pedirá confirmação para executar.");
                    }
                    trust_notice(ui, trust);
                } else if let Some(Err(error)) = &reviewed {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                } else {
                    form.show(ui, &self.state.projects, &self.catalog, &self.state.teams);
                }
            });
            show_error(ui, &form.error);
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                let button = if !form.review {
                    "Revisar agendamento"
                } else if trust {
                    "Confiar na pasta, salvar e autorizar"
                } else if automatic {
                    "Salvar e autorizar"
                } else {
                    "Salvar agendamento"
                };
                advance = style::primary(ui, button, !form.review || schedule.is_some()).clicked();
                if form.review {
                    back = ui.button("Voltar").clicked();
                }
                cancel = ui.button("Cancelar").clicked();
            });
        });
        if cancel || modal.should_close() {
            return false;
        }
        if back {
            form.error = None;
            form.review = false;
        }
        if advance {
            if form.review {
                if let Some(Ok(schedule)) = reviewed {
                    match self.schedule_save(schedule, trust) {
                        Ok(()) => return false,
                        Err(error) => form.error = Some(error),
                    }
                }
            } else {
                match form.build(item, &self.catalog, &self.state.projects) {
                    Ok(_) => {
                        form.error = None;
                        form.review = true;
                    }
                    Err(error) => form.error = Some(error),
                }
            }
        }
        true
    }

    fn schedule_review_dialog(
        &mut self,
        ctx: &egui::Context,
        id: u64,
        action: Decision,
        error: &mut Option<String>,
    ) -> bool {
        let Some(item) = self.state.schedules.iter().find(|item| item.id == id) else {
            return false;
        };
        let (title, confirm, trust_confirm) = match action {
            Decision::Run => (
                "Revisar execução",
                "Executar agora",
                "Confiar na pasta e executar",
            ),
            Decision::Arm => (
                "Autorizar execução automática",
                "Autorizar nesta sessão",
                "Confiar na pasta e autorizar",
            ),
            Decision::Delete => ("Remover agendamento", "Remover agendamento", ""),
        };
        let trust = action != Decision::Delete && self.schedule_needs_trust(item);
        let mut cancel = false;
        let mut accepted = false;
        let modal = style::modal(ctx, "schedule-review").show(ctx, |ui| {
            style::dialog_width(ui, 545.);
            ui.label(RichText::new(title).font(style::title_font(20.)));
            review_scroll(ui, |ui| match action {
                Decision::Delete => {
                    ui.label(format!("Remover «{}» e seu histórico de agendamento? As conversas criadas continuarão disponíveis.", item.name));
                }
                Decision::Run | Decision::Arm => {
                    self.schedule_summary(ui, item);
                    ui.add_space(4.);
                    if action == Decision::Arm {
                        ui.label("O Clodagy poderá iniciar esta tarefa sozinho enquanto estiver aberto. Ela poderá consumir créditos e usar as permissões dos perfis selecionados.");
                    } else {
                        if !item.paused && item.next_at.is_some_and(|at| at > schedule::now()) {
                            ui.label("A próxima execução continua prevista para o horário agendado.");
                        }
                        ui.label("Esta execução poderá consumir créditos e usar as permissões dos perfis selecionados.");
                    }
                    trust_notice(ui, trust);
                }
            });
            show_error(ui, error);
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                accepted = if action == Decision::Delete {
                    style::destructive(ui, confirm)
                } else {
                    style::primary(ui, if trust { trust_confirm } else { confirm }, true)
                }.clicked();
                cancel = ui.button("Cancelar").clicked();
            });
        });
        if cancel || modal.should_close() {
            return false;
        }
        if !accepted {
            return true;
        }
        let result = match action {
            Decision::Run => self.schedule_run(id, trust),
            Decision::Arm => self.schedule_arm(id, trust),
            Decision::Delete => self.schedule_delete(id),
        };
        match result {
            Ok(()) => false,
            Err(message) => {
                *error = Some(message);
                true
            }
        }
    }

    fn schedule_summary(&self, ui: &mut Ui, item: &Schedule) {
        ui.strong(&item.name);
        ui.label(recurrence_name(item.recurrence));
        if let Some(at) = item.next_at.filter(|_| !item.paused) {
            ui.label(format!("Horário agendado · {}", schedule::format_local(at)));
        } else {
            if let Recurrence::Once { at } = item.recurrence {
                ui.label(format!("Horário original · {}", schedule::format_local(at)));
            }
            if item.paused {
                ui.label("O agendamento está pausado.");
            }
        }
        ui.label(project_name(item.project.as_deref(), &self.state.projects));
        if let Some(path) = &item.project {
            ui.weak(path.display().to_string());
        }
        ui.label("Cada disparo abre uma nova conversa em segundo plano.");
        ui.add_space(6.);
        match &item.target {
            Target::Task { agent, prompt } => {
                ui.strong(agent_name(agent, &self.catalog));
                ui.label(prompt);
            }
            Target::Team { template, goal } => {
                ui.strong(&template.name);
                ui.label(goal);
                if item.project.is_some() {
                    ui.label("A equipe usa a pasta compartilhada do projeto. As etapas mantêm as liberações previstas e os resultados de uma etapa não são enviados automaticamente às outras.");
                } else {
                    ui.label("A equipe usa uma pasta compartilhada nova. As etapas mantêm as liberações previstas e os resultados de uma etapa não são enviados automaticamente às outras.");
                }
                if !template.constraints.trim().is_empty() {
                    ui.collapsing("Regras da equipe", |ui| {
                        ui.label(&template.constraints);
                    });
                }
                if !template.criteria.trim().is_empty() {
                    ui.collapsing("Critérios da equipe", |ui| {
                        ui.label(&template.criteria);
                    });
                }
                for (index, step) in template.steps.iter().enumerate() {
                    ui.push_id(index, |ui| {
                        ui.collapsing(format!("Etapa {} · {}", index + 1, step.role), |ui| {
                            ui.label(agent_name(&step.agent, &self.catalog));
                            if let Some(model) = &step.model {
                                ui.label(&model.name);
                            }
                            if let Some(effort) = &step.effort {
                                ui.label(crate::chat::models::effort_label(effort));
                            }
                            if step.requires_approval {
                                ui.label("Pede aprovação para iniciar.");
                            }
                            if step.requires_verdict {
                                ui.label("Pede parecer antes de continuar.");
                            }
                            if !step.after.is_empty() {
                                let steps = step
                                    .after
                                    .iter()
                                    .map(|index| (index + 1).to_string())
                                    .collect::<Vec<_>>();
                                ui.label(format!("Aguarda as etapas {}", steps.join(", ")));
                            }
                            ui.label(&step.instruction);
                        });
                    });
                }
            }
        }
    }
}

fn show_error(ui: &mut Ui, error: &Option<String>) {
    if let Some(error) = error {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
}

fn review_scroll(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .max_height((ui.ctx().screen_rect().height() - 195.).max(110.))
        .show(ui, body);
}

fn trust_notice(ui: &mut Ui, trust: bool) {
    if trust {
        ui.add_space(5.);
        ui.colored_label(ui.visuals().warn_fg_color, claude_trust::DESCRIPTION);
    }
}

fn project_name(directory: Option<&Path>, projects: &[Project]) -> String {
    let Some(directory) = directory else {
        return "Sem projeto".into();
    };
    projects
        .iter()
        .find(|project| !project.standalone && project.dir == directory)
        .map_or_else(|| "Projeto indisponível".into(), Project::name)
}

fn agent_name(id: &str, catalog: &Catalog) -> String {
    if id.is_empty() {
        return "Escolha um perfil".into();
    }
    catalog
        .agents
        .iter()
        .find(|agent| agent.id == id)
        .map_or_else(|| id.to_owned(), |agent| agent.caption())
}

fn target_name(target: &Target, catalog: &Catalog) -> String {
    match target {
        Target::Task { agent, .. } => agent_name(agent, catalog),
        Target::Team { template, .. } => format!("Equipe · {}", template.name),
    }
}

fn recurrence_name(recurrence: Recurrence) -> String {
    match recurrence {
        Recurrence::Once { .. } => "Uma vez".into(),
        Recurrence::Interval { minutes: 1 } => "A cada minuto".into(),
        Recurrence::Interval { minutes } => format!("A cada {minutes} minutos"),
        Recurrence::Daily { hour, minute } => format!("Diariamente às {hour:02}:{minute:02}"),
        Recurrence::Weekly {
            weekday,
            hour,
            minute,
        } => {
            let day = DAYS
                .get(weekday as usize)
                .copied()
                .unwrap_or("Dia inválido");
            format!("{day} às {hour:02}:{minute:02}")
        }
    }
}
