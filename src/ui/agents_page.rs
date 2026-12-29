use super::{App, Dialog, style, usage::Usage};
use crate::agents::{Agent, Catalog, Manual, expanded};
use eframe::egui::{self, Align, Color32, RichText, vec2};
use std::{collections::HashMap, path::Path};

#[derive(Default)]
pub(super) struct Filters {
    query: String,
    availability: Availability,
}

#[derive(Default, PartialEq, Eq)]
enum Availability {
    #[default]
    All,
    Ready,
    Unavailable,
}

impl Availability {
    fn matches(&self, ready: bool) -> bool {
        match self {
            Self::All => true,
            Self::Ready => ready,
            Self::Unavailable => !ready,
        }
    }
}

#[derive(Default)]
pub(super) struct Registration {
    id: Option<String>,
    name: String,
    path: String,
    args: String,
    error: Option<&'static str>,
}

impl Registration {
    pub fn title(&self) -> &'static str {
        if self.id.is_some() {
            "Editar CLI local"
        } else {
            "Cadastrar CLI local"
        }
    }
}

fn parse_arguments(value: &str) -> Result<Vec<String>, &'static str> {
    if value.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str::<Vec<String>>(value)
        .map_err(|_| "Use uma lista JSON de textos, um item por argumento.")
}

fn catalog_columns(width: f32) -> usize {
    if width >= 980. { 2 } else { 1 }
}

