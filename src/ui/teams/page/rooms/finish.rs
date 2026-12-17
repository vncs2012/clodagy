//! A team can span several receipts. Only change tasks identified by the
//! selected team's own receipts and their current ownership in this project.
use super::*;
use crate::{
    team::Receipt,
    ui::task_list::TaskStatus,
    workspace::{Meta, Project},
};
use std::collections::BTreeSet;

#[derive(PartialEq, Eq)]
pub(super) struct Change {
    project: usize,
    parent: u64,
    room: bool,
    finish: bool,
    tasks: Vec<u64>,
}

fn members(p: &Project, parent: u64, room: Option<&Room>, run: Option<&Run>) -> BTreeSet<u64> {
    let mut ids = BTreeSet::from([parent]);
    let owned = |task, by| {
        p.sessions.get(&task).is_some_and(|m| {
            m.parent_task == Some(by)
                && m.team_chat.is_none()
                && p.team_run.as_ref().is_none_or(|r| r.parent != task)
        })
    };
    if let Some(room) = room {
        let links = room
            .agents
            .iter()
            .map(|a| a.task)
            .chain(room.posts.iter().filter_map(|post| post.task))
            .chain(room.board.cards.iter().filter_map(|card| card.last_task));
        ids.extend(links.filter(|&task| owned(task, parent)));
    }
    let mut add = |step: &Receipt| {
        if let Some(task) = step.owner_task().filter(|&task| owned(task, parent)) {
            ids.insert(task);
        }
        for link in &step.consultations {
            if ids.contains(&link.caller) && owned(link.task, link.caller) {
                ids.insert(link.task);
            }
        }
        // Validation terminals have no parent link. Require both the
        // receipt and the local recipe runner.
        if let Some(v) = &step.validation
            && p.sessions.get(&v.task).is_some_and(|m| {
                m.original.agent == crate::recipe::AGENT
                    && m.chat.is_none()
                    && m.team_chat.is_none()
                    && m.parent_task.is_none_or(|id| id == parent)
            })
        {
            ids.insert(v.task);
        }
    };
    if let Some(run) = run {
        run.steps.iter().for_each(&mut add);
        for attempt in &run.previous {
            attempt.steps.iter().for_each(&mut add);
        }
    }
    let history = room.map_or(&p.team_history, |r| &r.history);
    for entry in history.iter().filter(|h| h.parent == parent) {
        entry.steps.iter().for_each(&mut add);
    }
    ids
}

const UNAVAILABLE: &str = "A equipe mudou. Confira a seleção novamente.";
const PENDING: &str = "Conclua a rodada ou resolva as pendências da equipe antes de finalizar.";
const BUSY: &str = "Aguarde os agentes e terminais ou resolva as aprovações e mensagens na fila.";

