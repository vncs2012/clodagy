//! The remote panel reads a projection of saved receipts and room posts.
mod control;
mod plan;
mod skill;
use super::{App, Pending, State, acceptance, page::executor};
use crate::{
    agents::Agent,
    chat::excerpt,
    team::{
        Receipt, Run, Step, Template,
        board::{MAX_CARDS, Status as CardStatus},
        history,
        room::{Room, Speaker},
    },
    ui::{
        TaskFocus,
        claude_trust::Folder,
        delegation,
        new_task::{Mode, TaskLocation},
    },
    workspace::{Meta, Project},
};
use eframe::egui;
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    cmp::Reverse,
    hash::{BuildHasher, Hash, RandomState},
    sync::OnceLock,
};

const MAX_TEAMS: usize = 64;
const MAX_MESSAGES: usize = 32;
const MESSAGE_BYTES: usize = 4_000;

pub(in crate::ui) struct RemoteTeamCreation<'a> {
    pub template: usize,
    pub version: &'a str,
    pub project: Option<usize>,
    pub project_version: Option<&'a str>,
    pub agent: &'a str,
    pub name: &'a str,
}

fn selection_version(selection: impl Hash) -> String {
    static HASHER: OnceLock<RandomState> = OnceLock::new();
    let fingerprint = HASHER.get_or_init(RandomState::new).hash_one(selection);
    format!("{fingerprint:016x}")
}

fn template_version(template: &Template) -> Option<String> {
    Some(selection_version((
        "template",
        serde_json::to_vec(template).ok()?,
    )))
}

fn project_version(index: usize, project: &Project) -> Option<String> {
    if project.standalone {
        return None;
    }
    Some(selection_version(("project", index, &project.dir)))
}

fn can_coordinate(agent: &Agent) -> bool {
    agent.family != "opencode" && delegation::can_execute(agent, &Default::default())
}

struct Activity {
    attention: bool,
    running: bool,
    updated_at: Option<i64>,
}

#[derive(Clone, Copy)]
enum Team<'a> {
    Room(u64, &'a Meta, &'a Room),
    Run(&'a Run),
    Archived(&'a history::Entry),
}

impl Team<'_> {
    fn kind(self) -> &'static str {
        match self {
            Self::Room(..) => "room",
            Self::Run(_) | Self::Archived(_) => "run",
        }
    }

    fn task(self) -> u64 {
        match self {
            Self::Room(task, ..) => task,
            Self::Run(run) => run.parent,
            Self::Archived(entry) => entry.parent,
        }
    }

    fn id(self) -> String {
        format!("{}:{}", self.kind(), self.task())
    }
}

struct Flow<'a> {
    goal: &'a str,
    card_title: Option<&'a str>,
    started_at: Option<i64>,
    steps: &'a [Receipt],
}

impl<'a> From<&'a Run> for Flow<'a> {
    fn from(run: &'a Run) -> Self {
        Self {
            goal: &run.goal,
            card_title: run.info.card_title.as_deref(),
            started_at: run.info.started_at,
            steps: &run.steps,
        }
    }
}

impl<'a> From<&'a history::Entry> for Flow<'a> {
    fn from(entry: &'a history::Entry) -> Self {
        Self {
            goal: &entry.goal,
            card_title: None,
            started_at: entry.started_at,
            steps: &entry.steps,
        }
    }
}

fn team_views(project: &Project) -> impl Iterator<Item = Team<'_>> {
    let mut run_parents = std::collections::BTreeSet::new();
    if let Some(run) = &project.team_run {
        run_parents.insert(run.parent);
    }
    let archived = project
        .team_history
        .iter()
        .rev()
        .filter(move |entry| run_parents.insert(entry.parent))
        .map(Team::Archived);
    let rooms = project
        .sessions
        .iter()
        .filter_map(|(&task, meta)| Some(Team::Room(task, meta, meta.team_chat.as_ref()?)));
    rooms
        .chain(project.team_run.iter().map(Team::Run))
        .chain(archived)
}

