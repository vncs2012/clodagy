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

enum CatalogAction<'a> {
    Edit(&'a str),
    Remove(&'a str),
}

impl App {
    pub(super) fn agents_page(&mut self, ui: &mut egui::Ui) {
        style::settings_column(ui, |ui| {
            let width = ui.available_width();
            if width < 610. {
                page_title(ui);
                ui.add_space(5.);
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
            ui.add_space(7.);
            self.agent_filters
                .show(ui, ready, self.catalog.agents.len());
            ui.add_space(4.);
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
    }

    pub(super) fn registration_form(&mut self, ui: &mut egui::Ui, form: &mut Registration) -> bool {
        ui.weak("Informe o caminho de uma CLI já instalada.");
        ui.add_space(4.);
        field(ui, "Nome da ferramenta", "Minha ferramenta", &mut form.name);
        field(
            ui,
            "Executável instalado",
            "/caminho/para/agente",
            &mut form.path,
        );
        field(
            ui,
            "Argumentos opcionais · lista JSON",
            r#"["--profile", "trabalho local"]"#,
            &mut form.args,
        );

        if let Some(error) = form.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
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
                let args = if form.args.trim().is_empty() {
                    Ok(vec![])
                } else {
                    serde_json::from_str::<Vec<String>>(&form.args)
                };
                let path = expanded(Path::new(form.path.trim()));
                form.error = match args {
                    Err(_) => Some("Use uma lista JSON de textos, um item por argumento."),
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
                        self.refresh(ui.ctx());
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
        ui.heading("Agentes locais");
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
            (width - 365.).min(380.)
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

    let light = !ui.visuals().dark_mode;
    let mut action = None;
    for group in groups {
        let first = group[0];
        ui.push_id(&first.family, |ui| {
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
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
                            &catalog.path,
                            scanning,
                        ) {
                            action = Some(request);
                        }
                    });
                }
            });
            ui.add_space(2.);
        });
    }
    ui.small(
        "A disponibilidade se refere à CLI local. Cada ferramenta administra o próprio login.",
    );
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
                    .small()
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
                ui.horizontal_wrapped(|ui| {
                    edit = ui.button("Editar cadastro").clicked();
                    remove = ui.button("Remover cadastro").clicked();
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
