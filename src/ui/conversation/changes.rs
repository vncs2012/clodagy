mod comment;
mod overlap;
use super::{Action, History, Panel, git, style};
use crate::{
    chat::work_location::{self, Evidence, Location},
    git::Checkout,
    pull_request::Base,
    ui::folder,
};
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, RichText, vec2};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Changes {
    pub turn: super::turn::Turn,
    filtered: bool,
    pub comment: comment::Editor,
    pub concurrent: bool,
    refresh: bool,
    busy: bool,
    inventory: Option<Result<git::Inventory, String>>,
    checkouts: Vec<Checkout>,
    selected: Option<git::File>,
    patch: Option<(git::File, Result<Patch, String>)>,
    patch_dirty: bool,
    pending: Option<Receiver<Update>>,
    pr_base: Option<Base>,
    requested: Option<(PathBuf, bool)>,
    work: std::collections::VecDeque<Location>,
    checked_at: Option<Instant>,
    picker: Option<folder::Picker>,
    overlap: overlap::State,
}

enum Update {
    Inventory {
        result: Result<git::Inventory, String>,
        checkouts: Option<Vec<Checkout>>,
    },
    Patch(git::File, Result<Patch, String>),
}

impl Changes {
    pub fn review_root(&self) -> Option<&Path> {
        self.inventory
            .as_ref()?
            .as_ref()
            .ok()
            .map(|repo| repo.root.as_path())
    }

    pub fn refresh(&mut self) {
        self.refresh = true;
        self.refresh_overlap();
    }

    pub(super) fn refresh_overlap(&mut self) {
        self.overlap.refresh();
    }

    fn directory<'a>(&'a self, panel: &Panel<'a>) -> &'a Path {
        panel.review_dir.unwrap_or_else(|| {
            self.inventory
                .as_ref()
                .and_then(|result| result.as_ref().ok())
                .map_or(panel.dir, |repo| repo.root.as_path())
        })
    }

