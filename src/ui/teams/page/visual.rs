//! Interactive editor for the same template used by the classic form.
//! Only explicit Save changes the team's persistent copy.
use super::{
    canvas::{self, Action, Canvas},
    *,
};
use crate::team::diagram;
use egui::{
    Key, Modifiers,
    util::undoer::{Settings, Undoer},
};
use std::collections::HashSet;

pub(super) struct Visual {
    pub(super) enabled: bool,
    canvas: Canvas,
    history: Undoer<Template>,
    pub(super) revision: u64,
}

impl Default for Visual {
    fn default() -> Self {
        Self::new(false)
    }
}

impl Visual {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            canvas: Canvas::default(),
            history: Undoer::with_settings(Settings {
                max_undos: 24,
                stable_time: 0.6,
                ..Default::default()
            }),
            revision: 0,
        }
    }

    pub(super) fn toggle(&mut self, ui: &mut Ui) {
        let label = if self.enabled {
            "Formulário"
        } else {
            "Editor visual"
        };
        if ui
            .button(RichText::new(label).color(style::accent(!ui.visuals().dark_mode)))
            .on_hover_text("Alternar a edição desta equipe sem perder o rascunho")
            .clicked()
        {
            self.enabled = !self.enabled;
            self.canvas.cancel();
        }
    }

    pub(super) fn cancel(&mut self) {
        self.canvas.cancel();
    }

    fn remember(&mut self, team: &Template) {
        if self.enabled {
            // Mark discrete canvas gestures immediately, even if two edits
            // happen inside the text editor's coalescing interval.
            self.history.feed_state(0., team);
            self.history.add_undo(team);
        }
    }
}

impl Editor {
    pub(super) fn add_step(&mut self, agent: &str, after: Option<usize>) {
        if self.template.steps.len() >= MAX_STEPS {
            return;
        }
        self.visual.remember(&self.template);
        let index = self.template.steps.len();
        self.template.steps.push(Step {
            agent: agent.to_owned(),
            after: after.into_iter().collect(),
            ..Default::default()
        });
        canvas::append_position(&mut self.template);
        self.edited(index, true);
    }

    pub(super) fn remove_step(&mut self, index: usize) {
        self.visual.remember(&self.template);
        match diagram::remove(&mut self.template, index) {
            Ok(next) => self.edited(next, true),
            Err(message) => self.error = Some(message),
        }
    }

    fn edited(&mut self, selected: usize, fit: bool) {
        self.error = None;
        self.visual.cancel();
        if fit {
            self.visual.canvas.reset_view();
        }
        self.visual.revision += 1;
        self.visual.remember(&self.template);
        self.select_step(selected);
    }

    fn action(&mut self, action: Action) {
        if let Action::Select(i) = action {
            if self.step != i {
                self.select_step(i);
            }
            self.error = None;
            return;
        }
        self.visual.remember(&self.template);
        let result = match action {
            Action::Connect(from, to) => diagram::connect(&mut self.template, from, to),
            Action::Disconnect(from, to) => {
                diagram::disconnect(&mut self.template, from, to).map(|()| to)
            }
            Action::Select(_) => unreachable!(),
        };
        match result {
            Ok(i) => self.edited(i, self.template.diagram.is_empty()),
            Err(message) => {
                self.visual.cancel();
                self.error = Some(message);
            }
        }
    }

