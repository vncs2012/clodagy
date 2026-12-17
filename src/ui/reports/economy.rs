//! Usage snapshots and reuse references from retained team rounds.
use super::{Period, csv_label, message_time, style};
use crate::{
    chat::meter::Total,
    team::{
        Receipt, Run,
        history::{self, Entry, Kind, Reuse},
    },
    ui::conversation::meter::number,
    workspace::Project,
};
use eframe::egui::{self, RichText, Ui};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Grouping {
    #[default]
    Team,
    Agent,
    Role,
}

#[derive(Default)]
struct Stats {
    sent: u64,
    usage: Total,
    measured: u64,
    partial: u64,
    reused: u64,
    estimated: u64,
    partial_estimates: u64,
    reference: Option<u64>,
}

impl Stats {
    fn sent(&mut self, step: &Receipt) {
        self.sent += 1;
        if let Some(usage) = step.usage
            && let Some(tokens) = usage.tokens
        {
            self.usage.add(Total {
                tokens: Some(tokens),
                ..Total::default()
            });
            self.measured += 1;
            self.partial += u64::from(usage.partial);
        }
    }

    fn reused(&mut self, reuse: &Reuse) {
        self.reused += 1;
        if let Some(tokens) = reuse.tokens {
            self.estimated += 1;
            self.partial_estimates += u64::from(reuse.partial);
            self.reference = Some(self.reference.unwrap_or_default().saturating_add(tokens));
        }
    }
}

struct Round<'a> {
    name: &'a str,
    started_at: Option<i64>,
    kind: Kind,
    steps: &'a [Receipt],
    reuse: Option<&'a [Reuse]>,
}

impl<'a> From<&'a Run> for Round<'a> {
    fn from(run: &'a Run) -> Self {
        Self {
            name: &run.name,
            started_at: run.info.started_at,
            kind: run.info.kind,
            steps: &run.steps,
            reuse: run.info.reuse.as_deref(),
        }
    }
}

impl<'a> From<&'a Entry> for Round<'a> {
    fn from(entry: &'a Entry) -> Self {
        Self {
            name: &entry.name,
            started_at: entry.started_at,
            kind: entry.kind,
            steps: &entry.steps,
            reuse: entry.reuse.as_deref(),
        }
    }
}

fn rounds<'a>(run: Option<&'a Run>, history: &'a [Entry]) -> impl Iterator<Item = Round<'a>> {
    run.into_iter()
        .map(Round::from)
        .chain(history.iter().rev().map(Round::from))
}

#[derive(Default)]
struct Team<'a> {
    total: Stats,
    agents: BTreeMap<&'a str, Stats>,
    roles: BTreeMap<&'a str, Stats>,
}

#[derive(Default)]
struct Report<'a> {
    total: Stats,
    teams: BTreeMap<(usize, &'a str), Team<'a>>,
    undated: u64,
    unknown_reuse: u64,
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
            let rooms = project
                .sessions
                .values()
                .filter_map(|meta| meta.team_chat.as_ref());
            let records = rounds(project.team_run.as_ref(), &project.team_history)
                .chain(rooms.flat_map(|room| rounds(room.run.as_ref(), &room.history)));
            let mut seen = HashSet::new();
            for round in records {
                let mut sent = round
                    .steps
                    .iter()
                    .filter_map(|step| step.started_task().map(|task| (task, step)))
                    .peekable();
                if sent.peek().is_none() {
                    continue;
                }
                let time = message_time(round.started_at);
                if !period.contains(now_ms, time) {
                    report.undated += u64::from(time.is_none());
                    continue;
                }
                // Retained legacy receipts can refer to the same conversation.
                let mut sent = sent.filter(|(task, _)| seen.insert(*task)).peekable();
                if sent.peek().is_none() {
                    continue;
                }
                let team = report.teams.entry((index, round.name)).or_default();
                for (_, step) in sent {
                    report.total.sent(step);
                    team.total.sent(step);
                    team.agents.entry(&step.executor).or_default().sent(step);
                    team.roles.entry(&step.role).or_default().sent(step);
                }
                if round.kind == Kind::Round {
                    continue;
                }
                if let Some(reuse) = round.reuse {
                    for reuse in reuse {
                        report.total.reused(reuse);
                        team.total.reused(reuse);
                        team.roles.entry(&reuse.role).or_default().reused(reuse);
                        team.agents
                            .entry(&reuse.executor)
                            .or_default()
                            .reused(reuse);
                    }
                } else {
                    report.unknown_reuse += 1;
                }
            }
        }
        report
    }

    fn rows(&self, projects: &[Project], grouping: Grouping) -> Vec<Row<'_>> {
        let names = projects.iter().map(Project::name).collect::<Vec<_>>();
        let mut counts = BTreeMap::<&str, usize>::new();
        for name in &names {
            *counts.entry(name).or_default() += 1;
        }
        let mut rows = Vec::new();
        for (&(index, team_name), team) in &self.teams {
            let name = &names[index];
            let project = if counts[name.as_str()] > 1 {
                format!("{name} (projeto {})", index + 1)
            } else {
                name.clone()
            };
            let team_name = named(team_name, "Equipe sem nome");
            match grouping {
                Grouping::Team => rows.push(Row {
                    project,
                    team: team_name,
                    agent: None,
                    role: None,
                    stats: &team.total,
                }),
                Grouping::Agent => rows.extend(team.agents.iter().map(|(&agent, stats)| Row {
                    project: project.clone(),
                    team: team_name,
                    agent: Some(named(agent, "Perfil sem nome")),
                    role: None,
                    stats,
                })),
                Grouping::Role => rows.extend(team.roles.iter().map(|(&role, stats)| Row {
                    project: project.clone(),
                    team: team_name,
                    agent: None,
                    role: Some(named(role, "Papel sem nome")),
                    stats,
                })),
            }
        }
        rows
    }
}