    fn start(&mut self, ui: &egui::Ui, job: impl FnOnce() -> Update + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        let ctx = ui.ctx().clone();
        self.pending = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, ui: &egui::Ui, panel: &Panel<'_>, history: &History) {
        let target = panel.review_dir.unwrap_or(panel.dir);
        let discover = panel.review_dir.is_none()
            && (panel.worktree.is_none()
                || history
                    .work_locations
                    .iter()
                    .any(|location| location.evidence != Evidence::Session));
        if discover && self.work != history.work_locations {
            self.work.clone_from(&history.work_locations);
            self.refresh = true;
        }
        if !self
            .requested
            .as_ref()
            .is_some_and(|(path, auto)| path == target && *auto == discover)
        {
            self.filtered = false;
            self.requested = Some((target.to_path_buf(), discover));
            self.inventory = None;
            self.checkouts.clear();
            self.selected = None;
            self.patch = None;
            self.pending = None;
            self.checked_at = None;
            self.refresh = true;
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Update::Inventory { result, checkouts }) => {
                    if let Some(checkouts) = checkouts {
                        self.checkouts = checkouts;
                    }
                    self.selected = result.as_ref().ok().and_then(|repo| {
                        self.selected
                            .as_ref()
                            .and_then(|selected| repo.files.iter().find(|f| f.same_entry(selected)))
                            .or_else(|| repo.files.first())
                            .cloned()
                    });
                    self.patch_dirty = true;
                    self.checked_at = Some(Instant::now());
                    if result.as_ref().ok().map(|repo| &repo.root)
                        != self
                            .inventory
                            .as_ref()
                            .and_then(|old| old.as_ref().ok())
                            .map(|repo| &repo.root)
                    {
                        self.patch = None;
                        ui.ctx().request_repaint();
                    }
                    self.inventory = Some(result);
                }
                Ok(Update::Patch(file, result)) => self.patch = Some((file, result)),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.inventory = Some(Err("A consulta do Git foi interrompida.".into()));
                    self.patch = None;
                    self.checked_at = Some(Instant::now());
                }
            }
            self.pending = None;
        }
        let wait = self.checked_at.map(|checked| {
            let interval = if self.inventory.as_ref().is_some_and(Result::is_ok) {
                3
            } else {
                10
            };
            Duration::from_secs(interval).saturating_sub(checked.elapsed())
        });
        let refresh = std::mem::take(&mut self.refresh);
        if refresh || wait.is_some_and(|wait| wait.is_zero()) {
            let dir = self.directory(panel).to_path_buf();
            let resolve = discover && (refresh || dir == target);
            let target = target.to_path_buf();
            let name = panel.name.to_owned();
            let worktree = panel
                .worktree
                .filter(|tree| panel.review_dir.is_none() || tree.dir == target)
                .cloned();
            let pr_base = self.pr_base.clone();
            let mut work = Vec::new();
            if resolve {
                work.extend(work_location::from_history(history));
                work.extend(history.work_locations.iter().cloned());
            }
            self.start(ui, move || {
                let (directory, checkouts) = if resolve {
                    let location =
                        crate::git::locate_observed_review(&target, &name, pr_base.as_ref(), &work);
                    (location.directory, Some(location.choices))
                } else {
                    (Ok(dir), None)
                };
                let result = directory.and_then(|directory| {
                    let worktree = worktree.as_ref().filter(|tree| {
                        tree.dir.starts_with(&directory) || directory.starts_with(&tree.dir)
                    });
                    git::inventory(&directory, worktree, pr_base.as_ref())
                });
                Update::Inventory { result, checkouts }
            });
        } else {
            if let Some(wait) = wait {
                ui.ctx().request_repaint_after(wait);
            }
            if let (Some(Ok(repo)), Some(file)) = (&self.inventory, &self.selected)
                && (self.patch_dirty
                    || !self
                        .patch
                        .as_ref()
                        .is_some_and(|(loaded, _)| loaded == file))
            {
                let root = repo.root.clone();
                let comparison = repo
                    .comparison
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .cloned();
                let file = file.clone();
                self.patch_dirty = false;
                self.start(ui, move || {
                    let patch = git::patch(&root, &file, comparison.as_ref()).map(Patch::new);
                    Update::Patch(file, patch)
                });
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        panel: &Panel<'_>,
        busy: bool,
        pr_base: Option<Base>,
        review_pending: bool,
        history: &History,
        expand: Option<&mut bool>,
    ) -> Option<Action> {
        let id = panel.id;
        self.refresh |= self.busy && !busy;
        self.busy = busy;
        if self.pr_base != pr_base {
            self.pr_base = pr_base;
            self.refresh = true;
        }
        self.poll(ui, panel, history);
        let review_root = self
            .inventory
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .map(|repo| repo.root.as_path());
        self.overlap.update(ui.ctx(), panel, review_root);
        let light = !ui.visuals().dark_mode;
        let mut action = None;
        let mut filtered = None;
        if let Some(Ok(repo)) = &self.inventory {
            let observation = self.turn.for_repo(&repo.root);
            if observation.is_err() {
                self.filtered = false;
            }
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.filtered, false, "Todos");
                let turn = ui.add_enabled_ui(observation.is_ok(), |ui| {
                    ui.selectable_value(&mut self.filtered, true, "Último turno")
                }).inner;
                if let Some(expanded) = expand
                    && ui.button("Ampliar").on_hover_text("Usar toda a área da tarefa para ler o diff").clicked() {
                    *expanded = true;
                    ui.ctx().request_repaint();
                }
                if let Err(reason) = observation {
                    turn.on_disabled_hover_text(reason);
                } else {
                    turn.on_hover_text("Filtrar arquivos por mudanças observadas durante o último turno desta sessão.");
                }
            });
            if self.concurrent || self.turn.concurrent {
                let warning = if self.concurrent {
                    "Outra execução ou terminal ativo nesta pasta."
                } else {
                    "Houve outra execução ou terminal ativo durante o turno."
                };
                ui.label(
                    RichText::new(warning)
                        .color(ui.visuals().warn_fg_color)
                        .small(),
                );
            }
            if self.filtered
                && let Ok(observed) = observation
            {
                let matched = repo
                    .files
                    .iter()
                    .enumerate()
                    .filter(|(_, file)| {
                        observed.changed.contains(&file.path)
                            || file
                                .previous()
                                .is_some_and(|path| observed.changed.contains(path))
                    })
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>();
                ui.small("A primeira leitura pode perder edições iniciais. O diff atual inclui mudanças de qualquer autor, inclusive anteriores ao turno.");
                filtered = Some(matched);
            }
        }
        let short = ui.available_height() < 290.;
        if !short {
            ui.add_space(5.);
        }
        let mut repository_details = |ui: &mut egui::Ui| {
            egui::Frame::new()
                .fill(style::rail(light))
                .stroke((1., style::line(light)))
                .corner_radius(10)
                .inner_margin(egui::Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let count = filtered.as_ref().map(Vec::len).or_else(|| {
                            self.inventory
                                .as_ref()?
                                .as_ref()
                                .ok()
                                .map(|repo| repo.files.len())
                        });
                        let title = match count {
                            Some(1) => "1 arquivo".to_owned(),
                            Some(n) => format!("{n} arquivos"),
                            None => "Arquivos".to_owned(),
                        };
                        ui.label(RichText::new(title).font(style::title_font(17.)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_enabled_ui(self.inventory.is_some(), |ui| {
                                if style::icon_button(
                                    ui,
                                    style::Icon::Refresh,
                                    "Atualizar alterações",
                                    false,
                                )
                                .clicked()
                                {
                                    self.refresh();
                                    ui.ctx().request_repaint();
                                }
                            });
                        });
                    });
                    let directory = self.directory(panel).to_path_buf();
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Escolher pasta").clicked() {
                            self.picker = Some(folder::Picker::new(directory.clone(), ui.ctx()));
                        }
                        if !self.checkouts.is_empty() {
                            egui::ComboBox::from_id_salt(("review-worktrees", id))
                                .selected_text("Worktrees do projeto")
                                .truncate()
                                .height(280.)
                                .show_ui(ui, |ui| {
                                    ui.set_max_width(
                                        (ui.ctx().screen_rect().width() - 64.).min(480.),
                                    );
                                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                                    for checkout in &self.checkouts {
                                        let path = checkout
                                            .directory
                                            .strip_prefix(panel.dir)
                                            .unwrap_or(&checkout.directory);
                                        let name = if checkout.branch.is_empty() {
                                            "HEAD destacado"
                                        } else {
                                            &checkout.branch
                                        };
                                        let label = format!("{name} · {}", path.display());
                                        if ui
                                            .selectable_label(
                                                checkout.directory == directory,
                                                label,
                                            )
                                            .on_hover_text(checkout.directory.display().to_string())
                                            .clicked()
                                        {
                                            action = Some(Action::SetReviewDirectory(
                                                id,
                                                Some(checkout.directory.clone()),
                                            ));
                                            ui.close_menu();
                                        }
                                    }
                                });
                        }
                        if panel.review_dir.is_some()
                            && ui.small_button("Voltar à seleção automática").clicked()
                        {
                            action = Some(Action::SetReviewDirectory(id, None));
                        }
                    });
                    let path = directory.display().to_string();
                    ui.add(egui::Label::new(RichText::new(&path).small().weak()).truncate())
                        .on_hover_text(path);
                    if let Some(Ok(repo)) = &self.inventory {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Label::new(RichText::new(&repo.branch).monospace().size(12.))
                                    .truncate(),
                            )
                            .on_hover_text(&repo.branch);
                        });
                        let scope = match &repo.comparison {
                            Ok(Some(comparison)) => {
                                format!("Commits desde {} e alterações locais", comparison.label)
                            }
                            Ok(None) => "Alterações locais · Base da branch indisponível".into(),
                            Err(error) => format!("Alterações locais · {error}"),
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(scope).color(style::muted(light)).size(12.),
                            )
                            .wrap(),
                        );
                    }
                });
        };
        if short {
            egui::CollapsingHeader::new("Pasta e base da comparação")
                .id_salt(("review-repository", id))
                .show(ui, repository_details);
        } else {
            repository_details(ui);
        }
        if let Some(task) = self.overlap.show(ui, panel) {
            action = Some(Action::OpenOverlapTask(task));
        }
        if let Some(picker) = &mut self.picker {
            let modal = style::modal(ui.ctx(), ("review-directory", id)).show(ui.ctx(), |ui| {
                style::dialog_width(ui, 530.);
                style::dialog_title(ui, "Pasta das alterações", style::Icon::Folder);
                picker.show_for(
                    ui,
                    "Escolha o repositório ou a worktree a revisar.",
                    "Usar esta pasta",
                )
            });
            let close = modal.should_close();
            if let Some(folder::Choice::Open(path)) = modal.inner {
                action = Some(Action::SetReviewDirectory(id, Some(path)));
                self.picker = None;
            } else if close || matches!(modal.inner, Some(folder::Choice::Cancel)) {
                self.picker = None;
            }
        }
        if !short {
            ui.add_space(5.);
        }
        let repo = match &self.inventory {
            None => {
                message(
                    ui,
                    "Consultando o Git…",
                    "Lendo os arquivos alterados.",
                    true,
                );
                return action;
            }
            Some(Err(error)) => {
                if review_pending && panel.review_dir.is_none() && panel.worktree.is_none() {
                    message(
                        ui,
                        "Consultando o PR ou MR…",
                        "Buscando a branch da tarefa.",
                        true,
                    );
                } else {
                    message(ui, "Alterações indisponíveis", error, false);
                }
                return action;
            }
            Some(Ok(repo)) if repo.files.is_empty() => {
                message(
                    ui,
                    "Nenhuma alteração para revisar",
                    "Os arquivos alterados aparecem aqui conforme o trabalho avança.",
                    false,
                );
                return action;
            }
            Some(Ok(repo)) => repo,
        };
        let count = filtered.as_ref().map_or(repo.files.len(), Vec::len);
        if count == 0 {
            message(
                ui,
                "Nenhum arquivo correspondente",
                "As leituras podem não registrar edições muito rápidas. Use Todos para revisar o diff atual.",
                false,
            );
            return action;
        }
        let at =
            |index: usize| &repo.files[filtered.as_ref().map_or(index, |indices| indices[index])];
        if let Some(files) = &filtered
            && self
                .selected
                .as_ref()
                .is_none_or(|selected| !files.iter().any(|&i| &repo.files[i] == selected))
        {
            self.selected = Some(at(0).clone());
            ui.ctx().request_repaint();
        }
        let mut files = |ui: &mut egui::Ui, height: f32| {
            egui::ScrollArea::vertical()
                .id_salt(("changed-files-list", id))
                .max_height(height)
                .auto_shrink([false, true])
                .show_rows(ui, 41., count, |ui, rows| {
                    for index in rows {
                        let file = at(index);
                        let active = self.selected.as_ref() == Some(file);
                        if ui
                            .push_id(index, |ui| file_row(ui, file, active))
                            .inner
                            .clicked()
                        {
                            self.selected = Some(file.clone());
                            ui.ctx().request_repaint();
                        }
                    }
                });
        };
        if ui.available_width() >= 650. {
            let width = (ui.available_width() * 0.28).clamp(200., 270.);
            egui::SidePanel::left(egui::Id::new(("changed-files", id)))
                .exact_width(width)
                .resizable(false)
                .show_separator_line(true)
                .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(4, 3)))
                .show_inside(ui, |ui| {
                    let height = ui.available_height();
                    files(ui, height);
                });
        } else if ui.available_height() >= 315. {
            let height = (ui.available_height() * 0.32).min(180.);
            files(ui, height);
            ui.separator();
        } else if count > 1 || self.selected.is_none() {
            // With one file the diff header already shows the name. Reserve
            // the remaining height for the patch instead of a one-item picker.
            let label = self.selected.as_ref().map_or_else(
                || "Selecionar arquivo".into(),
                |file| file.path.to_string_lossy(),
            );
            let label = compact_path(&label, ui.available_width());
            egui::ComboBox::from_id_salt(("changed-file", id))
                .width((ui.available_width() - 12.).max(1.))
                .height(220.)
                .truncate()
                .selected_text(label)
                .show_ui(ui, |ui| {
                    ui.set_max_width((ui.ctx().screen_rect().width() - 64.).min(480.));
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    for index in 0..count {
                        let file = at(index);
                        ui.push_id(index, |ui| {
                            let (_, status) = file.status();
                            let text = format!("{}  {}", status, file.path.display());
                            ui.selectable_value(&mut self.selected, Some(file.clone()), text);
                        });
                    }
                });
        }
        let Some(file) = &self.selected else {
            return action;
        };
        let patch = self.patch.as_ref().filter(|(loaded, _)| loaded == file);
        ui.push_id(("diff", id, &file.path, file.untracked()), |ui| {
            let patch = patch.map(|(_, result)| result);
            if let Some(index) = file_diff(ui, file, patch)
                && let Some(Ok(patch)) = patch
            {
                self.comment.select(repo, file, patch, index);
                ui.ctx().request_repaint();
            }
        });
        action
    }
}

