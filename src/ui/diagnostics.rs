mod report;
mod sessions;

use super::{App, Page, style};
use crate::{
    agents::{Agent, Catalog},
    chat::Adapter,
    workspace::Project,
};
use eframe::egui::{self, RichText, Ui};

const PAGE_SIZE: usize = 20;

#[derive(Default)]
pub(super) struct Diagnostics {
    section: Section,
    availability: Option<Availability>,
    cli_search: String,
    session_state: Option<sessions::State>,
    project: Option<usize>,
    persistent_only: bool,
    visible_rows: usize,
    report_copied: bool,
}

#[derive(Default, PartialEq, Eq)]
enum Section {
    #[default]
    Cli,
    Sessions,
    Guidance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Availability {
    Ready,
    Missing,
    Invalid,
    ProbeFailed,
}

impl Availability {
    const ALL: [Self; 4] = [Self::Ready, Self::Missing, Self::Invalid, Self::ProbeFailed];

    fn of(agent: &Agent) -> Self {
        match (agent.ready, agent.exe.is_some(), agent.target.is_some()) {
            (true, _, _) => Self::Ready,
            (false, false, _) => Self::Missing,
            (false, true, false) => Self::Invalid,
            (false, true, true) => Self::ProbeFailed,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Ready => "Disponíveis",
            Self::Missing => "Não encontradas",
            Self::Invalid => "Executável inválido",
            Self::ProbeFailed => "Falha na verificação",
        }
    }

    fn badge(self) -> &'static str {
        match self {
            Self::Ready => "Disponível",
            Self::Missing => "Não encontrada",
            Self::Invalid | Self::ProbeFailed => self.label(),
        }
    }

    fn guidance(self) -> Option<&'static str> {
        match self {
            Self::Ready => None,
            Self::Missing => {
                Some("Confira o PATH recebido pelo Clodagy ou cadastre o executável em Agentes.")
            }
            Self::Invalid => Some(
                "Confira se o arquivo existe, se o link aponta para a instalação e se há permissão de execução.",
            ),
            Self::ProbeFailed => Some(
                "Confira a instalação e os pré-requisitos da CLI antes de verificar novamente.",
            ),
        }
    }
}

enum Action {
    Agents,
    Terminals,
    Task {
        project: usize,
        task: u64,
        run: Option<u64>,
    },
}

impl App {
    pub(super) fn diagnostics_page(&mut self, ui: &mut Ui) {
        let scanning = self.scan.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Central de diagnóstico").font(style::title_font(22.)));
            if !scanning && !self.catalog.agents.is_empty() {
                let count = self.catalog.agents.iter().filter(|a| a.ready).count();
                ui.colored_label(
                    style::accent(!ui.visuals().dark_mode),
                    format!(
                        "{count} de {} perfis disponíveis",
                        self.catalog.agents.len()
                    ),
                );
            }
        });
        ui.weak("Verifique os perfis locais e acompanhe as sessões. O relatório copia apenas contagens e estados.");
        let mut copy = false;
        ui.horizontal_wrapped(|ui| {
            let refresh_label = if scanning {
                "Verificando…"
            } else {
                "Verificar novamente"
            };
            if scanning {
                ui.spinner();
            }
            if ui
                .add_enabled(!scanning, egui::Button::new(refresh_label))
                .on_hover_text("Atualiza perfis, capacidade local e inventário tmux.")
                .clicked()
            {
                self.diagnostics.report_copied = false;
                self.refresh(ui.ctx());
            }
            copy = ui
                .button("Copiar relatório")
                .on_hover_text("Copia apenas contagens e estados do inventário completo.")
                .clicked();
            if self.diagnostics.report_copied || copy {
                ui.weak("Relatório copiado");
            }
        });
        let rows = if copy || self.diagnostics.section == Section::Sessions {
            sessions::collect(
                &self.state.projects,
                &self.chats,
                &self.sessions,
                &self.persistence,
            )
        } else {
            Vec::new()
        };
        if copy {
            ui.ctx().copy_text(report::build(
                &self.catalog,
                &rows,
                self.scan.is_some(),
                self.persistence.available(),
            ));
            self.diagnostics.report_copied = true;
        }

        let d = &mut self.diagnostics;
        ui.add_space(5.);
        ui.horizontal_wrapped(|ui| {
            for (section, label) in [
                (Section::Cli, "CLIs e perfis"),
                (Section::Sessions, "Sessões"),
                (Section::Guidance, "Orientações"),
            ] {
                if ui.selectable_label(d.section == section, label).clicked() {
                    d.section = section;
                    d.visible_rows = 0;
                }
            }
        });
        ui.separator();

        let action = match self.diagnostics.section {
            Section::Cli => cli_list(ui, &self.catalog, &mut self.diagnostics, scanning),
            Section::Sessions => session_list(
                ui,
                &self.state.projects,
                &rows,
                &mut self.diagnostics,
                self.persistence.available(),
                scanning,
            ),
            Section::Guidance => guidance(ui),
        };
        match action {
            Some(Action::Agents) => {
                self.page = Page::Agents;
                self.compact_nav = false;
            }
            Some(Action::Terminals) => self.open_terminals(ui.ctx()),
            Some(Action::Task { project, task, run }) => {
                self.open_from_diagnostics(project, task, run)
            }
            None => {}
        }
    }
}

