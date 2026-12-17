//! Productivity and usage from local workspace records.
mod economy;

use super::{App, style};
use crate::{
    chat::meter::{Ledger, Total},
    workspace::Project,
};
use eframe::egui::{self, RichText, Ui};
use std::{
    collections::BTreeMap,
    fmt::Write,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub(super) struct Reports {
    view: View,
    period: Period,
    project: Option<usize>,
    grouping: Grouping,
    economy_grouping: economy::Grouping,
}

#[derive(Default, PartialEq, Eq)]
enum View {
    #[default]
    Productivity,
    Economy,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Period {
    Week,
    Month,
    #[default]
    All,
}

impl Period {
    const fn days(self) -> Option<u64> {
        match self {
            Self::Week => Some(7),
            Self::Month => Some(30),
            Self::All => None,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Week => "Últimos 7 dias",
            Self::Month => "Últimos 30 dias",
            Self::All => "Todo o histórico",
        }
    }

    fn contains(self, now_ms: u64, time_ms: Option<u64>) -> bool {
        self.days().is_none_or(|days| {
            time_ms.is_some_and(|time| {
                (now_ms.saturating_sub(days * 86_400_000)..=now_ms).contains(&time)
            })
        })
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Grouping {
    #[default]
    Project,
    Agent,
}

#[derive(Default)]
struct Stats {
    tasks: usize,
    finished: usize,
    messages: usize,
    turns: usize,
    usage: Total,
}

impl Stats {
    fn productivity(&mut self, finished: bool, messages: usize) {
        self.tasks += 1;
        self.finished += usize::from(finished);
        self.messages += messages;
    }

    fn measure(&mut self, turns: usize, usage: Total) {
        self.turns += turns;
        self.usage.add(usage);
    }
}

#[derive(Default)]
struct Coverage {
    undated_messages: usize,
    undated_turns: usize,
    deleted_messages: usize,
    older_turns: u64,
    terminal_tasks: usize,
    without_usage: usize,
}

#[derive(Default)]
struct Report<'a> {
    total: Stats,
    projects: BTreeMap<usize, Stats>,
    agents: BTreeMap<&'a str, Stats>,
    coverage: Coverage,
}

fn message_time(sent_at: Option<i64>) -> Option<u64> {
    u64::try_from(sent_at?).ok()?.checked_mul(1_000)
}

impl<'a> Report<'a> {
    fn collect(
        projects: &'a [Project],
        selection: Option<usize>,
        period: Period,
        now_ms: u64,
    ) -> Self {
        let mut report = Self::default();
        for (index, project) in projects.iter().enumerate() {
            if selection.is_some_and(|selected| selected != index) {
                continue;
            }
            for (&id, task) in &project.sessions {
                let (profile, messages, metered) = if let Some(history) = &task.chat {
                    report.coverage.deleted_messages += history.discarded;
                    report.coverage.undated_messages += history
                        .messages
                        .iter()
                        .filter(|message| message_time(message.sent_at).is_none())
                        .count();
                    if !has_measurements(&history.meter) {
                        report.coverage.without_usage += 1;
                    }
                    let messages = history
                        .messages
                        .iter()
                        .filter(|message| period.contains(now_ms, message_time(message.sent_at)))
                        .count();
                    let metered =
                        report.measure(index, &history.caption, &history.meter, period, now_ms);
                    (history.caption.as_str(), messages, metered)
                } else {
                    report.coverage.terminal_tasks += 1;
                    (task.active_run(id).1.tool.as_str(), 0, false)
                };
                if period == Period::All || messages > 0 || metered {
                    report.total.productivity(task.finished, messages);
                    report
                        .projects
                        .entry(index)
                        .or_default()
                        .productivity(task.finished, messages);
                    report
                        .agents
                        .entry(profile)
                        .or_default()
                        .productivity(task.finished, messages);
                }
            }
        }
        report
    }

    fn measure(
        &mut self,
        project: usize,
        profile: &'a str,
        ledger: &'a Ledger,
        period: Period,
        now_ms: u64,
    ) -> bool {
        if !has_measurements(ledger) {
            return false;
        }
        self.coverage.older_turns = self.coverage.older_turns.saturating_add(
            ledger
                .turns
                .front()
                .map_or(0, |turn| turn.number.saturating_sub(1)),
        );
        let mut usage = Total::default();
        let mut turns = 0;
        for turn in &ledger.turns {
            let time = (turn.time != 0).then_some(turn.time);
            self.coverage.undated_turns += usize::from(time.is_none());
            if !period.contains(now_ms, time) {
                continue;
            }
            turns += 1;
            let agent = self.agents.entry(&turn.agent).or_default();
            if period == Period::All {
                agent.turns += 1;
            } else {
                agent.measure(1, turn.total);
                usage.add(turn.total);
            }
        }
        if period == Period::All {
            // The cumulative counters preserve older turns and undated CLI quotes.
            usage = ledger.total;
            if ledger.agents.is_empty() {
                self.agents.entry(profile).or_default().measure(0, usage);
            }
            for (agent, total) in &ledger.agents {
                self.agents.entry(agent).or_default().measure(0, *total);
            }
        } else if turns == 0 {
            return false;
        }
        self.total.measure(turns, usage);
        self.projects
            .entry(project)
            .or_default()
            .measure(turns, usage);
        turns > 0
    }
}

fn has_measurements(ledger: &Ledger) -> bool {
    !ledger.turns.is_empty() || ledger.total != Total::default()
}

impl App {
    pub(super) fn reports_page(&mut self, ui: &mut Ui) {
        let projects = &self.state.projects;
        let filters = &mut self.reports;
        filters.controls(ui, projects);
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64);
        if filters.view == View::Economy {
            if economy::show(
                ui,
                projects,
                filters.project,
                filters.period,
                now_ms,
                &mut filters.economy_grouping,
            ) {
                self.notice = Some("Relatório CSV copiado.".into());
            }
            return;
        }
        let report = Report::collect(projects, filters.project, filters.period, now_ms);
        ui.add_space(9.);
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Resumo").font(style::title_font(17.)));
            metrics(ui, &report.total);
        });
        ui.add_space(9.);
        let mut grouping = |ui: &mut Ui| {
            ui.selectable_value(&mut filters.grouping, Grouping::Project, "Por projeto");
            ui.selectable_value(&mut filters.grouping, Grouping::Agent, "Por agente");
        };
        let export = |ui: &mut Ui| {
            ui.add_enabled(!report.projects.is_empty(), style::secondary("Copiar CSV"))
                .on_hover_text("Copia os totais do período e do agrupamento selecionados")
                .clicked()
        };
        let copy = if ui.available_width() >= 315. {
            ui.horizontal_wrapped(|ui| {
                grouping(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), export)
                    .inner
            })
            .inner
        } else {
            ui.horizontal_wrapped(grouping);
            export(ui)
        };
        let rows = report.rows(projects, filters.grouping);
        if copy {
            ui.ctx().copy_text(csv(
                &rows,
                filters.period,
                filters.grouping,
                &report.coverage,
            ));
            self.notice = Some("Relatório CSV copiado.".into());
        }
        if rows.is_empty() {
            ui.weak("Nenhum registro de atividade no período selecionado.");
        } else {
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let wide = ui.available_width() >= 790.;
                if wide {
                    let group = if filters.grouping == Grouping::Agent {
                        "Agente"
                    } else {
                        "Projeto"
                    };
                    table_row(ui, group, None);
                }
                for (index, (name, stats)) in rows.iter().enumerate() {
                    if index > 0 || wide {
                        ui.separator();
                    }
                    if wide {
                        table_row(ui, name, Some(stats));
                    } else {
                        ui.add(
                            egui::Label::new(RichText::new(name).font(style::title_font(15.)))
                                .truncate(),
                        )
                        .on_hover_text(name);
                        metrics(ui, stats);
                    }
                }
            });
        }
        ui.add_space(5.);
        egui::CollapsingHeader::new("Cobertura dos dados")
            .default_open(true)
            .show(ui, |ui| coverage(ui, &report.coverage, filters.period));
    }
}