fn message(ui: &mut egui::Ui, title: &str, detail: &str, loading: bool) {
    ui.add_space((ui.available_height() * 0.20).min(70.));
    ui.vertical_centered(|ui| {
        if loading {
            ui.spinner();
        }
        ui.label(RichText::new(title).font(style::title_font(16.)));
        ui.add(egui::Label::new(RichText::new(detail).weak()).wrap());
    });
}

fn file_row(ui: &mut egui::Ui, file: &git::File, active: bool) -> egui::Response {
    let light = !ui.visuals().dark_mode;
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width().max(1.), 41.),
        egui::Sense::click(),
    );
    let (mark, status) = file.status();
    let path = file.path.to_string_lossy();
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            active,
            format!("{status} {path}"),
        )
    });
    let painter = ui.painter_at(rect);
    if active || response.hovered() {
        let fill = if active {
            tone(light, [226, 234, 249], [35, 47, 70])
        } else {
            ui.visuals().selection.bg_fill
        };
        painter.rect_filled(rect, 7., fill);
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            7.,
            (1., style::focus_line(light)),
            egui::StrokeKind::Inside,
        );
    }
    let badge = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 19., rect.center().y),
        vec2(23., 23.),
    );
    let kind = match mark {
        "+" => Kind::Added,
        "−" => Kind::Removed,
        _ => Kind::Hunk,
    };
    painter.rect_filled(badge, 6., kind.fill(light));
    painter.text(
        badge.center(),
        Align2::CENTER_CENTER,
        mark,
        FontId::monospace(12.),
        kind.ink(ui),
    );
    let name = file
        .path
        .file_name()
        .map_or_else(|| path.clone(), |s| s.to_string_lossy());
    let parent = file
        .path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    let location = parent.map_or_else(|| status.into(), Path::to_string_lossy);
    let area = egui::Rect::from_min_max(rect.min + vec2(38., 2.), rect.max - vec2(8., 2.));
    {
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(area));
        ui.set_clip_rect(ui.clip_rect().intersect(area));
        ui.spacing_mut().item_spacing.y = 1.;
        ui.add(
            egui::Label::new(RichText::new(name).font(style::title_font(13.)))
                .truncate()
                .selectable(false)
                .sense(egui::Sense::hover()),
        );
        ui.add(
            egui::Label::new(RichText::new(location).size(11.).color(style::muted(light)))
                .truncate()
                .selectable(false)
                .sense(egui::Sense::hover()),
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{status}\n{path}"))
}

