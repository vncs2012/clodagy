use super::*;
use crate::{
    chat::activity::{Child, ChildEntry, Speaker, State as ChildState},
    team::skill::workflow::{Phase, Progress, Route},
    ui::conversation::Conversation,
};

mod conversations;

pub(super) fn show(
    ui: &mut Ui,
    parent: u64,
    entry: &std::path::Path,
    stage: &Stage<'_>,
    current: Option<&Conversation>,
    cache: &mut egui_commonmark::CommonMarkCache,
    actions: &mut Actions,
) {
    let history = stage.task.and_then(|task| task.chat.as_ref());
    ui.horizontal(|ui| heading(ui, "Progresso do SKILL.md", Icon::Subagents));
    let flow = project_flow(
        ui,
        (parent, stage.id()),
        entry,
        current,
        history,
        Layout::Map,
    );
    if flow.is_none() {
        mode_status(ui, history, stage.state());
    }

    let Some(id) = stage.id() else { return };
    ui.add_space(10.);
    let mut conversations = |ui: &mut Ui| {
        conversations::show(
            ui,
            id,
            conversations::Target::Flow(flow.as_ref().map(|f| (f.route, f.selected))),
            current,
            history,
            cache,
            actions,
        );
    };
    if let Some(flow) = &flow {
        if ui.available_width() >= 850. {
            let width = (ui.available_width() * 0.38).round();
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.;
                ui.allocate_ui_with_layout(
                    vec2(width, 0.),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(width);
                        ui.set_max_width(width);
                        flow.details(ui);
                    },
                );
                ui.vertical(conversations);
            });
        } else {
            flow.details(ui);
            ui.add_space(10.);
            conversations(ui);
        }
    } else {
        conversations(ui);
    }
    ui.add_space(10.);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Map,
    Sidebar,
}

type History = crate::chat::History;

pub(in crate::ui::teams::page) fn sidebar(
    ui: &mut Ui,
    parent: u64,
    step: &Receipt,
    entry: &std::path::Path,
    current: Option<&Conversation>,
    history: Option<&History>,
) {
    if let Some(flow) = project_flow(
        ui,
        (parent, step.task),
        entry,
        current,
        history,
        Layout::Sidebar,
    ) {
        ui.add_space(7.);
        flow.paths(ui);
    } else {
        mode_status(ui, history, step.state);
    }
}

fn mode_status(ui: &mut Ui, history: Option<&History>, state: State) {
    let text = if history
        .and_then(|h| h.skill_progress.as_ref())
        .is_some_and(|p| p.routes.is_empty())
    {
        "A skill não forneceu etapas para acompanhar."
    } else if state == State::Running || state.pending() {
        "Aguardando o modo da CLI"
    } else {
        "A CLI não informou o modo nesta execução."
    };
    ui.add(egui::Label::new(RichText::new(text).weak()).wrap());
}

pub(in crate::ui::teams::page) fn member(
    app: &mut App,
    ui: &mut Ui,
    task: u64,
    name: &str,
    cache: &mut egui_commonmark::CommonMarkCache,
) {
    let history = app.state.projects[app.state.current]
        .sessions
        .get(&task)
        .and_then(|meta| meta.chat.as_ref());
    let mut actions = Actions::default();
    conversations::show(
        ui,
        task,
        conversations::Target::Member(name),
        app.chats.get(&task),
        history,
        cache,
        &mut actions,
    );
    app.team_conversation_actions(&mut actions, ui.ctx());
}

fn project_flow<'a>(
    ui: &mut Ui,
    key: (u64, Option<u64>),
    entry: &std::path::Path,
    current: Option<&Conversation>,
    history: Option<&'a History>,
    layout: Layout,
) -> Option<Flow<'a>> {
    let history = history?;
    let progress = history.skill_progress.as_ref()?;
    let reported = history.subagent_results.iter().filter_map(|result| {
        let work = saved_work(result)?;
        match result.outcome {
            Outcome::Completed => Some(Observation::Result(work)),
            Outcome::Failed => Some(Observation::Failed(work)),
            Outcome::Interrupted => None,
        }
    });
    let active = current
        .into_iter()
        .flat_map(Conversation::team_children)
        .filter(|member| member.state.active() || member.state == ChildState::Decision)
        .filter_map(|member| live_work(member).map(Observation::Active));
    render_flow(
        ui,
        key,
        entry,
        progress,
        current.is_some_and(|chat| chat.busy),
        reported.chain(active),
        layout,
    )
}

