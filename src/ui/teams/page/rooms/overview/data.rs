use super::*;
use crate::team::history;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Row {
    pub(super) project: usize,
    pub(super) id: u64,
    pub(super) room: bool,
    pub(super) project_name: String,
    pub(super) title: String,
    pub(super) subtitle: String,
    pub(super) status: String,
    pub(super) state: Option<State>,
    pub(super) unread: usize,
    pub(super) cards: usize,
    pub(super) attention: bool,
    pub(super) running: bool,
    pub(super) step: Option<usize>,
    pub(super) approval: Option<u64>,
    pub(super) plan: bool,
    pub(super) finished: bool,
    pub(super) closed: bool,
}

type Decisions = HashMap<(usize, u64, Option<u64>), DecisionKind>;

#[derive(Clone, Copy, Default)]
struct ChatActivity {
    busy: bool,
    approval: bool,
}

pub(super) fn collect(app: &App) -> Vec<Row> {
    let decisions = index_decisions(
        app.team_decisions_ref()
            .iter()
            .filter(|item| app.decision_current(item)),
    );
    collect_rows(
        &app.state.projects,
        &decisions,
        |run| app.conversation_status(run),
        |task| {
            app.chats
                .get(&task)
                .map_or_else(ChatActivity::default, |chat| ChatActivity {
                    busy: chat.busy,
                    approval: !chat.terminal && chat.approval_description().is_some(),
                })
        },
    )
}

fn index_decisions<'a>(items: impl Iterator<Item = &'a TeamDecision>) -> Decisions {
    let mut decisions = Decisions::new();
    for item in items {
        let decision = decisions
            .entry((item.project, item.parent, item.room))
            .or_insert(item.kind);
        if item.kind == DecisionKind::Plan {
            *decision = item.kind;
        }
    }
    decisions
}