fn compact_path(path: &str, width: f32) -> &str {
    if path.chars().count() as f32 * 8. <= width - 100. {
        return path;
    }
    path.rsplit('/').next().unwrap_or(path)
}

fn file_diff(
    ui: &mut egui::Ui,
    file: &git::File,
    patch: Option<&Result<Patch, String>>,
) -> Option<usize> {
    let light = !ui.visuals().dark_mode;
    let path = file.path.to_string_lossy();
    let width = ui.available_width();
    ui.horizontal(|ui| {
        ui.add_space(5.);
        let ready = patch.and_then(|patch| patch.as_ref().ok());
        let mut copy = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(patch) = ready {
                if !patch.raw.is_empty() {
                    copy =
                        style::icon_button(ui, style::Icon::Copy, "Copiar diff do arquivo", false)
                            .clicked();
                }
                if width > 320. && patch.added + patch.removed > 0 {
                    ui.label(
                        RichText::new(format!("+{}", patch.added))
                            .monospace()
                            .size(12.)
                            .color(Kind::Added.ink(ui)),
                    );
                    ui.label(
                        RichText::new(format!("−{}", patch.removed))
                            .monospace()
                            .size(12.)
                            .color(Kind::Removed.ink(ui)),
                    );
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(compact_path(&path, width)).font(style::title_font(14.)),
                    )
                    .truncate(),
                )
                .on_hover_text(format!("{}\n{path}", file.status().1));
            });
        });
        if copy && let Some(patch) = ready {
            ui.ctx().copy_text(patch.raw.clone());
        }
    });
    if let Some(previous) = file.previous() {
        ui.add(
            egui::Label::new(
                RichText::new(format!("Antes: {}", previous.display()))
                    .size(12.)
                    .color(style::muted(light)),
            )
            .truncate(),
        );
    }
    match patch {
        None => message(ui, "Carregando o diff…", "", true),
        Some(Err(error)) => message(ui, "Diff indisponível", error, false),
        Some(Ok(patch)) => return patch.show(ui),
    }
    None
}