impl Change {
    fn prepare(
        p: &Project,
        project: usize,
        parent: u64,
        room: bool,
        blocked: impl Fn(u64, &Meta) -> bool,
    ) -> Result<Self, &'static str> {
        let meta = p.sessions.get(&parent).ok_or(UNAVAILABLE)?;
        let chat = meta.team_chat.as_ref();
        let run = p.team_view(room.then_some(parent));
        if room != chat.is_some()
            || (!room && run.is_none())
            || run.is_some_and(|r| r.parent != parent)
        {
            return Err(UNAVAILABLE);
        }
        let finish = !meta.team_finished();
        if finish
            && (chat.is_some_and(|r| r.pending || r.board.active.is_some())
                || run.is_some_and(Run::active))
        {
            return Err(PENDING);
        }
        let mut tasks = vec![];
        for id in members(p, parent, chat, run) {
            let task = &p.sessions[&id];
            if finish && (task.turn_pending || !task.message_queue.is_empty() || blocked(id, task))
            {
                return Err(BUSY);
            }
            if id == parent
                || (finish && !task.finished)
                || (!finish
                    && task.finished
                    && meta
                        .finished_team
                        .as_ref()
                        .is_some_and(|closed| closed.contains(&id)))
            {
                tasks.push(id);
            }
        }
        Ok(Self {
            project,
            parent,
            room,
            finish,
            tasks,
        })
    }

    fn apply(self, p: &mut Project) {
        for id in &self.tasks {
            p.sessions.get_mut(id).unwrap().mark_finished(self.finish);
        }
        if self.finish {
            p.sessions.get_mut(&self.parent).unwrap().finished_team = Some(self.tasks);
        }
    }

    pub(super) fn confirm(&self, app: &mut App, ctx: &egui::Context) -> bool {
        let current = app.team_change(self.project, self.parent, self.room);
        let issue = match &current {
            Ok(current) if current == self => None,
            Err(reason) => Some(*reason),
            _ => Some(UNAVAILABLE),
        };
        let mut close = false;
        let mut confirmed = false;
        let modal = style::modal(ctx, ("finish-team", self.parent)).show(ctx, |ui| {
            style::dialog_width(ui, 470.);
            ui.label(RichText::new("Finalizar equipe?").font(style::title_font(20.)));
            if let Some(reason) = issue {
                ui.colored_label(ui.visuals().warn_fg_color, reason);
            } else {
                let p = &app.state.projects[self.project];
                let kind = if self.room { "Sala" } else { "Fluxo" };
                ui.weak(format!("{} · {kind} #{}", p.name(), self.parent));
                ui.strong(if self.room {
                    &p.sessions[&self.parent].name
                } else {
                    &p.team_run.as_ref().unwrap().name
                });
                ui.add_space(6.);
                ui.label(
                    "A equipe sairá da lista lateral. O histórico e os rascunhos serão mantidos.",
                );
                let mut open = self
                    .tasks
                    .iter()
                    .filter(|id| !p.sessions[id].finished)
                    .peekable();
                if open.peek().is_some() {
                    ui.label("Tarefas que irão para Finalizadas");
                    egui::ScrollArea::vertical()
                        .max_height(140.)
                        .show(ui, |ui| {
                            for id in open {
                                ui.label(format!("#{id} · {}", p.sessions[id].name));
                            }
                        });
                }
                ui.weak("Para voltar, use Visão geral → Finalizadas → Reabrir equipe.");
            }
            ui.add_space(8.);
            ui.horizontal_wrapped(|ui| {
                confirmed = style::primary(ui, "Finalizar equipe", issue.is_none()).clicked();
                close = ui.button("Cancelar").clicked();
            });
        });
        if confirmed && let Ok(change) = current {
            app.apply_team_change(change);
        }
        confirmed || close || modal.should_close()
    }
}