enum CatalogAction<'a> {
    Edit(&'a str),
    Remove(&'a str),
}

impl App {
    pub(super) fn agents_page(&mut self, ui: &mut egui::Ui) {
        style::page_column(ui, 1320., |ui| {
            let width = ui.available_width();
            style::eyebrow(ui, "CONFIGURAÇÃO DE AGENTES");
            if width < 920. {
                page_title(ui);
                ui.add_space(9.);
                ui.horizontal_wrapped(|ui| self.catalog_toolbar(ui));
            } else {
                ui.horizontal(|ui| {
                    page_title(ui);
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        self.catalog_toolbar(ui);
                    });
                });
            }
            let ready = self.catalog.agents.iter().filter(|a| a.ready).count();
            let manual = self
                .catalog
                .agents
                .iter()
                .filter(|agent| self.state.manual.iter().any(|entry| entry.id == agent.id))
                .count();
            ui.add_space(8.);
            ui.horizontal_wrapped(|ui| {
                ui.small(format!(
                    "{} ferramentas · {ready} disponíveis · {manual} cadastros locais",
                    self.catalog.agents.len()
                ));
                if self.scan.is_some() {
                    ui.spinner();
                    ui.small("Verificação em andamento");
                }
            });
            ui.add_space(8.);
            self.agent_filters
                .show(ui, ready, self.catalog.agents.len());
            ui.add_space(9.);
            let mut action = None;
            egui::ScrollArea::vertical()
                .id_salt("local-agent-list")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    action = catalog_list(
                        ui,
                        &self.catalog,
                        &self.state.manual,
                        &self.agent_filters,
                        &mut self.profile_usage,
                        self.scan.is_some(),
                    );
                    ui.add_space(12.);
                });
            match action {
                Some(CatalogAction::Edit(id)) => {
                    if let Some(entry) = self.state.manual.iter().find(|m| m.id == id) {
                        self.dialog = Some(Dialog::RegisterCli(Registration {
                            id: Some(entry.id.clone()),
                            name: entry.name.clone(),
                            path: entry.exe.display().to_string(),
                            args: serde_json::to_string(&entry.args).unwrap(),
                            error: None,
                        }));
                    }
                }
                Some(CatalogAction::Remove(id)) => {
                    self.state.manual.retain(|m| m.id != id);
                    self.dirty = true;
                    self.refresh(ui.ctx());
                }
                None => {}
            }
        });
    }

    fn catalog_toolbar(&mut self, ui: &mut egui::Ui) {
        let scanning = self.scan.is_some();
        if style::primary(ui, "+  Cadastrar CLI", true).clicked() {
            self.dialog = Some(Dialog::RegisterCli(Registration::default()));
        }
        let label = if scanning {
            "Verificando…"
        } else {
            "Verificar novamente"
        };
        if ui
            .add_enabled(
                !scanning,
                egui::Button::new(label)
                    .min_size(vec2(0., 34.))
                    .corner_radius(7),
            )
            .clicked()
        {
            self.refresh(ui.ctx());
        }
        if ui
            .add(egui::Button::new("Diagnósticos").min_size(vec2(0., 34.)))
            .on_hover_text("Verificar instalações, perfis, sessões e orientações")
            .clicked()
        {
            self.open_diagnostics();
        }
    }

    pub(super) fn registration_form(&mut self, ui: &mut egui::Ui, form: &mut Registration) -> bool {
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical()
            .id_salt("local-cli-registration")
            .max_height((ctx.screen_rect().height() - 220.).clamp(155., 500.))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.weak("Cadastre uma CLI instalada para que ela apareça na seleção de agentes.");
                ui.add_space(8.);
                style::eyebrow(ui, "IDENTIFICAÇÃO");
                ui.add_space(4.);
                field(ui, "Nome da ferramenta", "Minha ferramenta", &mut form.name);
                ui.add_space(8.);
                style::eyebrow(ui, "EXECUÇÃO LOCAL");
                ui.add_space(4.);
                field(
                    ui,
                    "Caminho do executável",
                    "/usr/local/bin/minha-ferramenta",
                    &mut form.path,
                );
                ui.small("Aceita caminho absoluto ou um caminho iniciado por `~/`.");
                ui.add_space(6.);
                ui.label("Argumentos opcionais · lista JSON");
                ui.add(
                    egui::TextEdit::multiline(&mut form.args)
                        .desired_width(f32::INFINITY)
                        .desired_rows(2)
                        .margin(egui::Margin::symmetric(9, 7))
                        .hint_text(r#"["--profile", "trabalho local"]"#),
                );
                ui.small("Deixe vazio se a CLI não precisar de argumentos adicionais.");
                if let Some(error) = form.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            });

        let mut saved = false;
        let mut cancel = false;
        style::dialog_actions(ui, |ui| {
            if style::primary(
                ui,
                "Salvar cadastro",
                !form.name.trim().is_empty() && !form.path.trim().is_empty(),
            )
            .clicked()
            {
                let args = parse_arguments(&form.args);
                let path = expanded(Path::new(form.path.trim()));
                form.error = match args {
                    Err(error) => Some(error),
                    Ok(_) if !path.is_absolute() => Some("Use o caminho absoluto do executável."),
                    Ok(args) => {
                        let id = form
                            .id
                            .clone()
                            .unwrap_or_else(|| format!("local-{}", self.state.id()));
                        self.state.manual.retain(|m| m.id != id);
                        self.state.manual.push(Manual {
                            id: id.clone(),
                            name: form.name.trim().to_owned(),
                            exe: path,
                            args,
                        });
                        self.state.selected_agent = id;
                        self.agent_filters = Filters::default();
                        self.dirty = true;
                        self.refresh(&ctx);
                        saved = true;
                        None
                    }
                };
            }
            cancel = ui.add(style::secondary("Cancelar")).clicked();
        });
        saved || cancel
    }
}

fn page_title(ui: &mut egui::Ui) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.;
        ui.label(RichText::new("Agentes locais").font(style::title_font(25.)));
        ui.weak("Instalações, perfis e limites de uso.");
    });
}

fn field(ui: &mut egui::Ui, title: &str, placeholder: &str, value: &mut String) {
    ui.label(title);
    ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(9, 7))
            .hint_text(placeholder),
    );
}