impl Report<'_> {
    fn rows(&self, projects: &[Project], grouping: Grouping) -> Vec<(String, &Stats)> {
        let mut rows = match grouping {
            Grouping::Project => {
                let project_rows = self
                    .projects
                    .iter()
                    .map(|(&i, stats)| (i, projects[i].name(), stats))
                    .collect::<Vec<_>>();
                let mut names = BTreeMap::<&str, usize>::new();
                for (_, name, _) in &project_rows {
                    *names.entry(name).or_default() += 1;
                }
                project_rows
                    .iter()
                    .map(|(i, name, stats)| {
                        let title = if names[name.as_str()] > 1 {
                            format!("{name} (projeto {})", i + 1)
                        } else {
                            name.clone()
                        };
                        (title, *stats)
                    })
                    .collect::<Vec<_>>()
            }
            Grouping::Agent => self
                .agents
                .iter()
                .map(|(&agent, stats)| {
                    let name = if agent.is_empty() {
                        "Agente sem nome"
                    } else {
                        agent
                    };
                    (name.to_owned(), stats)
                })
                .collect(),
        };
        rows.sort_by(|(a, _), (b, _)| a.cmp(b));
        rows
    }
}

impl Reports {
    fn views(&mut self, ui: &mut Ui) {
        ui.selectable_value(&mut self.view, View::Productivity, "Produtividade e uso");
        ui.selectable_value(&mut self.view, View::Economy, "Economia das equipes");
    }

