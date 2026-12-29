use super::*;
mod archive;
mod canvas;
mod exchange;
mod execution;
mod import;
mod library;
mod machines;
mod overlap;
mod relaunch;
mod repair;
mod resume;
mod review;
mod visual;
pub(super) use review::ReviewOptions;
mod rooms;
mod timeline;
use crate::{
    agents::Catalog,
    chat::models::effort_label,
    team::{MAX_INSTRUCTION, MAX_STEPS, MAX_TEAMS, MAX_TEXT, Step},
    ui::{claude_trust, conversation::FormFields, delegation::model_picker, style},
};
use egui::{RichText, TextEdit, Ui};
use std::{collections::BTreeMap, path::Path};

#[derive(Default)]
pub(super) struct Editor {
    fields: FormFields,
    machines: machines::Manager,
    room: Option<u64>,
    setup: Option<rooms::Setup>,
    tab: rooms::Tab,
    workspace: rooms::Layout,
    overview: rooms::Overview,
    messages: rooms::messages::Panel,
    focus_chat: bool,
    library: bool,
    project: Option<usize>,
    import: Option<import::Wizard>,
    exchange: Option<exchange::Panel>,
    before_import: Option<Box<Editor>>,
    parent: Option<u64>,
    selected: Option<usize>,
    template: Template,
    visual: visual::Visual,
    goal: String,
    parameters: BTreeMap<String, String>,
    edit_pipeline_goal: bool,
    edit_rules: bool,
    share: bool,
    picker: model_picker::Catalog,
    step: usize,
    review: Option<Launch>,
    relaunch: Option<relaunch::Draft>,
    error: Option<String>,
    managing: bool,
    deleting: Option<usize>,
    show_run: bool,
    focus_step: Option<usize>,
    repair: Option<repair::Draft>,
    resume: Option<resume::Draft>,
    show_history: bool,
    overlap: overlap::Comparison,
}

impl App {
    pub(in crate::ui) fn creating_team_checkout(&self) -> bool {
        self.teams
            .editor
            .review
            .as_ref()
            .is_some_and(|l| l.parallel.creating())
            || self
                .teams
                .pending
                .values()
                .any(|p| matches!(p, Pending::Review(r) if r.launch.parallel.creating()))
    }

    pub(in crate::ui) fn poll_team_checkouts(&mut self) {
        if let Some(launch) = &mut self.teams.editor.review {
            launch.parallel.poll();
        }
        for p in self.teams.pending.values_mut() {
            if let Pending::Review(r) = p {
                r.launch.parallel.poll();
            }
        }
    }
}

fn starter(agent: &str) -> Template {
    let steps = [
        (
            "Implementação",
            "Implemente o objetivo na pasta da tarefa. Resuma as mudanças e os riscos.",
        ),
        (
            "Revisão",
            "Revise as alterações e aponte problemas com arquivo e linha. Não edite arquivos.",
        ),
        (
            "Testes",
            "Execute os testes pertinentes e informe o resultado. Não edite arquivos.",
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (role, instruction))| Step {
        role: role.into(),
        instruction: instruction.into(),
        agent: agent.to_owned(),
        after: if i == 0 { vec![] } else { vec![0] },
        ..Default::default()
    })
    .collect();
    Template {
        name: "Entrega de código".into(),
        steps,
        ..Default::default()
    }
}

fn available_team_name(base: &str, teams: &[Template]) -> String {
    let used = |name: &str| {
        teams
            .iter()
            .any(|team| team.name.eq_ignore_ascii_case(name))
    };
    if !used(base) {
        return base.to_owned();
    }
    for n in 2.. {
        let suffix = format!(" ({n})");
        let name = base.chars().take(64 - suffix.len()).collect::<String>() + &suffix;
        if !used(&name) {
            return name;
        }
    }
    unreachable!()
}

fn pipeline_starter(agent: &str) -> Template {
    Template {
        name: "Atualização de documentação".into(),
        steps: vec![
            Step {
                role: "Plano".into(),
                agent: agent.into(),
                instruction: "Localize a documentação e descreva as edições necessárias. Não edite arquivos.".into(),
                ..Step::default()
            },
            Step {
                role: "Atualização".into(),
                agent: agent.into(),
                instruction: "Atualize somente a documentação pertinente. Indique os arquivos alterados.".into(),
                after: vec![0],
                requires_approval: true,
                ..Step::default()
            },
            Step {
                role: "Conferência".into(),
                agent: agent.into(),
                instruction: "Confira se a documentação reflete o projeto e informe divergências. Não edite arquivos.".into(),
                after: vec![1],
                ..Step::default()
            },
        ],
        pipeline_goal: "Atualizar a documentação de {{componente}} para {{publico}}.".into(),
        ..Default::default()
    }
}

impl Editor {
    fn load(&mut self, index: Option<usize>, team: Template) {
        self.fields = FormFields::default();
        self.before_import = None;
        self.import = None;
        self.exchange = None;
        self.template = team;
        if self.template.diagram.len() != self.template.steps.len() {
            self.template.diagram.clear();
        }
        self.visual = visual::Visual::new(self.visual.enabled);
        self.selected = index;
        self.select_step(0);
        self.review = None;
        self.error = None;
        self.deleting = None;
        self.edit_pipeline_goal = false;
        self.parameters.clear();
    }

    fn select_step(&mut self, index: usize) {
        self.picker = Default::default();
        self.step = index;
    }

    fn new_team(&mut self, agent: &str) {
        self.load(
            None,
            Template {
                steps: vec![Step {
                    agent: agent.into(),
                    ..Step::default()
                }],
                ..Template::default()
            },
        );
        self.goal.clear();
    }