impl Filters {
    fn show(&mut self, ui: &mut egui::Ui, ready: usize, total: usize) {
        let width = ui.available_width();
        let search_width = if width < 690. {
            width
        } else {
            (width - 375.).min(440.)
        };
        ui.horizontal_wrapped(|ui| {
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .desired_width((search_width - 20.).max(80.))
                    .margin(egui::Margin::symmetric(9, 6))
                    .hint_text("Buscar agente ou perfil"),
            );
            search.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::TextEdit,
                    true,
                    "Buscar agente ou perfil",
                )
            });
            if search.has_focus()
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.query.clear();
                search.surrender_focus();
            }
            for (label, filter) in [
                (format!("Todos {total}"), Availability::All),
                (format!("Disponíveis {ready}"), Availability::Ready),
                (
                    format!("Indisponíveis {}", total - ready),
                    Availability::Unavailable,
                ),
            ] {
                if ui
                    .add(
                        egui::Button::new(label)
                            .selected(self.availability == filter)
                            .min_size(vec2(0., 31.))
                            .corner_radius(7),
                    )
                    .clicked()
                {
                    self.availability = filter;
                }
            }
            if !self.query.trim().is_empty() || self.availability != Availability::All {
                if ui
                    .add(egui::Button::new("Limpar filtros").min_size(vec2(0., 31.)))
                    .clicked()
                {
                    self.query.clear();
                    self.availability = Availability::All;
                }
            }
        });
    }

    fn matches(&self, agent: &Agent, query: &str) -> bool {
        self.availability.matches(agent.ready)
            && (query.is_empty()
                || [&agent.name, &agent.id, &agent.family]
                    .into_iter()
                    .any(|s| s.to_lowercase().contains(query))
                || agent
                    .profile
                    .as_ref()
                    .is_some_and(|name| name.to_lowercase().contains(query))
                || agent
                    .exe
                    .as_ref()
                    .is_some_and(|path| path.to_string_lossy().to_lowercase().contains(query)))
    }
}

fn catalog_list<'a>(
    ui: &mut egui::Ui,
    catalog: &'a Catalog,
    manual: &[Manual],
    filters: &Filters,
    usage: &mut HashMap<String, Usage>,
    scanning: bool,
) -> Option<CatalogAction<'a>> {
    let mut groups = Vec::<Vec<&Agent>>::new();
    let query = filters.query.trim().to_lowercase();
    for agent in catalog
        .agents
        .iter()
        .filter(|agent| filters.matches(agent, &query))
    {
        if let Some(group) = groups
            .iter_mut()
            .find(|group| group[0].family == agent.family)
        {
            group.push(agent);
        } else {
            groups.push(vec![agent]);
        }
    }
    if groups.is_empty() {
        ui.add_space(14.);
        ui.weak(if scanning && catalog.agents.is_empty() {
            "Verificando instalações locais…"
        } else {
            "Nenhum perfil corresponde à busca."
        });
        return None;
    }

    let mut action = None;
    let width = ui.available_width();
    let columns = catalog_columns(width);
    let card_width = if columns == 2 {
        (width - 12.) / 2.
    } else {
        width
    };
    for row in groups.chunks(columns) {
        let row_profiles = row.iter().map(Vec::len).max().unwrap_or_default();
        let profile_height = if card_width < 565. { 66. } else { 44. };
        let row_height = 54. + row_profiles as f32 * profile_height;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.;
            for group in row {
                ui.allocate_ui_with_layout(
                    vec2(card_width, 0.),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(card_width);
                        if let Some(request) = family_card(
                            ui,
                            group,
                            manual,
                            usage,
                            &catalog.path,
                            scanning,
                            row_height,
                        ) {
                            action = Some(request);
                        }
                    },
                );
            }
        });
        ui.add_space(10.);
    }
    ui.small(
        "A disponibilidade se refere à CLI local. Cada ferramenta administra o próprio login.",
    );
    action
}