#[derive(Clone, Copy)]
enum Kind {
    Section,
    Hunk,
    Added,
    Removed,
    Context,
    Meta,
}

fn tone(light: bool, day: [u8; 3], night: [u8; 3]) -> Color32 {
    let [r, g, b] = if light { day } else { night };
    Color32::from_rgb(r, g, b)
}

impl Kind {
    fn fill(self, light: bool) -> Color32 {
        match self {
            Self::Section => tone(light, [239, 242, 248], [29, 34, 44]),
            Self::Hunk => tone(light, [230, 237, 251], [31, 41, 61]),
            Self::Added => tone(light, [225, 245, 234], [21, 46, 37]),
            Self::Removed => tone(light, [252, 232, 234], [57, 31, 39]),
            Self::Context | Self::Meta => Color32::TRANSPARENT,
        }
    }

    fn ink(self, ui: &egui::Ui) -> Color32 {
        let light = !ui.visuals().dark_mode;
        match self {
            Self::Hunk => tone(light, [57, 83, 133], [164, 190, 239]),
            Self::Added => tone(light, [18, 95, 62], [147, 225, 186]),
            Self::Removed => tone(light, [138, 48, 60], [249, 169, 182]),
            Self::Meta => style::muted(light),
            Self::Context | Self::Section => ui.visuals().text_color(),
        }
    }
}

