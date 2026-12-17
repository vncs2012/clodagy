//! Local comparison of writer checkouts. One bounded scan per change of
//! writer state, plus an explicit refresh for work done outside Clodagy.
use super::*;
use crate::overlap::{Checkout, TeamReport, observe_team};
use std::sync::mpsc::{self, Receiver, TryRecvError};

type Key = Vec<(Checkout, State)>;

#[derive(Default)]
pub(super) struct Comparison {
    key: Key,
    job: Option<Receiver<TeamReport>>,
    report: Option<TeamReport>,
}

fn writers(run: &Run, main: &Path) -> Key {
    if !run.steps.iter().any(|s| s.checkout_writer) {
        return vec![];
    }
    let mut key = Key::new();
    for (i, step) in run.steps.iter().enumerate() {
        if step.task.is_none() {
            continue;
        }
        let (dir, base) = match &step.checkout {
            Some(tree) if step.checkout_writer => (tree.dir.clone(), tree.base_commit.clone()),
            Some(_) => continue,
            None => (main.to_owned(), None),
        };
        if !key.iter().any(|(c, _)| c.dir == dir) {
            key.push((
                Checkout {
                    task: i as u64,
                    dir,
                    base,
                },
                step.state,
            ));
        }
    }
    key
}

impl Comparison {
    fn start(&mut self, ctx: &egui::Context, key: Key) {
        self.key = key;
        self.report = None;
        let folders = self.key.iter().map(|(c, _)| c.clone()).collect::<Vec<_>>();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("team-overlap".into())
            .spawn(move || {
                let _ = tx.send(observe_team(&folders));
                ctx.request_repaint();
            });
        self.job = Some(rx);
    }

    pub(super) fn show(&mut self, ui: &mut Ui, run: &Run, main: &Path, select: &mut Option<usize>) {
        let key = writers(run, main);
        if key.len() < 2 {
            *self = Self::default();
            return;
        }
        if let Some(job) = &self.job {
            match job.try_recv() {
                Err(TryRecvError::Empty) => {}
                result => {
                    self.report = Some(result.unwrap_or_else(|_| TeamReport {
                        incomplete: true,
                        ..Default::default()
                    }));
                    self.job = None;
                }
            }
        }
        if self.job.is_none() && key != self.key {
            self.start(ui.ctx(), key);
        }
        let Some(report) = &self.report else {
            ui.weak("Conferindo arquivos em comum entre as pastas…");
            return;
        };
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            if !report.pairs.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, "Arquivos em comum · revise antes de integrar");
            } else if !report.incomplete {
                ui.weak("Nenhum arquivo em comum na última comparação.");
            }
            if report.incomplete {
                ui.weak("Comparação parcial").on_hover_text("Uma pasta não pôde ser lida, falta o commit base ou a consulta atingiu o limite.");
            }
            refresh = ui.link("Comparar novamente").clicked();
        });
        for (left, right) in &report.pairs {
            ui.horizontal_wrapped(|ui| {
                for i in [*left as usize, right.task as usize] {
                    if ui.link(&run.steps[i].role).clicked() {
                        *select = Some(i);
                    }
                }
                let names = right
                    .paths
                    .iter()
                    .take(3)
                    .map(|p| p.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" · ");
                ui.add(
                    egui::Label::new(excerpt(&names, 110))
                        .wrap()
                        .selectable(true),
                )
                .on_hover_text(names);
                if right.paths.len() > 3 {
                    ui.weak(format!("+{} arquivos", right.paths.len() - 3));
                }
            });
        }
        if refresh {
            self.start(ui.ctx(), self.key.clone());
        }
    }
}
