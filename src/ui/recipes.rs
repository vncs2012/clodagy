use super::{App, Dialog, Page, style};
use crate::{
    recipe::{self, Kind, Recipe},
    session::{FRAME_DELAY, Launch, Session, Status},
    workspace::{AgentRun, Meta},
};
use eframe::egui::{self, RichText, Ui};
use std::{path::PathBuf, sync::mpsc, thread};

#[derive(Default)]
pub(super) struct Form {
    project: PathBuf,
    index: Option<usize>,
    recipe: Recipe,
    port: String,
    deleting: bool,
    issue: Option<String>,
    focus: bool,
}

impl Form {
    fn select(&mut self, list: &[Recipe], index: Option<usize>) {
        self.index = index;
        self.recipe = index.and_then(|i| list.get(i)).cloned().unwrap_or_default();
        self.port = self.recipe.port.map(|n| n.to_string()).unwrap_or_default();
        self.issue = None;
        self.deleting = false;
        self.focus = index.is_none();
    }

    fn validated(&self, list: &[Recipe]) -> Result<(Recipe, PathBuf), String> {
        let mut recipe = self.recipe.clone();
        recipe.name = recipe.name.trim().to_string();
        recipe.folder = recipe.folder.trim().to_string();
        if list
            .iter()
            .enumerate()
            .any(|(i, r)| self.index != Some(i) && r.name == recipe.name)
        {
            return Err("Já existe uma receita com esse nome neste projeto.".into());
        }
        recipe.port = if recipe.kind == Kind::Server && !self.port.trim().is_empty() {
            Some(
                self.port
                    .trim()
                    .parse::<u16>()
                    .ok()
                    .filter(|p| *p > 0)
                    .ok_or("Informe uma porta entre 1 e 65535.")?,
            )
        } else {
            None
        };
        let dir = recipe.directory(&self.project)?;
        Ok((recipe, dir))
    }

    fn fields(&mut self, ui: &mut Ui, recipes: &[Recipe]) {
        let mut next = self.index;
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("recipe")
                .width((ui.available_width() - 168.).max(112.))
                .selected_text(
                    self.index
                        .and_then(|i| recipes.get(i))
                        .map_or("Nova receita", |r| &r.name),
                )
                .truncate()
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut next, None, "Nova receita");
                    for (index, recipe) in recipes.iter().enumerate() {
                        ui.selectable_value(&mut next, Some(index), &recipe.name);
                    }
                });
            if ui.button("+ Nova").clicked() {
                next = None;
            }
            if self.index.is_some() && ui.button("Excluir").clicked() {
                self.deleting = true;
            }
        });
        if next != self.index {
            self.select(recipes, next);
        }
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.recipe.kind, Kind::Validation, "Validação");
            ui.selectable_value(&mut self.recipe.kind, Kind::Server, "Servidor local");
        });
        ui.weak(if self.recipe.kind == Kind::Validation {
            "Aguarda sua vez na fila de validações do Clodagy."
        } else {
            "Executa fora da fila. Consulte as portas pelo terminal da receita."
        });
        let name = ui.label("Nome");
        let input = ui
            .add(
                egui::TextEdit::singleline(&mut self.recipe.name)
                    .desired_width(f32::INFINITY)
                    .hint_text("Ex. Testes do projeto"),
            )
            .labelled_by(name.id);
        if self.focus && !ui.is_sizing_pass() && ui.is_enabled() {
            input.request_focus();
            self.focus = false;
        }
        let label = ui.label("Pasta dentro do projeto");
        ui.add(
            egui::TextEdit::singleline(&mut self.recipe.folder)
                .desired_width(f32::INFINITY)
                .hint_text("Raiz do projeto"),
        )
        .labelled_by(label.id);
        if self.recipe.kind == Kind::Server {
            ui.horizontal(|ui| {
                let port = ui.label("Porta esperada (opcional)");
                ui.add(
                    egui::TextEdit::singleline(&mut self.port)
                        .desired_width(80.)
                        .hint_text("3000"),
                )
                .labelled_by(port.id);
            });
        }
        let label = ui.label("Comando local · /bin/sh");
        ui.add(
            egui::TextEdit::multiline(&mut self.recipe.command)
                .desired_width(f32::INFINITY)
                .desired_rows(2)
                .code_editor()
                .hint_text(if self.recipe.kind == Kind::Server {
                    "npm run dev"
                } else {
                    "cargo test"
                }),
        )
        .labelled_by(label.id);
        ui.weak("A receita fica salva em texto no computador. Evite incluir segredos.");
    }
}