fn family_card<'a>(
    ui: &mut egui::Ui,
    group: &[&'a Agent],
    manual: &[Manual],
    usage: &mut HashMap<String, Usage>,
    path: &std::ffi::OsStr,
    scanning: bool,
    row_height: f32,
) -> Option<CatalogAction<'a>> {
    let first = group[0];
    let light = !ui.visuals().dark_mode;
    let mut action = None;
    ui.push_id(&first.family, |ui| {
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height((row_height - 20.).max(80.));
            ui.horizontal(|ui| {
                let (icon, _) = ui.allocate_exact_size(vec2(32., 32.), egui::Sense::hover());
                style::family_icon(ui.painter(), icon, &first.family, light);
                ui.add(
                    egui::Label::new(RichText::new(&first.name).font(style::title_font(18.)))
                        .truncate(),
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let count = group.len();
                    ui.small(if count == 1 {
                        "1 perfil".into()
                    } else {
                        format!("{count} perfis")
                    });
                });
            });
            for agent in group {
                ui.separator();
                ui.push_id(&agent.id, |ui| {
                    if let Some(request) = profile(
                        ui,
                        agent,
                        manual.iter().any(|item| item.id == agent.id),
                        usage,
                        path,
                        scanning,
                    ) {
                        action = Some(request);
                    }
                });
            }
        });
    });
    action
}

fn profile<'a>(
    ui: &mut egui::Ui,
    agent: &'a Agent,
    manual: bool,
    usages: &mut HashMap<String, Usage>,
    path: &std::ffi::OsStr,
    scanning: bool,
) -> Option<CatalogAction<'a>> {
    let key = ui.make_persistent_id("installation-details");
    let mut detail = ui.data(|d| d.get_temp::<bool>(key).unwrap_or(false));
    let light = !ui.visuals().dark_mode;
    let usage = Usage::supported(agent).then(|| usages.entry(agent.id.clone()).or_default());
    let actions = |ui: &mut egui::Ui, detail: &mut bool, usage: Option<&mut Usage>| {
        if let Some(usage) = usage {
            usage.toggle_button(ui, agent, path, scanning);
        }
        if ui
            .add(
                egui::Button::new(if *detail {
                    "Ocultar detalhes"
                } else {
                    "Detalhes"
                })
                .selected(*detail)
                .min_size(vec2(0., 31.))
                .corner_radius(7),
            )
            .clicked()
        {
            *detail = !*detail;
            ui.data_mut(|d| d.insert_temp(key, *detail));
        }
    };
    let label = |ui: &mut egui::Ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.add(
                egui::Label::new(RichText::new(agent.profile_label()).size(14.).strong())
                    .truncate(),
            )
            .on_hover_text(agent.caption());
            let capability = if manual {
                "Cadastro manual"
            } else if !agent.ready {
                "Instalação local"
            } else if super::Adapter::for_agent(agent).is_some() {
                "Chat e terminal"
            } else {
                "Terminal"
            };
            let version = agent
                .version
                .as_deref()
                .map(|s| format!("{capability}  ·  {s}"));
            ui.add(
                egui::Label::new(
                    RichText::new(version.as_deref().unwrap_or(capability))
                        .size(12.)
                        .color(style::muted(light)),
                )
                .truncate(),
            );
        });
    };

    let compact = ui.available_width() < 565.;
    let mut usage = usage;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if !compact {
                actions(ui, &mut detail, usage.as_deref_mut());
                ui.add_space(7.);
            }
            availability_badge(ui, agent);
            ui.with_layout(egui::Layout::left_to_right(Align::Center), label);
        });
    });
    if compact {
        ui.horizontal_wrapped(|ui| actions(ui, &mut detail, usage.as_deref_mut()));
    }
    let action = if detail {
        installation(ui, agent, manual)
    } else {
        None
    };
    if let Some(usage) = usage {
        usage.inline_details(ui, agent, path, scanning);
    }
    action
}

fn availability_badge(ui: &mut egui::Ui, agent: &Agent) {
    let light = !ui.visuals().dark_mode;
    let (text, ink) = if agent.ready {
        (
            "Disponível",
            if light {
                Color32::from_rgb(31, 108, 75)
            } else {
                Color32::from_rgb(143, 215, 175)
            },
        )
    } else if agent.exe.is_none() {
        ("Não encontrado", style::muted(light))
    } else {
        ("Indisponível", ui.visuals().warn_fg_color)
    };
    egui::Frame::new()
        .fill(ink.gamma_multiply(if light { 0.10 } else { 0.12 }))
        .stroke((1., ink.gamma_multiply(0.25)))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .corner_radius(12)
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(12.).color(ink));
        });
}

