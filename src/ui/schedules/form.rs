use super::{DAYS, project_name};
use crate::{
    agents::Catalog,
    schedule::{self, MAX_INTERVAL_MINUTES, MAX_NAME, Permission, Recurrence, Schedule, Target},
    team::{MAX_TEXT, Template},
    workspace::Project,
};
use eframe::egui::{self, ComboBox, TextEdit, Ui};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Task,
    Team,
}

#[derive(Clone, Copy, PartialEq)]
enum Frequency {
    Once,
    Interval,
    Daily,
    Weekly,
}

impl Frequency {
    fn label(self) -> &'static str {
        match self {
            Self::Once => "Uma vez",
            Self::Interval => "Em intervalos",
            Self::Daily => "Diariamente",
            Self::Weekly => "Semanalmente",
        }
    }
}

pub(super) struct Form {
    pub(super) id: u64,
    pub(super) error: Option<String>,
    pub(super) review: bool,
    name: String,
    project: Option<PathBuf>,
    kind: Kind,
    agent: String,
    prompt: String,
    template: Option<Box<Template>>,
    goal: String,
    resolved: bool,
    parameters: BTreeMap<String, String>,
    frequency: Frequency,
    date: String,
    hour: u8,
    minute: u8,
    weekday: u8,
    interval: u32,
    permission: Permission,
}

