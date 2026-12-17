use super::*;
use crate::machine::sync::{Changes, Session, Snapshot};
use std::{path::PathBuf, sync::Arc};

#[derive(Default)]
pub(in crate::ui::teams::page) struct Preparation {
    pending: Option<JoinHandle<Result<Snapshot, String>>>,
    error: Option<String>,
}

fn diff(ui: &mut Ui, changes: &Changes, height: f32) {
    if changes.patch.is_empty() {
        ui.weak("Sem alterações rastreadas.");
        return;
    }
    let light = !ui.visuals().dark_mode;
    let row = ui.text_style_height(&egui::TextStyle::Monospace);
    let total = changes.summary.len() + 1 + changes.rows();
    egui::ScrollArea::both()
        .id_salt("changes")
        .auto_shrink([false, true])
        .max_height(height)
        .show_rows(ui, row, total, |ui, range| {
            for i in range {
                if let Some(file) = changes.summary.get(i) {
                    ui.add(egui::Label::new(RichText::new(file).monospace().strong()).extend());
                } else if i == changes.summary.len() {
                    ui.separator();
                } else {
                    let line = changes.line(i - changes.summary.len() - 1);
                    let color = match line.as_bytes().first() {
                        Some(b'+') if light => egui::Color32::from_rgb(18, 102, 70),
                        Some(b'+') => egui::Color32::from_rgb(130, 211, 173),
                        Some(b'-') => ui.visuals().error_fg_color,
                        Some(b'@') => style::accent(light),
                        _ if line.starts_with("index ") => ui.visuals().weak_text_color(),
                        _ => ui.visuals().text_color(),
                    };
                    ui.add(egui::Label::new(RichText::new(line).monospace().color(color)).extend());
                }
            }
        });
}

pub(super) fn outgoing(ui: &mut Ui, launch: &mut Launch) {
    let plan = &mut launch.file_sync;
    let review = &mut launch.review.sync;
    if plan.stages.is_empty() {
        plan.snapshot = None;
        *review = Preparation::default();
        return;
    }
    ui.separator();
    ui.strong("Arquivos para as etapas marcadas");
    ui.weak("Cada etapa terá uma cópia ao lado da pasta remota. O destino precisa ter o mesmo commit. Entram alterações rastreadas e novos arquivos com git add. Submódulos ficam de fora.");
    if review.pending.as_ref().is_some_and(JoinHandle::is_finished) {
        match review
            .pending
            .take()
            .unwrap()
            .join()
            .unwrap_or_else(|_| Err("Leitura interrompida.".into()))
        {
            Ok(snapshot) => plan.snapshot = Some(Arc::new(snapshot)),
            Err(message) => review.error = Some(message),
        }
    }
    ui.horizontal_wrapped(|ui| {
        if let Some(s) = &plan.snapshot {
            ui.monospace(format!(
                "Base {} · {} bytes",
                s.commit(),
                s.changes.patch.len()
            ));
        }
        if review.pending.is_none() && ui.small_button("Atualizar prévia").clicked() {
            launch.machines_approved = false;
            plan.snapshot = None;
            review.error = None;
        }
    });
    if let Some(s) = &plan.snapshot {
        diff(ui, &s.changes, 132.);
    } else if let Some(error) = &review.error {
        ui.colored_label(ui.visuals().warn_fg_color, error);
    } else {
        if review.pending.is_none() {
            let dir = launch.folder.path().to_owned();
            review.pending = Some(std::thread::spawn(move || Snapshot::read(&dir)));
        }
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Conferindo os arquivos locais…");
        });
    }
}

pub(super) fn list(ui: &mut Ui, project: &Project) -> Option<u64> {
    let mut tasks = project
        .sessions
        .iter()
        .rev()
        .filter_map(|(&id, meta)| {
            let chat = meta.chat.as_ref()?;
            chat.file_sync.as_ref()?;
            Some((id, meta, chat.machine.as_ref()?))
        })
        .peekable();
    tasks.peek()?;
    let mut selected = None;
    ui.strong("Cópias Git das etapas");
    for (id, meta, machine) in tasks {
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Revisar arquivos").clicked() {
                selected = Some(id);
            }
            ui.label(format!("#{} · {} · {}", id, machine.host, meta.name));
        });
    }
    ui.separator();
    selected
}

enum State {
    Ready,
    Loading(JoinHandle<Result<Changes, String>>),
    Preview(Arc<Changes>),
    Applying(JoinHandle<Result<(), String>>),
    Finished(Result<(), String>),
}