    fn team_deleted(&mut self, removed: usize, agent: &str) {
        if self.selected == Some(removed) {
            self.new_team(agent);
        } else {
            self.selected = self.selected.map(|i| if i > removed { i - 1 } else { i });
            if let Some(previous) = &mut self.before_import {
                previous.team_deleted(removed, agent);
            }
        }
    }

    fn save(&mut self, teams: &mut Vec<Template>) -> Result<(), String> {
        self.template.name = self.template.name.trim().to_owned();
        self.template.pipeline_goal = self.template.pipeline_goal.trim().to_owned();
        self.template.validate()?;
        if teams.iter().enumerate().any(|(i, t)| {
            Some(i) != self.selected && t.name.eq_ignore_ascii_case(&self.template.name)
        }) {
            return Err("Já existe uma equipe com esse nome. Escolha outro nome.".into());
        }
        if let Some(i) = self.selected {
            teams[i] = self.template.clone();
        } else if teams.len() >= MAX_TEAMS {
            return Err(format!("Você já tem {MAX_TEAMS} equipes salvas."));
        } else {
            self.selected = Some(teams.len());
            teams.push(self.template.clone());
        }
        self.before_import = None;
        self.error = None;
        Ok(())
    }

    fn edit_step(
        &mut self,
        ui: &mut Ui,
        catalog: &Catalog,
        dir: &Path,
        trusted: &mut std::collections::HashSet<Folder>,
    ) {
        let mut index = self.step;
        let mut add = false;
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Etapas").strong());
                ui.weak(format!("{} de {MAX_STEPS}", self.template.steps.len()));
                if !self.template.runs_skill() {
                    add = ui
                        .add_enabled(
                            self.template.steps.len() < MAX_STEPS,
                            style::secondary("+ Adicionar etapa"),
                        )
                        .on_disabled_hover_text("O fluxo já tem o máximo de oito etapas.")
                        .clicked();
                }
            });
            ui.add_space(5.);
            ui.horizontal_wrapped(|ui| {
                for (i, step) in self.template.steps.iter().enumerate() {
                    let label = if step.role.trim().is_empty() {
                        "Nova etapa"
                    } else {
                        step.role.as_str()
                    };
                    let gates = match (step.requires_verdict, step.requires_approval) {
                        (true, true) => "  ·  Parecer + liberação",
                        (true, false) => "  ·  Parecer",
                        (false, true) => "  ·  Liberação",
                        (false, false) => "",
                    };
                    ui.selectable_value(&mut index, i, format!("{:02}  {}{}", i + 1, label, gates));
                }
            });
        });
        if add {
            index = self.template.steps.len();
            self.add_step("", index.checked_sub(1));
        }
        if self.step != index {
            self.select_step(index);
        }
        self.step_fields(ui, catalog, dir, trusted);
    }

    fn step_fields(
        &mut self,
        ui: &mut Ui,
        catalog: &Catalog,
        dir: &Path,
        trusted: &mut std::collections::HashSet<Folder>,
    ) {
        let index = self.step;
        let count = self.template.steps.len();
        if index >= count {
            return;
        }
        let (before, tail) = self.template.steps.split_at_mut(index);
        let (step, later) = tail.split_first_mut().unwrap();
        let mut remove = false;
        let mut pick = index;
        let visual = self.visual.enabled && step.skill_entry.is_none();
        let frame = if visual {
            egui::Frame::NONE
        } else {
            style::settings_card(ui)
        };
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.push_id(("team-step", index, self.visual.revision), |ui| {
                ui.horizontal_wrapped(|ui| {
                    if visual {
                        egui::ComboBox::from_id_salt("choose-step")
                            .selected_text(excerpt(&step.role, 28))
                            .width(160.)
                            .show_ui(ui, |ui| {
                                for (n, s) in before.iter().chain(std::iter::once(&*step)).chain(later.iter()).enumerate() {
                                    ui.selectable_value(&mut pick, n, format!("{}  {}", n+1, excerpt(&s.role, 28)));
                                }
                            });
                    } else {
                        ui.weak(format!("Etapa {} de {}", index + 1, count));
                    }
                    if count > 1 {
                        let required = later.iter().any(|other| other.after.contains(&index));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            remove = ui
                                .add_enabled(!required, egui::Button::new("Remover etapa").small())
                                .on_disabled_hover_text(
                                    "Retire esta dependência das etapas seguintes antes de remover.",
                                )
                                .clicked();
                        });
                    }
                });
                if !visual {
                    ui.horizontal_wrapped(|ui| gates(ui, step));
                }
                ui.horizontal(|ui| {
                    ui.label("Nome");
                    let field_width = (ui.available_width() - 52.).max(100.);
                    ui.allocate_ui(egui::vec2(field_width, 30.), |ui| {
                        self.fields.edit(ui, "", &mut step.role, "Nome da etapa", 1, 48)
                    });
                });
                ui.label("Perfil local");
                let agent = |id: &str| {
                    catalog
                        .agents
                        .iter()
                        .find(|a| a.id == id && Adapter::for_agent(a).is_some())
                };
                let mut profile = step.agent.clone();
                egui::ComboBox::from_id_salt("profile")
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(agent(&profile).map_or_else(
                        || {
                            if profile.is_empty() {
                                "Escolher perfil".into()
                            } else {
                                format!("{profile} · indisponível")
                            }
                        },
                        Agent::caption,
                    ))
                    .show_ui(ui, |ui| {
                        for item in catalog
                            .agents
                            .iter()
                            .filter(|a| Adapter::for_agent(a).is_some())
                        {
                            ui.selectable_value(&mut profile, item.id.clone(), item.caption());
                        }
                    });
                if profile != step.agent {
                    step.agent = profile;
                    step.model = None;
                    step.effort = None;
                }
                let source = agent(&step.agent)
                    .map(|agent| model_picker::Source::new(agent, &catalog.path, dir, trusted));
                if let Some(folder) =
                    self.picker
                        .show(ui, "model", source, &mut step.model, &mut step.effort)
                {
                    trusted.insert(folder);
                }
                let using_sol = step.model.as_ref().is_some_and(|m| m.id == "gpt-6.2-sol")
                    && step.effort.as_deref() == Some("medium");
                if self.template.skill_path.is_some()
                    && agent(&step.agent).is_some_and(|a| a.family == "codex")
                    && !using_sol
                    && ui.small_button("Usar Sol médio nesta etapa").clicked()
                {
                    crate::team::plan::prefer_sol(step);
                }
                let label = if step.instruction.len() > MAX_TEXT {
                    format!("Instrução · {} caracteres", step.instruction.chars().count())
                } else {
                    "Instrução".to_owned()
                };
                self.fields.edit(ui, label, &mut step.instruction, "O que esta etapa deve entregar?", 2, MAX_INSTRUCTION);
                if visual {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| gates(ui, step));
                    ui.checkbox(&mut step.omit_dependency_results,"Ocultar respostas anteriores")
                        .on_hover_text("Aguarda as dependências sem incluir suas respostas no pedido deste agente.");
                } else if !before.is_empty() {
                    ui.separator();
                    style::eyebrow(ui, "DEPENDÊNCIAS");
                    ui.strong("Aguardar conclusão com sucesso");
                    ui.horizontal_wrapped(|ui| {
                        for (i, prior) in before.iter().enumerate() {
                            let mut enabled = step.after.contains(&i);
                            if ui
                                .checkbox(&mut enabled, format!("{} · {}", i + 1, prior.role))
                                .changed()
                            {
                                step.after.retain(|&n| n != i);
                                if enabled {
                                    step.after.push(i);
                                    step.after.sort_unstable();
                                }
                            }
                        }
                    });
                    if step.after.is_empty() {
                        ui.weak("Inicia em paralelo com as demais etapas sem dependências.");
                    } else if step.omit_dependency_results {
                        ui.weak("Revisão independente. As respostas das etapas anteriores ficam de fora.");
                    }
                }
            });
        });
        if remove {
            self.remove_step(index);
        } else if pick != index {
            self.visual.cancel();
            self.select_step(pick);
        }
    }
}