fn named<'a>(name: &'a str, fallback: &'static str) -> &'a str {
    if name.trim().is_empty() {
        fallback
    } else {
        name
    }
}

struct Row<'a> {
    project: String,
    team: &'a str,
    agent: Option<&'a str>,
    role: Option<&'a str>,
    stats: &'a Stats,
}

pub(super) fn show(
    ui: &mut Ui,
    projects: &[Project],
    selection: Option<usize>,
    period: Period,
    now_ms: u64,
    grouping: &mut Grouping,
) -> bool {
    let report = Report::collect(projects, selection, period, now_ms);
    ui.add_space(9.);
    style::settings_card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Resumo das equipes").font(style::title_font(17.)));
        metrics(ui, &report.total);
    });
    ui.add_space(9.);
    let mut groups = |ui: &mut Ui| {
        ui.selectable_value(grouping, Grouping::Team, "Por equipe");
        ui.selectable_value(grouping, Grouping::Agent, "Por agente");
        ui.selectable_value(grouping, Grouping::Role, "Por papel");
    };
    let export = |ui: &mut Ui| {
        ui.add_enabled(!report.teams.is_empty(), style::secondary("Copiar CSV"))
            .on_hover_text("Copia os dados do período, projeto e agrupamento selecionados")
            .clicked()
    };
    let copy = if ui.available_width() >= 415. {
        ui.horizontal_wrapped(|ui| {
            groups(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), export)
                .inner
        })
        .inner
    } else {
        ui.horizontal_wrapped(&mut groups);
        export(ui)
    };
    let rows = report.rows(projects, *grouping);
    if copy {
        ui.ctx().copy_text(csv(&rows, period, *grouping, &report));
    }
    if rows.is_empty() {
        ui.weak("Nenhuma equipe com etapas iniciadas no período selecionado.");
    } else {
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (index, row) in rows.iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                let (title, context) = match row.agent.or(row.role) {
                    Some(agent) => (agent, format!("{} · {}", row.team, row.project)),
                    None => (row.team, row.project.clone()),
                };
                ui.label(RichText::new(title).font(style::title_font(15.)));
                ui.weak(context);
                metrics(ui, row.stats);
            }
        });
    }
    ui.add_space(5.);
    egui::CollapsingHeader::new("Cobertura dos dados")
        .id_salt("team-economy")
        .default_open(true)
        .show(ui, |ui| coverage(ui, &report, period));
    copy
}

