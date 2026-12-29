//! Local queue visibility. An entry grants control over its wait only.
use super::{App, Page, style};
use crate::{
    session::Status,
    validation_queue::{
        self, Validation,
        metrics::{MemoryUsage, Usage},
    },
};
use eframe::egui::{self, RichText, Ui};
use std::time::{Duration, Instant};

mod parameters;
use parameters::{Limit, Measurements};

struct Entry {
    id: u64,
    validation: Validation,
}

#[derive(Default)]
pub(super) struct Validations {
    events: Option<async_channel::Receiver<Validation>>,
    unavailable: bool,
    entries: Vec<Entry>,
    next_id: u64,
    next_check: Option<Instant>,
    limit: Limit,
    measurements: Measurements,
}

impl Validations {
    pub(super) fn active_in(&self, affected: impl Fn(&std::path::Path) -> bool) -> bool {
        self.entries
            .iter()
            .any(|e| affected(&e.validation.directory))
    }

    pub(super) fn applying_limit(&self) -> bool {
        self.limit.applying()
    }
}

impl App {
    pub(super) fn validation_counts(&mut self, ctx: &egui::Context) -> (usize, usize) {
        let queue = &mut self.validations;
        queue.limit.poll();
        if self.page != Page::Validations {
            queue.measurements.clear();
        }
        if queue.events.is_none() && !queue.unavailable {
            let repaint = ctx.clone();
            match validation_queue::listen(move || repaint.request_repaint()) {
                Ok(rx) => queue.events = Some(rx),
                Err(_) => queue.unavailable = true,
            }
        }
        let Some(events) = &queue.events else {
            return (0, 0);
        };
        if !events.is_empty() {
            while let Ok(entry) = events.try_recv() {
                queue.next_id += 1;
                queue.entries.push(Entry {
                    id: queue.next_id,
                    validation: entry,
                });
            }
            queue.next_check = None;
        }
        if queue.entries.is_empty() {
            return (0, 0);
        }
        let now = Instant::now();
        if queue.next_check.is_none_or(|next| now >= next) {
            queue.entries.retain_mut(|entry| entry.validation.refresh());
            queue.next_check = Some(now + Duration::from_millis(200));
        }
        if !queue.entries.is_empty()
            && let Some(next) = queue.next_check
        {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
        let waiting = queue
            .entries
            .iter()
            .filter(|e| e.validation.waiting())
            .count();
        (queue.entries.len() - waiting, waiting)
    }

    fn validation_source(&self, source: u32) -> Option<(u64, Option<u64>, &str)> {
        for project in &self.state.projects {
            for (&id, task) in &project.sessions {
                if self
                    .chats
                    .get(&id)
                    .is_some_and(|chat| chat.pid == Some(source))
                {
                    return Some((id, None, &task.name));
                }
                if let Some((run, _)) = task.runs(id).find(|(run, _)| {
                    task.persistent
                        .get(run)
                        .is_some_and(|key| self.persistence.pid(key) == Some(source))
                        || self.sessions.get(run).is_some_and(
                            |s| matches!(s.status(), Status::Live(pid) if pid == source),
                        )
                }) {
                    return Some((id, Some(run), &task.name));
                }
            }
        }
        None
    }

    pub(super) fn validations_page(&mut self, ui: &mut Ui) {
        let queue = &mut self.validations;
        queue.limit.load(ui.ctx(), &self.store.root);
        queue.measurements.update(ui.ctx(), &queue.entries);
        let mut apply = false;
        let mut action = None;
        style::settings_column(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Fila de validações").font(style::title_font(24.)));
                if !self.validations.entries.is_empty() {
                    ui.weak("Todas as tarefas desta janela");
                }
            });
            {
                let queue = &mut self.validations;
                apply = queue.limit.show(ui, &queue.entries);
            }
            ui.add_space(12.);
            egui::ScrollArea::vertical().id_salt("validations").show(ui, |ui| {
                ui.set_width(ui.available_width());
                let queue = &self.validations;
                if queue.unavailable {
                    ui.colored_label(ui.visuals().warn_fg_color, "Observação da fila indisponível nesta janela.");
                } else if queue.entries.is_empty() {
                    style::settings_card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add_space(5.);
                        style::section_title(ui, style::Icon::Queue, "Fila vazia");
                        ui.add_space(4.);
                        ui.label("Inicie uma receita de validação para acompanhar a execução aqui.");
                        ui.add_space(8.);
                        if let Some(project) = self.state.projects.get(self.state.current).filter(|p| !p.standalone) {
                            ui.horizontal_wrapped(|ui| {
                                if style::primary(ui, "Abrir receitas", true).clicked() {
                                    action = Some(Action::Recipes);
                                }
                                ui.weak(project.name()).on_hover_text(project.dir.display().to_string());
                            });
                        } else if style::primary(ui, "Abrir projeto…", true).clicked() {
                            action = Some(Action::Project);
                        }
                        ui.add_space(5.);
                    });
                } else {
                    action = self.validation_list(ui);
                }
                ui.add_space(12.);
                ui.separator();
                ui.strong("Como funciona o limite");
                ui.weak("Receitas de validação e comandos reconhecidos do Claude compartilham as vagas. Cada ferramenta controla o próprio paralelismo interno.");
            });
        });
        if apply {
            self.validations.limit.apply(ui.ctx(), &self.store.root);
        }
        match action {
            Some(Action::Recipes) => self.open_recipes(None),
            Some(Action::Project) => self.pick_project(ui.ctx()),
            Some(Action::Cancel(index)) => {
                if self.validations.entries[index]
                    .validation
                    .cancel_wait()
                    .is_err()
                {
                    self.notice = Some("A espera já terminou ou não pôde ser cancelada.".into());
                }
            }
            Some(Action::Open(id, run)) => {
                self.open_inbox_task(id);
                if let Some(run) = run {
                    if let Some(task) = self.state.projects[self.state.current]
                        .sessions
                        .get_mut(&id)
                    {
                        task.select_run(id, run);
                    }
                    if let Some(chat) = self.chats.get_mut(&id) {
                        chat.terminal = true;
                    }
                }
            }
            None => {}
        }
    }

    fn validation_list(&self, ui: &mut Ui) -> Option<Action> {
        let entries = &self.validations.entries;
        let running = entries.iter().filter(|e| !e.validation.waiting()).count();
        let reason = match self.validations.limit.saved {
            Some(limit) if running > limit => "A espera continua até haver espaço no novo limite.",
            _ => "Aguardando uma vaga de validação.",
        };
        let mut action = None;
        for waiting in [false, true] {
            let rows = entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.validation.waiting() == waiting);
            let count = rows.clone().count();
            if count == 0 {
                continue;
            }
            let section = if waiting {
                "AGUARDANDO"
            } else {
                "EM EXECUÇÃO"
            };
            style::eyebrow(ui, &format!("{section}   {count}"));
            for (index, entry) in rows {
                let item = &entry.validation;
                let source = self.validation_source(item.source);
                let usage = self.validations.measurements.usage.get(&entry.id);
                let response = ui.push_id(entry.id, |ui| {
                    style::settings_card(ui)
                        .show(ui, |ui| {
                            validation_row(ui, item, index, source, reason, usage)
                        })
                        .inner
                });
                action = action.or(response.inner);
                ui.add_space(8.);
            }
        }
        action
    }
}