pub(super) struct Ports {
    task: u64,
    pid: u32,
    rx: mpsc::Receiver<Result<Vec<String>, String>>,
    result: Option<Result<Vec<String>, String>>,
}

impl App {
    pub(super) fn open_recipes(&mut self, name: Option<String>) {
        let Some(p) = self
            .state
            .projects
            .get(self.state.current)
            .filter(|p| !p.standalone)
        else {
            self.notice = Some("Abra uma pasta de projeto para definir receitas.".into());
            return;
        };
        let index = if let Some(name) = name {
            p.recipes.iter().position(|r| r.name == name)
        } else {
            (!p.recipes.is_empty()).then_some(0)
        };
        let mut form = Form {
            project: p.dir.clone(),
            ..Default::default()
        };
        form.select(&p.recipes, index);
        self.compact_nav = false;
        self.dialog = Some(Dialog::Recipes(form));
    }

    pub(super) fn recipes_form(&mut self, ui: &mut Ui, form: &mut Form) -> bool {
        let Some(project) = self
            .state
            .projects
            .get_mut(self.state.current)
            .filter(|p| p.dir == form.project && !p.standalone)
        else {
            return true;
        };
        ui.add(
            egui::Label::new(
                RichText::new(form.project.display().to_string())
                    .small()
                    .weak(),
            )
            .truncate(),
        )
        .on_hover_text(form.project.display().to_string());
        if form.deleting
            && let Some(index) = form.index.filter(|i| *i < project.recipes.len())
        {
            ui.label(format!("Excluir a receita «{}» deste projeto? Os processos já iniciados continuarão em execução.",project.recipes[index].name));
            style::dialog_actions(ui, |ui| {
                if style::destructive(ui, "Excluir receita").clicked() {
                    project.recipes.remove(index);
                    form.select(&project.recipes, None);
                    self.dirty = true;
                }
                if ui.button("Voltar").clicked() {
                    form.deleting = false;
                }
            });
            return false;
        }
        let max_height = (ui.ctx().screen_rect().height() - 219.).max(110.);
        egui::ScrollArea::vertical()
            .id_salt("recipe-fields")
            .max_height(max_height)
            .auto_shrink([false, true])
            .show(ui, |ui| form.fields(ui, &project.recipes));
        if let Some(e) = &form.issue {
            ui.add(egui::Label::new(RichText::new(e).color(ui.visuals().warn_fg_color)).truncate())
                .on_hover_text(e);
        }
        let mut run = false;
        let mut save = false;
        let mut close = false;
        let unchanged = form
            .index
            .and_then(|i| project.recipes.get(i))
            .is_some_and(|r| {
                r == &form.recipe && r.port.map(|n| n.to_string()).unwrap_or_default() == form.port
            });
        style::dialog_actions(ui, |ui| {
            run = style::primary(
                ui,
                if unchanged {
                    "Executar"
                } else {
                    "Salvar e executar"
                },
                true,
            )
            .clicked();
            save = ui
                .add_enabled(!unchanged, style::secondary("Salvar"))
                .clicked();
            close = ui.add(style::secondary("Cancelar")).clicked();
        });
        if !save && !run {
            return close;
        }
        let (recipe, dir) = match form.validated(&project.recipes) {
            Ok(pair) => pair,
            Err(error) => {
                form.issue = Some(error);
                return false;
            }
        };
        if run
            && let Some(port) = recipe.port
            && recipe::occupied(port)
        {
            form.issue = Some(format!(
                "A porta {port} está ocupada. Confira o servidor e o comando."
            ));
            return false;
        }
        let session = if run {
            let spec = Launch {
                exe: "/bin/sh".into(),
                args: recipe.args(),
                cwd: dir.clone(),
                path: self.catalog.path.clone(),
                history: self.state.history,
                config_home: None,
                validation_lock: (recipe.kind == Kind::Validation)
                    .then(|| self.store.root.join(crate::validation_queue::LOCK_FILE)),
            };
            let ctx = ui.ctx().clone();
            match Session::new(spec, move || ctx.request_repaint_after(FRAME_DELAY)) {
                Ok(session) => Some(session),
                Err(error) => {
                    form.issue = Some(error.to_string());
                    return false;
                }
            }
        } else {
            None
        };
        let name = recipe.name.clone();
        if let Some(i) = form.index {
            project.recipes[i] = recipe;
        } else {
            project.recipes.push(recipe);
        }
        self.dirty = true;
        if let Some(session) = session {
            let id = self.state.id();
            let p = &mut self.state.projects[self.state.current];
            let mut meta = Meta::new(
                name.clone(),
                AgentRun {
                    agent: recipe::AGENT.into(),
                    tool: name,
                },
            );
            meta.local_dir = Some(dir);
            p.sessions.insert(id, meta);
            p.select(id);
            self.sessions.insert(id, session);
            self.focus = Some(id);
            self.page = Page::Work;
        }
        true
    }