fn team_view<'a>(project: &'a Project, kind: &str, task: u64) -> Option<Team<'a>> {
    match kind {
        "room" => {
            let meta = project.sessions.get(&task)?;
            Some(Team::Room(task, meta, meta.team_chat.as_ref()?))
        }
        "run" => project
            .team_run
            .as_ref()
            .filter(|run| run.parent == task)
            .map(Team::Run)
            .or_else(|| {
                project
                    .team_history
                    .iter()
                    .rfind(|entry| entry.parent == task)
                    .map(Team::Archived)
            }),
        _ => None,
    }
}

fn limit_team_summaries(entries: &mut Vec<(Activity, usize, Team<'_>)>) {
    let key = |(activity, _, team): &(Activity, usize, Team<'_>)| {
        (
            Reverse(activity.attention),
            Reverse(activity.running),
            Reverse(activity.updated_at),
            Reverse(team.task()),
            matches!(team, Team::Room(..)),
        )
    };
    if entries.len() > MAX_TEAMS {
        entries.select_nth_unstable_by_key(MAX_TEAMS, key);
        entries.truncate(MAX_TEAMS);
    }
    entries.sort_unstable_by_key(key);
}

fn state_key(state: State) -> &'static str {
    match state {
        State::Waiting => "waiting",
        State::AwaitingApproval => "awaitingApproval",
        State::Running => "running",
        State::AwaitingVerdict => "awaitingVerdict",
        State::Done => "done",
        State::Rejected => "rejected",
        State::Failed => "failed",
        State::Interrupted => "interrupted",
        State::Blocked => "blocked",
        State::Cancelled => "cancelled",
    }
}

fn message_time(meta: &Meta) -> Option<i64> {
    meta.chat
        .as_ref()?
        .messages
        .iter()
        .rev()
        .find_map(|m| m.sent_at)
}

fn existing_task(project: &Project, task: Option<u64>) -> Option<u64> {
    task.filter(|task| project.sessions.contains_key(task))
}

fn step_time(project: &Project, step: &Receipt, started_at: Option<i64>) -> Option<i64> {
    let task = step.task.and_then(|id| project.sessions.get(&id));
    started_at.max(task.and_then(message_time))
}

fn flow_time(project: &Project, flow: &Flow<'_>) -> Option<i64> {
    flow.steps
        .iter()
        .filter_map(|step| step_time(project, step, flow.started_at))
        .max()
        .max(flow.started_at)
}

fn attention(step: &Receipt) -> bool {
    step.state == State::AwaitingApproval
        || (step.state == State::AwaitingVerdict && !acceptance::checking(step))
}

fn receipt_projection(
    project: &Project,
    id: usize,
    step: &Receipt,
    started_at: Option<i64>,
    live: bool,
) -> Value {
    let activity = match step.state {
        State::AwaitingVerdict if acceptance::checking(step) => "Validação em andamento",
        State::AwaitingVerdict => "Aguardando parecer sobre o resultado",
        State::AwaitingApproval => "O trabalho depende de liberação",
        State::Waiting if !step.after.is_empty() => "Aguardando etapas anteriores",
        State::Waiting => "Aguardando início",
        State::Running => "Agente trabalhando na conversa da etapa",
        _ => step.state.label(),
    };
    let helper = step.active_helper();
    let executor = helper.map_or(&step.executor, |h| &h.executor);
    let activity = helper.map_or_else(
        || activity.to_owned(),
        |h| format!("Apoio de {} · {activity}", h.role),
    );
    json!({
        "id": id, "role": excerpt(&step.role, 192), "executor": excerpt(executor, 160),
        "status": step.state.label(), "state": state_key(step.state), "activity": activity,
        "updatedAt": step_time(project, step, started_at), "dependsOn": step.after,
        "taskId": existing_task(project, step.task), "attention": live && attention(step),
    })
}

fn flow_steps(
    project: &Project,
    flow: &Flow<'_>,
    live: bool,
    detail: bool,
) -> (Vec<Value>, usize, usize) {
    let steps = flow
        .steps
        .iter()
        .take(if detail { flow.steps.len() } else { 0 })
        .enumerate()
        .map(|(id, step)| receipt_projection(project, id, step, flow.started_at, live))
        .collect();
    let completed = flow
        .steps
        .iter()
        .filter(|step| step.state == State::Done)
        .count();
    (steps, completed, flow.steps.len())
}

