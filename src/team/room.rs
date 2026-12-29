//! Persistent chat data. Authorizations, approved plans and active CLI handles
//! deliberately live only in the desktop controller.
use super::{Run, State, Template};
use crate::chat::{excerpt, now_timestamp};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub(crate) mod mailbox;

#[derive(Clone, Serialize, Deserialize)]
pub struct Room {
    #[serde(
        default,
        skip_serializing_if = "super::collaboration::Discussion::is_empty"
    )]
    pub(crate) discussion: super::collaboration::Discussion,
    #[serde(default, skip_serializing_if = "mailbox::Mailbox::is_empty")]
    pub(crate) mailbox: mailbox::Mailbox,
    #[serde(default, skip_serializing_if = "super::telegram::History::is_empty")]
    pub(crate) telegram: super::telegram::History,
    pub team: Template,
    pub coordinator: String,
    #[serde(default, skip_serializing_if = "super::board::Board::is_empty")]
    pub(crate) board: super::board::Board,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) persistent: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) agents: Vec<RoleSession>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub draft: String,
    #[serde(default)]
    pub posts: VecDeque<Post>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Run>,
    /// Other live cards in the same room. Only the focused run drives the Flow tab.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) parallel: std::collections::BTreeMap<u64, Run>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<super::history::Entry>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
}

/// A bookmark to a completed conversation, never permission to start a turn.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RoleSession {
    pub member: usize,
    pub task: u64,
    pub messages: usize,
    pub identity: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Speaker {
    User,
    Coordinator,
    Member,
    Notice,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Post {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) starts_round: bool,
    pub speaker: Speaker,
    pub name: String,
    pub text: String,
    pub time: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<State>,
}