pub(super) struct Review {
    task: u64,
    state: State,
}

impl Review {
    pub(super) fn new(task: u64) -> Self {
        Self {
            task,
            state: State::Ready,
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        project: &Project,
        busy: &impl Fn(u64) -> bool,
    ) -> bool {
        self.poll();
        let mut close = false;
        let applying = matches!(self.state, State::Applying(_));
        let modal = style::modal(ctx, ("file-sync", self.task)).show(ctx, |ui| {
            style::dialog_width(ui, 730.);
            style::dialog_title(ui, "Arquivos da etapa", style::Icon::Diff);
            let target = project.sessions.get(&self.task).and_then(|meta| {
                let h = meta.chat.as_ref()?;
                Some((meta, h.machine.as_ref()?, h.file_sync.as_ref()?))
            });
            if let Some((meta, m, s)) = target {
                ui.strong(format!("#{} · {} · {}", self.task, m.label(), meta.name));
                if let Ok(path) = s.directory(m) {
                    ui.monospace(path);
                }
                let dir = meta.directory(&project.dir);
                ui.label(format!("Destino local · {}", dir.display()));
                ui.separator();
                if !project.machines.contains(m) {
                    ui.label("O destino SSH mudou ou foi removido. Confira o cadastro.");
                } else if busy(self.task) {
                    ui.label("Aguarde a conclusão do turno antes de revisar os arquivos.");
                } else {
                    self.controls(ui, m, s, dir.to_owned());
                }
            } else {
                ui.label("Conversa indisponível.");
            }
            style::dialog_actions(ui, |ui| {
                close = ui
                    .add_enabled(!applying, egui::Button::new("Fechar"))
                    .clicked();
            });
        });
        !matches!(self.state, State::Applying(_)) && (close || modal.should_close())
    }

    fn controls(&mut self, ui: &mut Ui, m: &Machine, s: &Session, dir: PathBuf) {
        match &self.state {
            State::Loading(_) | State::Applying(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if matches!(self.state, State::Loading(_)) {
                        "Consultando os arquivos por SSH…"
                    } else {
                        "Conferindo e aplicando os arquivos revisados…"
                    });
                });
                return;
            }
            State::Ready => {
                ui.label("Consulte o que mudou na cópia desde o envio. Arquivos novos precisam de git add no destino. A consulta não altera o projeto local.");
            }
            State::Preview(changes) => {
                diff(
                    ui,
                    changes,
                    (ui.ctx().screen_rect().height() - 400.).clamp(110., 370.),
                );
                if !changes.patch.is_empty() {
                    ui.weak("Confira o patch. A aplicação altera os arquivos na pasta local, sem adicionar ao índice ou criar um commit.");
                    if style::primary(ui, "Aplicar ao projeto local", true).clicked() {
                        let session = s.clone();
                        let reviewed = Arc::clone(changes);
                        self.state = State::Applying(std::thread::spawn(move || {
                            session.apply(&dir, &reviewed)
                        }));
                        ui.ctx().request_repaint();
                        return;
                    }
                }
            }
            State::Finished(Ok(())) => {
                ui.strong("Mudanças aplicadas na pasta local.");
                return;
            }
            State::Finished(Err(error)) => {
                ui.colored_label(ui.visuals().warn_fg_color, error);
            }
        }
        if ui.button("Consultar mudanças por SSH").clicked() {
            let (session, machine) = (s.clone(), m.clone());
            self.state =
                State::Loading(std::thread::spawn(move || session.preview(&machine, &dir)));
            ui.ctx().request_repaint();
        }
    }

    fn poll(&mut self) {
        match &self.state {
            State::Loading(job) if job.is_finished() => {
                let State::Loading(job) = std::mem::replace(&mut self.state, State::Ready) else {
                    unreachable!()
                };
                self.state = match job
                    .join()
                    .unwrap_or_else(|_| Err("Consulta interrompida.".into()))
                {
                    Ok(changes) => State::Preview(Arc::new(changes)),
                    Err(error) => State::Finished(Err(error)),
                };
            }
            State::Applying(job) if job.is_finished() => {
                let State::Applying(job) = std::mem::replace(&mut self.state, State::Ready) else {
                    unreachable!()
                };
                self.state =
                    State::Finished(job.join().unwrap_or_else(|_| {
                        Err("Aplicação interrompida. Confira a pasta.".into())
                    }));
            }
            _ => {}
        }
    }
}