impl App {
    pub(super) fn team_change(
        &self,
        project: usize,
        parent: u64,
        room: bool,
    ) -> Result<Change, &'static str> {
        let p = self.state.projects.get(project).ok_or(UNAVAILABLE)?;
        if self.teams.live.contains_key(&parent)
            || self.teams.pending.contains_key(&parent)
            || matches!(
                self.teams.autonomy.get(&parent),
                Some(autonomy::Batch::Active(_))
            )
        {
            return Err(PENDING);
        }
        Change::prepare(p, project, parent, room, |id, task| {
            let chat = self.chats.get(&id);
            chat.is_some_and(|c| c.blocks_team_finish())
                || TaskStatus::observe(id, task, chat, &self.sessions, &self.persistence)
                    .finish_action()
                    .is_none()
        })
    }

    pub(super) fn apply_team_change(&mut self, change: Change) {
        let finish = change.finish;
        let project = change.project;
        change.apply(&mut self.state.projects[project]);
        self.dirty = true;
        self.notice = Some(
            if finish {
                "Equipe finalizada. Histórico preservado."
            } else {
                "Equipe reaberta."
            }
            .into(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        team::consult::Participation,
        workspace::{AgentRun, QueueTarget, QueuedMessage},
    };

    fn sample() -> Project {
        let mut p = Project::new("/projeto".into());
        for (id, owner) in [
            (1, None),
            (2, Some(1)),
            (3, Some(2)),
            (4, Some(3)),
            (5, Some(1)),
            (6, Some(7)),
            (7, None),
        ] {
            let mut m = Meta::new(
                format!("Conversa {id}"),
                AgentRun {
                    agent: "codex".into(),
                    tool: "Codex CLI".into(),
                },
            );
            m.chat = Some(Default::default());
            m.parent_task = owner;
            m.needs_review = true;
            p.sessions.insert(id, m);
        }
        let team = Template {
            name: "Equipe".into(),
            steps: vec![Step {
                role: "Pesquisa".into(),
                instruction: "Conferir".into(),
                agent: "codex".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut run = Run::new(1, &team, "Conferir", false).unwrap();
        let step = &mut run.steps[0];
        step.task = Some(2);
        step.state = State::Done;
        for (caller, task) in [(2, 3), (3, 4), (2, 6)] {
            step.consultations.push(Participation {
                caller,
                task,
                role: "Apoio".into(),
                executor: "codex".into(),
            });
        }
        p.team_run = Some(run);
        p
    }
    fn prepare(p: &Project) -> Result<Change, &'static str> {
        Change::prepare(p, 0, 1, false, |_, _| false)
    }

    #[test]
    fn closes_only_workers_and_owned_support_and_restores_only_open_tasks() {
        let mut p = sample();
        p.sessions.get_mut(&3).unwrap().mark_finished(true);
        let change = prepare(&p).unwrap();
        assert_eq!(change.tasks, [1, 2, 4]);
        change.apply(&mut p);
        for id in 1..=7 {
            assert_eq!(p.sessions[&id].finished, id <= 4);
            assert_eq!(p.sessions[&id].needs_review, id > 4);
        }
        assert!(p.sessions[&1].team_finished());
        let mut restored: Project =
            serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
        prepare(&restored).unwrap().apply(&mut restored);
        for id in 1..=7 {
            assert_eq!(restored.sessions[&id].finished, id == 3);
        }
        assert!(restored.sessions[&1].finished_team.is_none());
    }

    #[test]
    fn running_steps_pending_decisions_and_busy_workers_block_the_entire_change() {
        let mut p = sample();
        for state in [
            State::Running,
            State::Waiting,
            State::AwaitingApproval,
            State::AwaitingVerdict,
        ] {
            p.team_run.as_mut().unwrap().steps[0].state = state;
            assert_eq!(prepare(&p).err(), Some(PENDING));
        }
        p.team_run.as_mut().unwrap().steps[0].state = State::Done;
        assert_eq!(
            Change::prepare(&p, 0, 1, false, |id, _| id == 4).err(),
            Some(BUSY)
        );
        p.sessions.get_mut(&2).unwrap().turn_pending = true;
        assert_eq!(prepare(&p).err(), Some(BUSY));
        let task = p.sessions.get_mut(&2).unwrap();
        task.turn_pending = false;
        task.message_queue.push(QueuedMessage {
            text: "Aguardando".into(),
            unconfirmed: false,
            target: QueueTarget {
                agent: "codex".into(),
                project: "/projeto".into(),
                directory: "/projeto".into(),
                folder_identity: "pasta".into(),
                profile_identity: None,
            },
        });
        assert_eq!(prepare(&p).err(), Some(BUSY));
        assert!(p.sessions.values().all(|m| !m.finished));
    }

    #[test]
    fn changing_members_or_parent_invalidates_confirmation() {
        let mut p = sample();
        let original = prepare(&p).unwrap();
        p.sessions.get_mut(&3).unwrap().parent_task = Some(7);
        let updated = prepare(&p).unwrap();
        assert!(updated != original);
        assert_eq!(updated.tasks, [1, 2]);
        p.team_run.as_mut().unwrap().parent = 7;
        assert_eq!(prepare(&p).err(), Some(UNAVAILABLE));
    }

    #[test]
    fn a_room_without_a_run_can_close_after_the_plan_is_discarded() {
        let mut p = sample();
        p.team_run = None;
        let mut room = Room::new(Template::default(), "codex".into());
        room.pending = true;
        p.sessions.get_mut(&1).unwrap().team_chat = Some(room);
        let check = |p: &Project| Change::prepare(p, 0, 1, true, |_, _| false);
        assert_eq!(check(&p).err(), Some(PENDING));
        p.sessions
            .get_mut(&1)
            .unwrap()
            .team_chat
            .as_mut()
            .unwrap()
            .pending = false;
        let change = check(&p).unwrap();
        assert_eq!(change.tasks, [1]);
        change.apply(&mut p);
        assert!(p.sessions[&1].team_finished() && !p.sessions[&2].finished);
        assert!(prepare(&p).is_err());
    }
}
