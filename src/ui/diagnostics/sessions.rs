use super::super::{App, Page, conversation::Conversation, persistence::Terminals};
use crate::{
    chat::{History, Outcome},
    persistent::Key,
    session::{Session, Status},
    workspace::Project,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum State {
    Failed,
    Interrupted,
    Active,
    Ended,
    Idle,
    Unknown,
}

impl State {
    pub(super) const ALL: [Self; 6] = [
        Self::Active,
        Self::Ended,
        Self::Interrupted,
        Self::Failed,
        Self::Idle,
        Self::Unknown,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Active => "Ativas",
            Self::Ended => "Encerradas",
            Self::Interrupted => "Interrompidas",
            Self::Failed => "Com falha",
            Self::Idle => "Sem execução",
            Self::Unknown => "A confirmar",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Chat,
    Terminal,
    Persistent,
}

impl Kind {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Chat => "Conversa",
            Self::Terminal => "Terminal local",
            Self::Persistent => "Terminal persistente",
        }
    }
}

pub(super) struct Record<'a> {
    pub(super) project: usize,
    pub(super) task: u64,
    pub(super) run: u64,
    pub(super) name: &'a str,
    pub(super) profile: &'a str,
    pub(super) kind: Kind,
    pub(super) state: State,
    pub(super) detail: &'static str,
    pub(super) native_saved: bool,
    pub(super) exit_code: Option<i32>,
}

pub(super) fn collect<'a>(
    projects: &'a [Project],
    chats: &HashMap<u64, Conversation>,
    sessions: &HashMap<u64, Session>,
    persistence: &Terminals,
) -> Vec<Record<'a>> {
    let mut rows = Vec::new();
    for (project, workspace) in projects.iter().enumerate() {
        for (&task, meta) in &workspace.sessions {
            if let Some(history) = &meta.chat {
                let (state, detail) =
                    chat_state(history, chats.get(&task), meta.finished, meta.turn_pending);
                rows.push(Record {
                    project,
                    task,
                    run: task,
                    name: &meta.name,
                    profile: &history.caption,
                    kind: Kind::Chat,
                    state,
                    detail,
                    native_saved: history.native_session.is_some(),
                    exit_code: None,
                });
            }

            for (run, agent) in meta.runs(task) {
                let status = sessions.get(&run).map(Session::status);
                let persistent = meta.persistent.get(&run);
                if persistent.is_none()
                    && status.is_none()
                    && (meta.team_chat.is_some() || (meta.chat.is_some() && run == task))
                {
                    continue;
                }
                let (state, detail) = match persistent {
                    Some(key) => persistent_state(persistence, key, status.as_ref()),
                    None => terminal_state(status.as_ref(), meta.finished),
                };
                rows.push(Record {
                    project,
                    task,
                    run,
                    name: &meta.name,
                    profile: &agent.tool,
                    kind: if persistent.is_some() {
                        Kind::Persistent
                    } else {
                        Kind::Terminal
                    },
                    state,
                    detail,
                    native_saved: false,
                    exit_code: match status {
                        Some(Status::Ended(code)) if persistent.is_none() => Some(code),
                        _ => None,
                    },
                });
            }
        }
    }
    rows.sort_unstable_by_key(|record| {
        (
            record.state,
            std::cmp::Reverse(record.task),
            std::cmp::Reverse(record.run),
        )
    });
    rows
}

fn chat_state(
    history: &History,
    live: Option<&Conversation>,
    finished: bool,
    pending: bool,
) -> (State, &'static str) {
    if live.is_some_and(|chat| chat.approval_description().is_some()) {
        return (State::Active, "Aguardando sua decisão");
    }
    if live.is_some_and(|chat| chat.busy || chat.has_active_child()) {
        return (State::Active, "Execução em andamento");
    }
    match history.outcome {
        Some(Outcome::Interrupted) => (State::Interrupted, "Último turno interrompido"),
        Some(Outcome::Failed) => (State::Failed, "Falha no último turno"),
        _ if pending => (State::Unknown, "Turno pendente sem execução confirmada"),
        _ if finished => (State::Ended, "Tarefa finalizada"),
        _ if live.is_some_and(Conversation::connected) => {
            (State::Active, "CLI conectada · aguardando mensagem")
        }
        Some(Outcome::Completed) => (State::Ended, "Último turno concluído"),
        None => (State::Idle, "Histórico disponível · sem turno em execução"),
    }
}