fn cli_list(
    ui: &mut Ui,
    catalog: &Catalog,
    filters: &mut Diagnostics,
    scanning: bool,
) -> Option<Action> {
    let mut agents_clicked = false;
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        let search = ui.add(
            egui::TextEdit::singleline(&mut filters.cli_search)
                .desired_width(220_f32.min(ui.available_width()))
                .hint_text("Buscar CLI, perfil ou caminho"),
        );
        search.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::TextEdit,
                true,
                "Buscar CLI, perfil ou caminho",
            )
        });
        changed |= search.changed();
        changed |= filter(
            ui,
            "diagnostics-cli-state",
            &mut filters.availability,
            "Toda disponibilidade",
            &Availability::ALL,
            Availability::label,
        );
        agents_clicked = ui.button("Abrir Agentes").clicked();
    });
    if changed {
        filters.visible_rows = 0;
    }
    if scanning {
        if catalog.agents.is_empty() {
            ui.weak("Verificando instalações locais…");
            return agents_clicked.then_some(Action::Agents);
        }
        ui.weak("Exibindo o resultado da verificação anterior.");
    }

    let query = filters.cli_search.trim().to_lowercase();
    let agents: Vec<_> = catalog
        .agents
        .iter()
        .filter(|agent| {
            filters
                .availability
                .is_none_or(|state| state == Availability::of(agent))
                && (query.is_empty()
                    || [&agent.name, agent.profile_label()]
                        .iter()
                        .any(|value| value.to_lowercase().contains(&query))
                    || agent
                        .exe
                        .as_ref()
                        .is_some_and(|path| path.to_string_lossy().to_lowercase().contains(&query)))
        })
        .collect();

    list_count(
        ui,
        agents.len(),
        "perfis exibidos",
        "Nenhum perfil corresponde aos filtros.",
    );
    ui.add_space(5.);
    let visible = &agents[..agents.len().min(filters.visible_rows.max(PAGE_SIZE))];
    if ui.available_width() >= 900. {
        for pair in visible.chunks(2) {
            ui.columns(2, |columns| {
                for (ui, agent) in columns.iter_mut().zip(pair) {
                    profile_details(ui, agent, true);
                }
            });
        }
    } else {
        for agent in visible {
            profile_details(ui, agent, false);
        }
    }
    show_more(ui, filters, agents.len());
    agents_clicked.then_some(Action::Agents)
}

fn profile_details(ui: &mut Ui, agent: &Agent, paired: bool) {
    let state = Availability::of(agent);
    let light = !ui.visuals().dark_mode;
    let color = match state {
        Availability::Ready => style::accent(light),
        Availability::Missing => style::muted(light),
        Availability::Invalid | Availability::ProbeFailed => ui.visuals().warn_fg_color,
    };
    let support = if !agent.ready {
        "Suporte local não confirmado"
    } else if Adapter::for_agent(agent).is_some() {
        "Conversa e terminal"
    } else {
        "Somente terminal"
    };
    card(ui, |ui| {
        // Balance short rows while allowing long paths and explanations to wrap.
        if paired {
            ui.set_min_height(120.);
        }
        ui.horizontal_wrapped(|ui| {
            style::cli_icon(ui, &agent.family, &agent.name);
            ui.label(RichText::new(agent.caption()).font(style::title_font(17.)));
            ui.colored_label(color, state.badge());
        });
        ui.horizontal_wrapped(|ui| {
            ui.weak(support);
            if let Some(version) = &agent.version {
                ui.weak("·");
                ui.add(egui::Label::new(version).wrap());
            }
        });
        if let Some(path) = &agent.exe {
            ui.add(
                egui::Label::new(RichText::new(path.display().to_string()).monospace())
                    .wrap()
                    .selectable(true),
            );
        }
        ui.add_space(3.);
        ui.add(egui::Label::new(&agent.diagnostic).wrap());
        if let Some(guidance) = state.guidance() {
            ui.weak(guidance);
        }
    });
}

