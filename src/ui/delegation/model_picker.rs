use crate::{
    agents::Agent,
    chat::{
        Adapter, Event, Link, Query, Start,
        models::{Model, effort_label},
    },
    ui::claude_trust::{self, Folder},
};
use eframe::egui;
use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    hash::Hash,
    path::{Path, PathBuf},
    sync::mpsc::TryRecvError,
};

pub(in crate::ui) struct Source<'a> {
    agent: &'a Agent,
    path: &'a OsStr,
    dir: &'a Path,
    trusted: &'a HashSet<Folder>,
}

impl<'a> Source<'a> {
    pub(in crate::ui) fn new(
        agent: &'a Agent,
        path: &'a OsStr,
        dir: &'a Path,
        trusted: &'a HashSet<Folder>,
    ) -> Self {
        Self {
            agent,
            path,
            dir,
            trusted,
        }
    }

    fn folder(&self) -> Result<Option<Folder>, String> {
        if Adapter::for_agent(self.agent) == Some(Adapter::Claude) {
            Folder::resolve(self.dir)
                .map(Some)
                .map_err(|error| format!("Pasta do Claude indisponível ({error})."))
        } else {
            Ok(None)
        }
    }
}

#[derive(PartialEq, Eq)]
struct Origin {
    profile: String,
    exe: Option<PathBuf>,
    target: Option<PathBuf>,
    args: Vec<String>,
    config_home: Option<(&'static str, PathBuf)>,
    version: Option<String>,
    path: OsString,
    directory: PathBuf,
}

impl From<&Source<'_>> for Origin {
    fn from(source: &Source<'_>) -> Self {
        Self {
            profile: source.agent.id.clone(),
            exe: source.agent.exe.clone(),
            target: source.agent.target.clone(),
            args: source.agent.args.clone(),
            config_home: source
                .agent
                .config_home
                .as_ref()
                .map(|home| (home.variable(), home.path().to_owned())),
            version: source.agent.version.clone(),
            path: source.path.to_owned(),
            directory: source.dir.to_owned(),
        }
    }
}

#[derive(Default)]
enum Lookup {
    #[default]
    Idle,
    NeedsTrust(Folder),
    Loading(Link),
    Ready(Vec<Model>),
    Failed(String),
}

#[derive(Default)]
pub(in crate::ui) struct Catalog {
    origin: Option<Origin>,
    lookup: Lookup,
}

impl Catalog {
    fn set_lookup(&mut self, lookup: Lookup) {
        if let Lookup::Loading(link) = std::mem::replace(&mut self.lookup, lookup) {
            link.stop();
        }
    }

    fn query(&mut self, source: &Source<'_>, ctx: &egui::Context) {
        match source.folder() {
            Ok(Some(folder)) if !source.trusted.contains(&folder) => {
                self.set_lookup(Lookup::NeedsTrust(folder));
                return;
            }
            Err(error) => {
                self.set_lookup(Lookup::Failed(error));
                return;
            }
            Ok(_) => {}
        }
        let ctx = ctx.clone();
        // Effort reads the catalog and the profile default, without submitting a turn.
        let lookup = match Link::open(
            source.agent.clone(),
            source.path.to_owned(),
            source.dir.to_owned(),
            Start::Inspect(Query::Effort),
            move || ctx.request_repaint_after(crate::session::FRAME_DELAY),
        ) {
            Ok(link) => Lookup::Loading(link),
            Err(error) => Lookup::Failed(error.to_string()),
        };
        self.set_lookup(lookup);
    }

    fn poll(&mut self) {
        let Lookup::Loading(link) = &self.lookup else {
            return;
        };
        let result = loop {
            match link.events.try_recv() {
                Ok(Event::Models(models)) => break Lookup::Ready(models),
                Ok(
                    Event::Notice(error)
                    | Event::Disconnected(error)
                    | Event::Failure { message: error, .. },
                ) => {
                    break Lookup::Failed(error);
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    break Lookup::Failed("A CLI encerrou a consulta de modelos.".into());
                }
            }
        };
        self.set_lookup(result);
    }

