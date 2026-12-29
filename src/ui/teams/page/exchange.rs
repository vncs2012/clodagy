use super::*;
use crate::team::exchange::{Package, local_profiles};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Mode {
    Export,
    Import,
}

pub(super) struct Panel {
    mode: Mode,
    directory: PathBuf,
    export: Result<Package, String>,
    export_path: String,
    import_path: String,
    imported: Option<Package>,
    mapping: Vec<String>,
    confirmed: bool,
    error: Option<String>,
}

pub(super) enum Action {
    Stay,
    Back,
    Exported,
    Import,
}

impl Panel {
    pub(super) fn new(dir: PathBuf, template: &Template, catalog: &Catalog) -> Self {
        let export_path = dir
            .join("equipe.clodagy.json")
            .to_string_lossy()
            .into_owned();
        Self {
            mode: Mode::Export,
            directory: dir,
            export: Package::new(template, catalog),
            export_path,
            import_path: String::new(),
            imported: None,
            mapping: Vec::new(),
            confirmed: false,
            error: None,
        }
    }

    pub(super) fn mode(&self) -> Mode {
        self.mode
    }

    pub(super) fn show(&mut self, ui: &mut Ui, catalog: &Catalog) -> Action {
        let mut back = false;
        let mode = self.mode;
        ui.horizontal_wrapped(|ui| {
            ui.weak("Equipes");
            ui.weak("/");
            ui.strong("Compartilhar equipe");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                back = ui
                    .add(style::secondary("Voltar"))
                    .on_hover_text("Voltar ao editor · Esc")
                    .clicked();
            });
        });
        if back {
            return Action::Back;
        }
        ui.add_space(7.);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mode, Mode::Export, "Exportar JSON");
            ui.selectable_value(&mut self.mode, Mode::Import, "Importar JSON");
        });
        if mode != self.mode {
            self.error = None;
        }
        ui.add_space(10.);
        match self.mode {
            Mode::Export => self.export_ui(ui),
            Mode::Import => self.import_ui(ui, catalog),
        }
    }

    fn export_ui(&mut self, ui: &mut Ui) -> Action {
        let package = match &self.export {
            Ok(package) => package,
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                ui.weak("Volte ao editor para revisar a equipe ou importe um arquivo JSON.");
                return Action::Stay;
            }
        };
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            style::section_title(ui, style::Icon::Alert, "Antes de compartilhar");
            ui.label("Confira se as instruções e os demais textos incluem credenciais, caminhos locais ou informações privadas.");
            ui.weak("O JSON leva a equipe em edição. Configurações dos perfis, vínculo com a skill, histórico e permissões de execução ficam neste computador.");
        });
        preview(ui, package);
        ui.add_space(8.);
        style::section_title(ui, style::Icon::Folder, "Salvar arquivo JSON em");
        path_field(
            ui,
            "exchange-export-path",
            &mut self.export_path,
            "ex. ~/Downloads/equipe.clodagy.json",
        );
        ui.checkbox(
            &mut self.confirmed,
            "Revisei o conteúdo que será compartilhado.",
        );
        if style::primary(
            ui,
            "Gravar arquivo",
            self.confirmed && !self.export_path.trim().is_empty(),
        )
        .clicked()
        {
            match package.write(&resolve_path(&self.directory, &self.export_path)) {
                Ok(()) => return Action::Exported,
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        Action::Stay
    }

    fn import_ui(&mut self, ui: &mut Ui, catalog: &Catalog) -> Action {
        style::section_title(ui, style::Icon::Folder, "Arquivo de equipe");
        ui.weak("Abra um JSON local para conferir as etapas e escolher os perfis antes de salvar uma cópia.");
        let response = path_field(
            ui,
            "exchange-import-path",
            &mut self.import_path,
            "ex. ~/Downloads/equipe.clodagy.json",
        );
        if response.changed() {
            self.imported = None;
            self.mapping.clear();
            self.error = None;
        }
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let open = ui
            .add_enabled(
                !self.import_path.trim().is_empty(),
                style::secondary("Ler arquivo"),
            )
            .clicked();
        if (enter || open) && !self.import_path.trim().is_empty() {
            self.imported = None;
            self.mapping.clear();
            self.error = None;
            match Package::read(&resolve_path(&self.directory, &self.import_path)) {
                Ok(package) => {
                    self.mapping = package.default_mapping(catalog);
                    self.imported = Some(package);
                }
                Err(error) => self.error = Some(error),
            }
        }

        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let Some(package) = &self.imported else {
            return Action::Stay;
        };
        ui.add_space(10.);
        ui.label("Confira as instruções de quem compartilhou a equipe e associe as etapas aos perfis deste computador.");
        let team = preview(ui, package);
        ui.add_space(8.);
        style::section_title(ui, style::Icon::Agents, "Perfis locais");
        let available: Vec<_> = local_profiles(catalog).collect();
        if available.is_empty() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Configure um perfil Codex, Claude Code ou Antigravity para importar.",
            );
        }
        let mut ready = true;
        for (index, (step, selected)) in team.steps.iter().zip(&mut self.mapping).enumerate() {
            let chosen = available
                .iter()
                .find(|agent| agent.id == *selected)
                .copied();
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} · {}", index + 1, step.role));
                egui::ComboBox::from_id_salt(("exchange-profile", index))
                    .width(230_f32.min(ui.max_rect().width()))
                    .truncate()
                    .selected_text(
                        chosen.map_or_else(|| "Escolher perfil local".into(), Agent::caption),
                    )
                    .show_ui(ui, |ui| {
                        for agent in &available {
                            ui.selectable_value(selected, agent.id.clone(), agent.caption())
                                .on_hover_text(&agent.id);
                        }
                    });
            });
            // Read the current choice after the combo changes.
            let chosen = available.iter().find(|agent| agent.id == *selected);
            if let Some(agent) = chosen {
                if package.uses_other_family(index, agent)
                    && (step.model.is_some() || step.effort.is_some())
                {
                    ui.weak("Esta etapa usará o modelo e o esforço padrão do perfil escolhido.");
                }
            } else {
                ready = false;
                let hint = if package.has_local_match(index, catalog) {
                    "Confirme se o perfil com o mesmo nome corresponde à configuração esperada."
                } else {
                    "Escolha um perfil local para substituir o perfil de origem."
                };
                ui.colored_label(ui.visuals().warn_fg_color, hint);
            }
        }
        ui.add_space(8.);
        ui.weak("A cópia ganha um número se o nome já existir. Salvar a cópia não inicia o fluxo.");
        if style::primary(ui, "Salvar cópia local", ready).clicked() {
            return Action::Import;
        }
        Action::Stay
    }

    pub(super) fn export_path(&self) -> PathBuf {
        resolve_path(&self.directory, &self.export_path)
    }

    pub(super) fn save_copy(
        &mut self,
        catalog: &Catalog,
        teams: &mut Vec<Template>,
    ) -> Option<usize> {
        let package = self.imported.as_ref()?;
        match package.apply(&self.mapping, catalog, teams) {
            Ok(index) => Some(index),
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }
}