pub(in crate::ui::teams::page) fn member_key(child: &Child) -> &str {
    if child.role.is_empty() {
        &child.name
    } else {
        &child.role
    }
}

pub(in crate::ui::teams::page) fn saved_member_key(result: &crate::chat::SubagentResult) -> &str {
    result
        .details
        .as_ref()
        .and_then(|detail| detail.role.as_deref())
        .filter(|role| !role.is_empty())
        .or_else(|| match saved_work(result)? {
            Work::Triage => Some("bugnaldo-triagem"),
            Work::Roadmap | Work::Validation => Some("bugnaldo-qa"),
            Work::Review => Some("bugnaldo-revisor"),
            Work::Tests => Some("bugnaldo-tester"),
            Work::Development => None,
        })
        .unwrap_or(&result.name)
}

struct Flow<'a> {
    route: &'a Route,
    selected: usize,
    manual: egui::Id,
    status: String,
    paths: Vec<graph::Path>,
}

impl Flow<'_> {
    fn details(&self, ui: &mut Ui) {
        let step = &self.route.stages[self.selected];
        panel(ui).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.weak(format!("Etapa {:02} · {}", self.selected + 1, self.status));
            ui.label(RichText::new(&step.title).font(style::title_font(19.)));

            if self.paths(ui) {
                ui.separator();
            }
            ui.add(egui::Label::new(&step.detail).wrap().selectable(true));
        });
    }

    fn paths(&self, ui: &mut Ui) -> bool {
        let next = (self.route.ordered && self.selected + 1 < self.route.stages.len())
            .then_some(self.selected + 1);
        let mut paths = self
            .paths
            .iter()
            .filter(|path| path.from == self.selected)
            .peekable();
        if next.is_none() && paths.peek().is_none() {
            return false;
        }
        ui.separator();
        ui.strong("Caminhos possíveis");
        if let Some(next) = next {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Pode seguir");
                self.step_link(ui, next);
            });
        }
        for path in paths {
            ui.add_space(3.);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(path.kind.label()).color(path.kind.color(ui)));
                self.step_link(ui, path.to);
            });
            ui.add(egui::Label::new(RichText::new(path.when).weak()).wrap());
        }
        true
    }

    fn step_link(&self, ui: &mut Ui, target: usize) {
        let label = format!("{} · {}", target + 1, self.route.stages[target].title);
        if ui.add(egui::Button::new(label).wrap()).clicked() {
            ui.data_mut(|data| data.insert_temp(self.manual, target));
            ui.ctx().request_repaint();
        }
    }
}

fn skill_paths(entry: &std::path::Path, route: &Route) -> Vec<graph::Path> {
    if entry.parent().and_then(std::path::Path::file_name) != Some("seu-bugnaldo".as_ref())
        || !route.ordered
        || !route.title.eq_ignore_ascii_case("Implementar ou corrigir")
    {
        return Vec::new();
    }
    use graph::PathKind::{Parallel, Return};

    // These links describe decisions in fluxo-tarefa.md and its technical/QA references.
    // They are visual guidance, never dependencies for dispatching a CLI.
    [
        ("Planejar a fila", "Testes automatizados", Parallel,
         "Se houver recurso isolado, o Test pode medir a base enquanto o Dev implementa e o QA prepara o roteiro."),
        ("Delegar e implementar", "Validação com QA independente", Parallel,
         "Com o Dev pausado e o candidato congelado, os cenários funcionais independentes podem avançar enquanto o Test fecha o parecer."),
        ("Testes automatizados", "Delegar e implementar", Return,
         "Se o Test encontrar uma regressão no candidato, o Dev corrige e o Test repete os gates afetados."),
        ("Validação com QA independente", "Delegar e implementar", Return,
         "Se o QA devolver um achado, encaminhe o delta ao Dev e repita a validação do critério afetado."),
        ("Consolidar e entregar", "Testes automatizados", Return,
         "Se a composição mudar o candidato, reabra os testes afetados e confira o novo SHA."),
        ("Consolidar e entregar", "Validação com QA independente", Return,
         "Se o novo candidato afetar critérios já validados, reabra a validação correspondente."),
    ]
    .into_iter()
    .filter_map(|(from, to, kind, when)| {
        let locate = |title| route.stages.iter().position(|stage| stage.title == title);
        Some(graph::Path {
            from: locate(from)?,
            to: locate(to)?,
            kind,
            when,
        })
    })
    .collect()
}