fn metrics(ui: &mut Ui, stats: &Stats) {
    let usage = stats.usage.tokens;
    let fields = [
        ("Etapas iniciadas", number(stats.sent)),
        (
            "Tokens medidos",
            display(usage.map(|tokens| tokens.total())),
        ),
        ("Etapas não repetidas", number(stats.reused)),
        (
            "Economia estimada",
            stats
                .reference
                .map_or_else(|| "—".into(), |tokens| format!("{} tokens", number(tokens))),
        ),
    ];
    let columns = if ui.available_width() >= 570. {
        4
    } else if ui.available_width() >= 258. {
        2
    } else {
        1
    };
    for row in fields.chunks(columns) {
        ui.columns(columns, |cols| {
            for (col, (label, value)) in cols.iter_mut().zip(row) {
                col.spacing_mut().item_spacing.y = 3.;
                col.label(RichText::new(*label).size(13.).weak());
                col.add(egui::Label::new(RichText::new(value).font(style::title_font(17.))).wrap());
            }
        });
    }
    if let Some(tokens) = usage {
        ui.weak(format!(
            "Entrada sem cache {} · Leitura de cache {} · Gravação de cache {} · Saída {}",
            number(tokens.input),
            number(tokens.cache_read),
            number(tokens.cache_write),
            number(tokens.output),
        ));
    }
    let mut gaps = Vec::new();
    let missing_usage = stats.sent - stats.measured;
    if missing_usage > 0 {
        gaps.push(format!(
            "Etapas sem medição de tokens · {}",
            number(missing_usage)
        ));
    }
    if stats.partial > 0 {
        gaps.push(format!(
            "Etapas com medição parcial · {}",
            number(stats.partial)
        ));
    }
    let missing_reference = stats.reused - stats.estimated;
    if missing_reference > 0 {
        gaps.push(format!(
            "Etapas não repetidas sem referência · {}",
            number(missing_reference)
        ));
    }
    if stats.partial_estimates > 0 {
        gaps.push(format!(
            "Etapas não repetidas com referência parcial · {}",
            number(stats.partial_estimates)
        ));
    }
    if !gaps.is_empty() {
        ui.weak(gaps.join("    "));
    }
}

fn display(value: Option<u64>) -> String {
    value.map_or_else(|| "—".into(), number)
}

fn coverage(ui: &mut Ui, report: &Report<'_>, period: Period) {
    ui.weak("A economia estimada soma as medições históricas disponíveis das etapas que ficaram de fora de uma retomada ou correção. O valor de uma nova execução poderia ser diferente.");
    ui.weak("Os tokens medidos vêm dos registros de execução das etapas. O total inclui entrada sem cache, leitura e gravação de cache e saída. O traço indica ausência de valor.");
    ui.weak(format!(
        "O período usa a data de início da rodada. Cada execução de projeto ou conversa de equipe mantém até {} rodadas anteriores, além da atual.",
        history::LIMIT
    ));
    if report.total.partial > 0 || report.total.partial_estimates > 0 {
        ui.weak("Um registro parcial pode incluir a contagem de tokens e ainda faltar o preço do modelo.");
    }
    if report.unknown_reuse > 0 {
        ui.weak(format!(
            "Retomadas ou correções antigas sem registro das etapas não repetidas · {}",
            number(report.unknown_reuse)
        ));
    }
    if period != Period::All && report.undated > 0 {
        ui.weak(format!(
            "Rodadas sem data disponíveis no histórico completo · {}",
            number(report.undated)
        ));
    }
}

