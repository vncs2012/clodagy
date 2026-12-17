use super::{App, Page, TaskFocus, folder, style};
use crate::{agents::Catalog, chat::Adapter, workspace::Project, worktree::Worktree};
use eframe::egui::{self, Align, Color32, RichText, Sense, StrokeKind};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Chat,
    Terminal,
    Resume,
    Persistent { resume: bool },
}
impl Mode {
    pub(super) fn persistent(self) -> bool {
        matches!(self, Self::Persistent { .. })
    }
    pub(super) fn resumes(self) -> bool {
        matches!(self, Self::Resume | Self::Persistent { resume: true })
    }
    fn action(self) -> &'static str {
        match self {
            Self::Chat => "Iniciar conversa",
            Self::Terminal => "Abrir terminal",
            Self::Resume => "Retomar no terminal",
            Self::Persistent { .. } => "Abrir terminal persistente",
        }
    }
}

pub(super) enum TaskLocation {
    Project(usize, Option<Worktree>),
    Standalone,
    Subtask {
        reserved: Option<u64>,
        project: usize,
        parent: u64,
        isolated: Option<Worktree>,
    },
}

pub(super) struct Form {
    name: String,
    agent: String,
    mode: Mode,
    focus_name: bool,
    error: Option<String>,
    directory: Option<PathBuf>,
    picker: Option<folder::Picker>,
    isolated: bool,
    persistent: bool,
    worktree_job: Option<Receiver<Result<Worktree, String>>>,
}
impl Form {
    fn new(agent: String, directory: Option<PathBuf>) -> Self {
        Self {
            name: String::new(),
            agent,
            mode: Mode::Chat,
            focus_name: true,
            error: None,
            directory,
            picker: None,
            isolated: false,
            persistent: false,
            worktree_job: None,
        }
    }

    pub(super) fn creating_worktree(&self) -> bool {
        self.worktree_job.is_some()
    }

    fn choose_directory(&mut self, directory: Option<PathBuf>) {
        if directory != self.directory {
            self.error = None;
            self.isolated &= directory.is_some();
            self.directory = directory;
        }
    }

    fn directory_field(&mut self, ui: &mut egui::Ui, projects: &[Project]) {
        ui.horizontal(|ui| {
            let label = ui.strong("Pasta");
            let layer = ui.layer_id();
            let path = self
                .directory
                .as_ref()
                .map_or_else(|| "Sem projeto".to_owned(), |dir| dir.display().to_string());
            egui::ComboBox::from_id_salt("new-task-project")
                .selected_text(path.as_str())
                .width((ui.available_width() - 144.).max(90.))
                .truncate()
                .show_ui(ui, |ui| {
                    ui.ctx().set_sublayer(layer, ui.layer_id());
                    if ui
                        .selectable_label(self.directory.is_none(), "Sem projeto")
                        .clicked()
                    {
                        self.choose_directory(None);
                    }
                    for project in projects.iter().filter(|p| !p.standalone) {
                        if ui
                            .selectable_label(
                                self.directory.as_ref() == Some(&project.dir),
                                project.name(),
                            )
                            .on_hover_text(project.dir.display().to_string())
                            .clicked()
                        {
                            self.choose_directory(Some(project.dir.clone()));
                        }
                    }
                })
                .response
                .labelled_by(label.id)
                .on_hover_text(path);
            if ui.button("Escolher pasta…").clicked() {
                let start = self
                    .directory
                    .clone()
                    .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
                    .unwrap_or_else(|| PathBuf::from("/"));
                self.picker = Some(folder::Picker::new(start, ui.ctx()));
            }
        });
    }