fn planned_step(id: usize, step: &Step, executor: &str, reviewing: bool) -> Value {
    let (state, status) = if reviewing {
        ("waiting", "Aguardando revisão do plano")
    } else {
        ("idle", "Sem execução")
    };
    json!({
        "id": id, "role": excerpt(&step.role, 192), "executor": excerpt(executor, 160),
        "status": status, "state": state, "activity": status, "updatedAt": null,
        "dependsOn": step.after, "taskId": null, "attention": false,
    })
}

fn display_project(project: &Project) -> String {
    if project.dir.file_name().is_none() && !project.standalone {
        return "Projeto".into();
    }
    excerpt(&project.name(), 256)
}

pub(super) fn team_text(
    project: &Project,
    parent: Option<&Meta>,
    worker: Option<&Meta>,
    input: &str,
    limit: usize,
) -> String {
    let mut text = Cow::Borrowed(input);
    let paths = worker
        .into_iter()
        .chain(parent)
        .map(|meta| (meta.directory(&project.dir), "[pasta de trabalho]"))
        .chain(std::iter::once((
            project.dir.as_path(),
            "[pasta do projeto]",
        )));
    for (path, replacement) in paths {
        let path = path.to_string_lossy();
        if path.len() > 1 && text.contains(path.as_ref()) {
            text = Cow::Owned(text.replace(path.as_ref(), replacement));
        }
    }
    if text.len() > limit {
        excerpt(&text, limit)
    } else {
        text.into_owned()
    }
}

fn board_cards(project: &Project, meta: &Meta, room: &Room) -> Vec<Value> {
    room.board
        .cards
        .iter()
        .take(MAX_CARDS)
        .map(|card| {
            let worker = card.last_task.and_then(|id| project.sessions.get(&id));
            let owner = card
                .member
                .and_then(|index| room.team.steps.get(index))
                .map(|step| team_text(project, Some(meta), worker, &step.role, 192));
            let state = match card.status {
                CardStatus::Todo => "todo",
                CardStatus::Doing => "doing",
                CardStatus::Blocked => "blocked",
                CardStatus::Review => "review",
                CardStatus::Done => "done",
            };
            json!({
                "id": card.id,
                "title": team_text(project, Some(meta), worker, &card.title, 512),
                "owner": owner,
                "state": state,
                "running": room.board.active == Some(card.id),
            })
        })
        .collect()
}

fn display_goal<'a>(goal: &'a str, card_title: Option<&'a str>, detail: bool) -> Option<&'a str> {
    match card_title {
        Some(title) => detail.then_some(title),
        None => Some(goal),
    }
}

impl App {
    pub(in crate::ui) fn remote_team_creation_options(&self) -> Value {
        let templates: Vec<_> = self.state.teams.iter().enumerate().filter_map(|(id, template)| {
            template.validate().ok()?;
            let roles: Vec<_> = template.steps.iter().map(|step| excerpt(&step.role, 192)).collect();
            Some(json!({"id": id, "name": template.name, "roles": roles, "version": template_version(template)?}))
        }).collect();
        let coordinators: Vec<_> = self
            .catalog
            .agents
            .iter()
            .filter(|agent| can_coordinate(agent))
            .map(|agent| json!({"id": agent.id, "name": excerpt(&agent.caption(), 160)}))
            .collect();
        let projects: Vec<_> = self.state.projects.iter().enumerate().filter_map(|(id, project)| {
            Some(json!({"id": id, "name": display_project(project), "version": project_version(id, project)?}))
        }).collect();
        let mut data = json!({});
        data["templates"] = Value::Array(templates);
        data["coordinators"] = Value::Array(coordinators);
        data["projects"] = Value::Array(projects);
        data
    }