enum Action {
    Recipes,
    Project,
    Open(u64, Option<u64>),
    Cancel(usize),
}

fn validation_row(
    ui: &mut Ui,
    item: &Validation,
    index: usize,
    source: Option<(u64, Option<u64>, &str)>,
    reason: &str,
    usage: Option<&Usage>,
) -> Option<Action> {
    ui.set_width(ui.available_width());
    let owner = if item.recipe {
        "Receita de validação"
    } else {
        "Claude"
    };
    ui.horizontal_wrapped(|ui| {
        let color = if item.waiting() {
            ui.visuals().warn_fg_color
        } else {
            style::accent(!ui.visuals().dark_mode)
        };
        ui.colored_label(color, RichText::new(item.tool).monospace().strong());
        ui.weak(owner);
    });
    let name = source.map_or("Tarefa indisponível", |(_, _, name)| name);
    ui.add(egui::Label::new(RichText::new(name).font(style::title_font(17.))).wrap());
    ui.add(egui::Label::new(RichText::new(item.directory.display().to_string()).weak()).wrap());
    if item.waiting() {
        ui.add(egui::Label::new(reason).wrap());
    } else {
        let mut cpu = "CPU · medindo…".to_owned();
        let mut memory = "Memória · medindo…".to_owned();
        if let Some(usage) = usage {
            if let Some(value) = usage.cpu_percent {
                let percent = format!("{value:.1}").replace('.', ",");
                cpu = format!("CPU · {percent}%");
            } else if usage.memory.is_none() {
                cpu = "CPU · indisponível".into();
            }
            memory = match usage.memory {
                Some(MemoryUsage::Pss(bytes)) => memory_label(bytes, "PSS"),
                Some(MemoryUsage::Rss(bytes)) => memory_label(bytes, "RSS"),
                None => "Memória · indisponível".into(),
            };
        }
        ui.horizontal_wrapped(|ui| {
            ui.weak(cpu)
                .on_hover_text("CPU da árvore da validação. 100% equivale a um núcleo.");
            ui.weak(memory)
                .on_hover_text("Memória da validação e dos processos filhos.");
        });
    }
    ui.horizontal_wrapped(|ui| {
        if let Some((id, run, _)) = source
            && ui.add(style::secondary("Abrir tarefa")).clicked()
        {
            return Some(Action::Open(id, run));
        }
        if item.waiting() {
            let label = if item.cancelling {
                "Cancelando…"
            } else {
                "Cancelar espera"
            };
            if ui
                .add_enabled(!item.cancelling, style::secondary(label))
                .on_hover_text(
                    "Cancela apenas este comando antes de iniciar. O agente continua ativo.",
                )
                .clicked()
            {
                return Some(Action::Cancel(index));
            }
        }
        None
    })
    .inner
}

fn memory_label(bytes: u64, kind: &str) -> String {
    let mib = format!("{:.1}", bytes as f64 / (1024. * 1024.)).replace('.', ",");
    format!("Memória · {mib} MiB {kind}")
}