fn saved_work(result: &crate::chat::SubagentResult) -> Option<Work> {
    if result
        .details
        .as_ref()
        .is_some_and(|d| d.source == crate::chat::SubagentSource::Clodagy)
    {
        return None;
    }
    let details = result.details.as_ref();
    let role = details.and_then(|d| d.role.as_deref()).unwrap_or("");
    if role == "bugnaldo-qa"
        && let Some(work) = details
            .and_then(|d| d.instruction.as_deref())
            .and_then(qa_moment)
    {
        return Some(work);
    }
    work_kind(role, &result.name)
}

fn live_work(child: &Child) -> Option<Work> {
    if child.role == "bugnaldo-qa"
        && let Some(work) = child.transcript.iter().rev().find_map(|entry| match entry {
            ChildEntry::Message(message) if message.speaker == Speaker::Sender => {
                qa_moment(&message.text)
            }
            _ => None,
        })
    {
        return Some(work);
    }
    work_kind(&child.role, &child.task)
}

fn qa_moment(instruction: &str) -> Option<Work> {
    instruction
        .lines()
        .take(16)
        .find_map(|line| match line.trim().to_lowercase().as_str() {
            "momento: roteiro" => Some(Work::Roadmap),
            "momento: validação" => Some(Work::Validation),
            _ => None,
        })
}

fn render_flow<'a>(
    ui: &mut Ui,
    key: (u64, Option<u64>),
    entry: &std::path::Path,
    progress: &'a Progress,
    busy: bool,
    observations: impl Iterator<Item = Observation>,
    layout: Layout,
) -> Option<Flow<'a>> {
    let (mode, last) = progress.last?;
    let route = progress.routes.get(mode)?;
    let last_stage = route.stages.get(last)?;
    let paths = skill_paths(entry, route);
    let mut signals: Vec<Option<Observation>> = vec![None; route.stages.len()];
    for observation in observations {
        if let Some(i) = observation.work().step(route) {
            signals[i] = Some(observation);
        }
    }
    let active = busy
        .then(|| {
            (progress.phase(mode, last) == Some(Phase::Running))
                .then_some(last)
                .or_else(|| {
                    (0..route.stages.len())
                        .find(|&step| progress.phase(mode, step) == Some(Phase::Running))
                })
        })
        .flatten();
    let observed = focus_observation(&signals, active, Some(last));
    ui.strong(&route.title);
    if layout == Layout::Map {
        ui.horizontal_wrapped(|ui| {
            if let Some(i) = active {
                ui.label(format!("Em andamento · {}", route.stages[i].title));
            } else {
                ui.label(format!("Última etapa informada · {}", last_stage.title));
            }
            if let Some((_, observation)) = observed {
                ui.separator();
                ui.weak(format!(
                    "{} · {}",
                    observation.label(),
                    observation.work().label()
                ));
            }
        });
    }

    let items: Vec<_> = route
        .stages
        .iter()
        .enumerate()
        .map(|(i, stage)| {
            let (status, state) = match (progress.phase(mode, i), signals[i]) {
                (_, Some(Observation::Active(_))) => ("Subagente ativo", State::Running),
                (None, Some(Observation::Result(_))) => ("Resultado da CLI", State::Waiting),
                (None, Some(Observation::Failed(_))) => ("Falha do subagente", State::Blocked),
                (phase, _) => status(phase, busy && observed.is_none_or(|(focus, _)| focus <= i)),
            };
            let mut item = Receipt::from(&Step {
                role: stage.title.clone(),
                agent: status.into(),
                after: i
                    .checked_sub(1)
                    .filter(|_| route.ordered)
                    .into_iter()
                    .collect(),
                ..Step::default()
            });
            item.state = state;
            item
        })
        .collect();
    let manual = egui::Id::new(("native-flow-stage", key, mode));
    let default = observed.map(|(i, _)| i).or(active).unwrap_or(last);
    let mut pinned = ui.data(|data| data.get_temp::<usize>(manual));
    ui.horizontal_wrapped(|ui| {
        if layout == Layout::Map && route.ordered && items.len() > 1 {
            ui.small("→ Caminho usual");
        }
        if layout == Layout::Map && !paths.is_empty() {
            for kind in [graph::PathKind::Parallel, graph::PathKind::Return] {
                graph::path_key(ui, kind);
            }
        }
        if pinned.is_some() && ui.small_button("Acompanhar execução").clicked() {
            ui.data_mut(|data| data.remove::<usize>(manual));
            pinned = None;
        }
    });
    let previous = pinned.unwrap_or(default).min(items.len().saturating_sub(1));
    let mut selected = previous;
    if layout == Layout::Sidebar {
        for (i, item) in items.iter().enumerate() {
            phase_row(ui, &mut selected, i, item, Some(&item.executor));
        }
    } else if !items.is_empty() && ui.available_width() >= 490. {
        ui.push_id(("native-flow", key, mode), |ui| {
            preview_items(ui, &items, &mut selected, graph::View::Reported(&paths));
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            for (i, item) in items.iter().enumerate() {
                ui.selectable_value(&mut selected, i, format!("{} · {}", i + 1, item.role))
                    .on_hover_text(&item.executor);
            }
        });
    }
    if selected != previous {
        ui.data_mut(|data| data.insert_temp(manual, selected));
    }
    Some(Flow {
        route,
        selected,
        manual,
        status: items.get(selected)?.executor.clone(),
        paths,
    })
}