    pub(in crate::ui) fn remote_team_create(
        &mut self,
        request: RemoteTeamCreation<'_>,
        ctx: &egui::Context,
    ) -> Result<String, String> {
        if self.quit || self.dialog.is_some() {
            return Err("Conclua a operação aberta no computador antes de criar a sala.".into());
        }
        let team = self
            .state
            .teams
            .get(request.template)
            .filter(|team| template_version(team).as_deref() == Some(request.version))
            .ok_or("A equipe mudou. Atualize o painel e selecione a equipe novamente.")?;
        team.validate()?;
        if !self
            .catalog
            .agents
            .iter()
            .any(|agent| agent.id == request.agent && can_coordinate(agent))
        {
            return Err(
                "O perfil selecionado não está disponível para orquestrar esta sala.".into(),
            );
        }
        let location = if let Some(index) = request.project {
            let project = self
                .state
                .projects
                .get(index)
                .filter(|project| !project.standalone)
                .ok_or("Projeto indisponível.")?;
            if project_version(index, project).as_deref() != request.project_version {
                return Err("O projeto mudou ou está indisponível. Atualize o painel e selecione novamente.".into());
            }
            Folder::resolve(&project.dir).map_err(|_| "Pasta do projeto indisponível.")?;
            TaskLocation::Project(index, None)
        } else {
            if request.project_version.is_some() {
                return Err("Seleção de projeto inválida. Selecione o projeto novamente.".into());
            }
            TaskLocation::Standalone
        };
        let name = request.name.trim();
        if name.chars().count() > 96 || name.chars().any(char::is_control) {
            return Err("Use um nome de sala de até 96 caracteres em uma linha.".into());
        }
        let name = if name.is_empty() {
            format!("{} · {}", team.name, self.state.next)
        } else {
            name.to_owned()
        };
        let room = Room::new(team.clone(), request.agent.to_owned());
        let task = self.create_task(ctx, request.agent, &name, Mode::Chat, location, TaskFocus::PreserveDesktop)
            .map_err(|_| "Não foi possível criar a sala de equipe. Confira o perfil e a pasta do projeto.")?;
        let meta = self
            .state
            .projects
            .iter_mut()
            .find_map(|project| project.sessions.get_mut(&task))
            .expect("create_task registers the new conversation");
        meta.team_chat = Some(room);
        ctx.request_repaint();
        Ok(format!("room:{task}"))
    }

    pub(in crate::ui) fn remote_team_summaries(&self) -> Vec<Value> {
        let mut entries: Vec<_> = self
            .state
            .projects
            .iter()
            .enumerate()
            .flat_map(|(index, project)| {
                team_views(project)
                    .map(move |team| (self.team_activity_summary(project, team), index, team))
            })
            .collect();
        limit_team_summaries(&mut entries);
        entries
            .into_iter()
            .map(|(activity, index, team)| self.team_projection(index, team, activity, false))
            .collect()
    }

    pub(in crate::ui) fn remote_team_detail(&self, id: &str) -> Option<Value> {
        let (kind, task) = id.split_once(':')?;
        let task = task.parse::<u64>().ok()?;
        self.state
            .projects
            .iter()
            .enumerate()
            .find_map(|(index, project)| {
                let team = team_view(project, kind, task)?;
                Some(self.team_projection(
                    index,
                    team,
                    self.team_activity_summary(project, team),
                    true,
                ))
            })
    }

    pub(in crate::ui) fn remote_team_send(
        &mut self,
        id: &str,
        text: &str,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let task = id
            .strip_prefix("room:")
            .and_then(|s| s.parse().ok())
            .ok_or("Conversa de equipe indisponível.")?;
        let index = self
            .state
            .projects
            .iter()
            .position(|project| {
                project
                    .sessions
                    .get(&task)
                    .is_some_and(|meta| meta.team_chat.is_some())
            })
            .ok_or("Conversa de equipe indisponível.")?;
        if let Some(reason) = self.remote_team_input_blocked(index, task) {
            return Err(reason.into());
        }
        self.submit_team_message(ctx, index, task, text, true)
            .map_err(|reason| {
                let project = &self.state.projects[index];
                team_text(project, project.sessions.get(&task), None, &reason, 512)
            })
    }