    fn undo(&mut self, redo: bool) {
        let change = if redo {
            self.visual.history.redo(&self.template)
        } else {
            self.visual.history.undo(&self.template)
        };
        if let Some(team) = change {
            let name = &self.template.steps[self.step].role;
            let selected = team
                .steps
                .iter()
                .position(|s| &s.role == name)
                .unwrap_or_else(|| self.step.min(team.steps.len() - 1));
            self.template.clone_from(team);
            self.visual.revision += 1;
            self.visual.cancel();
            self.visual.canvas.reset_view();
            self.select_step(selected);
            self.error = None;
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, default_agent: &str) {
        if ui.is_enabled() && !ui.ctx().wants_keyboard_input() {
            let redo = ui.input_mut(|i| {
                i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                    || i.consume_key(Modifiers::COMMAND, Key::Y)
            });
            if redo || ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
                self.undo(redo);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            if ui
                .add_enabled(
                    self.template.steps.len() < MAX_STEPS,
                    egui::Button::new("+ Etapa"),
                )
                .on_hover_text("Adicionar uma etapa independente")
                .on_disabled_hover_text("A equipe já tem oito etapas.")
                .clicked()
            {
                self.add_step(default_agent, None);
            }
            if ui
                .add_enabled(
                    self.visual.history.has_undo(&self.template),
                    egui::Button::new("Desfazer"),
                )
                .on_hover_text("Desfazer edição · Ctrl+Z")
                .clicked()
            {
                self.undo(false);
            }
            if ui
                .add_enabled(
                    self.visual.history.has_redo(&self.template),
                    egui::Button::new("Refazer"),
                )
                .on_hover_text("Refazer edição · Ctrl+Shift+Z")
                .clicked()
            {
                self.undo(true);
            }
            ui.separator();
            if ui
                .button("Organizar")
                .on_hover_text("Redistribuir as etapas pelas dependências")
                .clicked()
            {
                self.visual.remember(&self.template);
                self.template.diagram.clear();
                self.visual.remember(&self.template);
                self.visual.cancel();
                self.visual.canvas.reset_view();
            }
            if ui
                .button("Ajustar")
                .on_hover_text("Enquadrar a equipe sem mover as etapas")
                .clicked()
            {
                self.visual.canvas.reset_view();
            }
            if ui.button("−").on_hover_text("Reduzir").clicked() {
                self.visual.canvas.zoom(1. / 1.2);
            }
            ui.monospace(format!("{:.0}%", self.visual.canvas.scale() * 100.));
            if ui.button("+").on_hover_text("Ampliar").clicked() {
                self.visual.canvas.zoom(1.2);
            }
        });
    }

    fn board(&mut self, ui: &mut Ui, catalog: &Catalog, default_agent: &str, height: f32) {
        self.toolbar(ui, default_agent);
        if ui.input(|i| i.pointer.primary_pressed()) {
            self.visual.remember(&self.template);
        }
        let positions = self.template.diagram.clone();
        if let Some(action) =
            self.visual
                .canvas
                .show(ui, &mut self.template, catalog, self.step, height)
        {
            self.action(action);
        }
        if positions != self.template.diagram {
            self.visual.remember(&self.template);
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        } else {
            ui.weak("Arraste os cartões para mover. Ligue pela saída à direita. Clique na linha para desconectar.");
        }
    }

