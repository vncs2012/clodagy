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
            let label = ui.strong("Projeto");
            let layer = ui.layer_id();
            let path = self
                .directory
                .as_ref()
                .map_or_else(|| "Sem projeto".to_owned(), |dir| dir.display().to_string());
            // ComboBox::width is a minimum. Bound the field itself so the folder
            // action cannot be pushed past the right edge by a long path.
            let width = (ui.available_width() - 150.).max(90.);
            ui.scope(|ui| {
                ui.set_max_width(width);
                let font = egui::TextStyle::Button.resolve(ui.style());
                let shown = style::middle_ellipsis(ui, &path, font, (width - 42.).max(1.));
                egui::ComboBox::from_id_salt("new-task-project")
                    .selected_text(shown)
                    .width(width)
                    .truncate()
                    .show_ui(ui, |ui| {
                        ui.ctx().set_sublayer(layer, ui.layer_id());
                        ui.set_max_width((ui.ctx().screen_rect().width() - 80.).min(360.));
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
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
            });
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
            let width = ui.available_width();
            let font = egui::TextStyle::Body.resolve(ui.style());
            let shown = style::middle_ellipsis(ui, a.profile_label(), font, (width - 22.).max(1.));
            let text = RichText::new(shown).color(ui.visuals().text_color());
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
            let width = ui.available_width();
            let font = egui::TextStyle::Body.resolve(ui.style());
            let selected = current.map_or_else(
                || "Escolher perfil".to_owned(),
                |agent| {
                    style::middle_ellipsis(ui, agent.profile_label(), font, (width - 34.).max(1.))
                },
            );
            egui::ComboBox::from_id_salt("new-task-profile")
                .width(width)
                .truncate()
                .selected_text(selected.as_str())
                .show_ui(ui, |ui| {
                    ui.ctx().set_sublayer(dialog_layer, ui.layer_id());
                    ui.set_width(width);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    if let Some(a) = current {
                        for p in catalog.profiles(&a.family) {
                            ui.selectable_value(&mut self.agent, p.id.clone(), p.profile_label())
                                .on_hover_text(p.caption());
                        }
                    }
                })
                .response
                .labelled_by(label.id)
                .on_hover_text(
                    current.map_or_else(|| "Escolher perfil".to_owned(), |agent| agent.caption()),
                );
        });
    }
}

fn show_project_context(screen: egui::Vec2) -> bool {
    screen.x >= 1200. && screen.y >= 680.
}

fn task_form_width(screen: egui::Vec2, with_context: bool) -> f32 {
    (screen.x - 64.).clamp(150., if with_context { 924. } else { 482. })
}

fn project_context(ui: &mut egui::Ui, form: &Form, catalog: &Catalog, projects: &[Project]) {
    let light = !ui.visuals().dark_mode;
    let project = form
        .directory
        .as_ref()
        .and_then(|directory| projects.iter().find(|project| project.dir == *directory));
    let name = project.map_or_else(
        || {
            form.directory.as_ref().map_or_else(
                || "Sem projeto".to_owned(),
                |directory| {
                    directory
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("Projeto")
                        .to_owned()
                },
            )
        },
        Project::name,
    );
    style::settings_card(ui)
        .fill(ui.visuals().panel_fill)
        .inner_margin(egui::Margin::symmetric(17, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(30., 30.), egui::Sense::hover());
                ui.painter().rect_filled(
                    rect,
                    8.,
                    style::accent(light).gamma_multiply(if light { 0.11 } else { 0.16 }),
                );
                style::draw_icon(
                    ui.painter(),
                    rect.center(),
                    style::Icon::Folder,
                    style::accent(light),
                );
                ui.add(egui::Label::new(RichText::new(name).strong()).truncate());
            });
            ui.add_space(6.);
            ui.separator();
            style::eyebrow(ui, "PASTA DE TRABALHO");
            let path = form.directory.as_ref().map_or_else(
                || "O Clodagy criará uma pasta própria.".to_owned(),
                |p| p.display().to_string(),
            );
            egui::ScrollArea::vertical()
                .id_salt("task-context-path")
                .max_height(94.)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(&path).monospace()).wrap())
                        .on_hover_text(&path);
                });
            ui.add_space(5.);
            style::eyebrow(ui, "AGENTE E PERFIL");
            if let Some(agent) = catalog.agents.iter().find(|agent| agent.id == form.agent) {
                ui.add(egui::Label::new(agent.caption()).wrap());
                ui.small(if Adapter::for_agent(agent).is_some() {
                    "Conversa e terminal"
                } else {
                    "Somente terminal"
                });
            } else {
                ui.weak("Selecione um perfil disponível para continuar.");
            }
            ui.add_space(5.);
            style::eyebrow(ui, "INÍCIO");
            ui.small(match form.mode {
                Mode::Chat => "Conversa · o agente começa no primeiro envio.",
                Mode::Terminal => "Terminal · inicia a interface da CLI.",
                Mode::Resume => "Retomar · continua a conversa anterior da CLI.",
                Mode::Persistent { .. } => "Terminal persistente · sessão local.",
            });
        });
}