impl Form {
    pub(super) fn new(
        item: Option<&Schedule>,
        project: Option<PathBuf>,
        catalog: &Catalog,
    ) -> Self {
        let initial = schedule::now().saturating_add(3600);
        let (year, month, day, hour, minute) =
            schedule::local_parts(initial).unwrap_or((2026, 1, 1, 9, 0));
        let mut form = Self {
            id: 0,
            error: None,
            review: false,
            name: String::new(),
            project,
            kind: Kind::Task,
            agent: catalog
                .agents
                .iter()
                .find(|agent| schedule::supports_agent(agent))
                .map(|agent| agent.id.clone())
                .unwrap_or_default(),
            prompt: String::new(),
            template: None,
            goal: String::new(),
            resolved: false,
            parameters: BTreeMap::new(),
            frequency: Frequency::Once,
            date: format!("{day:02}/{month:02}/{year:04}"),
            hour,
            minute,
            weekday: 1,
            interval: 60,
            permission: Permission::Confirm,
        };
        if let Some(item) = item {
            form.id = item.id;
            form.name.clone_from(&item.name);
            form.project.clone_from(&item.project);
            form.permission = item.permission;
            match &item.target {
                Target::Task { agent, prompt } => {
                    form.agent.clone_from(agent);
                    form.prompt.clone_from(prompt);
                }
                Target::Team { template, goal } => {
                    form.kind = Kind::Team;
                    form.template = Some(template.clone());
                    form.goal.clone_from(goal);
                    form.resolved = true;
                }
            }
            form.frequency = match item.recurrence {
                Recurrence::Once { at } => {
                    if let Some((year, month, day, hour, minute)) = schedule::local_parts(at) {
                        form.date = format!("{day:02}/{month:02}/{year:04}");
                        form.hour = hour;
                        form.minute = minute;
                    }
                    Frequency::Once
                }
                Recurrence::Interval { minutes } => {
                    form.interval = minutes;
                    Frequency::Interval
                }
                Recurrence::Daily { hour, minute } => {
                    form.hour = hour;
                    form.minute = minute;
                    Frequency::Daily
                }
                Recurrence::Weekly {
                    weekday,
                    hour,
                    minute,
                } => {
                    form.weekday = weekday;
                    form.hour = hour;
                    form.minute = minute;
                    Frequency::Weekly
                }
            };
        }
        form
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        projects: &[Project],
        catalog: &Catalog,
        teams: &[Template],
    ) {
        ui.strong("Nome");
        ui.add(
            TextEdit::singleline(&mut self.name)
                .hint_text("Ex.: Revisão semanal")
                .char_limit(MAX_NAME)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.);
        ui.strong("Projeto");
        ComboBox::from_id_salt("scheduled-project")
            .selected_text(project_name(self.project.as_deref(), projects))
            .truncate()
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.project, None, "Sem projeto");
                for project in projects.iter().filter(|project| !project.standalone) {
                    ui.selectable_value(
                        &mut self.project,
                        Some(project.dir.clone()),
                        project.name(),
                    )
                    .on_hover_text(project.dir.display().to_string());
                }
            });
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.kind, Kind::Task, "Tarefa avulsa");
            ui.selectable_value(&mut self.kind, Kind::Team, "Equipe salva");
        });
        match self.kind {
            Kind::Task => self.show_task(ui, catalog),
            Kind::Team => self.show_team(ui, teams),
        }
        ui.add_space(6.);
        self.show_recurrence(ui);
        ui.add_space(6.);
        ui.strong("Permissão de execução");
        ui.radio_value(
            &mut self.permission,
            Permission::Confirm,
            "Pedir confirmação",
        );
        ui.radio_value(
            &mut self.permission,
            Permission::Automatic,
            "Executar automaticamente enquanto o Clodagy estiver aberto",
        );
        if self.permission == Permission::Automatic {
            ui.label("Será preciso revisar esta autorização ao reabrir o Clodagy ou retomar um agendamento pausado.");
        }
    }

    fn show_task(&mut self, ui: &mut Ui, catalog: &Catalog) {
        ui.strong("Perfil de conversa");
        ComboBox::from_id_salt("scheduled-profile")
            .selected_text(super::agent_name(&self.agent, catalog))
            .truncate()
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                let mut profiles = catalog
                    .agents
                    .iter()
                    .filter(|agent| schedule::supports_agent(agent))
                    .peekable();
                if profiles.peek().is_none() {
                    ui.label("Nenhum perfil de conversa local disponível.");
                }
                for profile in profiles {
                    ui.selectable_value(&mut self.agent, profile.id.clone(), profile.caption());
                }
            });
        ui.strong("Mensagem");
        multiline(ui, &mut self.prompt, 5, crate::chat::MAX_PROMPT_BYTES);
    }

    fn show_team(&mut self, ui: &mut Ui, teams: &[Template]) {
        let selected = self
            .template
            .as_ref()
            .map_or("Escolha uma equipe", |t| t.name.as_str());
        ComboBox::from_id_salt("scheduled-team")
            .selected_text(selected)
            .truncate()
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                if teams.is_empty() {
                    ui.label("Salve uma equipe na página Equipes.");
                }
                for team in teams {
                    if ui.button(&team.name).clicked() {
                        self.template = Some(Box::new(team.clone()));
                        self.resolved = false;
                        self.parameters.clear();
                    }
                }
            });
        let Some(template) = &self.template else {
            return;
        };
        ui.label("O agendamento guarda sua própria cópia da equipe.");
        if self.resolved || template.pipeline_goal.trim().is_empty() {
            ui.strong("Objetivo");
            multiline(ui, &mut self.goal, 3, MAX_TEXT);
        } else {
            ui.strong("Objetivo da equipe");
            ui.label(&template.pipeline_goal);
            if let Ok(parameters) = template.pipeline_parameters() {
                for key in parameters {
                    ui.label(key);
                    ui.add(
                        TextEdit::singleline(self.parameters.entry(key.to_owned()).or_default())
                            .char_limit(MAX_TEXT)
                            .desired_width(f32::INFINITY),
                    );
                }
            }
        }
    }

    fn show_recurrence(&mut self, ui: &mut Ui) {
        ui.strong("Frequência");
        ComboBox::from_id_salt("scheduled-frequency")
            .selected_text(self.frequency.label())
            .show_ui(ui, |ui| {
                for frequency in [
                    Frequency::Once,
                    Frequency::Interval,
                    Frequency::Daily,
                    Frequency::Weekly,
                ] {
                    ui.selectable_value(&mut self.frequency, frequency, frequency.label());
                }
            });

        if self.frequency == Frequency::Interval {
            ui.horizontal_wrapped(|ui| {
                ui.label("A cada");
                ui.add(egui::DragValue::new(&mut self.interval).range(1..=MAX_INTERVAL_MINUTES));
                ui.label("minutos");
            });
            return;
        }

        if self.frequency == Frequency::Once {
            ui.horizontal_wrapped(|ui| {
                ui.label("Data (dd/mm/aaaa)");
                ui.add(
                    TextEdit::singleline(&mut self.date)
                        .desired_width(106.)
                        .char_limit(10),
                );
            });
        }
        if self.frequency == Frequency::Weekly {
            ComboBox::from_id_salt("scheduled-weekday")
                .selected_text(
                    DAYS.get(self.weekday as usize)
                        .copied()
                        .unwrap_or("Dia da semana"),
                )
                .show_ui(ui, |ui| {
                    for (index, day) in DAYS.iter().enumerate() {
                        ui.selectable_value(&mut self.weekday, index as u8, *day);
                    }
                });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Hora local");
            ui.add(
                egui::DragValue::new(&mut self.hour)
                    .range(0..=23)
                    .custom_formatter(|n, _| format!("{n:02.0}")),
            )
            .on_hover_text("Hora");
            ui.label("h");
            ui.add(
                egui::DragValue::new(&mut self.minute)
                    .range(0..=59)
                    .custom_formatter(|n, _| format!("{n:02.0}")),
            )
            .on_hover_text("Minuto");
            ui.label("min");
        });
    }

    pub(super) fn build(
        &self,
        current: Option<&Schedule>,
        catalog: &Catalog,
        projects: &[Project],
    ) -> Result<Schedule, String> {
        let target = match self.kind {
            Kind::Task => Target::Task {
                agent: self.agent.clone(),
                prompt: self.prompt.trim().to_owned(),
            },
            Kind::Team => {
                let template = self.template.clone().ok_or("Escolha uma equipe salva.")?;
                let goal = if self.resolved {
                    self.goal.trim().to_owned()
                } else {
                    template.resolve_goal(&self.goal, &self.parameters)?
                };
                Target::Team { template, goal }
            }
        };
        if self.project.as_ref().is_some_and(|directory| {
            !projects
                .iter()
                .any(|project| !project.standalone && &project.dir == directory)
        }) {
            return Err("Escolha um projeto disponível no Clodagy.".into());
        }
        let recurrence = self.recurrence()?;
        let next_at = recurrence.next_after(schedule::now());
        if next_at.is_none() {
            return Err("Escolha um horário futuro.".into());
        }
        let paused = current.is_some_and(|item| item.paused);
        let item = Schedule {
            id: self.id,
            name: self.name.trim().to_owned(),
            target,
            project: self.project.clone(),
            recurrence,
            permission: self.permission,
            paused,
            next_at: next_at.filter(|_| !paused),
            history: Vec::new(),
        };
        item.validate()?;
        item.validate_target(catalog)?;
        Ok(item)
    }

    fn recurrence(&self) -> Result<Recurrence, String> {
        Ok(match self.frequency {
            Frequency::Once => {
                let parts = self.date.trim().split('/').collect::<Vec<_>>();
                let error = "Informe uma data e uma hora local válidas.";
                let [day, month, year] = parts.as_slice() else {
                    return Err(error.into());
                };
                let at = schedule::local_timestamp(
                    year.parse().map_err(|_| error)?,
                    month.parse().map_err(|_| error)?,
                    day.parse().map_err(|_| error)?,
                    self.hour,
                    self.minute,
                )
                .ok_or(error)?;
                Recurrence::Once { at }
            }
            Frequency::Interval => Recurrence::Interval {
                minutes: self.interval,
            },
            Frequency::Daily => Recurrence::Daily {
                hour: self.hour,
                minute: self.minute,
            },
            Frequency::Weekly => Recurrence::Weekly {
                weekday: self.weekday,
                hour: self.hour,
                minute: self.minute,
            },
        })
    }
}

fn multiline(ui: &mut Ui, text: &mut String, rows: usize, max: usize) {
    ui.add(
        TextEdit::multiline(text)
            .desired_width(f32::INFINITY)
            .desired_rows(rows)
            .char_limit(max),
    );
}