    fn controls(&mut self, ui: &mut Ui, projects: &[Project]) {
        if self.project.is_some_and(|index| index >= projects.len()) {
            self.project = None;
        }
        let available = ui.available_width();
        let stack = available < 300.;
        let inline = available >= 680.;
        if !inline {
            ui.horizontal_wrapped(|ui| self.views(ui));
        }
        let mut controls = |ui: &mut Ui| {
            ui.spacing_mut().interact_size.y = 29.;
            egui::ComboBox::from_id_salt("reports-period")
                .width(available.min(152.))
                .truncate()
                .selected_text(self.period.label())
                .show_ui(ui, |ui| {
                    for period in [Period::Week, Period::Month, Period::All] {
                        ui.selectable_value(&mut self.period, period, period.label());
                    }
                })
                .response
                .on_hover_text("Período do relatório");
            let width = if stack {
                available.min(200.)
            } else {
                (ui.available_width() - 20.).clamp(120., 200.)
            };
            style::project_filter(ui, "reports-project", width, projects, &mut self.project)
                .on_hover_text("Filtrar o relatório por projeto");
            if inline {
                ui.add_space(10.);
                self.views(ui);
            }
        };
        if stack {
            ui.vertical(&mut controls);
        } else {
            ui.horizontal(controls);
        }
    }
}

fn table_row(ui: &mut Ui, name: &str, stats: Option<&Stats>) {
    use super::conversation::meter::{number, value};
    let mut cells = [
        "Tarefas",
        "Finalizadas",
        "Mensagens",
        "Turnos",
        "Tokens",
        "Custo est.",
    ]
    .map(String::from);
    if let Some(s) = stats {
        cells = [
            s.tasks.to_string(),
            s.finished.to_string(),
            s.messages.to_string(),
            s.turns.to_string(),
            s.usage
                .tokens
                .map_or_else(|| "—".into(), |t| number(t.total())),
            s.usage
                .usd_micros
                .map_or_else(|| "—".into(), |v| format!("US$ {}", value(v))),
        ];
    }
    ui.horizontal(|ui| {
        let widths = [67., 85., 91., 62., 112., 116.];
        let left =
            ui.available_width() - widths.iter().sum::<f32>() - 6. * ui.spacing().item_spacing.x;
        let height = if stats.is_none() { 24. } else { 32. };
        let label = |text: &str| {
            if stats.is_some() {
                RichText::new(text)
            } else {
                RichText::new(text).size(13.).weak()
            }
        };
        ui.allocate_ui_with_layout(
            egui::vec2(left, height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(left);
                ui.add(egui::Label::new(label(name)).truncate())
                    .on_hover_text(name);
            },
        );
        for (i, (cell, w)) in cells.iter().zip(widths).enumerate() {
            let mut text = label(cell);
            if i == 4 && stats.is_some_and(|s| s.usage.tokens.is_some()) {
                text = text.color(style::accent(!ui.visuals().dark_mode));
            }
            ui.allocate_ui_with_layout(
                egui::vec2(w, height),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.set_width(w);
                    ui.add(egui::Label::new(text).truncate())
                        .on_hover_text(cell);
                },
            );
        }
    });
    if let Some(stats) = stats {
        extra_usage(ui, stats.usage);
    }
}