    fn agent_field(&mut self, ui: &mut egui::Ui, catalog: &Catalog) {
        let label = ui.strong("Agente");
        let dialog_layer = ui.layer_id();
        let current = catalog
            .agents
            .iter()
            .find(|a| a.ready && a.id == self.agent);
        egui::ComboBox::from_id_salt("new-task-agent")
            .width(ui.available_width())
            .truncate()
            .selected_text(current.map_or("Escolher agente", |a| a.name.as_str()))
            .show_ui(ui, |ui| {
                ui.ctx().set_sublayer(dialog_layer, ui.layer_id());
                for a in catalog.groups() {
                    let active = current.is_some_and(|c| a.family == c.family);
                    if ui.selectable_label(active, &a.name).clicked() && !active {
                        self.agent = a.id.clone();
                    }
                }
            })
            .response
            .labelled_by(label.id);
    }

    fn profile_field(&mut self, ui: &mut egui::Ui, catalog: &Catalog) {
        let label = ui.strong("Perfil");
        let dialog_layer = ui.layer_id();
        let current = catalog
            .agents
            .iter()
            .find(|a| a.ready && a.id == self.agent);
        if let Some(a) = current
            && catalog.profiles(&a.family).count() == 1
        {
            let text = RichText::new(a.profile_label()).color(ui.visuals().text_color());
            let width = ui.available_width();
            let height = ui.spacing().interact_size.y;
            egui::Frame::new()
                .stroke((1., style::line(!ui.visuals().dark_mode)))
                .inner_margin(egui::Margin::symmetric(10, 0))
                .corner_radius(7)
                .show(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2((width - 22.).max(1.), height - 2.),
                        egui::Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add(egui::Label::new(text).truncate())
                                .labelled_by(label.id)
                                .on_hover_text(a.profile_label());
                        },
                    );
                })
                .response
                .on_hover_text("Único perfil disponível para este agente");
            return;
        }
        ui.add_enabled_ui(current.is_some(), |ui| {
            egui::ComboBox::from_id_salt("new-task-profile")
                .width(ui.available_width())
                .truncate()
                .selected_text(current.map_or("Escolher perfil", |a| a.profile_label()))
                .show_ui(ui, |ui| {
                    ui.ctx().set_sublayer(dialog_layer, ui.layer_id());
                    if let Some(a) = current {
                        for p in catalog.profiles(&a.family) {
                            ui.selectable_value(&mut self.agent, p.id.clone(), p.profile_label());
                        }
                    }
                })
                .response
                .labelled_by(label.id);
        });
    }
}