    fn dependencies(&mut self, ui: &mut Ui) {
        let to = self.step;
        let mut change = None;
        let steps = &self.template.steps;
        let after = &steps[to].after;
        let role = |i: usize| {
            let title = steps[i].role.trim();
            format!(
                "{}  {}",
                i + 1,
                if title.is_empty() {
                    "Nova etapa".into()
                } else {
                    excerpt(title, 22)
                }
            )
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong("Depende de");
            if steps.len() > 1 {
                egui::ComboBox::from_id_salt(("dependencies", to))
                    .selected_text("Editar ligações")
                    .show_ui(ui, |ui| {
                        for i in 0..steps.len() {
                            if i == to {
                                continue;
                            }
                            let mut linked = after.contains(&i);
                            if ui.checkbox(&mut linked, role(i)).changed() {
                                change = Some(if linked {
                                    Action::Connect(i, to)
                                } else {
                                    Action::Disconnect(i, to)
                                });
                                ui.close_menu();
                            }
                        }
                    });
            }
        });
        if after.is_empty() {
            ui.weak("Início independente");
        }
        ui.horizontal_wrapped(|ui| {
            for &from in after {
                if from < steps.len()
                    && ui
                        .small_button(format!("{}  ×", role(from)))
                        .on_hover_text("Desconectar esta etapa")
                        .clicked()
                {
                    change = Some(Action::Disconnect(from, to));
                }
            }
        });
        if let Some(action) = change {
            self.action(action);
        }
    }

    fn inspector(
        &mut self,
        ui: &mut Ui,
        catalog: &Catalog,
        dir: &Path,
        trusted: &mut HashSet<Folder>,
    ) {
        ui.push_id(("agent-inspector", self.visual.revision), |ui| {
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.step_fields(ui, catalog, dir, trusted);
                ui.separator();
                self.dependencies(ui);
            });
        });
    }

    pub(super) fn visual_editor(
        &mut self,
        ui: &mut Ui,
        catalog: &Catalog,
        dir: &Path,
        trusted: &mut HashSet<Folder>,
        default_agent: &str,
        unsaved: bool,
    ) -> bool {
        self.visual
            .history
            .feed_state(ui.input(|i| i.time), &self.template);
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            let width = ui.available_width();
            ui.spacing_mut().interact_size.y = 34.;
            let label = ui.label("Nome da equipe");
            let pending = unsaved && width >= 590.;
            let reserve = if pending { 247. } else { 126. };
            ui.allocate_ui(
                egui::vec2((width - label.rect.width() - reserve).max(135.), 32.),
                |ui| {
                    self.fields.edit(
                        ui,
                        "",
                        &mut self.template.name,
                        "Ex. Entrega de código",
                        1,
                        64,
                    )
                },
            );
            if pending {
                ui.weak("Ainda não salva");
            }
            save = style::primary(ui, "Salvar equipe", !self.fields.pending()).clicked();
        });
        ui.add_space(6.);
        let width = ui.available_width();
        if width >= 905. {
            let height = (ui.ctx().screen_rect().height() - 480.).clamp(340., 495.);
            let side = (width * 0.325).clamp(330., 390.);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.;
                ui.vertical(|ui| {
                    ui.set_width(width - side - 14.);
                    self.board(ui, catalog, default_agent, height);
                });
                ui.vertical(|ui| {
                    ui.set_width(side);
                    self.inspector(ui, catalog, dir, trusted);
                });
            });
        } else {
            self.board(
                ui,
                catalog,
                default_agent,
                (ui.ctx().screen_rect().height() * 0.38).clamp(275., 425.),
            );
            ui.add_space(6.);
            self.inspector(ui, catalog, dir, trusted);
        }
        ui.add_space(5.);
        save
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> Editor {
        let mut editor = Editor::default();
        editor.visual.enabled = true;
        let mut team = starter("codex");
        team.diagram = vec![[10, 100], [310, 20], [310, 180]];
        editor.load(Some(0), team);
        editor
    }

    #[test]
    fn edits_are_local_until_save_and_undo_does_not_rewrite_a_saved_team() {
        let mut e = editor();
        let original = e.template.clone();
        let mut saved = vec![original.clone()];
        e.action(Action::Disconnect(0, 2));
        let parallel = e.template.clone();
        e.action(Action::Connect(2, 0));
        assert_eq!(e.step, 1);
        assert_eq!(e.template.steps[1].role, "Implementação");
        assert_eq!(e.template.diagram[1], [10, 100]);
        assert!(saved[0] == original);
        e.save(&mut saved).unwrap();
        assert!(saved[0] == e.template);
        e.undo(false);
        assert!(e.template == parallel);
        assert!(saved[0] != e.template);
        e.undo(true);
        assert!(e.template == saved[0]);
        e.undo(false);
        e.action(Action::Connect(1, 2));
        assert!(!e.visual.history.has_redo(&e.template));
    }

    #[test]
    fn invalid_gestures_do_not_add_an_undo_or_modify_the_workflow() {
        let mut e = editor();
        let original = e.template.clone();
        e.action(Action::Connect(2, 0));
        assert!(e.error.as_deref().unwrap().contains("ciclo"));
        assert!(!e.visual.history.has_undo(&e.template));
        e.remove_step(0);
        assert!(e.error.is_some());
        assert!(e.template == original);
        assert!(!e.visual.history.has_undo(&e.template));
    }

    #[test]
    fn the_two_editors_share_positions_and_reset_history_on_team_change() {
        let mut e = editor();
        let old = e.template.clone();
        e.visual.enabled = false;
        e.add_step("", Some(2));
        assert_eq!(e.template.steps[3].after, [2]);
        assert_eq!(&e.template.diagram[..3], old.diagram.as_slice());
        e.visual.enabled = true;
        e.remove_step(3);
        assert!(e.template == old);
        assert!(e.visual.history.has_undo(&e.template));
        let next = pipeline_starter("codex");
        e.load(None, next.clone());
        assert!(e.visual.enabled);
        assert!(!e.visual.history.has_undo(&e.template));
        e.undo(false);
        assert!(e.template == next);
    }

    #[test]
    fn automatic_layout_is_optional_and_never_changes_prompts() {
        let old = starter("codex");
        let serialized = serde_json::to_value(&old).unwrap();
        assert!(serialized.get("diagram").is_none());
        let mut team: Template = serde_json::from_value(serialized).unwrap();
        team.diagram = vec![[25, 50], [300, 25], [300, 160]];
        let a = Run::new(1, &old, "Corrigir cadastro", true).unwrap();
        let b = Run::new(1, &team, "Corrigir cadastro", true).unwrap();
        let answers = vec!["teste".to_owned(); 3];
        for i in 0..3 {
            let instruction = &team.steps[i].instruction;
            assert_eq!(
                a.step_prompt(i, instruction, &answers, ""),
                b.step_prompt(i, instruction, &answers, "")
            );
        }
    }
}