fn metrics(ui: &mut Ui, stats: &Stats) {
    use super::conversation::meter::{number, value};
    let usage = stats.usage;
    let tokens = usage
        .tokens
        .map_or_else(|| "—".into(), |tokens| number(tokens.total()));
    let cost = usage
        .usd_micros
        .map_or_else(|| "—".into(), |m| format!("US$ {}", value(m)));
    let fields = [
        ("Tarefas", stats.tasks.to_string()),
        ("Finalizadas", stats.finished.to_string()),
        ("Mensagens", stats.messages.to_string()),
        ("Turnos", stats.turns.to_string()),
        ("Tokens", tokens),
        ("Custo estimado", cost),
    ];
    let columns = if ui.available_width() >= 790. {
        6
    } else if ui.available_width() >= 365. {
        3
    } else if ui.available_width() >= 210. {
        2
    } else {
        1
    };
    for row in fields.chunks(columns) {
        ui.columns(columns, |cols| {
            for (col, (label, text)) in cols.iter_mut().zip(row) {
                col.spacing_mut().item_spacing.y = 3.;
                col.label(RichText::new(*label).size(13.).weak());
                col.add(
                    egui::Label::new(
                        RichText::new(text).font(style::title_font(if columns == 6 {
                            21.
                        } else {
                            16.
                        })),
                    )
                    .truncate(),
                )
                .on_hover_text(text);
            }
        });
    }
    extra_usage(ui, usage);
}

fn extra_usage(ui: &mut Ui, usage: Total) {
    use super::conversation::meter::value;
    let mut details = Vec::new();
    if usage.searches > 0 {
        details.push(format!("Buscas web · {}", usage.searches));
    }
    if let Some(m) = usage.api_equivalent_micros {
        details.push(format!("Equivalente na API · US$ {}", value(m)));
    }
    if let Some(m) = usage.credit_micros {
        details.push(format!("Créditos estimados · {}", value(m)));
    }
    if usage.subscription {
        details.push("Inclui uso por assinatura".into());
    }
    if usage.partial {
        details.push("Uso parcial".into());
    }
    if !details.is_empty() {
        ui.weak(details.join("    "));
    }
}

fn coverage(ui: &mut Ui, data: &Coverage, period: Period) {
    ui.weak("O traço indica ausência de medição. Só entra no relatório o consumo informado pela CLI. Valores em dólares são estimativas ou referências da API. O valor faturado não está disponível.");
    ui.weak("As contagens de produtividade usam as mensagens salvas e o estado atual das tarefas. Cada conversa ou subtarefa é contada uma vez.");
    ui.weak("Na visão por agente, tarefas e mensagens ficam com o perfil da conversa. O uso de subagentes aparece quando a CLI fornece medição separada.");
    if period != Period::All {
        ui.weak("O período inclui tarefas com mensagens salvas ou medições datadas no intervalo. Cotações acumuladas sem data só entram no histórico completo.");
    } else {
        ui.weak(
            "O consumo acumulado inclui medições anteriores aos 100 turnos retidos por conversa.",
        );
    }
    for (count, label) in [
        (data.undated_messages as u64, "mensagens sem data"),
        (data.undated_turns as u64, "turnos medidos sem data"),
        (
            data.deleted_messages as u64,
            "mensagens fora do histórico retido",
        ),
        (data.older_turns, "turnos medidos fora do histórico retido"),
        (
            data.terminal_tasks as u64,
            "tarefas de terminal sem medição de conversa",
        ),
        (data.without_usage as u64, "conversas sem medição de uso"),
    ] {
        if count > 0 {
            ui.weak(format!("{label} · {count}"));
        }
    }
}