struct Line {
    kind: Kind,
    left: Option<usize>,
    right: Option<usize>,
    text: String,
}

struct SectionInfo {
    start: usize,
    title: &'static str,
    previous: Option<PathBuf>,
    fingerprint: u64,
}

struct Patch {
    sections: Vec<SectionInfo>,
    raw: String,
    lines: Vec<Line>,
    longest: usize,
    added: usize,
    removed: usize,
}

impl Patch {
    fn new(sections: Vec<git::Section>) -> Self {
        let mut patch = Self {
            raw: String::new(),
            sections: Vec::new(),
            lines: Vec::new(),
            longest: 0,
            added: 0,
            removed: 0,
        };
        for section in sections {
            patch.sections.push(SectionInfo {
                start: patch.lines.len(),
                title: section.title,
                previous: section.previous,
                fingerprint: section.fingerprint,
            });
            patch.raw.push_str(&section.text);
            patch.push(Kind::Section, None, None, section.title);
            let mut lines = None;
            let mut combined = false;
            for line in section.text.lines() {
                if line.starts_with("diff --") {
                    lines = None;
                    combined = false;
                    continue;
                }
                if line.starts_with("@@") {
                    lines = hunk_start(line);
                    combined = line.starts_with("@@@");
                    patch.push(Kind::Hunk, None, None, line);
                    continue;
                }
                if let Some((left, right)) = &mut lines {
                    match line.as_bytes().first() {
                        Some(b'+') => {
                            patch.push(Kind::Added, None, Some(*right), line);
                            *right += 1;
                            patch.added += 1;
                            continue;
                        }
                        Some(b'-') => {
                            patch.push(Kind::Removed, Some(*left), None, line);
                            *left += 1;
                            patch.removed += 1;
                            continue;
                        }
                        Some(b' ') => {
                            patch.push(Kind::Context, Some(*left), Some(*right), line);
                            *left += 1;
                            *right += 1;
                            continue;
                        }
                        _ => {}
                    }
                }
                if combined
                    || !["index ", "--- ", "+++ "]
                        .iter()
                        .any(|p| line.starts_with(p))
                {
                    let line = match line {
                        "new file mode 100644" => "Novo arquivo",
                        "deleted file mode 100644" => "Arquivo excluído",
                        "\\ No newline at end of file" => "Sem quebra de linha no fim do arquivo",
                        _ if line.starts_with("Binary files ") => "Arquivo binário",
                        _ => line,
                    };
                    patch.push(Kind::Meta, None, None, line);
                }
            }
            if patch
                .lines
                .last()
                .is_some_and(|line| matches!(line.kind, Kind::Section))
            {
                patch.push(
                    Kind::Meta,
                    None,
                    None,
                    "Sem linhas alteradas nesta comparação.",
                );
            }
        }
        patch
    }