    /// Show explicit CLI choices beside the caller's persisted selection.
    /// A returned folder is a user-confirmed Claude trust grant for this run.
    pub(in crate::ui) fn show(
        &mut self,
        ui: &mut egui::Ui,
        id: impl Hash,
        source: Option<Source<'_>>,
        model: &mut Option<Model>,
        effort: &mut Option<String>,
    ) -> Option<Folder> {
        let origin = source.as_ref().map(Origin::from);
        if self.origin != origin {
            self.origin = origin;
            self.set_lookup(Lookup::Idle);
        }
        let source = source?;
        if matches!(&self.lookup, Lookup::NeedsTrust(folder) if source.trusted.contains(folder)) {
            self.query(&source, ui.ctx());
        }
        self.poll();
        ui.push_id(id, |ui| {
            let mut consult = false;
            let label = ui
                .horizontal_wrapped(|ui| {
                    let label = ui.strong("Modelo");
                    match &self.lookup {
                        Lookup::Idle => consult = ui.small_button("Consultar CLI").clicked(),
                        Lookup::Loading(_) => {
                            ui.spinner();
                            ui.weak("Consultando a CLI…");
                        }
                        Lookup::Ready(_) | Lookup::Failed(_) => {
                            consult = ui.small_button("Consultar novamente").clicked();
                        }
                        Lookup::NeedsTrust(_) => {}
                    }
                    label.id
                })
                .inner;
            if consult {
                self.query(&source, ui.ctx());
            }
            let models = match &self.lookup {
                Lookup::Ready(models) => Some(models.as_slice()),
                _ => None,
            };
            let claude = Adapter::for_agent(source.agent) == Some(Adapter::Claude);
            show_model(ui, label, models, model, effort, claude);
            if let Some(effective) = models.and_then(|list| selected_model(list, model.as_ref()))
                && !effective.efforts.is_empty()
            {
                show_effort(ui, &effective.efforts, effort);
            } else if effort.is_some() {
                show_effort(ui, &[], effort);
            } else if models.is_some_and(|list| !list.is_empty()) {
                ui.weak("A CLI não informou níveis de esforço para este modelo.");
            }
            match &self.lookup {
                Lookup::NeedsTrust(folder) => {
                    ui.label(claude_trust::DESCRIPTION);
                    ui.add(
                        egui::Label::new(egui::RichText::new(folder.display()).monospace()).wrap(),
                    );
                    let (confirmed, cancelled) = ui
                        .horizontal_wrapped(|ui| {
                            (
                                ui.button("Confiar e consultar").clicked(),
                                ui.small_button("Cancelar consulta").clicked(),
                            )
                        })
                        .inner;
                    if confirmed {
                        if source.folder().ok().flatten().as_ref() == Some(folder) {
                            ui.ctx().request_repaint();
                            return Some(folder.clone());
                        }
                        self.set_lookup(Lookup::Failed(claude_trust::CHANGED.into()));
                    } else if cancelled {
                        self.set_lookup(Lookup::Idle);
                    }
                }
                Lookup::Ready(models) if models.is_empty() => {
                    ui.weak("A CLI não informou modelos para este perfil.");
                }
                Lookup::Failed(error) => {
                    ui.colored_label(ui.visuals().warn_fg_color, error);
                }
                _ => {}
            }
            None
        })
        .inner
    }
}

fn selected_model<'a>(models: &'a [Model], model: Option<&Model>) -> Option<&'a Model> {
    models
        .iter()
        .find(|entry| model.map_or(entry.current, |selected| selected.id == entry.id))
}

fn show_model(
    ui: &mut egui::Ui,
    label: egui::Id,
    models: Option<&[Model]>,
    model: &mut Option<Model>,
    effort: &mut Option<String>,
    claude: bool,
) {
    let layer = ui.layer_id();
    let old_id = model.as_ref().map(|entry| entry.id.clone());
    ui.add_enabled_ui(
        models.is_some_and(|list| !list.is_empty()) || model.is_some(),
        |ui| {
            egui::ComboBox::from_id_salt("model")
                .width(ui.available_width())
                .truncate()
                .selected_text(
                    model
                        .as_ref()
                        .map_or("Padrão do perfil", |entry| &entry.name),
                )
                .show_ui(ui, |ui| {
                    ui.ctx().set_sublayer(layer, ui.layer_id());
                    ui.selectable_value(model, None, "Padrão do perfil");
                    for entry in models
                        .into_iter()
                        .flatten()
                        .filter(|entry| !claude || entry.id != "default")
                    {
                        if ui
                            .selectable_label(old_id.as_ref() == Some(&entry.id), &entry.name)
                            .on_hover_text(&entry.id)
                            .clicked()
                        {
                            *model = Some(entry.clone());
                        }
                    }
                })
                .response
                .labelled_by(label);
        },
    );
    if model.as_ref().map(|entry| &entry.id) != old_id.as_ref() {
        *effort = None;
    }
    if model.is_some() && models.is_some_and(|list| selected_model(list, model.as_ref()).is_none())
    {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "O modelo salvo não apareceu nesta consulta.",
        );
    }
}

fn show_effort(ui: &mut egui::Ui, levels: &[String], effort: &mut Option<String>) {
    let label = ui.strong("Esforço de raciocínio");
    let layer = ui.layer_id();
    egui::ComboBox::from_id_salt("effort")
        .width(ui.available_width())
        .truncate()
        .selected_text(effort.as_deref().map_or("Automático", effort_label))
        .show_ui(ui, |ui| {
            ui.ctx().set_sublayer(layer, ui.layer_id());
            ui.selectable_value(effort, None, "Automático");
            for level in levels {
                ui.selectable_value(effort, Some(level.clone()), effort_label(level));
            }
        })
        .response
        .labelled_by(label.id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effort_catalog_uses_exact_selection_or_the_actual_profile_default() {
        let mut models = crate::chat::models::list(
            &serde_json::json!([
                {"model":"first", "isDefault":true, "supportedReasoningEfforts":["high"]},
                {"model":"configured", "supportedReasoningEfforts":["medium","ultra"]},
                {"model":"another", "supportedReasoningEfforts":["low"]}
            ]),
            "model",
            "displayName",
        );
        assert!(selected_model(&models, None).is_none());
        models[1].current = true;
        assert_eq!(
            selected_model(&models, None).unwrap().efforts,
            ["medium", "ultra"]
        );
        assert_eq!(
            selected_model(&models, Some(&models[2])).unwrap().efforts,
            ["low"]
        );
        assert!(selected_model(&models[..1], Some(&models[2])).is_none());
    }
}
