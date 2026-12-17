use super::style;
use crate::agents::expanded;
use eframe::egui::{self, RichText};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

enum ResultPath {
    Listed(PathBuf, Vec<Entry>),
    Chosen(PathBuf),
}
struct Entry {
    path: PathBuf,
    folder: bool,
}
pub enum Choice {
    Open(PathBuf),
    Cancel,
}

pub struct Picker {
    location: String,
    directory: PathBuf,
    entries: Vec<Entry>,
    files: bool,
    result: Option<Receiver<io::Result<ResultPath>>>,
    error: Option<String>,
    show_hidden: bool,
    focus: bool,
}

impl Picker {
    pub fn new(dir: PathBuf, ctx: &egui::Context) -> Self {
        Self::with_mode(dir, false, ctx)
    }

    pub fn file(dir: PathBuf, ctx: &egui::Context) -> Self {
        Self::with_mode(dir, true, ctx)
    }

    fn with_mode(dir: PathBuf, files: bool, ctx: &egui::Context) -> Self {
        let mut picker = Self {
            location: dir.display().to_string(),
            directory: dir.clone(),
            entries: vec![],
            files,
            result: None,
            error: None,
            show_hidden: false,
            focus: true,
        };
        picker.read(dir, false, ctx);
        picker
    }

    fn read(&mut self, dir: PathBuf, open: bool, ctx: &egui::Context) {
        self.error = None;
        let (tx, rx) = mpsc::sync_channel(1);
        self.result = Some(rx);
        let files = self.files;
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = (|| {
                if !dir.is_absolute() {
                    return Err(io::Error::other(
                        "Informe um caminho absoluto ou começando com ~/.",
                    ));
                }
                let dir = dir.canonicalize().map_err(|error| match error.kind() {
                    io::ErrorKind::NotFound => {
                        io::Error::new(error.kind(), "O caminho não foi encontrado.")
                    }
                    io::ErrorKind::PermissionDenied => {
                        io::Error::new(error.kind(), "Permissão negada para acessar o caminho.")
                    }
                    _ => error,
                })?;
                if open && files {
                    return if dir.is_file() {
                        Ok(ResultPath::Chosen(dir))
                    } else {
                        Err(io::Error::other("Escolha um arquivo."))
                    };
                }
                if !dir.is_dir() {
                    return Err(io::Error::other(
                        "O caminho aponta para um arquivo. Escolha uma pasta.",
                    ));
                }
                if open {
                    return Ok(ResultPath::Chosen(dir));
                }
                let mut entries: Vec<_> = fs::read_dir(&dir)?
                    .filter_map(Result::ok)
                    .filter_map(|entry| {
                        let path = entry.path();
                        let folder = path.is_dir();
                        (folder || (files && path.is_file())).then_some(Entry { path, folder })
                    })
                    .collect();
                // Keep the hidden entries together so switching visibility can use a slice.
                entries.sort_by(|a, b| {
                    hidden(&b.path)
                        .cmp(&hidden(&a.path))
                        .then_with(|| b.folder.cmp(&a.folder))
                        .then_with(|| a.path.cmp(&b.path))
                });
                Ok(ResultPath::Listed(dir, entries))
            })();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn take_result(&mut self) -> Option<Choice> {
        let result = match self.result.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Err(io::Error::other("A leitura da pasta foi interrompida."))
            }
        };
        self.result = None;
        match result {
            Ok(ResultPath::Chosen(dir)) => return Some(Choice::Open(dir)),
            Ok(ResultPath::Listed(dir, entries)) => {
                self.location = dir.to_string_lossy().into_owned();
                self.directory = dir;
                self.entries = entries;
            }
            Err(error) => {
                self.error = Some(error.to_string());
                self.focus = true;
            }
        }
        None
    }

    fn selected_path(&self) -> PathBuf {
        if self.location == self.directory.to_string_lossy() {
            self.directory.clone()
        } else {
            expanded(Path::new(self.location.trim()))
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) -> Option<Choice> {
        self.show_for(
            ui,
            "Escolha a pasta de trabalho dos agentes.",
            "Abrir projeto",
        )
    }

    pub fn show_for(
        &mut self,
        ui: &mut egui::Ui,
        instruction: &str,
        confirm: &str,
    ) -> Option<Choice> {
        if let Some(choice) = self.take_result() {
            return Some(choice);
        }
        ui.weak(instruction);
        ui.add_space(3.);
        let label = ui.strong(if self.files {
            "Caminho do arquivo"
        } else {
            "Caminho da pasta"
        });
        let busy = self.result.is_some();
        let mut browse = None;
        let mut file = None;
        let mut enter = false;
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !busy && !self.location.trim().is_empty(),
                        style::secondary("Ver subpastas"),
                    )
                    .clicked()
                {
                    browse = Some(self.selected_path());
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let field = ui
                        .add_enabled(
                            !busy,
                            egui::TextEdit::singleline(&mut self.location)
                                .desired_width(f32::INFINITY)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("/caminho/do/projeto")
                                .margin(egui::Margin::symmetric(8, 7)),
                        )
                        .labelled_by(label.id);
                    if self.focus && !busy && !ui.is_sizing_pass() && ui.is_enabled() {
                        field.request_focus();
                        self.focus = false;
                    }
                    if field.changed() {
                        self.error = None;
                    }
                    enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                });
            });
        });
        if let Some(error) = &self.error {
            ui.add(egui::Label::new(RichText::new(error).color(ui.visuals().warn_fg_color)).wrap());
        }

        let selected_folder = self.directory.file_name().map_or_else(
            || self.directory.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        ui.add_space(3.);
        style::settings_card(ui)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let parent = self.directory.parent();
                        if ui
                            .add_enabled(
                                !busy && parent.is_some(),
                                egui::Button::new("↑ Pasta superior"),
                            )
                            .clicked()
                        {
                            browse = parent.map(Path::to_owned);
                        }
                        ui.checkbox(&mut self.show_hidden, "Ocultas")
                            .on_hover_text("Mostrar ou ocultar nomes que começam com ponto");
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let label = if self.files {
                                format!("Arquivos e pastas de {selected_folder}")
                            } else {
                                format!("Subpastas de {selected_folder}")
                            };
                            ui.add(egui::Label::new(RichText::new(&label).strong()).truncate())
                                .on_hover_text(self.directory.display().to_string());
                        });
                    });
                });
                ui.separator();

                let start = if self.show_hidden {
                    0
                } else {
                    self.entries.partition_point(|entry| hidden(&entry.path))
                };
                let entries = &self.entries[start..];
                let screen_height = ui.ctx().screen_rect().height();
                let reserve = if screen_height < 550. && self.error.is_some() {
                    22.
                } else {
                    0.
                };
                let height = (screen_height - 322. - reserve).clamp(62., 218.);
                let mut list = egui::ScrollArea::vertical()
                    .id_salt(("project-folders", &self.directory))
                    .min_scrolled_height(height)
                    .max_height(height)
                    .auto_shrink([false, false]);
                if let Some(path) = &browse
                    && path == &self.directory
                {
                    list = list.vertical_scroll_offset(0.);
                }
                ui.spacing_mut().item_spacing.y = 2.;
                list.show_rows(ui, 32., entries.len(), |ui, rows| {
                    if busy && entries.is_empty() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.weak("Lendo a pasta…");
                        });
                    } else if entries.is_empty() {
                        ui.small(if self.files && start > 0 {
                            "Ative Ocultas para ver os arquivos desta pasta."
                        } else if self.files {
                            "Esta pasta está vazia."
                        } else if start > 0 {
                            "Ative Ocultas para ver as subpastas desta pasta."
                        } else {
                            "Esta pasta não contém subpastas."
                        });
                    }
                    ui.add_enabled_ui(!busy, |ui| {
                        for entry in &entries[rows] {
                            let path = &entry.path;
                            ui.push_id(path, |ui| {
                                let name = path.file_name().unwrap_or_default().to_string_lossy();
                                if style::list_row(
                                    ui,
                                    &name,
                                    entry.folder.then_some(style::Icon::Folder),
                                    false,
                                )
                                .on_hover_text(path.display().to_string())
                                .clicked()
                                {
                                    if entry.folder {
                                        browse = Some(path.clone());
                                    } else {
                                        file = Some(path.clone());
                                    }
                                }
                            });
                        }
                    });
                });
            });

        let mut choice = None;
        style::dialog_actions(ui, |ui| {
            if style::primary(
                ui,
                if busy { "Aguarde…" } else { confirm },
                !busy && !self.location.trim().is_empty(),
            )
            .clicked()
                || (!busy && enter && !self.location.trim().is_empty())
            {
                self.read(self.selected_path(), true, ui.ctx());
            }
            if ui.add(style::secondary("Cancelar")).clicked() {
                choice = Some(Choice::Cancel);
            }
        });
        if choice.is_none() && self.result.is_none() {
            if let Some(path) = file {
                self.read(path, true, ui.ctx());
            } else if let Some(dir) = browse {
                self.read(dir, false, ui.ctx());
            }
        }
        choice
    }
}

fn hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."))
}