fn resolve_path(directory: &Path, value: &str) -> PathBuf {
    let path = crate::agents::expanded(Path::new(value.trim()));
    directory.join(path)
}

fn path_field(ui: &mut Ui, id: &'static str, value: &mut String, hint: &str) -> egui::Response {
    ui.add(
        TextEdit::singleline(value)
            .id_salt(id)
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(9, 7))
            .char_limit(4096)
            .hint_text(hint),
    )
}

fn preview(ui: &mut Ui, package: &Package) -> Template {
    let team = package.preview();
    ui.add_space(10.);
    style::section_title(ui, style::Icon::Team, &team.name);
    ui.horizontal_wrapped(|ui| {
        ui.weak(format!("{} etapas", team.steps.len()));
        ui.weak(if team.diagram.is_empty() {
            "Diagrama automático"
        } else {
            "Posições do diagrama incluídas"
        });
        if let Ok(names) = team.pipeline_parameters()
            && !names.is_empty()
        {
            ui.weak(format!("Parâmetros · {}", names.join(", ")));
        }
    });
    egui::CollapsingHeader::new("Objetivo, regras e critérios").show(ui, |ui| {
        for (title, value) in [
            ("Objetivo reutilizável", &team.pipeline_goal),
            ("Regras", &team.constraints),
            ("Critérios", &team.criteria),
        ] {
            if !value.trim().is_empty() {
                ui.strong(title);
                ui.add(egui::Label::new(value).wrap().selectable(true));
            }
        }
        if team.pipeline_goal.trim().is_empty()
            && team.constraints.trim().is_empty()
            && team.criteria.trim().is_empty()
        {
            ui.weak("Nenhum objetivo reutilizável, regra ou critério definido.");
        }
    });
    for (index, step) in team.steps.iter().enumerate() {
        egui::CollapsingHeader::new(format!("{} · {}", index + 1, step.role))
            .id_salt(("portable-step", index))
            .show(ui, |ui| {
                ui.label(package.source_label(index));
                if let Some(model) = &step.model {
                    ui.label(format!("Modelo · {}", model.id));
                }
                if let Some(effort) = &step.effort {
                    ui.label(format!("Esforço · {effort}"));
                }
                if !step.after.is_empty() {
                    let dependencies = step
                        .after
                        .iter()
                        .map(|i| format!("{} · {}", i + 1, team.steps[*i].role))
                        .collect::<Vec<_>>()
                        .join(", ");
                    ui.label(format!("Depende de {dependencies}"));
                }
                if step.requires_approval {
                    ui.label("Requer liberação manual");
                }
                if step.requires_verdict {
                    ui.label("Requer parecer");
                }
                if step.omit_dependency_results {
                    ui.label("Oculta o resultado de dependências");
                }
                ui.add(egui::Label::new(&step.instruction).wrap().selectable(true));
            });
    }
    team
}