fn csv(rows: &[Row<'_>], period: Period, grouping: Grouping, report: &Report<'_>) -> String {
    let mut out = String::from(
        "periodo,agrupamento,projeto,equipe,agente,papel,etapas_iniciadas,etapas_com_medicao,etapas_com_medicao_parcial,tokens_medidos,tokens_entrada_sem_cache,tokens_cache_leitura,tokens_cache_gravacao,tokens_saida,etapas_nao_repetidas,etapas_com_referencia,etapas_com_referencia_parcial,tokens_economia_estimada,escopo_rodadas_sem_registro_de_reaproveitamento,escopo_rodadas_sem_data_excluidas\r\n",
    );
    let group = match grouping {
        Grouping::Team => "equipe",
        Grouping::Agent => "agente",
        Grouping::Role => "papel",
    };
    let optional = |value: Option<u64>| value.map_or_else(String::new, |value| value.to_string());
    for row in rows {
        let stats = row.stats;
        let usage = stats.usage.tokens;
        let fields = [
            csv_label(period.label()),
            group.into(),
            csv_label(&row.project),
            csv_label(row.team),
            row.agent.map_or_else(String::new, csv_label),
            row.role.map_or_else(String::new, csv_label),
            stats.sent.to_string(),
            stats.measured.to_string(),
            stats.partial.to_string(),
            optional(usage.map(|tokens| tokens.total())),
            optional(usage.map(|tokens| tokens.input)),
            optional(usage.map(|tokens| tokens.cache_read)),
            optional(usage.map(|tokens| tokens.cache_write)),
            optional(usage.map(|tokens| tokens.output)),
            stats.reused.to_string(),
            stats.estimated.to_string(),
            stats.partial_estimates.to_string(),
            optional(stats.reference),
            report.unknown_reuse.to_string(),
            report.undated.to_string(),
        ];
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chat::meter::Tokens,
        team::{State, Step, Template, correction::Attempt},
        workspace::{AgentRun, Meta},
    };

    const NOW: u64 = 1_800_000_000_000;
    const TODAY: i64 = (NOW / 1_000) as i64;

    fn run(name: &str, tasks: &[Option<u64>], time: Option<i64>) -> Run {
        let template = Template {
            name: name.into(),
            steps: tasks
                .iter()
                .enumerate()
                .map(|(i, _)| Step {
                    role: format!("Etapa {i}"),
                    agent: "Codex".into(),
                    instruction: "Instrução reservada".into(),
                    ..Step::default()
                })
                .collect(),
            ..Template::default()
        };
        let mut run = Run::new(1, &template, "Objetivo reservado", false).unwrap();
        run.info.started_at = time;
        run.info.reuse = Some(vec![]);
        run.info.budget.tokens = 30_000;
        for (step, &task) in run.steps.iter_mut().zip(tasks) {
            if let Some(task) = task {
                step.task = Some(task);
                step.state = State::Done;
                step.usage = Some(Total {
                    tokens: Some(Tokens {
                        input: 10,
                        cache_read: 20,
                        cache_write: 30,
                        output: 40,
                    }),
                    ..Total::default()
                });
            }
        }
        run
    }

    #[test]
    fn collects_only_retained_receipts_and_tracks_reuse_without_adding_it_to_usage() {
        let mut project = Project::new("/tmp/obra".into());
        let mut original = run("Entrega", &[Some(2), Some(3)], Some(TODAY));
        original.steps[0].usage.as_mut().unwrap().partial = true;
        original.steps[1].usage = None;
        original.steps[1].executor = "Claude".into();

        let mut corrected = run("Entrega", &[Some(4), None], Some(TODAY));
        corrected.info.kind = Kind::Correction;
        corrected.info.reuse = Some(vec![
            Reuse {
                role: "Preparação".into(),
                executor: "Codex".into(),
                tokens: Some(70),
                partial: true,
            },
            Reuse {
                role: "QA".into(),
                executor: "Claude".into(),
                tokens: None,
                partial: false,
            },
        ]);
        corrected.previous.push(Attempt {
            steps: run("Entrega", &[Some(90)], Some(TODAY)).steps,
            failed: 0,
            developer: 0,
            reason: "Motivo reservado".into(),
        });
        history::archive(&mut project.team_history, original.clone());
        project.team_run = Some(corrected);

        let mut meta = Meta::new(
            "Chat reservado".into(),
            AgentRun {
                agent: "codex".into(),
                tool: "Codex".into(),
            },
        );
        let mut room = crate::team::room::Room::new(Template::default(), "codex".into());
        history::archive(&mut room.history, original);
        let mut resume = run("Entrega", &[Some(5)], Some(TODAY));
        resume.info.kind = Kind::Resume;
        resume.info.reuse = Some(vec![Reuse {
            role: "Revisão".into(),
            executor: "Gemini".into(),
            tokens: Some(30),
            partial: false,
        }]);
        history::archive(&mut room.history, resume);
        room.run = Some(run("Entrega", &[Some(6)], Some(TODAY)));
        meta.team_chat = Some(room);
        project.sessions.insert(1, meta);
        let projects = [project];
        let report = Report::collect(&projects, None, Period::All, NOW);

        assert_eq!(report.total.sent, 5);
        assert_eq!(report.total.measured, 4);
        assert_eq!(report.total.partial, 1);
        assert_eq!(
            report.total.usage.tokens.unwrap(),
            Tokens {
                input: 40,
                cache_read: 80,
                cache_write: 120,
                output: 160,
            }
        );
        assert_eq!(report.total.reused, 3);
        assert_eq!(report.total.estimated, 2);
        assert_eq!(report.total.partial_estimates, 1);
        assert_eq!(report.total.reference, Some(100));
        assert_eq!(report.unknown_reuse, 0);

        let roles = report.rows(&projects, Grouping::Role);
        assert_eq!(roles.iter().map(|r| r.stats.sent).sum::<u64>(), 5);
        assert_eq!(roles.iter().map(|r| r.stats.reused).sum::<u64>(), 3);
        assert!(roles.iter().all(|r| r.role.is_some() && r.agent.is_none()));
        assert!(roles.iter().any(|r| r.role == Some("Revisão")));
        let agents = report.rows(&projects, Grouping::Agent);
        assert_eq!(agents.len(), 3);
        assert_eq!(agents[0].agent, Some("Claude"));
        assert_eq!(agents[0].stats.sent, 1);
        assert!(agents[0].stats.usage.tokens.is_none());
        assert_eq!(agents[0].stats.reused, 1);
        assert!(agents[0].stats.reference.is_none());
        assert_eq!(agents[2].agent, Some("Gemini"));
        assert_eq!(agents[2].stats.sent, 0);
        assert_eq!(agents[2].stats.reference, Some(30));
        assert_eq!(agents.iter().map(|row| row.stats.sent).sum::<u64>(), 5);
    }

    #[test]
    fn filters_use_round_start_seconds_and_skip_unsent_plans() {
        let cutoff = TODAY - 7 * 86_400;
        let mut project = Project::new("/tmp/obra".into());
        let mut no_dispatch = run("Rascunho", &[None], Some(TODAY));
        no_dispatch.info.kind = Kind::Resume;
        no_dispatch.info.reuse = Some(vec![Reuse {
            role: "Revisão".into(),
            executor: "Codex".into(),
            tokens: Some(9_000),
            partial: false,
        }]);
        project.team_run = Some(no_dispatch);
        let mut legacy = run("Entrega", &[Some(2)], Some(cutoff));
        legacy.info.kind = Kind::Correction;
        legacy.info.reuse = None;
        history::archive(&mut project.team_history, legacy);
        for (task, time) in [(3, Some(cutoff - 1)), (4, None), (5, Some(TODAY + 1))] {
            history::archive(
                &mut project.team_history,
                run("Entrega", &[Some(task)], time),
            );
        }
        let mut other = Project::new("/tmp/outro/obra".into());
        other.team_run = Some(run("Entrega", &[Some(2)], Some(TODAY)));
        let projects = [project, other];

        let week = Report::collect(&projects, Some(0), Period::Week, NOW);
        assert_eq!(week.total.sent, 1);
        assert_eq!(week.total.reused, 0);
        assert_eq!(week.undated, 1);
        assert_eq!(week.unknown_reuse, 1);
        assert_eq!(
            week.rows(&projects, Grouping::Team)[0].project,
            "obra (projeto 1)"
        );

        let month = Report::collect(&projects, None, Period::Month, NOW);
        assert_eq!(month.total.sent, 3);
        assert_eq!(month.teams.len(), 2);
        assert_eq!(
            Report::collect(&projects, None, Period::All, NOW)
                .total
                .sent,
            5
        );
        assert_eq!(
            Report::collect(&projects, Some(1), Period::Week, NOW)
                .total
                .sent,
            1
        );
    }

    #[test]
    fn csv_matches_grouping_and_keeps_unknown_tokens_empty() {
        let mut project = Project::new("/tmp/obra".into());
        let mut round = run("=Equipe, \"A\"", &[Some(2)], Some(TODAY));
        round.steps[0].executor = "@Perfil".into();
        round.steps[0].usage = None;
        project.team_run = Some(round);
        let projects = [project];
        let report = Report::collect(&projects, None, Period::Week, NOW);
        for (grouping, group, executor) in [
            (Grouping::Team, "equipe", ""),
            (Grouping::Agent, "agente", "\"'@Perfil\""),
        ] {
            let rows = report.rows(&projects, grouping);
            let data = csv(&rows, Period::Week, grouping, &report);
            let (header, lines) = data.split_once("\r\n").unwrap();
            assert!(header.contains("tokens_cache_leitura,tokens_cache_gravacao"));
            assert!(header.contains("tokens_economia_estimada"));
            assert_eq!(
                lines,
                format!(
                    "\"Últimos 7 dias\",{group},\"obra\",\"'=Equipe, \"\"A\"\"\",{executor},,1,0,0,,,,,,0,0,0,,0,0\r\n"
                )
            );
            assert!(!data.contains("reservad"));
        }
    }
}