fn terminal_state(status: Option<&Status>, finished: bool) -> (State, &'static str) {
    match status {
        Some(Status::Starting) => (State::Active, "Iniciando"),
        Some(Status::Live(_)) => (State::Active, "Processo em execução"),
        Some(Status::Stopping) => (State::Active, "Encerrando"),
        Some(Status::Ended(0)) => (State::Ended, "Processo encerrado"),
        Some(Status::Ended(_)) | Some(Status::Failed(_)) => (State::Failed, "Falha no terminal"),
        None if finished => (State::Ended, "Tarefa finalizada"),
        None => (State::Idle, "Sem processo local observado"),
    }
}

fn persistent_state(
    terminals: &Terminals,
    key: &Key,
    status: Option<&Status>,
) -> (State, &'static str) {
    if status.is_some_and(Status::running) {
        return (State::Active, terminals.status(key, true));
    }
    if terminals.pid(key).is_some() {
        return (State::Active, terminals.status(key, false));
    }
    if terminals.busy(key) {
        return (State::Unknown, terminals.status(key, false));
    }
    if terminals.ended(key) {
        return (State::Ended, "Sessão encerrada no tmux");
    }
    if terminals.error(key).is_some() {
        return (State::Failed, "Falha ao consultar ou conectar o terminal");
    }
    (State::Unknown, "Estado do tmux ainda não confirmado")
}

impl App {
    pub(super) fn open_from_diagnostics(&mut self, project: usize, task: u64, run: Option<u64>) {
        let Some(meta) = self
            .state
            .projects
            .get_mut(project)
            .and_then(|p| p.sessions.get_mut(&task))
        else {
            return;
        };
        self.state.current = project;
        self.compact_nav = false;
        let has_chat = meta.chat.is_some();
        if let Some(run) = run {
            meta.select_run(task, run);
        }
        if has_chat {
            self.visit_chat(task);
            if run.is_some() {
                let conversation = self.chats.entry(task).or_default();
                conversation.terminal = true;
                conversation.docked_terminal = false;
            }
        } else {
            self.state.projects[project].select(task);
            self.close_preview(task);
            self.focus = Some(task);
            self.page = Page::Work;
            self.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_conversations_use_structured_outcome() {
        let mut history: History = serde_json::from_value(serde_json::json!({
            "agent": "codex", "caption": "Codex CLI", "messages": [],
            "status": "texto externo não define o estado"
        }))
        .unwrap();
        assert_eq!(chat_state(&history, None, false, false).0, State::Idle);
        assert_eq!(chat_state(&history, None, false, true).0, State::Unknown);
        for (outcome, state) in [
            (Outcome::Interrupted, State::Interrupted),
            (Outcome::Failed, State::Failed),
            (Outcome::Completed, State::Ended),
        ] {
            history.outcome = Some(outcome);
            assert_eq!(chat_state(&history, None, false, false).0, state);
        }
    }

    #[test]
    fn terminals_distinguish_missing_running_and_final_processes() {
        assert_eq!(terminal_state(None, false).0, State::Idle);
        assert_eq!(terminal_state(None, true).0, State::Ended);
        assert_eq!(
            terminal_state(Some(&Status::Live(42)), false).0,
            State::Active
        );
        assert_eq!(
            terminal_state(Some(&Status::Ended(0)), false).0,
            State::Ended
        );
        assert_eq!(
            terminal_state(Some(&Status::Ended(7)), false).0,
            State::Failed
        );
    }
}
