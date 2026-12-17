use super::{App, Page, folder, style};
use eframe::egui::{self, RichText};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

pub(super) struct Form {
    task: u64,
    directory: Option<PathBuf>,
    picker: Option<folder::Picker>,
    error: Option<String>,
}

impl Form {
    pub fn new(task: u64) -> Self {
        Self {
            task,
            directory: None,
            picker: None,
            error: None,
        }
    }
}

impl App {
    pub(super) fn link_project_form(&mut self, ui: &mut egui::Ui, form: &mut Form) -> bool {
        let Some(family) = self.state.standalone_family(form.task) else {
            return true;
        };
        if let Some(picker) = &mut form.picker {
            match picker.show_for(
                ui,
                "Escolha a pasta que a conversa passará a usar.",
                "Usar esta pasta",
            ) {
                Some(folder::Choice::Open(directory)) => {
                    form.directory = Some(directory);
                    form.picker = None;
                    ui.ctx().request_repaint();
                }
                Some(folder::Choice::Cancel) => {
                    form.picker = None;
                    ui.ctx().request_repaint();
                }
                None => {}
            }
            return false;
        }

        ui.label(
            "O histórico acompanha a conversa. Os arquivos já criados ficam na pasta anterior.",
        );
        if family.len() > 1 {
            ui.label("As conversas delegadas desta tarefa também serão vinculadas.");
        }
        let projects = self
            .state
            .projects
            .iter()
            .filter(|project| !project.standalone);
        let layer = ui.layer_id();
        ui.add_space(4.);
        ui.horizontal(|ui| {
            let label = ui.strong("Projeto");
            let name = form.directory.as_ref().map_or_else(
                || "Escolher projeto".into(),
                |dir| dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy(),
            );
            if projects.clone().next().is_some() {
                egui::ComboBox::from_id_salt("link-project-choice")
                    .selected_text(name)
                    .width((ui.available_width() - 138.).max(90.))
                    .truncate()
                    .show_ui(ui, |ui| {
                        ui.ctx().set_sublayer(layer, ui.layer_id());
                        for project in projects {
                            if ui
                                .selectable_value(
                                    &mut form.directory,
                                    Some(project.dir.clone()),
                                    project.name(),
                                )
                                .on_hover_text(project.dir.display().to_string())
                                .changed()
                            {
                                form.error = None;
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
            }
            if ui.button("Escolher pasta…").clicked() {
                let start = form
                    .directory
                    .clone()
                    .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
                    .unwrap_or_else(|| PathBuf::from("/"));
                form.error = None;
                form.picker = Some(folder::Picker::new(start, ui.ctx()));
            }
        });
        if let Some(directory) = &form.directory {
            ui.add(
                egui::Label::new(
                    RichText::new(directory.display().to_string())
                        .small()
                        .weak(),
                )
                .wrap(),
            );
        }
        let blocker = self.link_blocker(&family);
        if let Some(message) = blocker.or(form.error.as_deref()) {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
        let mut cancel = false;
        let mut confirm = false;
        style::dialog_actions(ui, |ui| {
            confirm = style::primary(
                ui,
                "Vincular",
                blocker.is_none() && form.directory.is_some(),
            )
            .clicked();
            cancel = ui.add(style::secondary("Cancelar")).clicked();
        });
        if confirm && let Some(directory) = &form.directory {
            match self.link_project(form.task, directory) {
                Ok(()) => return true,
                Err(error) => form.error = Some(error),
            }
        }
        cancel
    }

    fn link_blocker(&self, family: &BTreeSet<u64>) -> Option<&'static str> {
        let project = &self.state.projects[self.state.current];
        if family
            .iter()
            .any(|id| self.chats.get(id).is_some_and(|c| c.directory_in_use()))
        {
            return Some(
                "Aguarde as execuções e responda às aprovações pendentes antes de vincular.",
            );
        }
        if family.iter().any(|id| {
            project.sessions[id].runs(*id).any(|(run, _)| {
                self.sessions
                    .get(&run)
                    .is_some_and(|s| s.status().running())
            })
        }) {
            return Some(
                "Encerre os terminais abertos desta conversa e das subtarefas antes de vincular.",
            );
        }
        None
    }

    fn link_project(&mut self, id: u64, directory: &Path) -> Result<(), String> {
        let family = self
            .state
            .standalone_family(id)
            .ok_or("Conversa sem projeto indisponível.")?;
        if let Some(error) = self.link_blocker(&family) {
            return Err(error.into());
        }
        let directory = directory
            .canonicalize()
            .map_err(|error| format!("Pasta do projeto indisponível ({error})."))?;
        if !directory.is_dir() {
            return Err("Escolha uma pasta de projeto.".into());
        }
        let moved = self.state.link_conversation(id, directory)?;
        for task in moved {
            if let Some(chat) = self.chats.get_mut(&task) {
                chat.disconnect();
            }
        }
        self.focus = Some(id);
        self.page = Page::Work;
        self.dirty = true;
        Ok(())
    }
}
