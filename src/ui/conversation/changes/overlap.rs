use super::{Panel, style};
use crate::{
    git,
    overlap::{Checkout, Report, observe},
    worktree::Worktree,
};
use eframe::egui::{self, RichText};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

struct Inputs {
    own: Checkout,
    review_root: PathBuf,
    others: Vec<Checkout>,
}

fn checkout(task: u64, tree: &Worktree) -> Checkout {
    Checkout {
        task,
        dir: tree.dir.clone(),
        base: tree.base_commit.clone(),
    }
}

struct Scan {
    inputs: Arc<Inputs>,
    response: Receiver<Result<Option<Report>, String>>,
}

#[derive(Default)]
pub(super) struct State {
    inputs: Option<Arc<Inputs>>,
    pending: Option<Scan>,
    report: Option<Result<Report, String>>,
    refresh: bool,
}

impl State {
    pub(super) fn refresh(&mut self) {
        self.refresh = true;
    }

    pub(super) fn update(
        &mut self,
        ctx: &egui::Context,
        panel: &Panel<'_>,
        review_root: Option<&Path>,
    ) {
        let others = panel
            .project_tasks
            .iter()
            .filter(|(task, _)| **task != panel.id)
            .filter_map(|(&task, meta)| meta.worktree.as_ref().map(|tree| (task, tree)));
        if let Some((own, root)) = panel
            .worktree
            .zip(review_root)
            .filter(|_| others.clone().next().is_some())
        {
            let unchanged = self.inputs.as_ref().is_some_and(|inputs| {
                inputs.review_root == root
                    && inputs.own.task == panel.id
                    && inputs.own.dir == own.dir
                    && inputs.own.base == own.base_commit
                    && inputs
                        .others
                        .iter()
                        .map(|c| (c.task, c.dir.as_path(), c.base.as_deref()))
                        .eq(others.clone().map(|(task, tree)| {
                            (task, tree.dir.as_path(), tree.base_commit.as_deref())
                        }))
            });
            if !unchanged {
                self.inputs = Some(Arc::new(Inputs {
                    own: checkout(panel.id, own),
                    review_root: root.to_owned(),
                    others: others.map(|(task, tree)| checkout(task, tree)).collect(),
                }));
                self.report = None;
                self.refresh = true;
            }
        } else {
            self.inputs = None;
            self.report = None;
        }

        if let Some(scan) = &self.pending {
            let result = match scan.response.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    Err("A consulta de sobreposição foi interrompida.".into())
                }
            };
            if !self.refresh
                && self
                    .inputs
                    .as_ref()
                    .is_some_and(|inputs| Arc::ptr_eq(inputs, &scan.inputs))
            {
                self.report = result.transpose();
            }
            self.pending = None;
        }

        if self.refresh
            && let Some(inputs) = &self.inputs
        {
            let (send, response) = mpsc::channel();
            self.pending = Some(Scan {
                inputs: inputs.clone(),
                response,
            });
            self.refresh = false;
            let inputs = inputs.clone();
            let ctx = ctx.clone();
            thread::spawn(move || {
                let result = git::repository_root(&inputs.own.dir).and_then(|root| {
                    if root == inputs.review_root {
                        observe(&inputs.own, &inputs.others).map(Some)
                    } else {
                        Ok(None)
                    }
                });
                let _ = send.send(result);
                ctx.request_repaint();
            });
        }
    }

    pub(super) fn show(&self, ui: &mut egui::Ui, panel: &Panel<'_>) -> Option<u64> {
        let refreshing = self.refresh || self.pending.is_some();
        let report = match self.report.as_ref()? {
            Ok(report) => report,
            Err(error) => {
                if refreshing {
                    ui.weak("Atualizando a sobreposição…");
                } else {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("Sobreposição indisponível · {error}"))
                                .small()
                                .weak(),
                        )
                        .wrap(),
                    );
                }
                return None;
            }
        };
        if report.matches.is_empty() && report.skipped == 0 && report.partial == 0 {
            return None;
        }

        let light = !ui.visuals().dark_mode;
        ui.add_space(5.);
        egui::Frame::new()
            .fill(style::rail(light))
            .stroke((1., style::line(light)))
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if refreshing {
                    ui.weak("Atualizando a sobreposição…");
                }
                let mut target = None;
                if !report.matches.is_empty() {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        RichText::new("Possível conflito no Git").strong(),
                    );
                    ui.small("Arquivos alterados em comum entre worktrees.");
                    let height = (ui.available_height() * 0.30).clamp(48., 145.);
                    egui::ScrollArea::vertical()
                        .id_salt(("overlap-matches", panel.id))
                        .max_height(height)
                        .show(ui, |ui| {
                            for matched in &report.matches {
                                let Some(meta) = panel.project_tasks.get(&matched.task) else {
                                    continue;
                                };
                                ui.push_id(matched.task, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.strong(&meta.name);
                                        if ui.small_button("Abrir tarefa").clicked() {
                                            target = Some(matched.task);
                                        }
                                    });
                                    if matched.paths.len() > 1 {
                                        egui::CollapsingHeader::new(format!(
                                            "{} arquivos em comum",
                                            matched.paths.len()
                                        ))
                                        .id_salt("overlap-paths")
                                        .show(ui, |ui| {
                                            let height =
                                                ui.text_style_height(&egui::TextStyle::Monospace);
                                            egui::ScrollArea::vertical()
                                                .id_salt("overlap-file-list")
                                                .max_height(94.)
                                                .show_rows(
                                                    ui,
                                                    height,
                                                    matched.paths.len(),
                                                    |ui, rows| {
                                                        for path in &matched.paths[rows] {
                                                            show_path(ui, path);
                                                        }
                                                    },
                                                );
                                        });
                                    } else if let Some(path) = matched.paths.first() {
                                        show_path(ui, path);
                                    }
                                });
                            }
                        });
                }
                if report.skipped > 0 || report.partial > 0 {
                    let mut details = Vec::new();
                    match report.skipped {
                        0 => {}
                        1 => details.push("1 worktree indisponível".into()),
                        n => details.push(format!("{n} worktrees indisponíveis")),
                    }
                    match report.partial {
                        0 => {}
                        1 => details.push("1 worktree sem base salva".into()),
                        n => details.push(format!("{n} worktrees sem base salva")),
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("Leitura parcial · {}", details.join(" · ")))
                                .small()
                                .weak(),
                        )
                        .wrap(),
                    )
                    .on_hover_text("Worktrees sem base salva contribuem com as alterações locais.");
                }
                target
            })
            .inner
    }
}

fn show_path(ui: &mut egui::Ui, path: &Path) {
    let label = path.to_string_lossy();
    ui.add(egui::Label::new(RichText::new(label.as_ref()).monospace()).truncate())
        .on_hover_text(label);
}