fn installation<'a>(
    ui: &mut egui::Ui,
    agent: &'a Agent,
    manual: bool,
) -> Option<CatalogAction<'a>> {
    let light = !ui.visuals().dark_mode;
    let mut edit = false;
    let mut remove = false;
    ui.add_space(3.);
    egui::Frame::new()
        .fill(ui.visuals().panel_fill)
        .stroke((1., style::line(light)))
        .inner_margin(10)
        .corner_radius(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            style::eyebrow(ui, "INSTALAÇÃO E CAPACIDADE");
            if let Some(exe) = &agent.exe {
                path_line(ui, "Executável", exe);
            }
            if let Some(target) = &agent.target
                && Some(target) != agent.exe.as_ref()
            {
                path_line(ui, "Destino do link", target);
            }
            ui.label(
                RichText::new(&agent.diagnostic)
                    .size(13.)
                    .color(if agent.ready {
                        style::muted(light)
                    } else {
                        ui.visuals().warn_fg_color
                    }),
            );
            if agent.ready && !Usage::supported(agent) {
                ui.small("Consulta de limites indisponível para este perfil.");
            }
            if manual {
                ui.separator();
                style::eyebrow(ui, "CADASTRO LOCAL");
                ui.small("Este perfil usa o executável e os argumentos definidos aqui.");
                ui.add_space(3.);
                ui.horizontal_wrapped(|ui| {
                    edit = ui.button("Editar cadastro").clicked();
                    remove = style::destructive(ui, "Remover cadastro").clicked();
                });
            }
        });
    if edit {
        Some(CatalogAction::Edit(&agent.id))
    } else if remove {
        Some(CatalogAction::Remove(&agent.id))
    } else {
        None
    }
}

fn path_line(ui: &mut egui::Ui, label: &str, path: &Path) {
    let text = path.display().to_string();
    ui.strong(label);
    ui.horizontal(|ui| {
        if style::icon_button(ui, style::Icon::Copy, "Copiar caminho", false).clicked() {
            ui.ctx().copy_text(text.clone());
        }
        ui.add(egui::Label::new(RichText::new(&text).monospace().size(12.)).truncate())
            .on_hover_text(text);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(profile: Option<&str>, executable: &str) -> Agent {
        Agent {
            family: "codex".into(),
            profile: profile.map(str::to_owned),
            config_home: None,
            id: "codex-profile".into(),
            name: "Codex CLI".into(),
            exe: Some(executable.into()),
            target: None,
            args: Vec::new(),
            resume: None,
            version: Some("0.1.0".into()),
            diagnostic: String::new(),
            ready: true,
            structured: true,
            claude_subagent_text: false,
            claude_streaming_text: false,
        }
    }

    #[test]
    fn profile_filters_match_name_profile_and_executable_case_insensitively() {
        let mut filters = Filters::default();
        let agent = agent(Some("Revisão local"), "/home/user/.local/bin/codex");

        filters.query = "REVISÃO".into();
        assert!(filters.matches(&agent, &filters.query.to_lowercase()));
        filters.query = "LOCAL/BIN".into();
        assert!(filters.matches(&agent, &filters.query.to_lowercase()));
        filters.availability = Availability::Unavailable;
        assert!(!filters.matches(&agent, ""));
    }

    #[test]
    fn manual_arguments_accept_an_empty_list_and_reject_non_string_lists() {
        assert_eq!(parse_arguments(" ").unwrap(), Vec::<String>::new());
        assert_eq!(
            parse_arguments(r#"["--profile", "trabalho local"]"#).unwrap(),
            vec!["--profile", "trabalho local"]
        );
        assert!(parse_arguments(r#"{"profile":"local"}"#).is_err());
        assert!(parse_arguments(r#"["--profile", 3]"#).is_err());
    }

    #[test]
    fn catalog_uses_two_columns_only_when_the_content_area_can_support_them() {
        assert_eq!(catalog_columns(826.), 1);
        assert_eq!(catalog_columns(979.), 1);
        assert_eq!(catalog_columns(980.), 2);
        assert_eq!(catalog_columns(1320.), 2);
    }
}