pub(in crate::ui::teams::page) fn phase_row(
    ui: &mut Ui,
    selected: &mut usize,
    index: usize,
    item: &Receipt,
    reported: Option<&str>,
) {
    let is_selected = *selected == index;
    let light = !ui.visuals().dark_mode;
    let stage = Stage {
        item,
        task: None,
        decision: false,
    };
    let summary = reported.unwrap_or_else(|| stage.label());
    let title = format!("{}  {}", index + 1, item.role);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.), Sense::click());
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{title}\n{summary}"));
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, is_selected, &title)
    });
    if ui.is_rect_visible(rect) {
        let accent = style::accent(light);
        if is_selected || response.hovered() {
            let fill =
                style::surface(light).lerp_to_gamma(accent, if is_selected { 0.15 } else { 0. });
            ui.painter().rect_filled(rect, 6, fill);
        }
        if is_selected || response.has_focus() {
            ui.painter()
                .rect_stroke(rect, 6, (1., accent), egui::StrokeKind::Inside);
        }
        dot(ui, rect.left_center() + vec2(14., 0.), &stage);
        let start = rect.left_center() + vec2(30., 0.);
        let width = rect.width() - 36.;
        text(
            ui,
            start - vec2(0., 7.),
            width,
            &title,
            style::title_font(13.),
            ui.visuals().strong_text_color(),
        );
        text(
            ui,
            start + vec2(0., 8.),
            width,
            summary,
            FontId::proportional(11.),
            stage.color(ui),
        );
    }
    if response.clicked() {
        *selected = index;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    Triage,
    Roadmap,
    Development,
    Review,
    Tests,
    Validation,
}

impl Work {
    fn label(self) -> &'static str {
        match self {
            Self::Triage => "Triagem",
            Self::Roadmap => "Roteiro QA",
            Self::Development => "Implementação",
            Self::Review => "Revisão independente",
            Self::Tests => "Testes técnicos",
            Self::Validation => "Validação QA",
        }
    }

    fn step(self, route: &Route) -> Option<usize> {
        let title = route.title.to_lowercase();
        let target = if title == "implementar ou corrigir" {
            match self {
                Self::Triage => "coletar a tarefa",
                Self::Roadmap => "planejar a fila",
                Self::Development | Self::Review => "delegar e implementar",
                Self::Tests => "testes automatizados",
                Self::Validation => "validação com qa independente",
            }
        } else {
            match self {
                Self::Roadmap | Self::Validation if title == "validar tarefa ou fila" => {
                    "validar tarefa ou fila"
                }
                Self::Tests if title == "rodar unittests ou suíte" => "rodar unittests ou suíte",
                _ => return None,
            }
        };
        route
            .stages
            .iter()
            .position(|stage| stage.title.to_lowercase().starts_with(target))
    }
}