fn mode_card(ui: &mut egui::Ui, mode: Mode, selected: bool) -> egui::Response {
    let (icon, title, detail) = match mode {
        Mode::Chat => (style::Icon::Chat, "Conversa", "Chat do Clodagy"),
        _ => (style::Icon::Agents, "Terminal", "Interface da CLI"),
    };
    let height = if ui.ctx().screen_rect().height() < 550. {
        48.
    } else {
        57.
    };
    let (r, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, title)
    });
    let light = !ui.visuals().dark_mode;
    let ink = style::accent(light);
    let p = ui.painter_at(r);
    let fill = if selected {
        ui.visuals().selection.bg_fill
    } else if response.hovered() {
        ui.visuals().widgets.hovered.bg_fill
    } else {
        ui.visuals().extreme_bg_color
    };
    let edge = if selected || response.has_focus() {
        ink
    } else {
        style::line(light)
    };
    p.rect(
        r,
        9.,
        fill,
        (if response.has_focus() { 2. } else { 1. }, edge),
        StrokeKind::Inside,
    );
    let color = if selected { ink } else { style::muted(light) };
    style::draw_icon(&p, r.left_center() + egui::vec2(21., 0.), icon, color);
    let pos = r.left_center() + egui::vec2(40., 0.);
    p.text(
        pos - egui::vec2(0., 1.),
        egui::Align2::LEFT_BOTTOM,
        title,
        style::title_font(16.),
        ui.visuals().strong_text_color(),
    );
    p.text(
        pos + egui::vec2(0., 2.),
        egui::Align2::LEFT_TOP,
        detail,
        egui::FontId::proportional(13.),
        style::muted(light),
    );
    let dot = r.right_top() + egui::vec2(-14., 14.);
    p.circle_stroke(dot, 4.5, (1., color));
    if selected {
        p.circle_filled(dot, 2.4, color);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl App {
    pub(super) fn open_new_task(&mut self) {
        let directory = self
            .state
            .projects
            .get(self.state.current)
            .filter(|p| !p.standalone)
            .map(|p| p.dir.clone());
        self.compact_nav = false;
        self.dialog = Some(super::Dialog::New(Form::new(
            self.state.selected_agent.clone(),
            directory,
        )));
    }

    fn finish_new_task(
        &mut self,
        ctx: &egui::Context,
        form: &mut Form,
        worktree: Option<Worktree>,
    ) -> bool {
        let projects = &mut self.state.projects;
        let original_len = projects.len();
        let location = match &form.directory {
            Some(dir) => {
                let index = projects
                    .iter()
                    .position(|p| !p.standalone && p.dir == *dir)
                    .unwrap_or_else(|| {
                        projects.push(Project::new(dir.clone()));
                        original_len
                    });
                TaskLocation::Project(index, worktree)
            }
            None => TaskLocation::Standalone,
        };
        match self.create_task(
            ctx,
            &form.agent,
            &form.name,
            if form.persistent && form.mode != Mode::Chat {
                Mode::Persistent {
                    resume: form.mode.resumes(),
                }
            } else {
                form.mode
            },
            location,
            TaskFocus::OpenOnDesktop,
        ) {
            Ok(_) => {
                self.state.selected_agent.clone_from(&form.agent);
                true
            }
            Err(error) => {
                self.state.projects.truncate(original_len);
                form.error = Some(error);
                false
            }
        }
    }

    pub(super) fn new_task_form(&mut self, ui: &mut egui::Ui, form: &mut Form) -> bool {
        let screen = ui.ctx().screen_rect().size();
        ui.set_width((screen.x - 64.).clamp(150., 482.));
        let light = !ui.visuals().dark_mode;
        let compact = screen.y < 550.;
        ui.spacing_mut().item_spacing.y = if compact { 3. } else { 5. };
        let widgets = &mut ui.visuals_mut().widgets;
        for state in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            state.corner_radius = egui::CornerRadius::same(7);
        }
        ui.label(
            RichText::new("Nova tarefa")
                .font(style::title_font(if compact { 24. } else { 28. }))
                .color(ui.visuals().strong_text_color()),
        );
        if let Some(picker) = &mut form.picker {
            let escape = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            let choice = if escape {
                Some(folder::Choice::Cancel)
            } else {
                picker.show_for(ui, "Escolha a pasta da tarefa.", "Usar esta pasta")
            };
            if let Some(choice) = choice {
                if let folder::Choice::Open(dir) = choice {
                    form.choose_directory(Some(dir));
                }
                form.picker = None;
                form.focus_name = true;
                ui.ctx().request_repaint();
            }
            return false;
        }
        ui.add_enabled_ui(!form.creating_worktree(), |ui| {
            form.directory_field(ui, &self.state.projects);
        });
        ui.add_space(if compact { 1. } else { 7. });
        ui.separator();
        if let Some(job) = &form.worktree_job {
            let result = match job.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => {
                    Err("A criação da worktree foi interrompida.".into())
                }
                Err(TryRecvError::Empty) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Criando branch e pasta da tarefa…");
                    });
                    return false;
                }
            };
            form.worktree_job = None;
            match result {
                Ok(worktree) => return self.finish_new_task(ui.ctx(), form, Some(worktree)),
                Err(error) => form.error = Some(error),
            }
        }
        let mut enter = false;
        let mut manage = false;
        let scanning = self.scan.is_some();
        let mut ready = false;
        let footer_height = if compact { 185. } else { 222. }
            + f32::from(form.isolated) * 20.
            + f32::from(form.error.is_some()) * 48.;
        egui::ScrollArea::vertical()
            .id_salt("new-task-fields")
            .max_height((screen.y - footer_height).max(85.))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add_space(if compact { 2. } else { 5. });
                let label = ui
                    .horizontal(|ui| {
                        let r = ui.strong("Nome da tarefa");
                        ui.label(
                            RichText::new("opcional")
                                .size(13.)
                                .color(style::muted(light)),
                        );
                        r
                    })
                    .inner;
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut form.name)
                            .char_limit(120)
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::symmetric(12, if compact { 6 } else { 9 }))
                            .hint_text(
                                RichText::new("Ex.: Revisar o fluxo de login")
                                    .color(style::muted(light)),
                            ),
                    )
                    .labelled_by(label.id);
                if form.focus_name && !ui.is_sizing_pass() && ui.is_enabled() {
                    form.focus_name = false;
                    edit.request_focus();
                }
                enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_space(if compact { 3. } else { 8. });
                if scanning {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Verificando agentes locais…");
                    });
                    return;
                }
                if !self.catalog.agents.iter().any(|a| a.ready) {
                    ui.strong("Nenhum agente disponível");
                    ui.label("Cadastre o caminho de uma CLI instalada para criar a tarefa.");
                    manage = ui.button("Abrir agentes locais").clicked();
                    return;
                }
                if form.agent.is_empty() {
                    form.agent.clone_from(&self.state.selected_agent);
                }
                let before = form.agent.clone();
                ui.spacing_mut().interact_size.y = if compact { 29. } else { 34. };
                if ui.available_width() < 330. {
                    form.agent_field(ui, &self.catalog);
                    form.profile_field(ui, &self.catalog);
                } else {
                    ui.columns(2, |cols| {
                        form.agent_field(&mut cols[0], &self.catalog);
                        form.profile_field(&mut cols[1], &self.catalog);
                    });
                }
                if form.agent != before {
                    form.error = None;
                    if form.mode == Mode::Resume {
                        form.mode = Mode::Terminal;
                    }
                }
                let Some(agent) = self
                    .catalog
                    .agents
                    .iter()
                    .find(|a| a.ready && a.id == form.agent)
                else {
                    ui.label("Escolha um agente disponível para continuar.");
                    return;
                };
                ready = true;
                ui.add_space(if compact { 3. } else { 8. });
                ui.strong("Abrir em");
                if Adapter::for_agent(agent).is_some() {
                    let mut choices = |ui: &mut egui::Ui, mode| {
                        let selected = form.mode == mode
                            || (mode == Mode::Terminal && form.mode == Mode::Resume);
                        if mode_card(ui, mode, selected).clicked() && !selected {
                            form.mode = mode;
                        }
                    };
                    if ui.available_width() < 310. {
                        choices(ui, Mode::Chat);
                        choices(ui, Mode::Terminal);
                    } else {
                        ui.columns(2, |cols| {
                            choices(&mut cols[0], Mode::Chat);
                            choices(&mut cols[1], Mode::Terminal);
                        });
                    }
                } else {
                    if form.mode != Mode::Resume || agent.resume.is_none() {
                        form.mode = Mode::Terminal;
                    }
                    ui.label("Somente Terminal · Este perfil usa a interface da CLI.");
                }
                if form.mode != Mode::Chat && agent.resume.is_some() {
                    let mut resume = form.mode == Mode::Resume;
                    if ui
                        .checkbox(&mut resume, "Retomar conversa anterior da CLI")
                        .changed()
                    {
                        form.mode = if resume { Mode::Resume } else { Mode::Terminal };
                    }
                }
                if form.mode != Mode::Chat {
                    let available = self.persistence.available();
                    ui.add_enabled_ui(available, |ui| {
                        ui.checkbox(&mut form.persistent, "Manter terminal ao sair · tmux local")
                            .on_hover_text(
                                "Desconecte o terminal e volte ao mesmo processo depois.",
                            );
                    })
                    .response
                    .on_disabled_hover_text("Instale o tmux para habilitar sessões persistentes.");
                    if !available {
                        form.persistent = false;
                    }
                }
                ui.add_space(3.);
            });
        ui.add_space(if compact { 2. } else { 5. });
        ui.separator();
        if form.directory.is_some() {
            let isolation = ui.scope(|ui| {
                let widgets = &mut ui.visuals_mut().widgets;
                widgets.inactive.bg_stroke = egui::Stroke::new(1., style::focus_line(light));
                widgets.inactive.corner_radius = 4.into();
                widgets.hovered.corner_radius = 4.into();
                widgets.active.corner_radius = 4.into();
                ui.checkbox(&mut form.isolated, "Usar branch e pasta próprias")
            });
            if isolation.inner.changed() {
                form.error = None;
            }
            if form.isolated {
                ui.add(
                    egui::Label::new(
                        RichText::new("Cria uma worktree a partir do commit atual do projeto.")
                            .small()
                            .weak(),
                    )
                    .wrap(),
                );
            }
        } else {
            ui.weak("Sem projeto · O Clodagy criará uma pasta própria.");
        }
        if let Some(error) = &form.error {
            egui::ScrollArea::vertical()
                .id_salt("new-task-error")
                .max_height(44.)
                .min_scrolled_height(20.)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(error).color(ui.visuals().error_fg_color))
                            .wrap(),
                    );
                });
        }
        ui.add_space(4.);
        let mut submit = false;
        let mut cancel = false;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 36.),
            egui::Layout::right_to_left(Align::Center),
            |ui| {
                let fill = style::accent(light);
                let text = if light {
                    Color32::WHITE
                } else {
                    style::rail(false)
                };
                submit = ui
                    .add_enabled(
                        ready,
                        egui::Button::new(RichText::new(form.mode.action()).strong().color(text))
                            .min_size(egui::vec2(133., 36.))
                            .fill(fill)
                            .corner_radius(8),
                    )
                    .clicked();
                cancel = ui
                    .add(
                        egui::Button::new("Cancelar")
                            .frame(false)
                            .min_size(egui::vec2(78., 36.)),
                    )
                    .clicked();
            },
        );
        if manage {
            self.page = Page::Agents;
            return true;
        }
        if ready
            && !cancel
            && form.picker.is_none()
            && (submit || enter)
            && !ui.input(|i| i.key_pressed(egui::Key::Escape))
        {
            let Some(project) = form.directory.clone().filter(|_| form.isolated) else {
                return self.finish_new_task(ui.ctx(), form, None);
            };
            let storage = self.store.root.clone();
            let name = form.name.clone();
            let ctx = ui.ctx().clone();
            let (tx, rx) = mpsc::channel();
            form.worktree_job = Some(rx);
            form.error = None;
            thread::spawn(move || {
                let _ = tx.send(Worktree::create(&project, &storage, &name));
                ctx.request_repaint();
            });
            ui.ctx().request_repaint();
            return false;
        }
        cancel
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_folder_keeps_the_draft_and_clears_project_only_options_when_standalone() {
        let mut form = Form::new("codex".into(), Some("/a".into()));
        form.name = "Revisar".into();
        form.mode = Mode::Resume;
        form.isolated = true;
        form.error = Some("Falha no Git".into());
        form.choose_directory(Some("/b".into()));
        assert!(form.isolated && form.error.is_none());
        assert_eq!(form.directory, Some("/b".into()));
        form.choose_directory(None);
        assert!(!form.isolated && form.directory.is_none());
        assert!(form.mode == Mode::Resume);
        assert_eq!(form.name, "Revisar");
        assert_eq!(form.agent, "codex");
    }
}