impl Room {
    pub fn new(mut team: Template, coordinator: String) -> Self {
        // A full local skill has one executor: the orchestrator selected for
        // this room. Never carry model flags over to a different profile.
        if let [step] = team.steps.as_mut_slice()
            && step.skill_entry.is_some()
            && step.agent != coordinator
        {
            step.agent.clone_from(&coordinator);
            step.model = None;
            step.effort = None;
        }
        Self {
            discussion: Default::default(),
            mailbox: Default::default(),
            telegram: Default::default(),
            team,
            coordinator,
            board: Default::default(),
            persistent: false,
            agents: Vec::new(),
            draft: String::new(),
            posts: VecDeque::new(),
            run: None,
            parallel: Default::default(),
            history: Vec::new(),
            pending: false,
        }
    }
    pub fn add(&mut self, speaker: Speaker, text: &str) {
        let name = match speaker {
            Speaker::User => "Você",
            Speaker::Coordinator => "Orquestrador",
            Speaker::Notice => "Equipe",
            Speaker::Member => "Agente",
        };
        self.push(Post {
            starts_round: false,
            speaker,
            name: name.into(),
            text: text.into(),
            time: now_timestamp(),
            task: None,
            state: None,
        });
    }
    pub fn push(&mut self, mut post: Post) {
        post.text = excerpt(&post.text, 24 * 1024);
        self.posts.push_back(post);
        let mut bytes = self.posts.iter().map(|p| p.text.len()).sum::<usize>();
        while self.posts.len() > 160 || bytes > 384 * 1024 {
            bytes -= self.posts.pop_front().unwrap().text.len();
        }
    }
    pub(crate) fn start_round(&mut self, roles: &str, continued: Option<u64>) {
        let notice = match continued {
            Some(task) => format!("Continuação da conversa #{task} com {roles}."),
            None => format!("Rodada iniciada com {roles}."),
        };
        self.add(Speaker::Notice, &notice);
        if let Some(post) = self.posts.back_mut() {
            post.starts_round = true;
        }
    }
    pub fn sync_states(&mut self, run: &Run) {
        for item in &run.steps {
            if let Some(task) = item.task
                && let Some(post) = self
                    .posts
                    .iter_mut()
                    .rev()
                    .take_while(|p| !p.starts_round)
                    .find(|p| p.task == Some(task))
            {
                post.state = Some(item.state);
            }
        }
    }
    pub fn interrupt(&mut self) {
        let active = self.run.as_ref().is_some_and(Run::active);
        if self.board.column_running {
            let task = if self.pending {
                None
            } else {
                self.run
                    .as_ref()
                    .and_then(|run| run.steps.iter().rev().find_map(|s| s.owner_task()))
            };
            self.board.finish_flow(task,None,Some("Execução interrompida ao fechar. Confira a conversa antes de repetir o cartão."));
        } else if self.board.active.is_some() {
            let task = self
                .run
                .as_ref()
                .and_then(|run| run.steps.last()?.owner_task());
            let complete = self.run.as_ref().is_some_and(|r| {
                !r.steps.is_empty() && r.steps.iter().all(|step| step.state == State::Done)
            });
            self.board.finish(complete, task);
        }
        for (card, mut run) in std::mem::take(&mut self.parallel) {
            run.interrupt_on_restore();
            self.board.active = Some(card);
            let task = run.steps.iter().rev().find_map(|s| s.owner_task());
            self.board.finish_flow(task, None, Some("Execução paralela interrompida ao fechar. Confira a conversa antes de repetir."));
            super::history::archive(&mut self.history, run);
        }
        if let Some(mut run) = self.run.take() {
            run.interrupt_on_restore();
            self.sync_states(&run);
            self.run = Some(run);
        }
        if std::mem::take(&mut self.pending) || active {
            self.add(Speaker::Notice,"Rodada interrompida ao fechar o Clodagy. Confira as conversas antes de fazer um novo pedido.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::Step;

    fn room() -> Room {
        Room::new(
            Template {
                name: "Oficina".into(),
                steps: vec![Step {
                    role: "Pesquisa".into(),
                    agent: "codex".into(),
                    instruction: "Pesquise".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            "codex".into(),
        )
    }

    #[test]
    fn a_new_skill_room_uses_its_chosen_profile_without_editing_the_saved_team() {
        let mut team = room().team;
        team.steps[0].effort = Some("high".into());
        let standard = Room::new(team.clone(), "outro".into());
        assert!(standard.team == team);
        team.steps[0].skill_entry = Some("/local/SKILL.md".into());
        team.steps[0].model =
            Some(serde_json::from_str(r#"{"id":"local","name":"Local"}"#).unwrap());
        assert!(Room::new(team.clone(), "codex".into()).team == team);
        let chosen = Room::new(team.clone(), "outro".into());
        let step = &chosen.team.steps[0];
        assert_eq!(step.agent, chosen.coordinator);
        assert!(step.model.is_none() && step.effort.is_none());
        assert_eq!(step.skill_entry, team.steps[0].skill_entry);
        assert_eq!(team.steps[0].agent, "codex");
    }

    #[test]
    fn old_rooms_load_with_an_empty_board_and_no_bookmarks() {
        let saved = serde_json::to_value(room()).unwrap();
        for key in ["persistent", "board", "agents", "mailbox", "telegram"] {
            assert!(saved.get(key).is_none());
        }
        let restored: Room = serde_json::from_value(saved).unwrap();
        assert!(!restored.persistent && restored.agents.is_empty() && restored.board.is_empty());
        assert!(restored.mailbox.is_empty());
    }

    #[test]
    fn interrupted_siblings_keep_distinct_task_links_and_never_restart() {
        let mut chat = room();
        for n in 1..=3 {
            let title = format!("Cartão {n}");
            let id = chat.board.create(&chat.team, &title, "", Some(0)).unwrap();
            let mut run = Run::new(1, &chat.team, &title, false).unwrap();
            run.steps[0].state = State::Running;
            run.steps[0].task = Some(20 + n);
            if n == 1 {
                chat.board.begin_column(id, 0).unwrap();
                chat.run = Some(run);
            } else {
                chat.board.cards.last_mut().unwrap().status = super::super::board::Status::Doing;
                chat.parallel.insert(id, run);
            }
        }
        let mut saved: Room = serde_json::from_slice(&serde_json::to_vec(&chat).unwrap()).unwrap();
        saved.interrupt();
        saved.interrupt();
        assert!(saved.parallel.is_empty() && saved.board.active.is_none());
        assert_eq!(saved.history.len(), 2);
        for card in saved.board.cards {
            assert_eq!(card.status, super::super::board::Status::Blocked);
            assert_eq!(card.last_task, Some(20 + card.id));
        }
    }

    #[test]
    fn restore_reconciles_a_card_even_if_closed_before_the_last_ui_poll() {
        use crate::team::board::Status;
        for (state, expected) in [
            (State::Running, Status::Blocked),
            (State::Done, Status::Done),
            (State::Failed, Status::Blocked),
            (State::AwaitingVerdict, Status::Blocked),
        ] {
            let mut chat = room();
            let id = chat
                .board
                .create(&chat.team, "Verificar", "teste", Some(0))
                .unwrap();
            chat.board.begin(id).unwrap();
            let mut run = Run::new(1, &chat.team, "Verificar", false).unwrap();
            run.steps[0].state = state;
            run.steps[0].task = Some(22);
            chat.run = Some(run);
            let mut saved: Room =
                serde_json::from_slice(&serde_json::to_vec(&chat).unwrap()).unwrap();
            saved.interrupt();
            saved.interrupt();
            let card = saved.board.get(id).unwrap();
            assert_eq!(card.last_task, Some(22));
            assert_eq!(card.status, expected);
            assert!(saved.board.active.is_none());
            assert!(!saved.run.unwrap().active());
        }
    }

    #[test]
    fn reused_task_does_not_overwrite_the_previous_round_post() {
        let mut chat = room();
        let mut run = Run::new(1, &chat.team, "Novo pedido", false).unwrap();
        run.steps[0].task = Some(22);
        run.steps[0].state = State::Running;
        chat.add(Speaker::Member, "Primeiro pedido");
        chat.posts[0].task = Some(22);
        chat.posts[0].state = Some(State::Done);
        chat.start_round("Pesquisa", None);
        chat.sync_states(&run);
        assert_eq!(chat.posts[0].state, Some(State::Done));
    }

    #[test]
    fn restored_plan_never_dispatches_a_new_member() {
        let t = Template {
            name: "Entrega".into(),
            steps: vec![Step {
                role: "QA".into(),
                agent: "codex".into(),
                instruction: "Testar".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut chat = Room::new(t.clone(), "codex".into());
        chat.run = Some(Run::new(12, &t, "Teste", false).unwrap());
        chat.pending = true;
        chat.draft = "outro pedido".into();
        let mut saved: Room = serde_json::from_str(&serde_json::to_string(&chat).unwrap()).unwrap();
        saved.interrupt();
        saved.interrupt();
        assert!(!saved.pending);
        assert!(!saved.run.unwrap().active());
        assert_eq!(saved.draft, "outro pedido");
        assert_eq!(saved.posts.len(), 1);
    }

    #[test]
    fn room_history_is_bounded_and_keeps_recent_unicode() {
        let mut chat = Room::new(Template::default(), "codex".into());
        for _ in 0..200 {
            chat.add(Speaker::User, "histórico");
        }
        assert_eq!(chat.posts.len(), 160);
        for _ in 0..24 {
            chat.add(Speaker::Coordinator, &"á".repeat(32000));
        }
        assert!(chat.posts.iter().map(|p| p.text.len()).sum::<usize>() <= 384 * 1024);
        assert!(chat.posts.back().unwrap().text.ends_with('á'));
    }
}