    fn remote_team_input_blocked(&self, index: usize, task: u64) -> Option<&'static str> {
        if self.quit || self.dialog.is_some() {
            return Some("Conclua a operação aberta no computador antes de enviar.");
        }
        if self.scan.is_some() {
            return Some("Aguarde a verificação das CLIs.");
        }
        self.team_message_blocked(index, task)
    }

    fn team_activity_summary(&self, project: &Project, team: Team<'_>) -> Activity {
        let (waiting, running, updated_at) = match team {
            Team::Room(task, meta, room) => {
                let live = self
                    .teams
                    .live
                    .get(&task)
                    .is_some_and(|live| live.room == Some(task));
                let waiting = matches!(self.teams.pending.get(&task), Some(Pending::Review(_)))
                    || (live
                        && room
                            .run
                            .as_ref()
                            .is_some_and(|run| run.steps.iter().any(attention)));
                let running = room.pending || room.run.as_ref().is_some_and(Run::active);
                let updated = room
                    .posts
                    .iter()
                    .rev()
                    .find_map(|post| post.time)
                    .max(message_time(meta));
                (
                    waiting,
                    running,
                    updated.max(
                        room.run
                            .as_ref()
                            .and_then(|run| flow_time(project, &Flow::from(run))),
                    ),
                )
            }
            Team::Run(run) => {
                let waiting = self
                    .teams
                    .live
                    .get(&run.parent)
                    .is_some_and(|live| live.room.is_none())
                    && run.steps.iter().any(attention);
                (waiting, run.active(), flow_time(project, &Flow::from(run)))
            }
            Team::Archived(entry) => (false, false, flow_time(project, &Flow::from(entry))),
        };
        Activity {
            attention: waiting,
            running,
            updated_at,
        }
    }

    fn team_projection(
        &self,
        index: usize,
        team: Team<'_>,
        activity: Activity,
        detail: bool,
    ) -> Value {
        let project = &self.state.projects[index];
        let task = team.task();
        let Activity {
            attention,
            running,
            updated_at,
        } = activity;
        let (name, flow, review) = match team {
            Team::Room(_, meta, room) => (
                meta.name.as_str(),
                room.run.as_ref().map(Flow::from),
                match self.teams.pending.get(&task) {
                    Some(Pending::Review(review)) => Some(review),
                    _ => None,
                },
            ),
            Team::Run(run) => (run.name.as_str(), Some(Flow::from(run)), None),
            Team::Archived(entry) => (entry.name.as_str(), Some(Flow::from(entry)), None),
        };
        let live = running && !matches!(team, Team::Archived(_));
        let mut goal = flow
            .as_ref()
            .and_then(|flow| display_goal(flow.goal, flow.card_title, detail));
        let mut started_at = flow.as_ref().and_then(|flow| flow.started_at);
        let (state, status, completed, total, steps) = if let Some(review) = review {
            goal = display_goal(
                &review.launch.goal,
                review
                    .launch
                    .continuity
                    .card
                    .as_ref()
                    .map(|card| card.title.as_str()),
                detail,
            );
            started_at = None;
            let steps = review
                .launch
                .team
                .steps
                .iter()
                .zip(&review.launch.profiles)
                .take(if detail {
                    review.launch.team.steps.len()
                } else {
                    0
                })
                .enumerate()
                .map(|(id, (step, agent))| planned_step(id, step, &executor(step, agent), true))
                .collect::<Vec<_>>();
            (
                "awaitingReview",
                "Plano pendente",
                0,
                review.launch.team.steps.len(),
                steps,
            )
        } else if let Team::Room(_, _, room) = team
            && room.pending
        {
            let (steps, completed, total) = if let Some(Pending::Asking {
                request,
                summary: false,
                ..
            }) = self.teams.pending.get(&task)
            {
                goal = Some(request);
                started_at = None;
                (Vec::new(), 0, 0)
            } else {
                flow.as_ref().map_or((Vec::new(), 0, 0), |flow| {
                    flow_steps(project, flow, live, detail)
                })
            };
            ("planning", "Orquestrando", completed, total, steps)
        } else if let Some(flow) = &flow {
            let (status, state) = history::status(flow.steps);
            let (steps, completed, total) = flow_steps(project, flow, live, detail);
            (state_key(state), status, completed, total, steps)
        } else {
            let total = match team {
                Team::Room(_, _, room) => room.team.steps.len(),
                _ => 0,
            };
            let steps = match team {
                Team::Room(_, _, room) if detail => room
                    .team
                    .steps
                    .iter()
                    .enumerate()
                    .map(|(id, step)| {
                        let agent = self
                            .catalog
                            .agents
                            .iter()
                            .find(|agent| agent.id == step.agent);
                        let caption = agent.map(|agent| executor(step, agent));
                        planned_step(id, step, caption.as_deref().unwrap_or(&step.agent), false)
                    })
                    .collect(),
                _ => Vec::new(),
            };
            ("idle", "Sem execução", 0, total, steps)
        };
        let mut value = json!({
            "id": team.id(), "kind": team.kind(), "name": excerpt(name, 256),
            "project": display_project(project), "taskId": existing_task(project, Some(task)),
            "state": state, "status": status, "startedAt": started_at, "updatedAt": updated_at,
            "progress": {"completed": completed, "total": total},
            "attention": attention, "running": running,
        });
        value["goal"] = goal.map_or(Value::Null, |goal| {
            Value::String(team_text(
                project,
                project.sessions.get(&task),
                None,
                goal,
                if detail { MESSAGE_BYTES } else { 640 },
            ))
        });
        if detail {
            value["steps"] = Value::Array(steps);
            self.add_mobile_controls(index, team, &mut value);
            let (messages, reason) = match team {
                Team::Room(_, meta, room) => {
                    if !room.board.cards.is_empty() {
                        value["board"] = Value::Array(board_cards(project, meta, room));
                    }
                    let messages = room
                        .posts
                        .iter()
                        .skip(room.posts.len().saturating_sub(MAX_MESSAGES))
                        .map(|post| {
                            let speaker = match post.speaker {
                                Speaker::User => "user",
                                Speaker::Coordinator => "coordinator",
                                Speaker::Member => "member",
                                Speaker::Notice => "notice",
                            };
                            let worker = post.task.and_then(|id| project.sessions.get(&id));
                            let mut message = json!({
                                "speaker": speaker, "name": excerpt(&post.name, 192),
                                "time": post.time, "taskId": existing_task(project, post.task),
                                "state": post.state.map(state_key),
                            });
                            message["text"] = Value::String(team_text(
                                project,
                                Some(meta),
                                worker,
                                &super::visible_post(project, post),
                                MESSAGE_BYTES,
                            ));
                            message
                        })
                        .collect::<Vec<_>>();
                    (messages, self.remote_team_input_blocked(index, task))
                }
                _ => (
                    Vec::new(),
                    Some("Esta execução tem acompanhamento por etapa."),
                ),
            };
            value["messages"] = Value::Array(messages);
            value["composer"] = json!({"enabled": reason.is_none(), "reason": reason});
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::AgentRun;
    use std::path::PathBuf;

    fn template() -> Template {
        Template {
            name: "Entrega".into(),
            steps: vec![
                Step {
                    role: "Implementação".into(),
                    instruction: "Instrução privada".into(),
                    agent: "codex".into(),
                    ..Default::default()
                },
                Step {
                    role: "Validação".into(),
                    instruction: "Outra instrução".into(),
                    agent: "codex".into(),
                    after: vec![0],
                    requires_approval: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    fn meta(name: &str) -> Meta {
        Meta::new(
            name.into(),
            AgentRun {
                agent: "codex".into(),
                tool: "Codex".into(),
            },
        )
    }

    #[test]
    fn active_and_archived_flows_are_keyed_by_parent_and_rooms_have_their_own_key() {
        let template = template();
        let mut project = Project::new("/tmp/project".into());
        let mut room = meta("Sala");
        room.team_chat = Some(Room::new(template.clone(), "codex".into()));
        project.sessions.insert(1, room);

        for (parent, goal) in [(1, "Um"), (2, "Dois"), (2, "Retomada"), (3, "Três")] {
            let mut run = Run::new(parent, &template, goal, false).unwrap();
            run.interrupt_on_restore();
            history::replace(&mut project.team_run, &mut project.team_history, run);
        }
        let mut old = Run::new(3, &template, "Execução anterior", false).unwrap();
        old.interrupt_on_restore();
        history::archive(&mut project.team_history, old);
        let teams: Vec<_> = team_views(&project).collect();
        assert_eq!(
            teams.iter().map(|team| team.id()).collect::<Vec<_>>(),
            ["room:1", "run:3", "run:2", "run:1"]
        );
        assert!(matches!(teams[2], Team::Archived(entry) if entry.goal == "Retomada"));
        assert!(matches!(
            team_view(&project, "room", 1),
            Some(Team::Room(1, ..))
        ));
        assert!(
            matches!(team_view(&project, "run", 1), Some(Team::Archived(entry)) if entry.goal == "Um")
        );
        assert!(
            matches!(team_view(&project, "run", 2), Some(Team::Archived(entry)) if entry.goal == "Retomada")
        );
        assert!(
            matches!(team_view(&project, "run", 3), Some(Team::Run(run)) if run.goal == "Três")
        );
        assert!(team_view(&project, "room", 2).is_none());
        assert!(team_view(&project, "run", 4).is_none());
        assert!(team_view(&project, "archived", 2).is_none());
    }

    #[test]
    fn team_summary_limit_preserves_attention_activity_and_recent_task_order() {
        let mut parent = meta("Sala");
        parent.team_chat = Some(Room::new(template(), "codex".into()));
        let room = parent.team_chat.as_ref().unwrap();
        let run = Run::new(126, &template(), "Empate", false).unwrap();
        let mut entries: Vec<_> = (0..128)
            .map(|id| {
                (
                    Activity {
                        attention: id == 3,
                        running: id == 4,
                        updated_at: (id % 2 == 0).then_some(0),
                    },
                    0,
                    Team::Room(id, &parent, room),
                )
            })
            .collect();
        entries.push((
            Activity {
                attention: false,
                running: false,
                updated_at: Some(0),
            },
            0,
            Team::Run(&run),
        ));

        limit_team_summaries(&mut entries);
        let ids: Vec<_> = entries.iter().map(|(_, _, team)| team.id()).collect();
        let expected = ["room:3", "room:4", "run:126"].map(String::from);
        assert_eq!(ids.len(), MAX_TEAMS);
        assert_eq!(&ids[..expected.len()], &expected);
        assert_eq!(
            ids[expected.len()..],
            (6..=126)
                .rev()
                .step_by(2)
                .map(|id| format!("room:{id}"))
                .collect::<Vec<_>>()
        );

        entries.truncate(3);
        entries.reverse();
        limit_team_summaries(&mut entries);
        assert_eq!(
            entries
                .iter()
                .map(|(_, _, team)| team.id())
                .collect::<Vec<_>>(),
            expected
        );
    }

    #[test]
    fn receipt_projection_shows_dependencies_and_existing_tasks_without_private_receipt_data() {
        let mut project = Project::new("/private/work/project".into());
        let mut worker = meta("Implementação");
        let mut history = crate::chat::History::default();
        history.append_user_with_files("Instrução privada".into(), Some(90), Vec::new());
        worker.chat = Some(history);
        project.sessions.insert(7, worker);
        let mut run = Run::new(1, &template(), "Verificar /private/work/project", false).unwrap();
        run.info.location = "internal-folder-id".into();
        run.info.started_at = Some(50);
        run.steps[0].task = Some(7);
        run.steps[0].state = State::Done;
        run.steps[1].task = Some(8);
        run.steps[1].state = State::AwaitingApproval;
        run.steps[1].error = Some("private diagnostic".into());

        let flow = Flow::from(&run);
        let (steps, completed, total) = flow_steps(&project, &flow, true, true);
        assert_eq!(total, 2);
        assert_eq!(
            flow_steps(&project, &flow, true, false),
            (vec![], completed, total)
        );
        assert_eq!(completed, 1);
        assert_eq!(steps[0]["taskId"], 7);
        assert_eq!(steps[0]["updatedAt"], 90);
        assert_eq!(steps[1]["dependsOn"], json!([0]));
        assert_eq!(steps[1]["state"], "awaitingApproval");
        assert_eq!(steps[1]["attention"], true);
        assert!(steps[1]["taskId"].is_null());
        assert!(!steps[1].to_string().contains("private diagnostic"));
        assert!(!steps[0].to_string().contains("Instrução privada"));

        history::archive(&mut project.team_history, run);
        let archived = Flow::from(&project.team_history[0]);
        let (steps, _, _) = flow_steps(&project, &archived, false, true);
        assert_eq!(steps[1]["attention"], false);
        assert!(!json!(steps).to_string().contains("internal-folder-id"));
        assert!(!json!(steps).to_string().contains("/private/work/project"));
    }

    #[test]
    fn room_text_masks_bound_directories_and_preserves_unicode_within_the_limit() {
        let project = Project::new("/private/project".into());
        let mut parent = meta("Sala");
        parent.local_dir = Some("/private/project/room".into());
        let mut worker = meta("Validação");
        worker.local_dir = Some("/private/worker".into());
        let text = format!(
            "Veja /private/worker, /private/project/room e /private/project {}",
            "á".repeat(1000)
        );
        let result = team_text(&project, Some(&parent), Some(&worker), &text, 400);
        assert!(!result.contains("/private"));
        assert!(result.contains("[pasta do projeto]"));
        assert!(result.ends_with('á'));
        assert!(result.len() <= 411);
    }

    #[test]
    fn long_room_text_is_redacted_before_excerpting_either_end() {
        let project = Project::new("/private/project".into());
        let long = "á".repeat(1200);
        let text = format!("/private/project {long} /private/project");
        let expected = format!("[pasta do projeto] {long} [pasta do projeto]");
        assert_eq!(
            team_text(&project, None, None, &text, 120),
            excerpt(&expected, 120)
        );
        assert_eq!(team_text(&project, None, None, &text, usize::MAX), expected);
        assert_eq!(
            team_text(&project, None, None, &long, 120),
            excerpt(&long, 120)
        );
    }

    #[test]
    fn board_projection_omits_private_fields_and_distinguishes_the_running_card() {
        let mut project = Project::new("/private/project".into());
        let parent = meta("Sala");
        let mut worker = meta("Validação");
        worker.local_dir = Some("/private/worker".into());
        project.sessions.insert(7, worker);
        let mut team = template();
        team.steps[0].role = "Validação /private/project".into();
        let mut room = Room::new(team, "codex".into());
        let card = room
            .board
            .create(
                &room.team,
                "Revisar /private/worker",
                "Descrição privada",
                Some(0),
            )
            .unwrap();
        room.board.cards[0].last_task = Some(7);
        room.board.begin(card).unwrap();
        assert_eq!(
            board_cards(&project, &parent, &room),
            vec![json!({
                "id": card,
                "title": "Revisar [pasta de trabalho]",
                "owner": "Validação [pasta de trabalho]",
                "state": "doing",
                "running": true,
            })]
        );
    }

    #[test]
    fn creation_version_tracks_the_selected_template_and_project_directory() {
        let mut candidate = template();
        let version = template_version(&candidate).unwrap();
        assert_eq!(
            template_version(&candidate).as_deref(),
            Some(version.as_str())
        );
        candidate.steps[1].after.clear();
        assert_ne!(
            template_version(&candidate).as_deref(),
            Some(version.as_str())
        );

        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let first = Project::new(root.join("src"));
        let second = Project::new(root.join("assets"));
        assert_ne!(project_version(0, &first), project_version(0, &second));
        assert_ne!(project_version(0, &first), project_version(1, &first));
        let mut standalone = first;
        standalone.standalone = true;
        assert!(project_version(0, &standalone).is_none());
    }
}