    pub(super) fn open_ports(&mut self, id: u64, ctx: &egui::Context) {
        let Some(Status::Live(pid)) = self.sessions.get(&id).map(Session::status) else {
            self.notice = Some("O processo não está ativo.".into());
            return;
        };
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(recipe::preview_urls(pid).map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        self.dialog = Some(Dialog::Ports(Ports {
            task: id,
            pid,
            rx,
            result: None,
        }));
    }

    pub(super) fn ports_form(&mut self, ui: &mut Ui, ports: &mut Ports) -> bool {
        if ports.result.is_none() {
            ports.result = ports.rx.try_recv().ok();
        }
        let active = self
            .sessions
            .get(&ports.task)
            .is_some_and(|s| s.status() == Status::Live(ports.pid));
        let mut close = false;
        if !active {
            ui.weak("O servidor encerrou.");
        } else {
            match &ports.result {
                None => {
                    ui.spinner();
                    ui.weak("Consultando o processo…");
                }
                Some(Err(e)) => {
                    ui.colored_label(ui.visuals().warn_fg_color, e);
                }
                Some(Ok(list)) if list.is_empty() => {
                    ui.weak(
                        "Nenhuma porta local em escuta. Aguarde o servidor iniciar e atualize.",
                    );
                }
                Some(Ok(list)) => {
                    ui.label("Escolha uma porta deste processo. Revise o protocolo e confirme a URL antes de abrir o preview.");
                    egui::ScrollArea::vertical()
                        .max_height(142.)
                        .show(ui, |ui| {
                            for url in list {
                                if ui.button(url).clicked() {
                                    self.dialog = Some(Dialog::Preview {
                                        id: ports.task,
                                        url: url.clone(),
                                        focus: false,
                                    });
                                    close = true;
                                }
                            }
                        });
                }
            }
        }
        style::dialog_actions(ui, |ui| {
            if ui.add(style::secondary("Fechar")).clicked() {
                close = true;
            }
            if active && ui.add(style::secondary("Atualizar")).clicked() {
                self.open_ports(ports.task, ui.ctx());
                close = true;
            }
        });
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recipes_survive_restore_without_creating_tasks_and_do_not_duplicate_names() {
        let root = std::env::current_dir().unwrap();
        let mut project = crate::workspace::Project::new(root.clone());
        let mut form = Form {
            project: root,
            recipe: Recipe {
                name: "Dev".into(),
                folder: ".".into(),
                command: "npm run dev".into(),
                kind: Kind::Server,
                port: None,
            },
            port: "3000".into(),
            ..Default::default()
        };
        project.recipes.push(form.validated(&[]).unwrap().0);
        assert!(form.validated(&project.recipes).is_err());
        form.index = Some(0);
        form.port = "65536".into();
        assert!(form.validated(&project.recipes).is_err());
        let saved = serde_json::to_vec(&project).unwrap();
        let restored: crate::workspace::Project = serde_json::from_slice(&saved).unwrap();
        assert_eq!(restored.recipes, project.recipes);
        assert!(restored.sessions.is_empty());
    }
}