fn collect_rows(
    projects: &[Project],
    decisions: &Decisions,
    run_status: impl Fn(&Run) -> (&'static str, State),
    chat_activity: impl Fn(u64) -> ChatActivity,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for (index, project) in projects.iter().enumerate() {
        let project_name = project.name();
        let project_chat = |task| {
            if project
                .sessions
                .get(&task)
                .is_some_and(|meta| meta.chat.is_some())
            {
                chat_activity(task)
            } else {
                ChatActivity::default()
            }
        };
        if let Some(run) = project
            .team_run
            .as_ref()
            .filter(|run| project.sessions.contains_key(&run.parent))
        {
            let id = run.parent;
            let mut row = Row {
                project: index,
                id,
                project_name: project_name.clone(),
                title: run.name.clone(),
                finished: project.sessions[&id].finished,
                closed: project.sessions[&id].team_finished(),
                subtitle: excerpt(&run.goal, 150),
                ..Row::default()
            };
            row.observe(
                Some(run),
                decisions.get(&(index, id, None)).copied(),
                false,
                &run_status,
                &project_chat,
            );
            rows.push(row);
        }
        for (&id, meta) in project.sessions.iter().rev() {
            let Some(room) = meta.team_chat.as_ref() else {
                continue;
            };
            let mut row = Row {
                project: index,
                id,
                room: true,
                project_name: project_name.clone(),
                title: meta.name.clone(),
                subtitle: room.team.name.clone(),
                unread: room.mailbox.unread(),
                cards: room.board.cards.len(),
                finished: meta.finished,
                closed: meta.team_finished(),
                ..Row::default()
            };
            row.observe(
                room.run.as_ref().filter(|run| run.parent == id),
                decisions.get(&(index, id, Some(id))).copied(),
                room.pending,
                &run_status,
                &project_chat,
            );
            rows.push(row);
        }
    }
    rows.sort_by_key(|row| (row.closed, !row.attention, !row.running, row.unread == 0));
    rows
}

impl Row {
    fn observe(
        &mut self,
        run: Option<&Run>,
        decision: Option<DecisionKind>,
        coordinating: bool,
        run_status: &impl Fn(&Run) -> (&'static str, State),
        chat_activity: &impl Fn(u64) -> ChatActivity,
    ) {
        if self.closed {
            self.status = "Finalizada".to_owned();
            return;
        }

        self.plan = decision == Some(DecisionKind::Plan);
        let decision_step = match decision {
            Some(DecisionKind::Release(index) | DecisionKind::Verdict(index)) => Some(index),
            _ => None,
        };
        let coordinator = if self.room {
            chat_activity(self.id)
        } else {
            ChatActivity::default()
        };
        self.approval = coordinator.approval.then_some(self.id);
        let mut approval_step = None;
        let mut active = None;
        let mut checking = None;
        let mut failed = None;
        let mut waiting = None;
        if let Some(run) = run {
            for (index, step) in run.steps.iter().enumerate() {
                let chat = step.task.map_or_else(ChatActivity::default, chat_activity);
                if chat.approval {
                    if self.approval.is_none() {
                        self.approval = step.task;
                        approval_step = Some(index);
                    }
                } else if chat.busy || step.state == State::Running {
                    active.get_or_insert(index);
                }
                if acceptance::checking(step) {
                    checking.get_or_insert(index);
                }
                match step.state {
                    State::Failed | State::Rejected | State::Interrupted | State::Blocked => {
                        failed.get_or_insert(index);
                    }
                    State::Waiting => {
                        waiting.get_or_insert(index);
                    }
                    _ => {}
                }
            }
        }
        let fresh_turn = !self.plan && !coordinator.approval && (coordinating || coordinator.busy);
        self.attention = self.plan
            || self.approval.is_some()
            || decision_step.is_some()
            || (failed.is_some() && !fresh_turn);
        self.running = fresh_turn || active.is_some() || checking.is_some();
        self.step = decision_step
            .or(approval_step)
            .or(failed)
            .or(checking)
            .or(active)
            .or(waiting);

        let receipt_status = |index| {
            let step = run?.steps.get(index)?;
            Some(history::status(std::slice::from_ref(step)))
        };
        let status = if self.plan {
            Some(("Plano aguardando confirmação", State::AwaitingApproval))
        } else if self.approval.is_some() {
            Some(("Aguardando aprovação da CLI", State::AwaitingApproval))
        } else if decision_step.is_some() {
            decision_step.and_then(receipt_status)
        } else if fresh_turn {
            Some((
                if coordinating {
                    "Orquestrando"
                } else {
                    "Respondendo"
                },
                State::Running,
            ))
        } else if failed.is_some() {
            failed.and_then(receipt_status)
        } else if checking.is_some() {
            Some(("Em verificação", State::Running))
        } else {
            run.map(run_status)
        };
        if self.room && self.finished && !self.running && !self.attention {
            self.status = "Arquivada".to_owned();
        } else if let Some((label, state)) = status {
            self.status = label.to_owned();
            self.state = Some(state);
        } else {
            self.status = "Sem rodada".to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        team::room::mailbox,
        workspace::{AgentRun, Meta},
    };

    fn team() -> Template {
        Template {
            name: "Oficina".into(),
            steps: vec![Step {
                role: "Revisão".into(),
                agent: "codex".into(),
                instruction: "Conferir o resultado".into(),
                ..Step::default()
            }],
            ..Template::default()
        }
    }

    fn task(name: &str, parent: Option<u64>) -> Meta {
        let mut meta = Meta::new(
            name.to_owned(),
            AgentRun {
                agent: "codex".into(),
                tool: "Codex CLI".into(),
            },
        );
        meta.chat = Some(Default::default());
        meta.parent_task = parent;
        meta
    }

    fn room(name: &str) -> Meta {
        let mut meta = task(name, None);
        meta.team_chat = Some(Room::new(team(), "codex".into()));
        meta
    }

    fn run(parent: u64, state: State) -> Run {
        let mut run = Run::new(parent, &team(), "Verificar entrega", false).unwrap();
        run.steps[0].state = state;
        run
    }

    fn status(run: &Run) -> (&'static str, State) {
        history::status(&run.steps)
    }

    #[test]
    fn sorts_attention_workers_and_unread_across_homonymous_projects() {
        let mut first = Project::new("/primeiro/projeto".into());
        first.sessions.insert(1, task("Tarefa principal", None));
        first.team_run = Some(run(1, State::Running));
        first.sessions.insert(2, room("Homônima"));
        first.sessions.insert(3, room("Homônima"));
        mailbox::send(&mut first, 2, 3, "Mensagem privada").unwrap();
        let meta = first.sessions.get_mut(&3).unwrap();
        let archived = meta.team_chat.as_mut().unwrap();
        archived.draft = "Rascunho privado".to_owned();
        archived
            .board
            .create(&archived.team, "Cartão", "Detalhe privado", Some(0))
            .unwrap();
        meta.finished = true;

        let mut second = Project::new("/segundo/projeto".into());
        second.sessions.insert(4, room("Homônima"));
        // A removed parent has no place to open this flow.
        second.team_run = Some(run(99, State::Done));
        let projects = [first, second];
        let before = serde_json::to_value(&projects).unwrap();
        let plan = TeamDecision {
            project: 1,
            parent: 4,
            room: Some(4),
            kind: DecisionKind::Plan,
            name: String::new(),
            goal: "Rascunho privado do plano".into(),
            role: String::new(),
            waiting_since: None,
            blocked: 0,
        };

        let decisions = index_decisions(std::iter::once(&plan));
        let rows = collect_rows(&projects, &decisions, status, |_| ChatActivity::default());
        assert_eq!(
            rows.iter()
                .map(|row| (row.project, row.id))
                .collect::<Vec<_>>(),
            [(1, 4), (0, 1), (0, 3), (0, 2)]
        );
        assert!(rows[0].plan && rows[0].attention && !rows[0].running);
        assert_eq!(rows[0].subtitle, "Oficina");
        assert_eq!(rows[0].project_name, rows[2].project_name);
        assert_eq!(rows[0].title, rows[2].title);
        assert!(!rows[1].room && rows[1].running);
        assert_eq!(rows[1].subtitle, "Verificar entrega");
        assert!(rows[2].finished && !rows[2].attention && !rows[2].running);
        assert_eq!((rows[2].unread, rows[2].cards), (1, 1));
        assert_eq!(rows[2].status, "Arquivada");
        assert_eq!(serde_json::to_value(&projects).unwrap(), before);
    }

    #[test]
    fn only_offers_cli_approvals_for_the_room_coordinator_or_a_current_worker() {
        let mut project = Project::new("/projeto".into());
        project.sessions.insert(1, task("Pai do fluxo", None));
        project.sessions.insert(2, task("Agente do fluxo", Some(1)));
        let mut flow = run(1, State::Done);
        flow.steps[0].task = Some(2);
        project.team_run = Some(flow);
        project.sessions.insert(3, room("Sala"));
        let approvals = |task| ChatActivity {
            busy: true,
            approval: matches!(task, 1 | 3),
        };
        let replying = |_: &Run| ("Respondendo", State::Running);

        let rows = collect_rows(
            std::slice::from_ref(&project),
            &Decisions::new(),
            replying,
            approvals,
        );
        assert_eq!((rows[0].id, rows[0].approval), (3, Some(3)));
        assert!(rows[0].attention && !rows[0].running);
        assert_eq!((rows[1].id, rows[1].approval), (1, None));
        assert_eq!(rows[1].status, "Respondendo");
        assert!(rows[1].running && !rows[1].attention);

        let rows = collect_rows(&[project], &Decisions::new(), replying, |task| {
            ChatActivity {
                busy: true,
                approval: task == 2,
            }
        });
        assert_eq!(
            (rows[0].id, rows[0].approval, rows[0].step),
            (1, Some(2), Some(0))
        );
        assert_eq!(rows[0].status, "Aguardando aprovação da CLI");
        assert!(rows[0].attention && !rows[0].running);
    }

    #[test]
    fn distinguishes_manual_verdict_automatic_verification_and_terminal_errors() {
        let mut project = Project::new("/projeto".into());
        project.sessions.insert(1, task("Pai do fluxo", None));
        let mut flow = run(1, State::AwaitingVerdict);
        flow.steps[0].requires_verdict = true;
        project.team_run = Some(flow);
        let mut decisions = Decisions::from([((0, 1, None), DecisionKind::Verdict(0))]);
        let collect = |project: &Project, decisions: &Decisions| {
            collect_rows(std::slice::from_ref(project), decisions, status, |_| {
                ChatActivity::default()
            })
            .pop()
            .unwrap()
        };
        let row = collect(&project, &decisions);
        assert!(row.attention && !row.running);
        assert_eq!(
            (row.state, row.step),
            (Some(State::AwaitingVerdict), Some(0))
        );

        decisions.clear();
        project.team_run.as_mut().unwrap().steps[0].verdict =
            Some(crate::team::verdict::manual(true, "Confirmado").unwrap());
        let row = collect(&project, &decisions);
        assert!(!row.attention && row.running);
        assert_eq!(row.status, "Em verificação");

        project.team_run.as_mut().unwrap().steps[0].state = State::Failed;
        let row = collect(&project, &decisions);
        assert!(row.attention && !row.running);
        assert_eq!((row.status.as_str(), row.step), ("Com falha", Some(0)));

        project.team_run.as_mut().unwrap().steps[0].state = State::Done;
        let row = collect(&project, &decisions);
        assert!(!row.attention && !row.running);
        assert_eq!(row.status, "Concluída");
    }
}