fn gates(ui: &mut Ui, step: &mut Step) {
    ui.checkbox(&mut step.requires_verdict, "Exigir parecer")
                        .on_hover_text("Depois da resposta, exige aprovação com evidência para liberar dependentes. Em pastas sem Git, o aceite é manual.");
    ui.checkbox(&mut step.requires_approval, "Exigir liberação")
        .on_hover_text("Pausa antes de iniciar a etapa, após as dependências concluírem.");
}

fn dependencies(after: &[usize]) -> String {
    if after.is_empty() {
        "Início imediato".into()
    } else {
        format!(
            "Após {}",
            after
                .iter()
                .map(|n| n.saturating_add(1).to_string())
                .collect::<Vec<_>>()
                .join(" + ")
        )
    }
}

pub(super) fn executor(step: &Step, agent: &Agent) -> String {
    let model = step.model.as_ref().map_or("Padrão do perfil", |m| &m.name);
    let effort = step.effort.as_deref().map_or("Automático", effort_label);
    format!("{}  ·  {model}  ·  {effort}", agent.caption())
}

fn state_color(ui: &Ui, state: State) -> egui::Color32 {
    let light = !ui.visuals().dark_mode;
    match state {
        State::Done if light => egui::Color32::from_rgb(32, 112, 82),
        State::Done => egui::Color32::from_rgb(121, 202, 164),
        State::Failed | State::Rejected => ui.visuals().error_fg_color,
        State::Interrupted | State::Blocked | State::AwaitingApproval | State::AwaitingVerdict => {
            ui.visuals().warn_fg_color
        }
        State::Running => style::accent(light),
        _ => style::muted(light),
    }
}

fn section_badge(ui: &mut Ui, icon: style::Icon, size: f32) {
    let light = !ui.visuals().dark_mode;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        9.,
        if light {
            style::rail(true)
        } else {
            ui.visuals().selection.bg_fill
        },
    );
    style::draw_icon(ui.painter(), rect.center(), icon, style::accent(light));
}