fn csv_label(text: &str) -> String {
    let needs_prefix = text.starts_with(['\t', '\r', '\n'])
        || text
            .trim_start()
            .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠']);
    format!(
        "\"{}{}\"",
        if needs_prefix { "'" } else { "" },
        text.replace('"', "\"\"")
    )
}

fn csv(
    rows: &[(String, &Stats)],
    period: Period,
    grouping: Grouping,
    coverage: &Coverage,
) -> String {
    let mut out = String::from(
        "periodo,agrupamento,grupo,tarefas,finalizadas_estado_atual,mensagens_salvas,turnos_medidos_retidos,tokens_entrada,tokens_cache_leitura,tokens_cache_gravacao,tokens_saida,buscas_web_registradas,custo_estimado_usd_micros,equivalente_api_usd_micros,creditos_estimados_micros,inclui_uso_por_assinatura,medicao_parcial_indicada,escopo_mensagens_sem_data,escopo_turnos_sem_data,escopo_mensagens_fora_do_historico,escopo_turnos_fora_do_historico,escopo_tarefas_de_terminal,escopo_conversas_sem_medicao\r\n",
    );
    let group = match grouping {
        Grouping::Project => "projeto",
        Grouping::Agent => "agente",
    };
    let number = |value: Option<u64>| value.map_or_else(String::new, |value| value.to_string());
    for (name, row) in rows {
        let usage = row.usage;
        let tokens = usage.tokens;
        let _ = write!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\r\n",
            csv_label(period.label()),
            group,
            csv_label(name),
            row.tasks,
            row.finished,
            row.messages,
            row.turns,
            number(tokens.map(|value| value.input)),
            number(tokens.map(|value| value.cache_read)),
            number(tokens.map(|value| value.cache_write)),
            number(tokens.map(|value| value.output)),
            number((usage.searches > 0).then_some(usage.searches)),
            number(usage.usd_micros),
            number(usage.api_equivalent_micros),
            number(usage.credit_micros),
            usage.subscription,
            usage.partial,
            coverage.undated_messages,
            coverage.undated_turns,
            coverage.deleted_messages,
            coverage.older_turns,
            coverage.terminal_tasks,
            coverage.without_usage,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chat::{
            History, Message,
            meter::{Tokens, Update},
        },
        workspace::{AgentRun, Meta},
    };

    const NOW: u64 = 1_800_000_000_000;

    fn record(ledger: &mut Ledger, key: u64, agent: Option<&str>, time: u64, total: Total) {
        ledger.record(
            Update::Turn {
                key: key.to_string(),
                agent: agent.map(str::to_owned),
                total,
            },
            "Codex CLI",
            "prompt privado",
        );
        ledger.turns.back_mut().unwrap().time = time;
    }

    fn conversation() -> Meta {
        let mut task = Meta::new(
            "título privado".into(),
            AgentRun {
                agent: "codex".into(),
                tool: "Codex CLI".into(),
            },
        );
        task.chat = Some(History {
            agent: "codex".into(),
            caption: "Codex CLI".into(),
            ..History::default()
        });
        task
    }

    #[test]
    fn periods_use_distinct_message_and_meter_clocks_and_keep_unknown_costs_empty() {
        let cutoff = NOW - 7 * 86_400_000;
        let mut task = conversation();
        task.finished = true;
        let history = task.chat.as_mut().unwrap();
        history.messages = [
            Some((cutoff / 1_000) as i64),
            Some((cutoff / 1_000 - 1) as i64),
            None,
        ]
        .into_iter()
        .map(|sent_at| Message {
            author: "Você".into(),
            text: "mensagem privada".into(),
            attachments: vec![],
            sent_at,
            reply_duration_ms: None,
            handoff: false,
        })
        .collect();
        record(
            &mut history.meter,
            1,
            None,
            cutoff - 1,
            Total {
                usd_micros: Some(700),
                ..Total::default()
            },
        );
        record(
            &mut history.meter,
            2,
            Some("Revisor"),
            cutoff,
            Total {
                tokens: Some(Tokens {
                    input: 12,
                    ..Tokens::default()
                }),
                credit_micros: Some(85),
                ..Total::default()
            },
        );
        record(
            &mut history.meter,
            3,
            None,
            0,
            Total {
                api_equivalent_micros: Some(300),
                subscription: true,
                ..Total::default()
            },
        );
        let mut projects = [
            Project::new("/private/app".into()),
            Project::new("/private/another".into()),
        ];
        projects[0].sessions.insert(1, task.clone());
        projects[1].sessions.insert(2, task);
        let report = Report::collect(&projects, Some(0), Period::Week, NOW);
        assert_eq!(report.total.tasks, 1);
        assert_eq!(report.total.finished, 1);
        assert_eq!(report.total.messages, 1);
        assert_eq!(report.total.turns, 1);
        assert_eq!(report.total.usage.tokens.unwrap().total(), 12);
        assert_eq!(report.total.usage.usd_micros, None);
        assert_eq!(report.total.usage.api_equivalent_micros, None);
        assert_eq!(report.total.usage.credit_micros, Some(85));
        assert_eq!(report.coverage.undated_messages, 1);
        assert_eq!(report.coverage.undated_turns, 1);
        assert_eq!(report.agents["Codex CLI"].tasks, 1);
        assert_eq!(report.agents["Revisor"].usage.credit_micros, Some(85));
        let export = csv(
            &report.rows(&projects, Grouping::Project),
            Period::Week,
            Grouping::Project,
            &report.coverage,
        );
        for private in [
            "mensagem privada",
            "prompt privado",
            "título privado",
            "/private/",
        ] {
            assert!(!export.contains(private));
        }
    }

    #[test]
    fn lifetime_uses_totals_once_but_filtered_usage_only_reads_retained_turns() {
        let mut task = conversation();
        let history = task.chat.as_mut().unwrap();
        history.discarded = 34;
        for key in 1..=104 {
            record(
                &mut history.meter,
                key,
                None,
                NOW - 1,
                Total {
                    tokens: Some(Tokens {
                        output: 1,
                        ..Tokens::default()
                    }),
                    ..Total::default()
                },
            );
        }
        history.meter.record(
            Update::Quote {
                usd: None,
                credits: Some(23),
            },
            "Codex CLI",
            "",
        );
        let mut project = Project::new("/workspace".into());
        project.sessions.insert(1, task);
        let projects = [project];
        let all = Report::collect(&projects, None, Period::All, NOW);
        assert_eq!(all.total.turns, 100);
        assert_eq!(all.total.usage.tokens.unwrap().output, 104);
        assert_eq!(all.agents["Codex CLI"].usage.tokens.unwrap().output, 104);
        assert_eq!(all.total.usage.credit_micros, Some(23));
        assert_eq!(all.coverage.older_turns, 4);
        assert_eq!(all.coverage.deleted_messages, 34);
        let recent = Report::collect(&projects, None, Period::Month, NOW);
        assert_eq!(recent.total.turns, 100);
        assert_eq!(recent.total.usage.tokens.unwrap().output, 100);
        assert_eq!(recent.total.usage.credit_micros, None);
    }

    #[test]
    fn csv_quotes_names_neutralizes_formulas_and_distinguishes_zero_from_missing() {
        let stats = Stats {
            usage: Total {
                usd_micros: Some(0),
                ..Total::default()
            },
            ..Stats::default()
        };
        let rows = [(String::from("  =2+3,\"x\""), &stats)];
        let csv = csv(&rows, Period::All, Grouping::Agent, &Coverage::default());
        assert!(csv.contains("\"'  =2+3,\"\"x\"\"\""));
        assert!(csv.ends_with(",0,0,0,0,,,,,,0,,,false,false,0,0,0,0,0,0\r\n"));
        assert_eq!(csv_label("Nome normal"), "\"Nome normal\"");
    }
}