    fn push(&mut self, kind: Kind, left: Option<usize>, right: Option<usize>, text: &str) {
        let end = text.floor_char_boundary(text.len().min(2048));
        let mut display = text[..end].replace('\t', "    ");
        if end < text.len() {
            display.push('…');
        }
        self.longest = self.longest.max(display.chars().count());
        self.lines.push(Line {
            kind,
            left,
            right,
            text: display,
        });
    }

    fn show(&self, ui: &mut egui::Ui) -> Option<usize> {
        if self.lines.is_empty() {
            message(
                ui,
                "Sem diff para este arquivo",
                "Atualize as alterações para conferir o estado do Git.",
                false,
            );
            return None;
        }
        let mut selected = None;
        let light = !ui.visuals().dark_mode;
        egui::Frame::new()
            .fill(tone(light, [250, 251, 253], [20, 22, 26]))
            .stroke((1., style::line(light)))
            .corner_radius(7)
            .inner_margin(1)
            .show(ui, |ui| {
                let font = FontId::monospace(12.);
                let char_width = ui.fonts(|fonts| fonts.glyph_width(&font, 'M'));
                let width = ui
                    .available_width()
                    .max(102. + char_width * self.longest as f32);
                ui.spacing_mut().item_spacing.y = 0.;
                if width > ui.available_width() {
                    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                }
                egui::ScrollArea::both()
                    .min_scrolled_height(132.)
                    .auto_shrink([false, false])
                    .show_rows(ui, 22., self.lines.len(), |ui, rows| {
                        for index in rows {
                            let line = &self.lines[index];
                            let number = line.right.or(line.left);
                            let sense = if number.is_some() {
                                egui::Sense::click()
                            } else {
                                egui::Sense::hover()
                            };
                            let (rect, response) = ui.allocate_exact_size(vec2(width, 22.), sense);
                            let painter = ui.painter();
                            let y = rect.center().y;
                            painter.rect_filled(rect, 0., line.kind.fill(light));
                            let numbered = number.is_some();
                            if let Some(n) = number {
                                let hint = format!("Comentar linha {n}");
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Button,
                                        ui.is_enabled(),
                                        &hint,
                                    )
                                });
                                if response.hovered() || response.has_focus() {
                                    painter.rect_stroke(
                                        rect,
                                        1.,
                                        (1., style::focus_line(light)),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if response
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(hint)
                                    .clicked()
                                {
                                    selected = Some(index);
                                }
                                let x = rect.left() + 81.;
                                painter.vline(x, rect.y_range(), (1., style::line(light)));
                                for (offset, number) in [(36., line.left), (73., line.right)] {
                                    if let Some(number) = number {
                                        painter.text(
                                            egui::pos2(rect.left() + offset, y),
                                            Align2::RIGHT_CENTER,
                                            number,
                                            FontId::monospace(11.),
                                            style::muted(light),
                                        );
                                    }
                                }
                            }
                            painter.text(
                                egui::pos2(rect.left() + if numbered { 91. } else { 12. }, y),
                                Align2::LEFT_CENTER,
                                &line.text,
                                if matches!(line.kind, Kind::Section) {
                                    style::title_font(13.)
                                } else {
                                    font.clone()
                                },
                                line.kind.ink(ui),
                            );
                        }
                    });
            });
        selected
    }
}

fn hunk_start(line: &str) -> Option<(usize, usize)> {
    let mut parts = line.strip_prefix("@@ ")?.split_whitespace();
    let number =
        |range: &str, prefix: char| range.strip_prefix(prefix)?.split(',').next()?.parse().ok();
    Some((number(parts.next()?, '-')?, number(parts.next()?, '+')?))
}

#[test]
fn narrow_diff_keeps_the_filename_and_wide_diff_keeps_the_path() {
    let path = "créditos/aplicação/clientes/busca.py";
    assert_eq!(compact_path(path, 330.), "busca.py");
    assert_eq!(compact_path(path, 800.), path);
    assert_eq!(compact_path("busca.py", 60.), "busca.py");
}