fn work_kind(role: &str, task: &str) -> Option<Work> {
    let task = task.trim().to_lowercase();
    let starts_with = |prefixes: &[&str]| prefixes.iter().any(|prefix| task.starts_with(*prefix));
    match role {
        "bugnaldo-junior" | "bugnaldo-pleno" | "bugnaldo-senior" => Some(Work::Development),
        "bugnaldo-revisor" => Some(Work::Review),
        "bugnaldo-tester" => Some(Work::Tests),
        "bugnaldo-triagem" => Some(Work::Triage),
        // The same QA profile performs two different jobs in independent sessions.
        "bugnaldo-qa" | "" if starts_with(&["qa roteiro", "roteiro qa", "momento: roteiro"]) => {
            Some(Work::Roadmap)
        }
        "bugnaldo-qa" | ""
            if starts_with(&[
                "qa validação",
                "validação qa",
                "validação funcional",
                "momento: validação",
                "validar candidato",
            ]) =>
        {
            Some(Work::Validation)
        }
        "" if task.starts_with("gate técnico") => Some(Work::Tests),
        "" if task.starts_with("revisão adversarial") => Some(Work::Review),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::skill::workflow::Stage;

    fn implementation() -> Route {
        Route {
            title: "Implementar ou corrigir".into(),
            stages: [
                "Preparar",
                "Coletar a tarefa completa",
                "Planejar a fila",
                "Preparar branches e worktrees",
                "Delegar e implementar",
                "Testes automatizados",
                "Validação com QA independente",
                "Consolidar e entregar",
            ]
            .into_iter()
            .map(|title| Stage {
                title: title.into(),
                detail: String::new(),
            })
            .collect(),
            references: Vec::new(),
            finish: String::new(),
            ordered: true,
        }
    }

    #[test]
    fn map_and_panel_wait_for_a_valid_cli_report_before_choosing_a_mode() {
        let mut progress = Progress::default();
        progress.routes = vec![
            implementation(),
            Route {
                title: "Validar tarefa ou fila".into(),
                stages: vec![Stage {
                    title: "Consultar referências".into(),
                    detail: String::new(),
                }],
                references: Vec::new(),
                finish: String::new(),
                ordered: true,
            },
        ];
        let entry = std::path::Path::new("/skills/seu-bugnaldo/SKILL.md");
        let displayed_route = |progress: &Progress, layout| {
            let ctx = egui::Context::default();
            style::load_fonts(&ctx);
            let mut title = None;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    title = render_flow(
                        ui,
                        (42, Some(43)),
                        entry,
                        progress,
                        true,
                        std::iter::empty(),
                        layout,
                    )
                    .map(|flow| flow.route.title.clone());
                });
            });
            title
        };
        let mut output = String::new();
        assert!(!progress.take_reports("[[fluxo 2 9 iniciada]]\n", &mut output));
        for layout in [Layout::Map, Layout::Sidebar] {
            assert_eq!(displayed_route(&progress, layout), None);
        }
        assert!(progress.take_reports("[[fluxo 2 1 iniciada]]\n", &mut output));
        for layout in [Layout::Map, Layout::Sidebar] {
            assert_eq!(
                displayed_route(&progress, layout).as_deref(),
                Some("Validar tarefa ou fila")
            );
        }
        assert!(progress.take_reports("[[fluxo 1 1 iniciada]]\n", &mut output));
        for layout in [Layout::Map, Layout::Sidebar] {
            assert_eq!(
                displayed_route(&progress, layout).as_deref(),
                Some("Implementar ou corrigir")
            );
        }
    }

    #[test]
    fn a_qa_script_and_an_independent_validation_point_to_different_cards() {
        let route = implementation();
        assert_eq!(
            work_kind("bugnaldo-qa", "QA roteiro de cadastro").and_then(|w| w.step(&route)),
            Some(2)
        );
        assert_eq!(
            work_kind("", "QA roteiro de cadastro").and_then(|w| w.step(&route)),
            Some(2)
        );
        assert_eq!(
            work_kind("bugnaldo-qa", "MOMENTO: VALIDAÇÃO").and_then(|w| w.step(&route)),
            Some(6)
        );
        assert_eq!(work_kind("bugnaldo-qa", "Conferir"), None);
        assert_eq!(
            qa_moment("Conferir cadastro\nMOMENTO: VALIDAÇÃO"),
            Some(Work::Validation)
        );
    }

    #[test]
    fn new_cli_activity_can_follow_an_older_report_without_completing_a_phase() {
        let mut signals = vec![None; 8];
        signals[2] = Some(Observation::Result(Work::Roadmap));
        assert_eq!(
            focus_observation(&signals, None, Some(1)),
            Some((2, Observation::Result(Work::Roadmap)))
        );
        signals[5] = Some(Observation::Active(Work::Tests));
        assert_eq!(
            focus_observation(&signals, Some(1), Some(1)),
            Some((5, Observation::Active(Work::Tests)))
        );
        assert_eq!(
            focus_observation(&signals, Some(6), Some(6)),
            Some((5, Observation::Active(Work::Tests)))
        );
    }

    #[test]
    fn only_the_known_skill_projects_parallel_and_return_paths() {
        let mut route = implementation();
        let entry = std::path::Path::new("/skills/seu-bugnaldo/SKILL.md");
        let paths = skill_paths(entry, &route);
        assert!(
            paths
                .iter()
                .any(|p| { p.from == 2 && p.to == 5 && p.kind == graph::PathKind::Parallel })
        );
        assert!(
            paths
                .iter()
                .any(|p| { p.from == 6 && p.to == 4 && p.kind == graph::PathKind::Return })
        );
        assert!(skill_paths(std::path::Path::new("/skills/other/SKILL.md"), &route).is_empty());
        route.stages[4].title = "Etapa renomeada".into();
        assert!(
            !skill_paths(entry, &route)
                .iter()
                .any(|p| p.to == 4 || p.from == 4)
        );
    }

    #[test]
    fn a_review_saved_before_roles_were_recorded_can_be_opened_from_implementation() {
        let result: crate::chat::SubagentResult = serde_json::from_value(serde_json::json!({
            "anchor": 1,
            "name": "Revisão adversarial do candidato",
            "outcome": "Completed",
            "summary": "Parecer disponível"
        }))
        .unwrap();
        assert_eq!(
            saved_work(&result).and_then(|work| work.step(&implementation())),
            Some(4)
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Observation {
    Active(Work),
    Result(Work),
    Failed(Work),
}

impl Observation {
    fn work(self) -> Work {
        match self {
            Self::Active(work) | Self::Result(work) | Self::Failed(work) => work,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Active(_) => "Atividade da CLI",
            Self::Result(_) => "Resultado da CLI",
            Self::Failed(_) => "Falha informada pela CLI",
        }
    }
}

fn focus_observation(
    signals: &[Option<Observation>],
    reported_active: Option<usize>,
    last: Option<usize>,
) -> Option<(usize, Observation)> {
    let ready = signals
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(i, state)| state.map(|state| (i, state)));
    ready
        .clone()
        .find(|&(_, state)| matches!(state, Observation::Active(_)))
        .or_else(|| {
            ready
                .filter(|&(_, state)| !matches!(state, Observation::Active(_)))
                .find(|&(i, _)| last.or(reported_active).is_none_or(|step| i > step))
        })
}

fn status(phase: Option<Phase>, busy: bool) -> (&'static str, State) {
    match phase {
        Some(Phase::Running) if busy => ("Em andamento", State::Running),
        Some(Phase::Running) => ("Último registro · iniciada", State::Interrupted),
        Some(Phase::Done) => ("Concluída", State::Done),
        Some(Phase::Blocked) => ("Bloqueada", State::Blocked),
        Some(Phase::Skipped) => ("Dispensada", State::Cancelled),
        None => ("Sem registro", State::Waiting),
    }
}