fn mode_card(ui: &mut egui::Ui, mode: Mode, selected: bool) -> egui::Response {
    let (icon, title, detail) = match mode {
        Mode::Chat => (style::Icon::Chat, "Conversa", "Mensagens e revisão"),
        _ => (style::Icon::Agents, "Terminal", "Comandos da CLI"),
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
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if mode == Mode::Chat {
            "Escreva no Clodagy. O primeiro envio inicia o agente na pasta escolhida."
        } else {
            "Inicie a CLI agora e use os comandos e atalhos dela no terminal."
        })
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
        let with_context = show_project_context(screen);
        ui.set_width(task_form_width(screen, with_context));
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
        if with_context {
            ui.label(
                RichText::new("Escolha como o agente vai trabalhar neste projeto.")
                    .color(style::muted(light)),
            );
            ui.add_space(9.);
        }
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
        if with_context {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 24.;
                let done = ui
                    .allocate_ui_with_layout(
                        egui::vec2(566., screen.y - 160.),
                        egui::Layout::top_down(Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 8.;
                            ui.set_width(566.);
                            self.task_fields(ui, form, compact)
                        },
                    )
                    .inner;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.;
                    ui.set_width(334.);
                    project_context(ui, form, &self.catalog, &self.state.projects);
                });
                done
            })
            .inner
        } else {
            self.task_fields(ui, form, compact)
        }
    }

    fn task_fields(&mut self, ui: &mut egui::Ui, form: &mut Form, compact: bool) -> bool {
        let screen = ui.ctx().screen_rect().size();
        let light = !ui.visuals().dark_mode;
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
        let footer_height = if compact {
            185.
        } else if show_project_context(screen) {
            264.
        } else {
            222.
        } + f32::from(form.isolated) * 20.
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
                    ui.label("Instale uma CLI ou cadastre o executável em Agentes locais.");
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
                    ui.label("Somente Terminal · Conversa indisponível neste perfil.");
                    ui.weak("Use a interface da CLI ou escolha outro perfil para conversar.");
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
                        ui.checkbox(
                            &mut form.persistent,
                            if available {
                                "Manter terminal ao sair · tmux local"
                            } else {
                                "Manter terminal ao sair · requer tmux"
                            },
                        )
                        .on_hover_text("Desconecte o terminal e volte ao mesmo processo depois.");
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
                    .on_hover_text("Exige um repositório Git com um commit. Edições locais não entram na nova pasta.")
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
    fn long_path_leaves_room_for_the_folder_action() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        style::install(&ctx);
        let mut form = Form::new(
            "codex".into(),
            Some(PathBuf::from(
                "/pasta/".to_owned() + &"ambiente/".repeat(15) + "Oficina",
            )),
        );
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(500., 430.),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let width = task_form_width(ctx.screen_rect().size(), false);
                let row = ui.scope(|ui| {
                    ui.set_width(width);
                    form.directory_field(ui, &[]);
                });
                assert!(
                    row.response.rect.width() <= width,
                    "folder row exceeds the modal"
                );
            });
        });
    }

    #[test]
    fn task_context_leaves_room_for_fields_and_footer() {
        assert!(show_project_context(egui::vec2(1366., 768.)));
        assert!(!show_project_context(egui::vec2(1130., 740.)));
        assert!(!show_project_context(egui::vec2(1366., 500.)));
        assert!(!show_project_context(egui::vec2(500., 430.)));
        assert_eq!(task_form_width(egui::vec2(500., 430.), false), 436.);
        assert_eq!(task_form_width(egui::vec2(1130., 740.), false), 482.);
        assert_eq!(task_form_width(egui::vec2(1366., 768.), true), 924.);
    }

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