fn session_list(
    ui: &mut Ui,
    projects: &[Project],
    rows: &[sessions::Record<'_>],
    filters: &mut Diagnostics,
    tmux_available: bool,
    scanning: bool,
) -> Option<Action> {
    let mut action = None;
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        let previous = filters.project;
        style::project_filter(
            ui,
            "diagnostics-project",
            158.,
            projects,
            &mut filters.project,
        );
        changed |= previous != filters.project;
        changed |= filter(
            ui,
            "diagnostics-session-state",
            &mut filters.session_state,
            "Todos os estados",
            &sessions::State::ALL,
            sessions::State::label,
        );
        changed |= ui
            .checkbox(&mut filters.persistent_only, "Somente persistentes")
            .changed();
    });
    if changed {
        filters.visible_rows = 0;
    }
    ui.horizontal_wrapped(|ui| {
        ui.weak(if scanning {
            "Verificando disponibilidade do tmux…"
        } else if tmux_available {
            "tmux disponível"
        } else {
            "tmux indisponível para terminais persistentes"
        });
        if ui.button("Abrir terminais persistentes").clicked() {
            action = Some(Action::Terminals);
        }
    });
    let rows: Vec<_> = rows
        .iter()
        .filter(|row| {
            filters.project.is_none_or(|project| row.project == project)
                && filters.session_state.is_none_or(|state| row.state == state)
                && (!filters.persistent_only || matches!(row.kind, sessions::Kind::Persistent))
        })
        .collect();
    list_count(
        ui,
        rows.len(),
        "sessões exibidas",
        "Nenhuma sessão corresponde aos filtros.",
    );
    for row in rows.iter().take(filters.visible_rows.max(PAGE_SIZE)) {
        ui.push_id((row.task, row.run, row.kind.label()), |ui| {
            card(ui, |ui| {
                ui.strong(row.name);
                ui.horizontal_wrapped(|ui| {
                    ui.weak(format!(
                        "{} · {} · {}",
                        projects[row.project].name(),
                        row.kind.label(),
                        row.profile
                    ));
                });
                let color = match row.state {
                    sessions::State::Failed => ui.visuals().error_fg_color,
                    sessions::State::Interrupted | sessions::State::Unknown => {
                        ui.visuals().warn_fg_color
                    }
                    _ => ui.visuals().text_color(),
                };
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(color, row.detail);
                    if let Some(code) = row.exit_code {
                        ui.weak(format!("Código de saída {code}"));
                    }
                    if row.native_saved {
                        ui.weak("Sessão nativa registrada");
                    }
                });
                if ui
                    .button(if matches!(row.kind, sessions::Kind::Persistent) {
                        "Ver terminais persistentes"
                    } else {
                        "Abrir tarefa"
                    })
                    .clicked()
                {
                    action = Some(match row.kind {
                        sessions::Kind::Persistent => Action::Terminals,
                        kind => Action::Task {
                            project: row.project,
                            task: row.task,
                            run: matches!(kind, sessions::Kind::Terminal).then_some(row.run),
                        },
                    });
                }
            });
        });
    }
    show_more(ui, filters, rows.len());
    action
}

fn guidance(ui: &mut Ui) -> Option<Action> {
    let mut action = None;
    card(ui, |ui| {
        style::section_title(ui, style::Icon::Agents, "CLI ausente ou indisponível");
        ui.label("Confirme o caminho da instalação, as permissões e o destino de links simbólicos. Após um ajuste no PATH, reinicie o Clodagy pelo ambiente que recebeu a alteração.");
        if ui.button("Abrir Agentes").clicked() {
            action = Some(Action::Agents);
        }
    });
    card(ui, |ui| {
        style::section_title(
            ui,
            style::Icon::Workspace,
            "CLI disponível apenas no terminal",
        );
        ui.label("O chat depende de um protocolo reconhecido nesta versão. Perfis cadastrados manualmente têm a permissão do executável verificada sem iniciar a CLI. Para autenticação ou limites, use os comandos e as instruções da própria ferramenta.");
    });
    card(ui, |ui| {
        style::section_title(ui, style::Icon::Alert, "Conversa interrompida ou com falha");
        ui.label("Abra a tarefa e confira o último estado da pasta e da conversa. Retome por lá quando decidir continuar.");
    });
    card(ui, |ui| {
        ui.strong("Terminal persistente desconectado");
        ui.label("Verifique novamente e consulte os terminais persistentes. Se a sessão estiver em execução no tmux, use Conectar nessa página.");
        if ui.button("Abrir terminais persistentes").clicked() {
            action = Some(Action::Terminals);
        }
    });
    action
}

fn filter<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    selected: &mut Option<T>,
    all: &'static str,
    choices: &[T],
    label: impl Fn(T) -> &'static str,
) -> bool {
    let previous = *selected;
    egui::ComboBox::from_id_salt(id)
        .selected_text(selected.map_or(all, &label))
        .width(158.)
        .show_ui(ui, |ui| {
            ui.selectable_value(selected, None, all);
            for &choice in choices {
                ui.selectable_value(selected, Some(choice), label(choice));
            }
        });
    previous != *selected
}

fn list_count(ui: &mut Ui, count: usize, description: &str, empty: &str) {
    if count == 0 {
        ui.weak(empty);
    } else {
        ui.weak(format!("{count} {description}"));
    }
}

fn show_more(ui: &mut Ui, filters: &mut Diagnostics, count: usize) {
    let visible = filters.visible_rows.max(PAGE_SIZE);
    if count > visible && ui.button("Mostrar mais").clicked() {
        filters.visible_rows = visible + PAGE_SIZE;
    }
}

fn card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    style::settings_card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        body(ui);
    });
    ui.add_space(3.);
}