impl App {
    fn manage_teams(&mut self, ctx: &egui::Context, e: &mut Editor) {
        let mut remove = None;
        let mut create = false;
        let mut close = false;
        let mut edit = None;
        let modal = style::modal(ctx, "manage-saved-teams").show(ctx, |ui| {
            style::dialog_width(ui, 660.);
            style::dialog_title(ui, "Gerenciar equipes", style::Icon::Subagents);
            ui.weak("Modelos locais para criar conversas e execuções. Abra uma equipe para editar a cópia salva.");
            ui.add_space(8.);
            if let Some((i, team)) = e
                .deleting
                .and_then(|i| self.state.teams.get(i).map(|t| (i, t)))
            {
                ui.label(format!("Excluir «{}» das equipes salvas?", team.name));
                ui.weak(
                    "Conversas, execuções e agendamentos existentes guardam suas próprias cópias.",
                );
                style::dialog_actions(ui, |ui| {
                    if style::destructive(ui, "Excluir equipe").clicked() {
                        remove = Some(i);
                    }
                    if ui.button("Voltar").clicked() {
                        e.deleting = None;
                    }
                });
                return;
            }
            if self.state.teams.is_empty() {
                ui.label("Nenhuma equipe salva.");
            }
            egui::ScrollArea::vertical()
                .max_height((ctx.screen_rect().height() * 0.56).clamp(112., 520.))
                .show(ui, |ui| {
                    for (i, team) in self.state.teams.iter().enumerate() {
                        ui.push_id(i, |ui| {
                            style::settings_card(ui).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    section_badge(ui, style::Icon::Team, 34.);
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&team.name).strong());
                                        let gate_count = team.steps.iter().filter(|step| {
                                            step.requires_approval || step.requires_verdict
                                        }).count();
                                        let mut detail = format!(
                                            "{} {}",
                                            team.steps.len(),
                                            if team.steps.len() == 1 { "etapa" } else { "etapas" }
                                        );
                                        if gate_count > 0 {
                                            detail.push_str(&format!(" · {gate_count} com aprovação"));
                                        }
                                        if team.skill_path.is_some() {
                                            detail.push_str(" · skill vinculada");
                                        }
                                        ui.weak(detail);
                                    });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("Excluir…").clicked() {
                                            e.deleting = Some(i);
                                        }
                                        if ui.small_button("Editar").clicked() {
                                            edit = Some(i);
                                        }
                                    });
                                });
                            });
                        });
                    }
                });
            style::dialog_actions(ui, |ui| {
                close = ui.add(style::secondary("Fechar")).clicked();
                create = style::primary(ui, "Nova equipe", self.scan.is_none()).clicked();
            });
        });
        if let Some(i) = remove {
            let team = self.state.teams.remove(i);
            e.team_deleted(i, self.default_member());
            e.deleting = None;
            self.dirty = true;
            self.notice = Some(format!("Equipe «{}» excluída da lista.", team.name));
        }
        if let Some(i) = edit
            && let Some(team) = self.state.teams.get(i).cloned()
        {
            e.load(Some(i), team);
            e.managing = false;
            e.deleting = None;
        }
        if create {
            e.new_team(self.default_member());
            e.show_run = false;
            e.room = None;
            e.tab = Default::default();
            e.library = true;
            e.workspace.reset_selection();
        }
        if close || create || modal.should_close() {
            e.managing = false;
            e.deleting = None;
        }
    }

    pub(in crate::ui) fn cancel_team_import(&mut self) -> bool {
        let editor = &mut self.teams.editor;
        if std::mem::take(&mut editor.overview.open) {
            return true;
        }
        if std::mem::take(&mut editor.managing) {
            editor.deleting = None;
            return true;
        }
        if let Some(setup) = editor.setup.take() {
            editor.room = setup.return_room;
            editor.error = None;
            return true;
        }
        if editor.import.take().is_some() || editor.exchange.take().is_some() {
            editor.error = None;
            return true;
        }
        if editor.repair.take().is_some()
            || editor.resume.take().is_some()
            || std::mem::take(&mut editor.show_history)
        {
            return true;
        }
        if editor.relaunch.is_some() {
            if !editor
                .review
                .as_ref()
                .is_some_and(|l| l.parallel.creating())
            {
                editor.cancel_relaunch();
            }
            return true;
        }
        if editor.room.take().is_some() || editor.show_run {
            editor.show_run = false;
            editor.library = true;
            editor.workspace.reset_selection();
            editor.tab = Default::default();
            editor.error = None;
            return true;
        }
        false
    }

    pub(in crate::ui) fn teams_page(&mut self, ui: &mut Ui) {
        self.draw_teams_page(ui);
        let editor = &mut self.teams.editor;
        editor.fields.finish_frame(
            ui.ctx(),
            &mut self.clipboard,
            &self.store.root,
            editor.parent.unwrap_or_default(),
        );
    }

    fn draw_teams_page(&mut self, ui: &mut Ui) {
        let mut editor = std::mem::take(&mut self.teams.editor);
        if editor.project == Some(self.state.current) {
            if let Some(project) = self.state.projects.get_mut(self.state.current) {
                self.dirty |= editor.machines.show(ui.ctx(), project, |id| {
                    self.chats.get(&id).is_some_and(|c| c.directory_in_use())
                });
            }
        } else {
            editor.machines = Default::default();
        }
        let project = self.state.projects.get(self.state.current);
        let parent = project.and_then(|p| {
            p.active()
                .filter(|id| p.sessions.get(id).is_some_and(|m| m.chat.is_some()))
        });
        let has_run = project.is_some_and(|p| p.team_run.is_some());
        let has_history = project.is_some_and(|p| !p.team_history.is_empty());
        let running = project
            .and_then(|p| p.team_run.as_ref())
            .is_some_and(Run::active);
        let title = project.map_or_else(|| "Sem projeto".to_owned(), |p| p.name());
        if editor.parent != parent || editor.project != Some(self.state.current) {
            editor.fields = FormFields::default();
            editor.project = Some(self.state.current);
            editor.overview.open = false;
            editor.visual.cancel();
            editor.repair = None;
            editor.resume = None;
            editor.show_history = false;
            editor.import = None;
            editor.exchange = None;
            editor.setup = None;
            editor.relaunch = None;
            editor.before_import = None;
            editor.parent = parent;
            editor.focus_step = None;
            editor.review = None;
            editor.share = false;
            editor.goal.clear();
            editor.parameters.clear();
            editor.error = None;
            editor.picker = Default::default();
            editor.library = false;
            let room = project.and_then(|p| {
                let id = parent?;
                let meta = p.sessions.get(&id)?;
                if meta.team_chat.is_some() {
                    Some(id)
                } else {
                    meta.parent_task
                        .filter(|id| p.sessions.get(id).is_some_and(|m| m.team_chat.is_some()))
                }
            });
            editor.workspace.reset_selection();
            editor.room = room;
            editor.show_run = has_run && room.is_none();
            editor.tab = if editor.room.is_some() {
                editor.workspace.last_tab(editor.room)
            } else {
                project
                    .filter(|_| editor.show_run)
                    .and_then(|p| p.team_run.as_ref())
                    .map_or(rooms::Tab::Chat, rooms::Tab::for_run)
            };
        }
        if editor.template.steps.is_empty() {
            if let Some(team) = self.state.teams.first() {
                editor.load(Some(0), team.clone());
            } else if self.scan.is_none() {
                editor.load(None, starter(self.default_member()));
            }
        }
        if editor.overview.open {
            self.teams_overview(ui, &mut editor);
            self.teams.editor = editor;
            return;
        }
        if editor.managing {
            self.manage_teams(ui.ctx(), &mut editor);
        }
        if let Some(id) = editor.room {
            if self.room_data(self.state.current, id).is_some() {
                self.chat_room_page(ui, &mut editor, id);
                self.teams.editor = editor;
                return;
            }
            editor.room = None;
        }
        if let Some(mut setup) = editor.setup.take() {
            egui::ScrollArea::vertical()
                .id_salt("team-setup")
                .show(ui, |ui| {
                    style::settings_column(ui, |ui| {
                        if self.room_setup(ui, &mut editor, &mut setup) {
                            editor.setup = Some(setup);
                        }
                    });
                });
            self.teams.editor = editor;
            return;
        }
        if editor.show_run
            && let Some(run) = self
                .state
                .projects
                .get(self.state.current)
                .and_then(|p| p.team_run.as_ref())
        {
            self.chat_room_page(ui, &mut editor, run.parent);
            self.teams.editor = editor;
            return;
        }
        if !editor.library
            && editor.relaunch.is_none()
            && editor.review.is_none()
            && !editor.show_history
            && editor.import.is_none()
            && editor.exchange.is_none()
        {
            self.teams_home(ui, &mut editor);
            self.teams.editor = editor;
            return;
        }
        if ui.available_width() >= 805.
            && editor.review.is_none()
            && editor.relaunch.is_none()
            && editor.import.is_none()
            && editor.exchange.is_none()
            && !editor.visual.enabled
            && self
                .state
                .projects
                .iter()
                .any(|p| p.team_run.is_some() || p.sessions.values().any(|m| m.team_chat.is_some()))
        {
            self.group_rail(ui, &mut editor, None);
            if editor.room.is_some() || editor.show_run || editor.setup.is_some() {
                self.teams.editor = editor;
                return;
            }
        }
        egui::ScrollArea::vertical()
            .id_salt((
                "teams",
                editor.show_run,
                editor.review.is_some(),
                editor.repair.is_some(),
                editor.resume.is_some(),
                editor.show_history,
                editor.relaunch.is_some(),
                editor.visual.enabled && editor.review.is_none() && !editor.show_run,
                editor.parent,
                editor.import.as_ref().map(import::Wizard::screen),
                editor.exchange.as_ref().map(exchange::Panel::mode),
            ))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if editor.show_history {
                    style::page_column(ui, 1152., |ui| self.round_history(ui, &mut editor));
                    return;
                }
                if editor.relaunch.is_some() {
                    style::page_column(ui, 960., |ui| self.relaunch_page(ui, &mut editor));
                    return;
                }
                if let Some(mut wizard) = editor.import.take() {
                    style::page_column(ui, 1120., |ui| match wizard.show(ui, &self.catalog) {
                        import::Action::Stay => editor.import = Some(wizard),
                        import::Action::Cancel => {}
                        import::Action::Use(mut team) => {
                            editor.before_import = None;
                            let old = std::mem::take(&mut editor);
                            editor.parent = parent;
                            editor.project = Some(self.state.current);
                            editor.library = true;
                            team.name = available_team_name(&team.name, &self.state.teams);
                            editor.load(None, team);
                            editor.before_import = Some(Box::new(old));
                        }
                    });
                    return;
                }
                if let Some(mut panel) = editor.exchange.take() {
                    style::page_column(ui, 960., |ui| match panel.show(ui, &self.catalog) {
                        exchange::Action::Stay => editor.exchange = Some(panel),
                        exchange::Action::Back => {}
                        exchange::Action::Exported => {
                            let path = panel.export_path();
                            self.notice =
                                Some(format!("Equipe exportada para {}.", path.display()));
                        }
                        exchange::Action::Import => {
                            if let Some(index) =
                                panel.save_copy(&self.catalog, &mut self.state.teams)
                            {
                                editor.load(Some(index), self.state.teams[index].clone());
                                editor.goal.clear();
                                editor.share = false;
                                self.dirty = true;
                                self.notice =
                                    Some("Cópia da equipe salva neste computador.".into());
                            } else {
                                editor.exchange = Some(panel);
                            }
                        }
                    });
                    return;
                }
                let wide = editor.visual.enabled && editor.review.is_none() && !editor.show_run;
                style::page_column(ui, if wide { 1350. } else { 960. }, |ui| {
                    let compact = ui.available_width() < 740.;
                    let title_line = |ui: &mut Ui| {
                        ui.weak("Biblioteca de equipes");
                        ui.weak("›");
                        ui.add(egui::Label::new(RichText::new(&title).strong()).truncate())
                            .on_hover_text(&title);
                    };
                    let mut actions = |ui: &mut Ui| {
                        if editor.review.is_none() {
                            self.team_header_actions(
                                ui,
                                &mut editor,
                                parent,
                                has_history,
                                has_run,
                                running,
                            );
                        }
                    };
                    if compact {
                        ui.horizontal(title_line);
                        ui.horizontal_wrapped(actions);
                    } else {
                        ui.horizontal(|ui| {
                            let width = ui.available_width() - 425.;
                            ui.allocate_ui_with_layout(
                                egui::vec2(width, 28.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_width(width);
                                    title_line(ui);
                                },
                            );
                            actions(ui);
                        });
                    }
                    ui.add_space(6.);
                    if self.scan.is_some() && editor.template.steps.is_empty() {
                        ui.spinner();
                        ui.label("Verificando perfis locais…");
                    } else if let Some(parent) = parent
                        && editor.review.is_some()
                    {
                        self.team_review(ui, parent, &mut editor);
                    } else {
                        self.team_form(ui, parent, &mut editor);
                    }
                    if !wide && let Some(error) = &editor.error {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                    ui.add_space(16.);
                })
            });
        self.teams.editor = editor;
    }

    fn default_member(&self) -> &str {
        self.catalog
            .agents
            .iter()
            .filter(|a| Adapter::for_agent(a).is_some())
            .min_by_key(|a| a.id != self.state.selected_agent)
            .map_or("", |a| a.id.as_str())
    }

    fn team_header_actions(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        parent: Option<u64>,
        has_history: bool,
        has_run: bool,
        running: bool,
    ) {
        ui.menu_button("Mais", |ui| {
            if has_history && ui.button("Histórico de execuções").clicked() {
                editor.show_history = true;
                ui.close_menu();
            }
            if has_run
                && !editor.show_run
                && ui
                    .button(if running {
                        "Execução atual"
                    } else {
                        "Última execução"
                    })
                    .clicked()
            {
                editor.show_run = true;
                editor.library = false;
                editor.workspace.reset_selection();
                editor.tab = rooms::Tab::Flow;
                ui.close_menu();
            }
            if ui.button("Compartilhar equipe…").clicked() {
                let dir = self
                    .state
                    .projects
                    .get(self.state.current)
                    .map(|p| {
                        parent
                            .and_then(|id| p.sessions.get(&id))
                            .map_or(p.dir.as_path(), |m| m.directory(&p.dir))
                    })
                    .unwrap_or(&self.store.root);
                editor.exchange = Some(exchange::Panel::new(
                    dir.to_owned(),
                    &editor.template,
                    &self.catalog,
                ));
                ui.close_menu();
            }
            if ui.button("Voltar às conversas").clicked() {
                editor.library = false;
                editor.project = None;
                ui.close_menu();
            }
        });
        self.room_picker(ui, editor);
        if ui
            .button(RichText::new("Chat").color(style::accent(!ui.visuals().dark_mode)))
            .on_hover_text("Preparar uma conversa com a equipe")
            .clicked()
        {
            self.setup_group(editor, None);
        }
        if style::primary(ui, "Executar", self.scan.is_none())
            .on_hover_text("Preparar a execução do fluxo")
            .clicked()
        {
            self.setup_room(editor, false);
        }
    }

    fn team_form(&mut self, ui: &mut Ui, parent: Option<u64>, e: &mut Editor) {
        let project = self.state.projects.get(self.state.current);
        let meta = project.and_then(|p| p.sessions.get(&parent?));
        let dir = project
            .map(|p| meta.map_or(p.dir.as_path(), |m| m.directory(&p.dir)))
            .unwrap_or(&self.store.root)
            .to_owned();
        let visual = e.visual.enabled && !e.template.runs_skill();
        let compact_tools = ui.available_width() < 760.;
        let mut save = false;
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                if !e.template.runs_skill() {
                    e.visual.toggle(ui);
                }
                let teams = &self.state.teams;
                if !teams.is_empty() {
                    egui::ComboBox::from_id_salt("team-presets")
                        .width(
                            (ui.available_width() - if compact_tools { 235. } else { 390. }).clamp(
                                if compact_tools { 125. } else { 180. },
                                if compact_tools { 200. } else { 280. },
                            ),
                        )
                        .truncate()
                        .selected_text(
                            e.selected
                                .and_then(|i| teams.get(i))
                                .map_or("Equipes salvas", |t| t.name.as_str()),
                        )
                        .show_ui(ui, |ui| {
                            ui.set_max_width(
                                (ui.ctx().screen_rect().width() - 48.).clamp(180., 420.),
                            );
                            for (i, t) in teams.iter().enumerate() {
                                if ui
                                    .selectable_label(e.selected == Some(i), &t.name)
                                    .clicked()
                                {
                                    e.load(Some(i), t.clone());
                                }
                            }
                        });
                }
                ui.menu_button(if compact_tools { "Criar" } else { "Modelos" }, |ui| {
                    if ui.button("Nova equipe vazia").clicked() {
                        e.new_team(self.default_member());
                        ui.close_menu();
                    }
                    if ui.button("Exemplo · entrega de código").clicked() {
                        e.load(None, starter(self.default_member()));
                        ui.close_menu();
                    }
                    if ui.button("Exemplo · pipeline de documentação").clicked() {
                        e.load(None, pipeline_starter(self.default_member()));
                        ui.close_menu();
                    }
                    if compact_tools {
                        ui.separator();
                        if ui.button("Importar skill…").clicked() {
                            e.import =
                                Some(import::Wizard::new(ui.ctx(), &dir, self.default_member()));
                            ui.close_menu();
                        }
                    }
                });
                if !compact_tools
                    && ui
                        .button(
                            RichText::new("Importar skill…")
                                .color(style::accent(!ui.visuals().dark_mode)),
                        )
                        .on_hover_text("Ler uma skill local como cópia editável")
                        .clicked()
                {
                    e.import = Some(import::Wizard::new(ui.ctx(), &dir, self.default_member()));
                }
                ui.menu_button(if compact_tools { "Mais" } else { "Gerenciar" }, |ui| {
                    if ui.button("Gerenciar equipes salvas").clicked() {
                        e.managing = true;
                        ui.close_menu();
                    }
                    e.machines.button(ui);
                });
            });
            ui.add_space(4.);
            ui.horizontal(|ui| {
                ui.label("Nome");
                let field_width = (ui.available_width() - 132.).max(110.);
                ui.allocate_ui(egui::vec2(field_width, 30.), |ui| {
                    e.fields
                        .edit(ui, "", &mut e.template.name, "Nome da equipe", 1, 64)
                });
                save = style::primary(ui, "Salvar", !e.fields.pending()).clicked();
            });
        });
        if let Some(path) = e.template.skill_path.clone() {
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    section_badge(ui, style::Icon::Folder, 30.);
                    let source = if e.template.runs_skill() {
                        "Instalação local"
                    } else {
                        "Cópia importada"
                    };
                    ui.vertical(|ui| {
                        ui.strong(source);
                        ui.weak(import::label(&path))
                            .on_hover_text(path.display().to_string());
                    });
                    if ui
                        .small_button("Reimportar…")
                        .on_hover_text("Ler a versão atual como uma nova equipe.")
                        .clicked()
                    {
                        let mut wizard = import::Wizard::new(ui.ctx(), &dir, self.default_member());
                        wizard.read(ui.ctx(), path.clone());
                        e.import = Some(wizard);
                    }
                    if e.before_import.is_some() && ui.small_button("Desfazer importação").clicked()
                    {
                        *e = *e.before_import.take().unwrap();
                    }
                });
            });
        }
        if visual {
            let default_member = self.default_member().to_owned();
            e.visual_editor(
                ui,
                &self.catalog,
                &dir,
                &mut self.claude_trusted,
                &default_member,
            );
        } else {
            e.edit_step(ui, &self.catalog, &dir, &mut self.claude_trusted);
        }
        ui.add_space(5.);
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.strong("Objetivo e regras");
                ui.toggle_value(&mut e.edit_pipeline_goal, "Objetivo reutilizável");
                ui.toggle_value(&mut e.edit_rules, "Regras e critérios");
            });
            if e.edit_pipeline_goal || e.edit_rules {
                ui.separator();
            }
            if e.edit_rules {
                ui.push_id("team-global-rules", |ui| {
                    review::rules(ui, &mut e.template, &mut e.fields)
                });
            }
            if e.edit_pipeline_goal {
                e.fields.edit(
                    ui,
                    "Objetivo reutilizável da equipe",
                    &mut e.template.pipeline_goal,
                    "Ex. Documentar {{componente}}",
                    2,
                    MAX_TEXT,
                );
                ui.weak("Use {{nome}} para um parâmetro desta execução ou deixe vazio para definir o objetivo ao preparar.");
            }
        });
        if save {
            match e.save(&mut self.state.teams) {
                Ok(()) => {
                    self.dirty = true;
                    self.notice = Some("Equipe salva neste computador.".into());
                }
                Err(error) => e.error = Some(error),
            }
        }
        ui.add_space(8.);
        let Some(parent) = parent.filter(|_| meta.is_some_and(|m| m.team_chat.is_none())) else {
            ui.horizontal_wrapped(|ui| {
                if style::primary(ui, "Preparar fluxo", self.scan.is_none()).clicked() {
                    self.setup_room(e, false);
                }
                ui.weak("Escolha uma conversa com ou sem projeto para executar o fluxo.");
            });
            return;
        };
        let title = RichText::new(format!("Objetivo comum · {}", meta.unwrap().name)).strong();
        if e.template.pipeline_goal.trim().is_empty() {
            e.fields.edit(
                ui,
                title,
                &mut e.goal,
                "Descreva o resultado esperado para a equipe",
                2,
                MAX_TEXT,
            );
        } else if e.template.skill_path.is_some()
            && matches!(
                e.template.pipeline_goal.as_str(),
                "{{tarefa}}" | "{{objetivo}}"
            )
        {
            let name = e.template.pipeline_goal.trim_matches(['{', '}']);
            e.fields.edit(
                ui,
                title,
                e.parameters.entry(name.into()).or_default(),
                if name == "tarefa" {
                    "URL ou ID da tarefa, critérios e referências autorizadas"
                } else {
                    "Descreva o objetivo desta execução"
                },
                2,
                MAX_TEXT,
            );
        } else {
            ui.label(title);
            ui.label(&e.template.pipeline_goal);
            match e.template.pipeline_parameters() {
                Ok(names) => {
                    for name in names {
                        ui.push_id(("pipeline-parameter", name), |ui| {
                            e.fields.edit(
                                ui,
                                name,
                                e.parameters.entry(name.into()).or_default(),
                                "Valor nesta execução",
                                1,
                                MAX_TEXT,
                            );
                        });
                    }
                }
                Err(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            }
        }
        if style::primary(
            ui,
            "Revisar execução",
            self.scan.is_none() && !e.fields.pending(),
        )
        .clicked()
        {
            match e
                .template
                .resolve_goal(&e.goal, &e.parameters)
                .and_then(|goal| self.prepare_team(parent, &e.template, &goal))
            {
                Ok(launch) => {
                    e.review = Some(launch);
                    e.error = None;
                    e.share = false;
                }
                Err(error) => e.error = Some(error),
            }
        }
    }

    fn team_review(&mut self, ui: &mut Ui, parent: u64, e: &mut Editor) {
        let launch = e.review.as_mut().unwrap();
        if review::options(
            ui,
            launch,
            &self.state.projects[self.state.current],
            None,
            &self.memory,
            &mut e.fields,
        ) {
            self.teams
                .efficiency
                .open_limits(self.state.team_limits, &launch.team.steps, None);
        }
        let quota_status = self
            .check_profiles(launch)
            .and_then(|()| launch.check_machines(&self.state.projects[self.state.current]));
        if let Err(reason) = &quota_status {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        }
        launch
            .parallel
            .show(ui, &launch.team, &launch.folder, &self.store.root);
        let team = &launch.team;
        ui.label(&launch.goal);
        ui.add(egui::Label::new(RichText::new(launch.folder.display()).monospace()).wrap());
        launch.execution_notice(ui);
        if let Some(path) = &team.skill_path {
            ui.label(egui::RichText::new(format!("Origem · {}", path.display())).weak());
            if team.runs_skill() {
                ui.label("A CLI abre a skill na máquina da etapa e segue o modo do pedido. Acompanhe scripts e subagentes pela conversa da etapa.");
            } else {
                ui.label("Confira as instruções e permissões de cada perfil. Importar o texto não ativa hooks nem restrições de ferramentas da skill.");
            }
        }
        for (i, (step, agent)) in team.steps.iter().zip(&launch.profiles).enumerate() {
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("{}  {}", i + 1, step.role));
                    if !step.requires_approval || !step.after.is_empty() {
                        ui.weak(dependencies(&step.after));
                    }
                    if step.requires_verdict {
                        ui.strong("Exige parecer");
                    }
                    if step.requires_approval {
                        ui.weak("Exige liberação para iniciar");
                    }
                });
                ui.label(executor(step, agent));
                if step.omit_dependency_results {
                    ui.weak("Sem respostas das dependências, mesmo com compartilhamento.");
                }
                if step.instruction.len() > 800 {
                    egui::CollapsingHeader::new(format!(
                        "Ler instrução completa · {} caracteres",
                        step.instruction.chars().count()
                    ))
                    .id_salt(("review-instruction", i))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(215.)
                            .show(ui, |ui| {
                                ui.add(egui::Label::new(&step.instruction).wrap().selectable(true));
                            });
                    });
                } else {
                    ui.label(&step.instruction);
                }
            });
        }
        if team.steps.iter().any(|s| !s.after.is_empty()) {
            ui.checkbox(
                &mut e.share,
                "Compartilhar respostas entre etapas dependentes",
            );
            ui.weak("Inclui até 3 KiB da resposta de cada dependência direta no pedido seguinte, mesmo entre perfis distintos.");
        }
        let trust = launch.needs_folder_trust(self);
        if trust {
            ui.label(claude_trust::DESCRIPTION);
            launch.explain_trust(ui, self);
        }
        let (start, back) = ui
            .horizontal_wrapped(|ui| {
                let label = if trust {
                    "Confiar e iniciar equipe"
                } else {
                    "Iniciar equipe"
                };
                (
                    style::primary(
                        ui,
                        label,
                        self.scan.is_none()
                            && !e.fields.pending()
                            && quota_status.is_ok()
                            && launch.parallel.ready().is_ok(),
                    )
                    .clicked(),
                    ui.add_enabled(
                        !launch.parallel.creating(),
                        egui::Button::new("Voltar e editar"),
                    )
                    .clicked(),
                )
            })
            .inner;
        if back {
            e.review = None;
            e.error = None;
            return;
        }
        if !start {
            return;
        }
        match self.prepare_team(parent, team, &launch.goal) {
            Ok(checked)
                if checked.profiles == launch.profiles && checked.folder == launch.folder => {}
            Err(error) => {
                e.error = Some(error);
                return;
            }
            Ok(_) => {
                e.error = Some("A pasta ou os perfis mudaram. Volte e revise a equipe.".into());
                return;
            }
        }
        if let Err(error) = self.check_profiles(launch) {
            e.error = Some(error);
            return;
        }
        let run = match launch.receipt(parent, e.share) {
            Ok(run) => run,
            Err(error) => {
                e.error = Some(error);
                return;
            }
        };
        if trust {
            self.claude_trusted.extend(launch.claude_folders().cloned());
        }
        let p = &mut self.state.projects[self.state.current];
        p.sessions.get_mut(&parent).unwrap().finished = false;
        crate::team::history::replace(&mut p.team_run, &mut p.team_history, run);
        let mut launch = e.review.take().unwrap();
        launch.review = Default::default();
        self.teams.live.insert(parent, launch);
        e.parameters.clear();
        e.relaunch = None;
        e.show_run = true;
        e.library = false;
        e.workspace.reset_selection();
        e.tab = rooms::Tab::Flow;
        e.focus_step = None;
        e.error = None;
        self.dirty = true;
        ui.ctx().request_repaint();
    }
}
