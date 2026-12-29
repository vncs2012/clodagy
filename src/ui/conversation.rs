mod approval;
pub(super) mod aside;
mod changes;
mod composer;
mod effort;
mod files;
mod git;
mod inspector;
mod menu;
pub(super) mod meter;
mod models;
mod queue;
mod reply;
pub(super) use queue::{QueueAction, profile_identity};
pub(super) use reply::FormFields;
mod remote_panel;
mod review;
use review::Tab;
mod skills;
mod transfer;
mod turn;
mod usage;
mod view;
use super::{App, Page, clipboard::ClipboardShortcut, notifications::Notice, pane::Action, style};
use crate::{
    agents::{Agent, Catalog},
    chat::activity::{Activity, Child, State},
    chat::{
        Adapter, Approval, Command, Event, FirstPrompt, History, Link, Outcome, Query, Skill,
        Start, SubagentDetails, SubagentSource,
        attachment::{self, DraftFile},
        memory::Memory,
    },
};
use eframe::egui::{self, RichText};
use std::{
    collections::VecDeque,
    sync::{Arc, mpsc::TryRecvError},
    thread::JoinHandle,
    time::Instant,
};
pub(super) use view::{answer, sent_attachments};

#[derive(Default)]
pub(super) struct Conversation {
    link: Option<Link>,
    family: String,
    pub busy: bool,
    follow_up: Option<FollowUp>,
    queue: queue::Runtime,
    connection_folder: Option<super::claude_trust::Folder>,
    connection_profile: Option<u64>,
    remote_cli: bool,
    pub terminal: bool,
    pub docked_terminal: bool,
    pub preview_adjacent: bool,
    draft: String,
    // Each editor has its own selection and asynchronous clipboard requests.
    pub(super) room_input: Option<Box<reply::Input>>,
    pub(super) team_reply: reply::Draft,
    draft_changed: bool,
    attachments: files::Draft,
    clipboard_shortcut: ClipboardShortcut,
    transfer: Option<Box<transfer::Form>>,
    pub(super) pid: Option<u32>,
    skills: Vec<Skill>,
    selected: Option<Skill>,
    skills_open: bool,
    looked_up: bool,
    lookup: Option<Link>,
    lookup_query: Option<Query>,
    models: models::Picker,
    children: Vec<Child>,
    skill_filter: String,
    skill_focus: bool,
    skill_index: usize,
    slash_search: bool,
    focus_draft: bool,
    usage: super::usage::Usage,
    quota_signal: Option<(Instant, crate::chat::usage::Signal)>,
    meter_by_agent: bool,
    compaction_available: bool,
    compaction: ContextCompaction,

    memory_status: Option<String>,
    receipt: Option<std::sync::mpsc::Receiver<Result<String, std::io::Error>>>,
    text: String,
    preview_text: String,
    skill_text: crate::team::skill::workflow::Stream,
    skill_preview: crate::team::skill::workflow::Stream,
    reply_started_at: Option<Instant>,
    last_reply_text_at: Option<i64>,
    review: Option<Tab>,
    compact_review: bool,
    expanded_review: bool,
    inspected_member: Option<inspector::Selection>,
    native_composers: std::collections::HashMap<String, NativeComposer>,
    changes: changes::Changes,
    pub(super) pull_request: super::pull_request::Tracker,
    filter: inspector::Filter,
    stop_confirm: bool,
    request_detail: Option<u64>,
    away_from_end: bool,
    go_latest: bool,
    go_to_reply: Option<usize>,
    first_visible_message: Option<usize>,
    timeline: view::Timeline,
    markdown: egui_commonmark::CommonMarkCache,
    approvals: VecDeque<Approval>,
    diagnostic: Option<String>,
    activity: Arc<VecDeque<Row>>,
    pub retired: Vec<JoinHandle<()>>,
}

#[derive(Default)]
enum ContextCompaction {
    #[default]
    Idle,
    Running {
        refreshed: bool,
    },
    Finished(Result<(), String>),
}

#[derive(Clone)]
struct Row {
    anchor: usize,
    offset: usize,
    item: Activity,
}

struct SettledTurn {
    duration_ms: Option<u64>,
}

pub(super) struct DelegationResult {
    parent: u64,
    name: String,
    outcome: Outcome,
    summary: String,
    details: SubagentDetails,
}

impl DelegationResult {
    pub(super) fn record(self, project: &mut crate::workspace::Project) -> bool {
        let Some(history) = project
            .sessions
            .get_mut(&self.parent)
            .and_then(|task| task.chat.as_mut())
        else {
            return false;
        };
        history.record_delegation_result(&self.name, self.outcome, &self.summary, self.details);
        true
    }
}

pub(super) struct WorkerOutput<'a> {
    history: &'a History,
    text: String,
    activity: Arc<VecDeque<Row>>,
    text_start: usize,
    approval: Option<String>,
    draft: String,
    input_blocked: Option<&'static str>,
    input_issue: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum InputSource {
    Chat,
    Composer,
    Transfer(String),
    Sidebar,
    Internal,
    TeamContinuation,
    TeamOrchestrator(String),
    TeamReply,
    Queued,
    Remote,
    Relay(String),
    RemoteRelay(String),
}

impl InputSource {
    fn recovery_history<'a>(&self, history: Option<&'a History>) -> Option<&'a History> {
        // Only the reviewed text may reach the new CLI on a transfer. This
        // gate also covers native resume, linked directories and ai-memory.
        history.filter(|h| !matches!(self, Self::Transfer(_)) && (h.count() > 0 || h.transferred()))
    }
}

#[derive(Default)]
struct NativeComposer {
    text: String,
    sending: bool,
    receipt: Option<Result<&'static str, String>>,
}

struct FollowUp {
    text: String,
    files: Vec<DraftFile>,
    sent_at: Option<i64>,
    started_at: Instant,
    accepted: bool,
    local_draft: bool,
    relay: Option<Relay>,
}

fn displayed_text<'a>(text: &'a str, preview: &str) -> std::borrow::Cow<'a, str> {
    if preview.is_empty() {
        std::borrow::Cow::Borrowed(text)
    } else {
        std::borrow::Cow::Owned([text, preview].concat())
    }
}

fn worker_text_tail(text: &str, preview: &str) -> (String, usize) {
    const LIMIT: usize = 32_768;
    if preview.len() >= LIMIT {
        let start = preview.ceil_char_boundary(preview.len() - LIMIT);
        return (preview[start..].to_owned(), text.len() + start);
    }
    let start = text.ceil_char_boundary(text.len().saturating_sub(LIMIT - preview.len()));
    ([&text[start..], preview].concat(), start)
}

struct Relay {
    child: String,
    note: String,
}

fn relay_to_claude(child: &str, text: &str) -> String {
    let request = serde_json::json!({"to": child, "message": text});
    format!(
        "Use a ferramenta SendMessage para encaminhar esta mensagem do usuário ao subagente desta sessão indicado pelo ID em `to`. Passe `message` exatamente como recebido. Se a CLI recusar, informe a falha.\n\n{request}"
    )
}

impl Conversation {
    pub(super) fn open_worker(&mut self, task: u64) {
        self.inspected_member = Some(inspector::Selection::Task(task));
        self.review = Some(Tab::Team);
    }

    fn compacting(&self) -> bool {
        matches!(self.compaction, ContextCompaction::Running { .. })
    }

    fn compaction_unavailable(&self) -> Option<&'static str> {
        if self.compacting() {
            Some("Compactando contexto…")
        } else if !self.connected() || self.pid.is_none() {
            Some("Retome a conversa para compactar o contexto.")
        } else if self.family != "codex" && !self.compaction_available {
            Some("Esta CLI não oferece compactação nesta conversa.")
        } else if self.busy || self.follow_up.is_some() || !self.approvals.is_empty() {
            Some("Aguarde o turno atual para compactar o contexto.")
        } else {
            None
        }
    }

    pub(super) fn compact_context(&mut self) -> std::io::Result<()> {
        if let Some(reason) = self.compaction_unavailable() {
            return Err(std::io::Error::other(reason));
        }
        self.link
            .as_mut()
            .ok_or_else(|| std::io::Error::other("Conexão encerrada."))?
            .send(Command::CompactContext)?;
        self.queue
            .pause(Some("A fila foi pausada para compactar o contexto."));
        self.compaction = ContextCompaction::Running { refreshed: false };
        self.busy = true;
        Ok(())
    }

    fn supports_follow_up(&self) -> bool {
        !self.remote_cli
            && self.connected()
            && !self.compacting()
            && matches!(self.family.as_str(), "claude" | "codex")
    }

    fn can_follow_up(&self) -> bool {
        self.busy && self.pid.is_some() && self.supports_follow_up() && self.follow_up.is_none()
    }

    pub(super) fn send_follow_up(&mut self, urgent: bool) -> std::io::Result<()> {
        let text = self.draft.trim().to_owned();
        if !text.is_empty() || !self.attachments.files.is_empty() {
            if self.attachments.importing() {
                return Err(std::io::Error::other("Aguarde a importação dos anexos."));
            }
            self.queue_follow_up(text, urgent, None, true)?;
            self.set_draft(String::new());
            self.focus_draft = true;
        }
        Ok(())
    }

    fn queue_follow_up(
        &mut self,
        text: String,
        urgent: bool,
        relay: Option<Relay>,
        with_files: bool,
    ) -> std::io::Result<()> {
        if !self.can_follow_up()
            || (urgent && (self.family != "claude" || !self.approvals.is_empty()))
        {
            return Err(std::io::Error::other(
                "O turno ainda não pode receber esta mensagem.",
            ));
        }
        let payload = attachment::prompt(
            &text,
            if with_files {
                &self.attachments.files
            } else {
                &[]
            },
        );
        if payload.len() > crate::chat::MAX_PROMPT_BYTES {
            return Err(std::io::Error::other("A mensagem excede 64 kB."));
        }
        let started_at = Instant::now();
        let sent_at = crate::chat::now_timestamp();
        self.link
            .as_mut()
            .unwrap()
            .send(Command::FollowUp(payload.into_owned(), urgent))?;
        self.follow_up = Some(FollowUp {
            text,
            files: if with_files {
                std::mem::take(&mut self.attachments.files)
            } else {
                vec![]
            },
            sent_at,
            started_at,
            accepted: false,
            local_draft: with_files,
            relay,
        });
        if with_files {
            self.attachments.error = None;
        }
        self.diagnostic = None;
        Ok(())
    }

    fn restore_follow_up(&mut self, reason: &str) {
        if let Some(follow_up) = self
            .follow_up
            .take()
            .filter(|follow_up| !follow_up.accepted)
        {
            if let Some(relay) = follow_up.relay {
                self.finish_native_message(&relay.child, Err(reason.to_owned()));
            } else {
                self.attachments.files.extend(follow_up.files);
                if self.draft.is_empty() {
                    self.draft = follow_up.text;
                } else if !follow_up.text.is_empty() {
                    self.draft = format!("{}\n\n{}", follow_up.text, self.draft);
                }
                self.draft_changed = true;
            }
        }
    }

    fn accept_follow_up(&mut self, h: &mut History) -> bool {
        let Some(message) = self.follow_up.as_mut().filter(|message| !message.accepted) else {
            return false;
        };
        message.accepted = true;
        let mut text = std::mem::take(&mut message.text);
        let files = std::mem::take(&mut message.files)
            .into_iter()
            .map(DraftFile::keep)
            .collect();
        let sent_at = message.sent_at;
        let started_at = message.started_at;
        self.draft_changed |= message.local_draft;
        if let Some(relay) = message.relay.take() {
            self.finish_native_message(&relay.child, Ok("Encaminhamento solicitado ao Claude."));
            text = relay.note;
        }
        let anchor = h.count();
        self.commit_text(h, false);
        if h.count() == anchor {
            for row in Arc::make_mut(&mut self.activity)
                .iter_mut()
                .filter(|row| row.anchor == anchor)
            {
                row.anchor += 1;
                row.offset = 0;
            }
        }
        h.append_user_with_files(text, sent_at, files);
        self.reply_started_at = Some(started_at);
        true
    }

    pub(super) fn watched_task(&self) -> Option<u64> {
        match &self.inspected_member {
            Some(inspector::Selection::Task(task)) if self.review == Some(Tab::Team) => Some(*task),
            _ => None,
        }
    }

    fn input_blocked(&self) -> Option<&'static str> {
        if self.follow_up.is_some() {
            Some("Aguardando confirmação da mensagem anterior.")
        } else if self.busy && !self.can_follow_up() {
            Some("Aguarde este turno liberar um novo envio.")
        } else {
            None
        }
    }

    fn native_input_blocked(&self, child: &Child) -> Option<&'static str> {
        if !self.connected() || self.pid.is_none() {
            Some("A conexão do subagente está encerrada.")
        } else if child.source == "claude" {
            self.input_blocked()
        } else if !child.can_message_codex() {
            Some("Aguardando o Codex abrir uma conversa que aceite mensagens.")
        } else {
            None
        }
    }

    fn finish_native_message(&mut self, child: &str, receipt: Result<&'static str, String>) {
        if let Some(composer) = self.native_composers.get_mut(child) {
            composer.sending = false;
            if receipt.is_ok() {
                composer.text.clear();
            }
            composer.receipt = Some(receipt);
        }
    }

    pub(super) fn worker_output<'a>(history: &'a History, chat: Option<&Self>) -> WorkerOutput<'a> {
        let (text, text_start) = chat.map_or_else(Default::default, |chat| {
            worker_text_tail(&chat.text, &chat.preview_text)
        });
        WorkerOutput {
            history,
            text,
            activity: chat.map_or_else(Default::default, |chat| Arc::clone(&chat.activity)),
            text_start,
            approval: chat
                .and_then(|chat| chat.approvals.front())
                .map(|request| request.description.clone()),
            draft: chat.map_or_else(String::new, |chat| chat.draft.clone()),
            input_blocked: chat.and_then(Self::input_blocked),
            input_issue: chat.and_then(|chat| chat.diagnostic.clone()),
        }
    }

    pub(super) fn with_draft(draft: &str) -> Self {
        Self {
            draft: draft.to_owned(),
            ..Default::default()
        }
    }

    pub(super) fn set_draft(&mut self, draft: String) {
        if self.draft != draft {
            self.draft = draft;
            self.draft_changed = true;
        }
    }

    pub(super) fn draft_changed(&self) -> bool {
        self.draft_changed
    }

    pub(super) fn save_draft(&mut self, saved: &mut String) -> bool {
        if !std::mem::take(&mut self.draft_changed) {
            return false;
        }
        // Until the CLI accepts a follow-up, keep its text recoverable alongside
        // newer edits. The saved copy is ordinary composer text on restart.
        let pending = self
            .follow_up
            .as_ref()
            .filter(|message| !message.accepted && message.local_draft)
            .map(|message| message.text.as_str())
            .filter(|text| !text.is_empty());
        let combined;
        let draft = match pending {
            Some(text) if self.draft.is_empty() => text,
            Some(text) => {
                combined = format!("{text}\n\n{}", self.draft);
                &combined
            }
            None => &self.draft,
        };
        if *saved == draft {
            return false;
        }
        draft.clone_into(saved);
        true
    }

    pub(super) fn append_to_draft(&mut self, note: &str) -> Result<(), &'static str> {
        let separator = if self.draft.is_empty() { "" } else { "\n\n" };
        if self.draft.chars().count() + separator.len() + note.chars().count() > 16_000 {
            return Err(
                "A observação e o rascunho excedem 16.000 caracteres. Reduza a observação.",
            );
        }
        self.draft.push_str(separator);
        self.draft.push_str(note);
        self.draft_changed = true;
        self.focus_draft = true;
        Ok(())
    }

    pub(super) fn append_preview_note(&mut self, note: &str) -> Result<(), &'static str> {
        self.append_to_draft(note)?;
        self.reveal_from_notification();
        Ok(())
    }

    pub(super) fn reveal_from_notification(&mut self) {
        self.terminal = false;
        self.docked_terminal = false;
        self.review = None;
        self.transfer = None;
        self.pull_request.close_editor();
        self.go_latest = true;
    }

    pub(super) fn reveal_message(&mut self, sequence: usize) {
        self.go_latest = false;
        self.go_to_reply = Some(sequence);
    }

    pub(super) fn team_preview(&self) -> String {
        if !self.busy {
            return String::new();
        }
        let (text, _) = worker_text_tail(&self.text, &self.preview_text);
        crate::chat::excerpt(&text, 1800)
    }

    pub(super) fn team_operations(&self) -> impl DoubleEndedIterator<Item = &Activity> {
        self.activity
            .iter()
            .filter(|row| row.anchor == 1)
            .map(|row| &row.item)
    }

    pub(super) fn team_children(&self) -> &[Child] {
        &self.children
    }

    pub(super) fn show_team_children(&mut self, member: Option<String>) {
        self.review = Some(Tab::Team);
        self.inspected_member = member.map(inspector::Selection::Native);
    }

    pub(super) fn team_elapsed(&self) -> Option<u64> {
        self.reply_started_at
            .filter(|_| self.busy)
            .map(|started| started.elapsed().as_secs())
    }

    pub(super) fn dashboard_activity(&self) -> impl DoubleEndedIterator<Item = &Activity> {
        self.activity.iter().map(|row| &row.item)
    }

    pub(super) fn dashboard_stream(&self) -> Option<&str> {
        let latest = if self.preview_text.is_empty() {
            &self.text
        } else {
            &self.preview_text
        };
        (self.busy && !latest.is_empty()).then_some(latest.as_str())
    }

    pub(super) fn dashboard_approval(&self) -> Option<(u64, &str)> {
        self.approvals
            .front()
            .map(|r| (r.remote_id, r.description.as_str()))
    }

    pub(super) fn reveal_approval(&mut self, approval: u64) -> bool {
        if self
            .approvals
            .front()
            .is_some_and(|r| r.remote_id == approval)
        {
            self.request_detail = Some(approval);
            true
        } else {
            false
        }
    }

    pub(super) fn approval_description(&self) -> Option<&str> {
        self.approvals.front().map(|r| r.description.as_str())
    }

    pub(super) fn quota(&self) -> Option<super::usage::Quota> {
        if let Some((at, signal)) = self.quota_signal
            && self.usage.observed().is_none_or(|observed| at > observed)
        {
            super::usage::Quota::from_signal(signal, at)
        } else {
            self.usage.quota()
        }
    }

    pub(super) fn status(&self, h: &History) -> (&'static str, State) {
        if !self.approvals.is_empty() {
            return ("Sua decisão", State::Decision);
        }
        if self.busy {
            if self.claude_waiting_for_child()
                || self.activity.iter().any(|r| {
                    r.item.state.active()
                        && r.item.kind == "Delegação"
                        && r.item.detail == "Aguardar subagente"
                })
            {
                return ("Aguardando subagente", State::Waiting);
            }
            if self.pid.is_none() {
                return ("Conectando", State::Starting);
            }
            return ("Em andamento", State::Running);
        }
        Self::saved_status(h)
    }
    pub(super) fn saved_status(h: &History) -> (&'static str, State) {
        match h.outcome {
            Some(Outcome::Failed) => ("Falhou", State::Failed),
            Some(Outcome::Interrupted) => ("Interrompida", State::Stopped),
            Some(Outcome::Completed) => ("Turno concluído", State::Done),
            None if h.status.is_some() => ("Sem atualização", State::Unknown),
            None if h.messages.is_empty() && !h.subagent_results.is_empty() => {
                ("Histórico de subagentes", State::Waiting)
            }
            None if h.messages.is_empty() => ("Pronta para começar", State::Waiting),
            None => ("Histórico", State::Waiting),
        }
    }
    fn activity(&mut self, anchor: usize, event: Activity) {
        let activity = Arc::make_mut(&mut self.activity);
        if let Some(row) = activity
            .iter_mut()
            .rev()
            .find(|r| r.anchor == anchor && r.item.id == event.id)
        {
            row.item.state = event.state;
            if !event.detail.is_empty() {
                row.item.detail = event.detail;
                row.item.kind = event.kind;
            }
        } else {
            if activity.len() >= 64 {
                activity.pop_front();
            }
            activity.push_back(Row {
                anchor,
                offset: self.text.len() + self.preview_text.len(),
                item: event,
            });
        }
    }
    fn stop_lookup(&mut self) {
        self.lookup_query = None;
        if let Some(link) = self.lookup.take() {
            self.retired.push(link.stop());
        }
    }
    fn poll_lookup(&mut self) {
        let Some(link) = &self.lookup else { return };
        loop {
            match link.events.try_recv() {
                Ok(Event::Models(models)) => self.models.result = Some(Ok(models)),
                Ok(Event::Skills(skills)) => {
                    self.skills = skills;
                    self.looked_up = true;
                }
                Ok(
                    Event::Notice(s) | Event::Disconnected(s) | Event::Failure { message: s, .. },
                ) => {
                    if matches!(self.lookup_query, Some(Query::Models | Query::Effort)) {
                        self.models.result = Some(Err(s));
                    } else {
                        self.diagnostic = Some(s);
                    }
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if matches!(self.lookup_query, Some(Query::Models | Query::Effort))
                        && self.models.result.is_none()
                    {
                        self.models.result =
                            Some(Err("A CLI encerrou a consulta de modelos.".into()));
                    }
                    self.stop_lookup();
                    break;
                }
            }
        }
    }
    pub(super) fn models_for_display(&self) -> &[crate::chat::models::Model] {
        self.models
            .result
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    pub(super) fn has_active_child(&self) -> bool {
        self.children.iter().any(|child| child.state.active())
    }
    fn claude_waiting_for_child(&self) -> bool {
        self.busy && self.children.iter().any(Child::blocks_parent)
    }
    pub fn connected(&self) -> bool {
        self.link.is_some()
    }
    pub(super) fn can_consult(
        &self,
        folder: &super::claude_trust::Folder,
        profile: &Agent,
    ) -> bool {
        !self.directory_in_use()
            && !self.compacting()
            && !self.queue.pending()
            && self.transfer.is_none()
            && (!self.connected()
                || (self.connection_folder.as_ref() == Some(folder)
                    && self.connection_profile == Some(queue::profile_identity(profile))))
    }
    pub(super) fn directory_in_use(&self) -> bool {
        self.busy
            || self.follow_up.is_some()
            || !self.approvals.is_empty()
            || self
                .children
                .iter()
                .any(|child| child.state.active() || child.state == State::Decision)
    }
    pub(super) fn blocks_team_finish(&self) -> bool {
        self.directory_in_use()
            || self.compacting()
            || self.queue.pending()
            || self.transfer.is_some()
    }
    fn message_attachments(&mut self, source: &InputSource) -> Option<&mut files::Draft> {
        match source {
            InputSource::Composer => Some(&mut self.attachments),
            InputSource::TeamReply => Some(&mut self.team_reply.input.attachments),
            _ => None,
        }
    }

    pub(super) fn idle_for_schedule(&self) -> bool {
        !self.directory_in_use()
            && !self.compacting()
            && !self.queue.pending()
            && self.transfer.is_none()
            && !self.attachments.importing()
            && !self.team_reply.input.importing()
            && !self
                .room_input
                .as_ref()
                .is_some_and(|input| input.importing())
            && self.lookup.is_none()
            && !self.usage.reading()
            && !self.changes.turn.pending()
            && !self
                .children
                .iter()
                .any(|child| child.active_turn.is_some())
            && !self
                .native_composers
                .values()
                .any(|composer| composer.sending)
    }
    pub fn decide(&mut self, request: u64, choice: String) -> std::io::Result<()> {
        resolve_once(&mut self.approvals, request, choice, |command| {
            self.link
                .as_mut()
                .ok_or_else(|| std::io::Error::other("Conexão encerrada."))?
                .send(command)
        })
    }
    pub fn disconnect(&mut self) {
        self.changes.turn.finish();
        if self.compacting() {
            self.compaction = ContextCompaction::Finished(Err(
                "A conexão encerrou antes da confirmação da compactação.".into(),
            ));
        }
        self.compaction_available = false;
        let reason = "A conexão encerrou antes da confirmação deste envio.";
        self.queue.disconnect();
        self.connection_folder = None;
        self.connection_profile = None;
        self.remote_cli = false;
        self.restore_follow_up(reason);
        for composer in self
            .native_composers
            .values_mut()
            .filter(|composer| composer.sending)
        {
            composer.sending = false;
            composer.receipt = Some(Err(reason.into()));
        }
        if let Some(link) = self.link.take() {
            self.retired.push(link.stop());
        }
        self.approvals.clear();
        self.usage.stop(&mut self.retired);
        self.stop_lookup();
        self.models = Default::default();
        self.looked_up = false;
        self.skills.clear();
        self.selected = None;
        for child in &mut self.children {
            child.stale();
        }
        for row in Arc::make_mut(&mut self.activity) {
            if row.item.state.active() {
                row.item.state = State::Unknown;
            }
        }
        self.pid = None;
        self.busy = false;
        self.reply_started_at = None;
        self.last_reply_text_at = None;
        self.clear_preview();
        self.skill_text.clear();
    }

    fn clear_preview(&mut self) {
        self.preview_text.clear();
        self.skill_preview.clear();
    }

    fn commit_text(&mut self, h: &mut History, completed: bool) {
        let mut text = std::mem::take(&mut self.text);
        if let Some(progress) = &mut h.skill_progress {
            let mut source = self.skill_text.take();
            if self.family == "claude" {
                source.push_str(&self.skill_preview.take());
            }
            text.clear();
            progress.take_reports(&source, &mut text);
        } else if self.family == "claude" {
            text.push_str(&self.preview_text);
        }
        self.clear_preview();
        let last_text_at = self.last_reply_text_at.take();
        if text.trim().is_empty() {
            return;
        }
        let sent_at = if completed {
            crate::chat::now_timestamp()
        } else {
            last_text_at
        };
        let duration_ms = self
            .reply_started_at
            .filter(|_| completed)
            .and_then(|start| start.elapsed().as_millis().try_into().ok());
        h.append_reply(text.trim_end().into(), sent_at, duration_ms);
    }

    fn append_confirmed(&mut self, h: &mut History, text: &str) -> bool {
        if let Some(progress) = &mut h.skill_progress {
            if let Some(source) = self.skill_text.push(text, &mut self.text) {
                return progress.take_reports(source, &mut self.text);
            }
        } else {
            self.text.push_str(text);
        }
        false
    }

    fn append_preview(&mut self, h: &History, text: &str) {
        if let Some(progress) = &h.skill_progress {
            if let Some(source) = self.skill_preview.push(text, &mut self.preview_text) {
                self.preview_text.push_str(&progress.visible(source));
            }
        } else {
            self.preview_text.push_str(text);
        }
    }

    fn settled_turn(&self) -> Option<SettledTurn> {
        (self.busy && !self.compacting()).then(|| SettledTurn {
            duration_ms: self
                .reply_started_at
                .and_then(|start| start.elapsed().as_millis().try_into().ok()),
        })
    }

    fn delegation_result(
        &self,
        task: &crate::workspace::Meta,
        turn: SettledTurn,
    ) -> Option<DelegationResult> {
        if task.conversation_aside {
            return None;
        }
        let history = task.chat.as_ref()?;
        let parent = task.parent_task?;
        let outcome = history.outcome?;
        let summary = match outcome {
            Outcome::Completed => super::delegation::last_answer(history),
            Outcome::Failed | Outcome::Interrupted => history.status.as_deref(),
        };
        let request = history
            .messages
            .iter()
            .enumerate()
            .rev()
            .find(|(_, message)| message.author == "Você");
        let instruction =
            request.map(|(_, message)| super::delegation::instruction_for_history(&message.text));
        let earliest_anchor =
            request.map_or(history.count(), |(index, _)| history.discarded + index + 1);
        let operations = self
            .activity
            .iter()
            .filter(|row| row.anchor >= earliest_anchor)
            .map(|row| &row.item);
        Some(DelegationResult {
            parent,
            name: task.name.clone(),
            outcome,
            summary: summary.unwrap_or_default().to_owned(),
            details: SubagentDetails::new(
                SubagentSource::Clodagy,
                instruction,
                turn.duration_ms,
                operations,
            ),
        })
    }

    fn cancel(&mut self, h: &mut History, memory: &Memory) -> Option<SettledTurn> {
        let settled = self.settled_turn();
        if settled.is_some() {
            self.commit_text(h, false);
            h.outcome = Some(Outcome::Interrupted);
            h.status = Some("Execução interrompida. O texto recebido está na conversa.".into());
            if h.memory_id().is_some() {
                let (tx, rx) = std::sync::mpsc::channel();
                if let Err(e) = memory.save(h, move |r| {
                    let _ = tx.send(r);
                }) {
                    h.status = Some(format!("Envio interrompido. Falha ao salvar memória: {e}"));
                } else {
                    self.receipt = Some(rx);
                }
            }
        }
        self.disconnect();
        settled
    }
    pub(super) fn cancel_task(
        &mut self,
        task: &mut crate::workspace::Meta,
        memory: &Memory,
    ) -> Option<DelegationResult> {
        self.queue.discard_reservation(&mut task.message_queue);
        if let Some(history) = &mut task.chat {
            let settled = self.cancel(history, memory)?;
            self.delegation_result(task, settled)
        } else {
            self.disconnect();
            None
        }
    }
    pub(super) fn checkpoint(&mut self, h: &History, memory: &Memory, ctx: &egui::Context) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        match memory.save(h, move |r| {
            let _ = tx.send(r);
            ctx.request_repaint();
        }) {
            Ok(()) => {
                self.receipt = Some(rx);
                self.memory_status = Some("Salvando memória…".into());
            }
            Err(e) => self.memory_status = Some(e.to_string()),
        }
    }
    fn poll(
        &mut self,
        h: &mut History,
        ctx: &egui::Context,
        memory: &Memory,
        work: &mut Vec<crate::chat::work_location::Location>,
        queue: &mut Vec<crate::workspace::QueuedMessage>,
    ) -> (bool, Option<SettledTurn>) {
        if let Some(r) = self.receipt.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.receipt = None;
            self.memory_status =
                Some(r.unwrap_or_else(|e| format!("Falha ao salvar memória: {e}")));
        }
        self.usage.poll(&mut self.retired);
        self.poll_lookup();
        self.retired.retain(|join| !join.is_finished());
        let mut changed = false;
        let mut settled = None;
        for _ in 0..64 {
            let Some(link) = &self.link else {
                break;
            };
            let event = match link.events.try_recv() {
                Ok(e) => e,
                Err(TryRecvError::Empty) => return (changed, settled),
                Err(TryRecvError::Disconnected) => {
                    if self.busy && !self.compacting() {
                        self.commit_text(h, false);
                        h.status=Some("Conexão encerrada antes da confirmação do resultado. Confira o estado da pasta antes de continuar.".into());
                        h.outcome = None;
                        changed = true;
                    }
                    self.disconnect();
                    break;
                }
            };
            match event {
                Event::Usage(_) | Event::Models(_) => {}
                Event::Quota(signal, observed) => self.quota_signal = Some((observed, signal)),
                Event::TurnStarted => {
                    self.busy = true;
                    self.reply_started_at.get_or_insert_with(Instant::now);
                    h.status = None;
                    h.outcome = None;
                    changed = true;
                }
                Event::Meter(update) => {
                    if let ContextCompaction::Running { refreshed } = &mut self.compaction
                        && let crate::chat::meter::Update::Context(context) = &update
                    {
                        *refreshed = context.is_some();
                    }
                    if let crate::chat::meter::Update::Context(context) = &update
                        && h.meter.context == *context
                    {
                        continue;
                    }
                    let label = if self.compacting() {
                        "Compactar contexto"
                    } else {
                        h.messages
                            .iter()
                            .rev()
                            .find(|message| message.author == "Você")
                            .map_or("", |message| message.text.as_str())
                    };
                    h.meter.record(update, &h.caption, label);
                    changed = true;
                }
                Event::CompactionAvailable(available) => self.compaction_available = available,
                Event::CompactionFinished(result) => {
                    if let ContextCompaction::Running { refreshed } = self.compaction {
                        if result.is_ok() && !refreshed {
                            h.meter.context = None;
                            changed = true;
                        }
                        self.busy = false;
                        self.approvals.clear();
                        self.compaction = ContextCompaction::Finished(result);
                    }
                }
                Event::Text(t) => {
                    if !t.trim().is_empty() {
                        self.last_reply_text_at = crate::chat::now_timestamp();
                    }
                    changed |= self.append_confirmed(h, &t);
                }
                Event::TextPreview(t) => {
                    if !t.trim().is_empty() {
                        self.last_reply_text_at = crate::chat::now_timestamp();
                    }
                    self.append_preview(h, &t);
                }
                Event::TextConfirmed(t) => {
                    self.clear_preview();
                    if let Some(text) = t {
                        if !text.trim().is_empty() {
                            self.last_reply_text_at = crate::chat::now_timestamp();
                        }
                        changed |= self.append_confirmed(h, &text);
                    }
                    for row in Arc::make_mut(&mut self.activity)
                        .iter_mut()
                        .filter(|row| row.anchor == h.count())
                    {
                        row.offset = row.offset.min(self.text.len());
                    }
                }
                Event::Activity(a) => self.activity(h.count(), a),
                Event::WorkLocation(location) => {
                    if h.machine.is_none() {
                        work.push(location.clone());
                    }
                    changed |= h.observe_work(location);
                }
                Event::ChildMessageResult { child, result } => {
                    self.finish_native_message(
                        &child,
                        result.map(|()| "Mensagem recebida pelo Codex."),
                    );
                }
                Event::Child(update) => {
                    let update = *update;
                    changed |= h.record_native_result(&update);
                    let id = format!("child/{}", update.id);
                    if let Some(row) = Arc::make_mut(&mut self.activity)
                        .iter_mut()
                        .rev()
                        .find(|r| r.item.id == id)
                    {
                        row.item.state = update.state;
                        row.item.detail = update.name.clone();
                    } else if self.busy {
                        self.activity(
                            h.count(),
                            Activity::new(&id, "Subagente", &update.name, update.state),
                        );
                    }

                    if let Some(existing) = self.children.iter_mut().find(|c| c.id == update.id) {
                        *existing = update;
                    } else {
                        if self.children.len() >= 128
                            && let Some(index) =
                                self.children.iter().position(|c| c.ended.is_some())
                        {
                            self.children.remove(index);
                        }
                        if self.children.len() < 128 {
                            self.children.push(update);
                        }
                    }
                }
                Event::Connected(pid) => self.pid = Some(pid),
                Event::Session { id, resumed } => {
                    h.native_session = Some(id);
                    if resumed {
                        h.memory_read = Some("Sessão original retomada pela CLI".into());
                    }
                    changed = true;
                }
                Event::ResumeUnavailable => {
                    h.native_session = None;
                    h.meter.start_connection(false);
                    h.memory_read =
                        Some("Sessão original indisponível · retomada pelo histórico salvo".into());
                    changed = true;
                }
                Event::Skills(list) => {
                    self.skills = list;
                    self.looked_up = true;
                }
                Event::Memory(s) => {
                    h.memory_read = Some(s);
                    changed = true;
                }
                Event::Disconnected(reason) => {
                    self.diagnostic = Some(reason);
                    if (self.busy || (h.skill_progress.is_some() && self.directory_in_use()))
                        && !self.compacting()
                    {
                        self.commit_text(h, false);
                        h.outcome = None;
                        h.status = Some("Conexão perdida antes da confirmação do resultado. Confira a pasta antes de continuar.".into());
                        if h.memory_id().is_some() {
                            self.checkpoint(h, memory, ctx);
                        }
                        changed = true;
                    }
                    self.disconnect();
                    break;
                }
                Event::Interrupted => {
                    settled = self.cancel(h, memory);
                    changed = true;
                    break;
                }
                Event::Notice(s) => self.diagnostic = Some(s),
                Event::ApprovalCancelled(id) => {
                    self.approvals.retain(|p| p.id != id);
                }
                Event::Approval(p) => {
                    self.queue
                        .pause(Some("A fila foi pausada por uma aprovação."));
                    self.approvals.push_back(p);
                }
                Event::FollowUpAccepted => changed |= self.accept_follow_up(h),
                Event::FollowUpSettled => {
                    self.restore_follow_up("A CLI encerrou o envio sem confirmar a mensagem.")
                }
                Event::FollowUpRejected(reason) => {
                    self.queue
                        .pause(Some("A fila foi pausada após uma recusa de envio."));
                    let relaying = self.follow_up.as_ref().is_some_and(|f| f.relay.is_some());
                    self.restore_follow_up(&reason);
                    self.diagnostic = Some(reason);
                    self.focus_draft = !relaying;
                }
                Event::TurnContinues { completed } => {
                    if !completed {
                        self.queue.interrupted();
                    }
                    let waiting_for_follow_up =
                        self.follow_up.as_ref().is_some_and(|f| !f.accepted);
                    self.commit_text(h, completed && waiting_for_follow_up);
                    if waiting_for_follow_up {
                        self.reply_started_at = None;
                    }
                    self.approvals.clear();
                    if h.memory_id().is_some() {
                        self.checkpoint(h, memory, ctx);
                    }
                    changed = true;
                }
                Event::Done => {
                    self.changes.turn.finish();
                    settled = self.settled_turn();
                    if settled.is_some() {
                        self.queue.completed(queue);
                    }
                    for r in Arc::make_mut(&mut self.activity) {
                        if r.item.state.active() && !r.item.id.starts_with("child/") {
                            r.item.state = State::Unknown;
                        }
                    }
                    self.commit_text(h, true);
                    self.reply_started_at = None;
                    self.busy = false;
                    self.approvals.clear();
                    h.status = None;
                    h.outcome = Some(Outcome::Completed);
                    h.limited_family = None;
                    if h.memory_id().is_some() {
                        self.checkpoint(h, memory, ctx);
                    }
                    changed = true;
                }
                Event::Failure { message, limited } => {
                    if h.machine.is_some() && !self.busy {
                        self.diagnostic = Some(message);
                        self.disconnect();
                        break;
                    }
                    if self.compacting() {
                        self.compaction = ContextCompaction::Finished(Err(message));
                        self.disconnect();
                        break;
                    }
                    settled = self.settled_turn();
                    self.commit_text(h, false);
                    if limited {
                        h.limited_family = Some(self.family.clone());
                    }
                    h.outcome = Some(Outcome::Failed);
                    h.status = Some(if let Some(m) = &h.machine {
                        if limited {
                            format!("SSH · {} · Limite informado pela CLI remota.", m.host)
                        } else if message.starts_with("SSH · ") {
                            message.clone()
                        } else {
                            format!("SSH · {} · A CLI remota interrompeu a conversa.", m.host)
                        }
                    } else if limited {
                        "Limite informado pela CLI.".into()
                    } else {
                        "A CLI interrompeu a conversa.".into()
                    });
                    if h.memory_id().is_some() {
                        self.checkpoint(h, memory, ctx);
                    }
                    self.diagnostic = Some(message);
                    self.disconnect();
                    changed = true;
                    break;
                }
            }
        }
        if self.connected() {
            ctx.request_repaint();
        }
        (changed, settled)
    }
}
impl App {
    pub(super) fn paste_clipboard(&mut self, task: u64, source: InputSource, ctx: &egui::Context) {
        let Some(history) = self
            .state
            .projects
            .get(self.state.current)
            .and_then(|p| p.sessions.get(&task))
            .and_then(|m| m.chat.as_ref())
        else {
            return;
        };
        let Some(chat) = self.chats.get_mut(&task) else {
            return;
        };
        let local = history.machine.is_none()
            && (source == InputSource::TeamReply || chat.follow_up.is_none());
        if let Some(files) = chat.message_attachments(&source) {
            files.paste(
                self.store.root.clone(),
                task,
                &mut self.clipboard,
                local,
                ctx,
            );
        }
    }

    pub(super) fn attach_files(
        &mut self,
        task: u64,
        files: super::file_drop::Files,
        ctx: &egui::Context,
    ) {
        if self
            .state
            .projects
            .get(self.state.current)
            .and_then(|p| p.sessions.get(&task))
            .is_some_and(|meta| meta.chat.is_some())
        {
            let chat = self.chats.entry(task).or_default();
            if chat.follow_up.is_none() {
                chat.attachments
                    .add(self.store.root.clone(), task, files, ctx);
                chat.focus_draft = true;
            }
        }
    }

    fn observe_review_activity(&mut self) {
        // A single owner excludes the task itself. None denotes another possible
        // writer (a terminal, a native worker, or several conversations).
        let mut editors = std::collections::HashMap::new();
        for project in &self.state.projects {
            for (&id, meta) in &project.sessions {
                let chat = self.chats.get(&id);
                let terminal = meta.runs(id).any(|(run, _)| {
                    self.sessions
                        .get(&run)
                        .is_some_and(|s| s.status().running())
                }) || meta
                    .persistent
                    .values()
                    .any(|key| self.persistence.pid(key).is_some());
                if terminal || chat.is_some_and(Conversation::has_active_child) {
                    editors.insert(meta.directory(&project.dir), None);
                } else if chat.is_some_and(Conversation::directory_in_use) {
                    editors
                        .entry(meta.directory(&project.dir))
                        .and_modify(|owner| *owner = None)
                        .or_insert(Some(id));
                }
            }
        }
        for project in &self.state.projects {
            for (&id, meta) in &project.sessions {
                if let Some(chat) = self.chats.get_mut(&id) {
                    let dir = meta.directory(&project.dir);
                    let concurrent = |path: &std::path::Path| {
                        editors.get(path).is_some_and(|owner| *owner != Some(id))
                    };
                    chat.changes.turn.observe(concurrent(dir));
                    chat.changes.concurrent = concurrent(chat.changes.review_root().unwrap_or(dir))
                        || concurrent(meta.review_dir.as_deref().unwrap_or(dir));
                }
            }
        }
    }

    pub(super) fn process_chats(&mut self, ctx: &egui::Context) {
        if self
            .chats
            .values()
            .any(|c| c.changes.turn.pending() || c.review == Some(Tab::Changes))
        {
            self.observe_review_activity();
        }
        let foreground = self.page == Page::Work
            && !self.inbox.searching()
            && self.dialog.is_none()
            && !self.compact_nav
            && ctx.input(|i| i.focused && i.viewport().minimized != Some(true));
        let current = self.state.current;
        let visible = self
            .state
            .projects
            .get(current)
            .filter(|_| foreground)
            .map(|p| p.visible_tasks().collect::<std::collections::HashSet<_>>());
        let watched = visible
            .iter()
            .flatten()
            .filter_map(|id| {
                let chat = self.chats.get(id)?;
                if chat.terminal
                    || chat.preview_adjacent
                    || self.preview.as_ref().is_some_and(|p| p.task == *id)
                {
                    return None;
                }
                chat.watched_task()
            })
            .collect::<std::collections::HashSet<_>>();
        let team_workers = self.running_team_workers();
        for (project, p) in self.state.projects.iter_mut().enumerate() {
            let project_name = p.name();
            let mut delegation_results = Vec::new();
            let mut delegated_work = Vec::new();
            let mut worktree_turn_ended = false;
            for (id, m) in &mut p.sessions {
                if let (Some(c), Some(h)) = (self.chats.get_mut(id), m.chat.as_mut()) {
                    if let Some(text) = c.attachments.poll() {
                        composer::insert_paste(
                            ctx,
                            egui::Id::new(("composer", *id)),
                            &mut c.draft,
                            &text,
                            composer::MAX_DRAFT_CHARS,
                        );
                        c.draft_changed = true;
                    }
                    c.team_reply.poll(ctx, *id);
                    if let (Some(input), Some(room)) = (&mut c.room_input, &mut m.team_chat) {
                        self.dirty |= input.poll_room(ctx, *id, &mut room.draft);
                    }
                    let background = !visible
                        .as_ref()
                        .is_some_and(|tasks| project == current && tasks.contains(id))
                        || c.terminal
                        || (c.review.is_some() && c.compact_review)
                        || (!c.preview_adjacent
                            && self
                                .preview
                                .as_ref()
                                .is_some_and(|preview| preview.task == *id));
                    let reading_aside = m.conversation_aside && watched.contains(id);
                    let previous = if background {
                        c.approvals.front().map(|p| p.id.clone())
                    } else {
                        None
                    };
                    let mut work = Vec::new();
                    let observation = (c.quota_signal.map(|(at, _)| at), c.usage.observed());
                    let (changed, settled) =
                        c.poll(h, ctx, &self.memory, &mut work, &mut m.message_queue);
                    if h.machine.is_none()
                        && observation != (c.quota_signal.map(|(at, _)| at), c.usage.observed())
                        && let Some(q) = c.quota()
                        && let Some(profile) = self.catalog.agents.iter().find(|a| a.id == h.agent)
                    {
                        self.teams.observe_quota(profile, q);
                    }
                    self.dirty |= changed;
                    let turn_ended = settled.is_some();
                    worktree_turn_ended |= turn_ended && m.worktree.is_some();
                    if let Some(parent) = m.parent_task
                        && !m.conversation_aside
                        && !work.is_empty()
                    {
                        delegated_work.push((parent, work));
                    }
                    if background {
                        let notice = if c
                            .approvals
                            .front()
                            .is_some_and(|p| Some(&p.id) != previous.as_ref())
                        {
                            Some(Notice::Approval)
                        } else if turn_ended
                            && !c.busy
                            && !team_workers.contains(id)
                            && !reading_aside
                        {
                            match h.outcome {
                                Some(Outcome::Completed) => Some(Notice::Completed),
                                Some(Outcome::Failed) => Some(Notice::Failed),
                                _ => None,
                            }
                        } else {
                            None
                        };
                        if let Some(notice) = notice {
                            self.notifications.post(
                                ctx,
                                *id,
                                &m.name,
                                &project_name,
                                notice,
                                self.state.hide_notification_names,
                            );
                        }
                    }
                    if !background || c.busy || m.finished || reading_aside {
                        self.dirty |= m.set_review(false);
                    } else if turn_ended {
                        let completed = matches!(h.outcome, Some(Outcome::Completed));
                        self.dirty |= m.set_review(completed);
                    }
                    if !c.busy
                        && let Some(turn) = settled
                        && let Some(result) = c.delegation_result(m, turn)
                    {
                        delegation_results.push(result);
                    }
                }
            }
            if worktree_turn_ended {
                for (id, meta) in &p.sessions {
                    if meta.worktree.is_some()
                        && let Some(chat) = self.chats.get_mut(id)
                    {
                        chat.changes.refresh_overlap();
                    }
                }
            }
            for (parent, work) in delegated_work {
                let mut parent = Some(parent);
                let mut seen = std::collections::HashSet::new();
                while let Some(id) = parent
                    && seen.insert(id)
                    && let Some(meta) = p.sessions.get_mut(&id)
                {
                    if let Some(h) = &mut meta.chat {
                        for location in &work {
                            self.dirty |= h.observe_work(location.clone());
                        }
                    }
                    parent = meta.parent_task;
                }
            }
            for result in delegation_results {
                self.dirty |= result.record(p);
            }
        }
        self.collect_team_results(ctx);
        self.closed_chats.retain(|w| !w.is_finished());
    }
    pub(super) fn inspect_cli(
        &mut self,
        id: u64,
        query: Query,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        self.inspect_cli_in(self.state.current, id, query, ctx)
    }

    pub(super) fn inspect_cli_in(
        &mut self,
        project_index: usize,
        id: u64,
        query: Query,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let project = self
            .state
            .projects
            .get(project_index)
            .ok_or("Projeto indisponível.")?;
        let task = project.sessions.get(&id).ok_or("Tarefa indisponível.")?;
        let h = task.chat.as_ref().ok_or("Conversa indisponível.")?;
        let dir = task.directory(&project.dir);
        if !dir.is_dir() {
            return Err(format!("Pasta de trabalho indisponível: {}", dir.display()));
        }
        let agent = self
            .catalog
            .agents
            .iter()
            .find(|a| a.id == h.agent && Adapter::for_agent(a).is_some())
            .ok_or("Perfil indisponível.")?;
        let c = self.chats.entry(id).or_default();
        match query {
            Query::Skills => {
                c.skills_open = true;
                c.skill_focus = true;
                c.skill_index = 0;
                if c.looked_up || c.connected() || c.lookup_query == Some(Query::Skills) {
                    return Ok(());
                }
            }
            Query::Models | Query::Effort => {
                if c.busy {
                    return Err("Aguarde o término do turno para escolher o modelo.".into());
                }
                c.models.focus = true;
                c.models.cursor = None;
                c.models.open = true;
                c.models.effort = query == Query::Effort;
                if c.lookup_query == Some(query) {
                    return Ok(());
                }
                c.models.filter.clear();
                c.models.result = None;
            }
            Query::Usage => {
                c.usage.open = true;
                if c.usage.reading() {
                    return Ok(());
                }
            }
        }
        if query == Query::Skills && matches!(agent.family.as_str(), "agy" | "opencode" | "grok") {
            c.looked_up = true;
            return Ok(());
        }
        if agent.family == "claude" {
            let folder = super::claude_trust::Folder::resolve(dir)
                .map_err(|error| format!("Pasta do Claude indisponível ({error})."))?;
            if !self.claude_trusted.contains(&folder) {
                c.skills_open = false;
                c.models.open = false;
                c.usage.open = false;
                self.dialog = Some(super::Dialog::TrustClaude {
                    project: project_index,
                    task: id,
                    target: agent.id.clone(),
                    text: None,
                    folder,
                    query: Some(query),
                    source: InputSource::Internal,
                });
                return Ok(());
            }
        }
        if query == Query::Usage {
            c.usage.start(agent, &self.catalog.path, dir, ctx);
            return Ok(());
        }
        let inspect = if query == Query::Effort && h.model.is_some() {
            Query::Models
        } else {
            query
        };
        c.stop_lookup();
        let ctx = ctx.clone();
        match Link::open(
            agent.clone(),
            self.catalog.path.clone(),
            dir.to_path_buf(),
            Start::Inspect(inspect),
            move || ctx.request_repaint_after(crate::session::FRAME_DELAY),
        ) {
            Ok(link) => {
                c.lookup = Some(link);
                c.lookup_query = Some(query);
            }
            Err(e) if matches!(query, Query::Models | Query::Effort) => {
                c.models.result = Some(Err(e.to_string()))
            }
            Err(e) => c.diagnostic = Some(e.to_string()),
        }
        Ok(())
    }
    pub(super) fn send_chat(
        &mut self,
        id: u64,
        target: &str,
        user_message: Option<&str>,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        self.send_message(id, target, user_message, InputSource::Chat, ctx)
    }
    pub(super) fn send_message(
        &mut self,
        id: u64,
        target: &str,
        user_message: Option<&str>,
        source: InputSource,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        self.send_message_in(self.state.current, id, target, user_message, source, ctx)
    }

    pub(super) fn send_message_in(
        &mut self,
        project: usize,
        id: u64,
        target: &str,
        user_message: Option<&str>,
        source: InputSource,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        if self.teams.waiting_for_consultation(id) {
            return Err("Aguarde o retorno do apoio antes de enviar outra mensagem.".into());
        }
        if self.scan.is_some() {
            return Err("Aguarde a verificação das CLIs.".into());
        }
        let a = self
            .catalog
            .agents
            .iter()
            .find(|a| a.id == target && Adapter::for_agent(a).is_some())
            .ok_or("O perfil está indisponível para conversa. Verifique Agentes locais.")?;
        let p = self
            .state
            .projects
            .get_mut(project)
            .ok_or("Projeto indisponível.")?;
        let meta = p.sessions.get_mut(&id).ok_or("Tarefa indisponível.")?;
        let dir = meta.directory(&p.dir);
        if !dir.is_dir() {
            return Err(format!("Pasta de trabalho indisponível: {}", dir.display()));
        }
        let c = self.chats.entry(id).or_default();
        if c.busy || c.follow_up.is_some() {
            return Err("Aguarde ou interrompa a resposta atual.".into());
        }
        if matches!(source, InputSource::RemoteRelay(_)) && !c.approvals.is_empty() {
            return Err("Responda à aprovação pendente para continuar.".into());
        }
        let existing = meta.chat.as_ref();
        let different = existing.is_none_or(|h| h.agent != a.id);
        let machine = existing.and_then(|h| h.machine.as_ref());
        if machine.is_none() && existing.is_some_and(|h| h.file_sync.is_some()) {
            return Err("O destino da cópia Git está indisponível.".into());
        }
        if let Some(m) = machine {
            m.validate()?;
            if different || m.family != a.family || !p.machines.contains(m) {
                return Err(
                    "O destino SSH mudou ou foi removido. Confira Máquinas neste projeto.".into(),
                );
            }
            if c.message_attachments(&source)
                .is_some_and(|draft| user_message.is_none() || !draft.files.is_empty())
                || (source == InputSource::Composer && c.selected.is_some())
            {
                return Err(
                    "Envie apenas texto à máquina remota, sem arquivos ou skills locais.".into(),
                );
            }
            if !(matches!(source, InputSource::TeamReply | InputSource::Composer)
                || (source == InputSource::Internal && existing.is_some_and(|h| h.count() == 0)))
            {
                return Err(
                    "Para enviar à máquina remota, continue pela aba Conversa em Equipes.".into(),
                );
            }
        }
        if source == InputSource::TeamReply {
            let folder = super::claude_trust::Folder::resolve(dir).map_err(|e| e.to_string())?;
            if different
                || meta.team_chat.is_some()
                || !meta.message_queue.is_empty()
                || !c.can_consult(&folder, a)
            {
                return Err(
                    "Confira a sessão e as pendências em Abrir conversa antes de continuar.".into(),
                );
            }
        }
        let transferring = matches!(source, InputSource::Transfer(_));
        if transferring
            && meta.team_chat.as_ref().is_some_and(|room| {
                room.pending || room.run.as_ref().is_some_and(crate::team::Run::active)
            })
        {
            return Err("Conclua a rodada ou descarte o plano pendente antes de trocar o orquestrador da sala.".into());
        }
        if transferring
            && (!different
                || existing.is_none_or(|h| !destination(a, h))
                || user_message.is_none_or(|m| m.trim().is_empty()))
        {
            return Err("Confira o perfil e o texto antes de transferir a conversa.".into());
        }
        if different
            && existing.is_some_and(|h| h.count() > 0 || h.limited_family.is_some())
            && !transferring
        {
            return Err(
                "Escolha o perfil de destino e revise o contexto da transferência antes de enviar."
                    .into(),
            );
        }
        let text = user_message
            .map(str::trim)
            .unwrap_or(crate::chat::CONTINUE_TASK);
        let draft = c
            .message_attachments(&source)
            .filter(|_| user_message.is_some());
        if draft.as_ref().is_some_and(|files| files.importing()) {
            return Err("Aguarde a importação dos anexos.".into());
        }
        let payload = attachment::prompt(text, draft.map_or(&[][..], |d| d.files.as_slice()));
        if payload.len() > crate::chat::MAX_PROMPT_BYTES {
            return Err("A mensagem excede 64 kB.".into());
        }
        let selected = if matches!(source, InputSource::Chat | InputSource::Composer)
            && !different
            && user_message.is_some()
        {
            c.selected.clone()
        } else {
            None
        };
        if machine.is_none()
            && (!payload.is_empty() || selected.is_some())
            && Adapter::for_agent(a) == Some(Adapter::Claude)
        {
            let folder = super::claude_trust::Folder::resolve(dir)
                .map_err(|error| format!("Pasta do Claude indisponível ({error})."))?;
            if !self.claude_trusted.contains(&folder) {
                if matches!(
                    source,
                    InputSource::Remote | InputSource::RemoteRelay(_) | InputSource::Queued
                ) {
                    return Err(super::claude_trust::REQUIRED.into());
                }
                self.dialog = Some(super::Dialog::TrustClaude {
                    project,
                    query: None,
                    source,
                    task: id,
                    target: target.to_owned(),
                    text: user_message.map(str::to_owned),
                    folder,
                });
                return Ok(());
            }
        }
        let mut new_meter_connection = false;
        let mut resuming_native = false;
        let started_at = Instant::now();
        let sent_at = crate::chat::now_timestamp();
        let sending = !payload.is_empty() || selected.is_some();
        if (different || sending) && source != InputSource::Queued {
            c.queue
                .pause(Some("A fila foi pausada por uma mudança na conversa."));
        }
        let capture = (sending && machine.is_none()).then(|| turn::Capture::start(dir, ctx));
        if sending {
            let model = existing
                .filter(|_| !different)
                .and_then(|h| h.model.as_ref())
                .map(|m| m.id.clone());
            let effort = existing
                .filter(|_| !different)
                .and_then(|h| h.effort.clone());
            let fresh = different || !c.connected();
            if fresh {
                let ctx = ctx.clone();
                let previous = source.recovery_history(existing);
                let (message, fallback) = previous.map_or_else(
                    || (payload.to_string(), payload.to_string()),
                    |h| {
                        let linked_directory = (meta.previous_dir.is_some()
                            && h.native_session.is_none())
                        .then_some(dir);
                        if let Some(fallback) = h.transferred_recovery(&payload, linked_directory) {
                            let instruction = h.recovery_instruction(&payload, linked_directory);
                            return (instruction, fallback);
                        }
                        let (context, instruction) = if different && linked_directory.is_none() {
                            (
                                h.context(),
                                format!("Mensagem atual do usuário:\n{payload}"),
                            )
                        } else {
                            (
                                h.recovery_context(),
                                h.recovery_instruction(&payload, linked_directory),
                            )
                        };
                        let fallback = crate::chat::recovery_prompt(&context, &instruction);
                        (instruction, fallback)
                    },
                );
                let memory = previous
                    .filter(|h| machine.is_none() && !h.transferred())
                    .and_then(|h| self.memory.load(h.memory_id()?.to_owned(), h.count()).ok());
                let resume = previous
                    .filter(|_| !different && a.family != "agy")
                    .and_then(|h| h.native_session.clone())
                    .map(|id| crate::chat::Resume {
                        id,
                        // Native role sessions already know their previous prompt.
                        // Do not append a copy of an old board to a new request.
                        prompt: if a.interactive_only()
                            || matches!(
                                source,
                                InputSource::TeamContinuation
                                    | InputSource::TeamReply
                                    | InputSource::TeamOrchestrator(_)
                            ) {
                            payload.to_string()
                        } else {
                            message.clone()
                        },
                    });
                resuming_native = resume.is_some();
                let new = Link::open(
                    a.clone(),
                    self.catalog.path.clone(),
                    dir.to_path_buf(),
                    Start::Turn(Box::new(FirstPrompt {
                        machine: machine.cloned(),
                        file_sync: existing
                            .and_then(|h| h.file_sync.clone())
                            .map(|s| (s, source == InputSource::Internal)),
                        remote_skill: existing.is_some_and(|h| h.skill_progress.is_some()),
                        validation_lock: (a.family == "claude")
                            .then(|| self.store.root.join(crate::validation_queue::LOCK_FILE)),
                        model,
                        effort,
                        skill: selected.clone(),
                        fallback,
                        message,
                        memory,
                        resume,
                    })),
                    move || ctx.request_repaint_after(crate::session::FRAME_DELAY),
                )
                .map_err(|e| e.to_string())?;
                let draft_skill = (source == InputSource::Queued)
                    .then(|| c.selected.take())
                    .flatten();
                c.disconnect();
                c.selected = draft_skill;
                c.children.clear();
                c.link = Some(new);
                c.connection_folder = super::claude_trust::Folder::resolve(dir).ok();
                c.connection_profile = Some(queue::profile_identity(a));
                c.remote_cli = machine.is_some();
                c.family = a.family.clone();
                new_meter_connection = true;
            } else if let Some(link) = &mut c.link {
                link.send(Command::Prompt(
                    payload.into_owned(),
                    selected.clone(),
                    model,
                    effort,
                ))
                .map_err(|e| e.to_string())?;
            }
        } else if different {
            c.disconnect();
        }
        if different {
            c.usage = Default::default();
            c.quota_signal = None;
        }
        let h = meta.chat.get_or_insert_with(Default::default);
        if new_meter_connection {
            h.meter.start_connection(resuming_native);
        }
        if different {
            h.model = None;
            h.limited_family = None;
            h.effort = None;
            h.native_session = None;
            h.meter.context = None;
            c.models = Default::default();
            c.usage = Default::default();
            c.children.clear();
            c.skill_filter.clear();
            c.slash_search = false;
            h.memory_read = None;
        }
        h.agent = a.id.clone();
        h.caption = h
            .machine
            .as_ref()
            .map_or_else(|| a.caption(), |m| format!("SSH · {}", m.label()));
        if transferring && let Some(room) = &mut meta.team_chat {
            room.coordinator.clone_from(&a.id);
        }
        if source != InputSource::Queued {
            c.terminal = false;
        }
        if sending {
            if let Some(capture) = capture {
                c.changes.turn.begin(capture);
            }
            if user_message.is_some() {
                let display = match &source {
                    InputSource::Relay(note)
                    | InputSource::RemoteRelay(note)
                    | InputSource::TeamOrchestrator(note) => note.clone(),
                    _ => selected
                        .as_ref()
                        .map_or_else(|| text.into(), |s| s.invocation(text)),
                };
                let files = if let Some(draft) = c.message_attachments(&source) {
                    draft.error = None;
                    std::mem::take(&mut draft.files)
                        .into_iter()
                        .map(DraftFile::keep)
                        .collect()
                } else {
                    vec![]
                };
                if let InputSource::Transfer(note) = &source {
                    h.record_transfer(text.to_owned(), note.clone(), sent_at);
                } else {
                    h.append_user_with_files(display, sent_at, files);
                }
                if matches!(source, InputSource::Chat | InputSource::Composer) {
                    c.selected = None;
                }
            }
            h.status =
                Some("Turno iniciado. Uma nova abertura da janela requer envio manual.".into());
            h.outcome = None;
            meta.finished = false;
            c.busy = true;
            c.compaction = ContextCompaction::Idle;
            c.reply_started_at = user_message.is_some().then_some(started_at);
            c.last_reply_text_at = None;
            c.approvals.clear();
            if matches!(
                source,
                InputSource::Chat | InputSource::Composer | InputSource::Sidebar
            ) && user_message.is_some()
                && c.draft.trim() == text
            {
                c.set_draft(String::new());
            }
            if source == InputSource::TeamReply && c.team_reply.text.trim() == text {
                c.team_reply.text.clear();
            }
            if source != InputSource::Queued {
                c.skills_open = false;
            }
            c.diagnostic = None;
            c.text.clear();
            c.skill_text.clear();
            c.clear_preview();
            meta.set_review(false);
        }
        self.dirty = true;
        Ok(())
    }

    pub(super) fn compose_worker(
        &mut self,
        parent: u64,
        task: u64,
        draft: String,
        send: bool,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let chat = self
            .state
            .projects
            .get(self.state.current)
            .and_then(|p| p.sessions.get(&task))
            .filter(|meta| meta.parent_task == Some(parent))
            .and_then(|meta| meta.chat.as_ref())
            .ok_or("Conversa do subagente indisponível.")?;
        let c = self.chats.entry(task).or_default();
        c.set_draft(draft);
        if !send || c.draft.trim().is_empty() {
            return Ok(());
        }
        if c.busy {
            return c.send_follow_up(false).map_err(|e| e.to_string());
        }
        let target = chat.agent.clone();
        let text = c.draft.clone();
        self.send_message(task, &target, Some(&text), InputSource::Sidebar, ctx)
    }

    pub(super) fn send_to_native_child(&mut self, parent: u64, id: &str, ctx: &egui::Context) {
        let result = self.submit_native_message(parent, id, ctx);
        if let Err(error) = result
            && let Some(c) = self.chats.get_mut(&parent)
        {
            c.finish_native_message(id, Err(error));
        }
    }

    fn submit_native_message(
        &mut self,
        parent: u64,
        id: &str,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let c = self
            .chats
            .get_mut(&parent)
            .ok_or("Conversa principal indisponível.")?;
        let child = c
            .children
            .iter()
            .find(|child| child.id == id)
            .ok_or("Subagente indisponível.")?;
        if let Some(reason) = c.native_input_blocked(child) {
            return Err(reason.into());
        }
        let composer = c
            .native_composers
            .get(id)
            .ok_or("Digite uma mensagem para o subagente.")?;
        if composer.sending || composer.text.trim().is_empty() {
            return Ok(());
        }
        let text = composer.text.trim();
        if text.len() > crate::chat::MAX_PROMPT_BYTES {
            return Err("A mensagem excede 64 kB.".into());
        }
        if child.source == "codex" {
            c.link
                .as_mut()
                .unwrap()
                .send(Command::ChildPrompt(id.to_owned(), text.to_owned()))
                .map_err(|error| error.to_string())?;
            let composer = c.native_composers.get_mut(id).unwrap();
            composer.receipt = None;
            composer.sending = true;
        } else {
            let prompt = relay_to_claude(id, text);
            let note = format!("Para {}\n{text}", child.title());
            if c.busy {
                c.queue_follow_up(
                    prompt,
                    false,
                    Some(Relay {
                        child: id.to_owned(),
                        note,
                    }),
                    false,
                )
                .map_err(|e| e.to_string())?;
                let composer = c.native_composers.get_mut(id).unwrap();
                composer.receipt = None;
                composer.sending = true;
            } else {
                let agent = self
                    .state
                    .projects
                    .get(self.state.current)
                    .and_then(|p| p.sessions.get(&parent))
                    .and_then(|m| m.chat.as_ref())
                    .ok_or("Conversa principal indisponível.")?
                    .agent
                    .clone();
                self.send_message(parent, &agent, Some(&prompt), InputSource::Relay(note), ctx)?;
                self.chats
                    .get_mut(&parent)
                    .unwrap()
                    .finish_native_message(id, Ok("Encaminhamento solicitado ao Claude."));
            }
        }
        Ok(())
    }
    pub(super) fn stop_chats(&mut self) {
        for p in &mut self.state.projects {
            let mut delegation_results = Vec::new();
            for (id, m) in &mut p.sessions {
                if let Some(c) = self.chats.get_mut(id)
                    && m.chat.is_some()
                {
                    if let Some(result) = c.cancel_task(m, &self.memory) {
                        delegation_results.push(result);
                    }
                    c.save_draft(&mut m.draft);
                }
            }
            for result in delegation_results {
                self.dirty |= result.record(p);
            }
        }
        for (_, c) in self.chats.drain() {
            self.closed_chats.extend(c.retired);
        }
        for w in self.closed_chats.drain(..) {
            let _ = w.join();
        }
    }
    pub(super) fn open_chat_terminal(&mut self, id: u64, ctx: &egui::Context) {
        let p = &self.state.projects[self.state.current];
        let Some(m) = p.sessions.get(&id) else {
            return;
        };
        let Some(h) = &m.chat else {
            return;
        };
        if let Some(chat) = self.chats.get_mut(&id)
            && chat.docked_terminal
        {
            chat.docked_terminal = false;
            self.focus = Some(id);
            return;
        }
        let target = h.agent.clone();
        let run = m.runs(id).find(|(_, r)| r.agent == target).map(|(k, _)| k);
        if let Some(key) = run {
            self.state.projects[self.state.current]
                .sessions
                .get_mut(&id)
                .unwrap()
                .select_run(id, key);
            // A stopped PTY still has scrollback. Reopening the panel must
            // not discard it or start another process without a request.
            if !self.sessions.contains_key(&key) {
                self.restart_terminal(ctx, id);
            }
        } else {
            match self.spawn_agent(ctx, &target, false, m.directory(&p.dir)) {
                Ok((s, r)) => {
                    let key = self.state.id();
                    self.state.projects[self.state.current]
                        .sessions
                        .get_mut(&id)
                        .unwrap()
                        .add_run(key, r);
                    self.sessions.insert(key, s);
                }
                Err(e) => {
                    self.notice = Some(e);
                    return;
                }
            }
        }
        let c = self.chats.entry(id).or_default();
        c.docked_terminal = true;
        c.terminal = false;
        c.focus_draft = false;
        self.focus = Some(id);
        self.dirty = true;
    }
}
pub(super) struct Panel<'a> {
    pub task_status: super::task_list::TaskStatus,
    pub workers: &'a [super::delegation::Worker<'a>],
    pub ledger: &'a [meter::Scope<'a>],
    pub parent: Option<(u64, &'a str)>,
    pub id: u64,
    pub name: &'a str,
    pub dir: &'a std::path::Path,
    pub standalone: bool,
    pub previous_dir: Option<&'a std::path::Path>,
    pub worktree: Option<&'a crate::worktree::Worktree>,
    pub project_tasks: &'a std::collections::BTreeMap<u64, crate::workspace::Meta>,
    pub review_dir: Option<&'a std::path::Path>,
    pub pull_request_url: Option<&'a str>,
    pub preview_url: Option<&'a str>,
    pub focus: bool,
    pub memory: Option<&'a Memory>,
}
impl Panel<'_> {
    fn allows_aside(&self) -> bool {
        self.project_tasks
            .get(&self.id)
            .is_some_and(|m| m.team_chat.is_none())
    }
}

fn side_by_side(width: f32) -> bool {
    width >= 795.
}

fn approval_sidebar(width: f32, height: f32, pending: bool, preview_adjacent: bool) -> bool {
    // At notebook widths the transcript and composer still need room to work.
    // The right rail appears when the task canvas can keep a useful reading
    // column beside it, which is typically a 1366 px desktop with navigation.
    pending && width >= 950. && height >= 560. && !preview_adjacent
}

fn show_summary(h: &History, c: &Conversation, workers: &[super::delegation::Worker<'_>]) -> bool {
    // Persisted results are already in the transcript. The rail is useful
    // only when it can show members of this session or a proposal to review.
    !workers.is_empty() || !c.children.is_empty() || super::delegation::has_proposal(h)
}

pub(super) fn panel(
    ui: &mut egui::Ui,
    h: &History,
    c: &mut Conversation,
    catalog: &Catalog,
    profile_usage: &mut std::collections::HashMap<String, super::usage::Usage>,
    panel: Panel<'_>,
    file_drop: Option<&mut super::file_drop::Frame>,
) -> Option<Action> {
    let Panel {
        id,
        focus: _,
        workers,
        parent,
        task_status,
        ..
    } = panel;
    let mut action = None;
    c.pull_request.sync(
        ui.ctx(),
        panel.review_dir.unwrap_or(panel.dir),
        panel.pull_request_url,
        (!c.busy).then(|| h.count()),
        (panel.review_dir.is_none() && panel.worktree.is_none()).then_some(panel.name),
    );
    let width = ui.available_width();
    let height = ui.available_height();
    let wide = side_by_side(width);
    let review_visible = c.review.is_some() && !c.preview_adjacent;
    let permission_sidebar =
        approval_sidebar(width, height, !c.approvals.is_empty(), c.preview_adjacent);
    let agent_caption = catalog
        .agents
        .iter()
        .find(|agent| agent.id == h.agent)
        .map_or_else(|| h.caption.clone(), |agent| agent.caption());
    let mut approval_in_sidebar = false;
    c.compact_review = (!wide || c.expanded_review) && !c.preview_adjacent;
    if let Some(selected) = c.pull_request.dialog(ui.ctx(), id, panel.pull_request_url) {
        action = Some(selected);
    }
    if review_visible {
        let full = c.compact_review;
        let mut show = |ui: &mut egui::Ui| {
            review::show(ui, h, c, &panel, catalog, profile_usage, &mut action);
        };
        if full {
            show(ui);
            return action;
        }
        let max = (width - 450.).min(width * 0.56);
        let light = !ui.visuals().dark_mode;
        egui::SidePanel::right(egui::Id::new(("task-review", id)))
            .width_range(330. ..=max)
            .default_width((width * 0.4).clamp(330., max))
            .resizable(true)
            .frame(
                egui::Frame::new()
                    .fill(style::surface(light))
                    .inner_margin(egui::Margin::symmetric(11, 9)),
            )
            .show_inside(ui, show);
    } else if permission_sidebar {
        let req = c
            .approvals
            .front()
            .expect("approval rail requires a request");
        let remote_id = req.remote_id;
        let count = c.approvals.len();
        let busy = c.busy;
        let draft = !c.draft.is_empty();
        let light = !ui.visuals().dark_mode;
        let mut show_changes = false;
        let selected = egui::SidePanel::right(egui::Id::new(("permission-review", id)))
            .width_range(315. ..=((width - 500.).min(width * 0.42).max(315.)))
            .default_width((width * 0.37).clamp(340., 420.))
            .resizable(true)
            .frame(
                egui::Frame::new()
                    .fill(style::surface(light))
                    .stroke((1., style::line(light)))
                    .inner_margin(egui::Margin::symmetric(13, 11)),
            )
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    let tab_icon = |ui: &mut egui::Ui, icon, color| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(17., 32.), egui::Sense::hover());
                        style::draw_icon(ui.painter(), rect.center(), icon, color);
                    };
                    tab_icon(ui, style::Icon::Alert, ui.visuals().warn_fg_color);
                    let permission = ui.selectable_label(true, "Permissão");
                    ui.painter().hline(
                        permission.rect.x_range(),
                        permission.rect.bottom(),
                        (2., style::accent(light)),
                    );
                    tab_icon(ui, style::Icon::Diff, style::muted(light));
                    let changes = ui.selectable_label(false, "Alterações");
                    if changes.clicked() {
                        show_changes = true;
                    }
                });
                ui.separator();
                approval::show(ui, req, count, &agent_caption, false, true, busy, draft)
            })
            .inner;
        if show_changes {
            review::select(ui, c, Tab::Changes);
        } else {
            match selected {
                Some(approval::Intent::Inspect) => c.request_detail = Some(remote_id),
                Some(approval::Intent::Stop) => c.stop_confirm = true,
                Some(approval::Intent::Decide(key)) => {
                    action = Some(Action::Decision(id, remote_id, key))
                }
                None => {}
            }
            approval_in_sidebar = true;
        }
    }
    review::header(
        ui,
        h,
        c,
        &panel,
        review_visible || c.preview_adjacent,
        approval_in_sidebar,
        &mut action,
    );
    if c.review != Some(Tab::Changes) {
        c.pull_request.row(ui, panel.pull_request_url, false);
    }
    if let Some((principal, name)) = parent {
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("← Principal").on_hover_text(name).clicked() {
                action = Some(Action::VisitTask(principal));
            }
            let aside = panel
                .project_tasks
                .get(&id)
                .is_some_and(|m| m.conversation_aside);
            ui.weak(if aside {
                "Conversa lateral"
            } else {
                "Subtarefa"
            });
            if super::delegation::has_result(h)
                && ui
                    .small_button(if aside {
                        "Inserir sugestão no rascunho"
                    } else {
                        "Levar resultado ao principal"
                    })
                    .clicked()
            {
                action = Some(Action::ReturnResult(id));
            }
        });
    }
    let mut right_gutter = 0.;
    if !review_visible
        && !approval_in_sidebar
        && !c.preview_adjacent
        && wide
        && show_summary(h, c, workers)
    {
        let before = ui.available_width();
        egui::SidePanel::right(egui::Id::new(("activity-summary", id)))
            .resizable(false)
            .exact_width((width * 0.22).clamp(222., 290.))
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(5, 8)))
            .show_inside(ui, |ui| {
                inspector::summary(ui, h, c, id, workers, &mut action)
            });
        right_gutter = before - ui.available_width();
    } else if !review_visible {
        inspector::running_names(ui, c, workers);
    }
    let drop_area = ui.available_rect_before_wrap();
    // An approval blocks follow-up messages. Give the decision priority on
    // short panes without clearing the draft or taking away the stop action.
    let compact_request = !c.approvals.is_empty()
        && (ui.available_height() < 405. || !c.attachments.files.is_empty());
    let composer_area = egui::TopBottomPanel::bottom(egui::Id::new(("chat-composer", id)))
        .show_separator_line(false)
        .frame(egui::Frame::NONE)
        .show_inside(ui, |ui| {
            view::column(ui, right_gutter, |ui| {
                if c.away_from_end && ui.small_button("↓  Ir para a última mensagem").clicked() {
                    c.go_latest = true;
                }
                if !approval_in_sidebar && let Some(req) = c.approvals.front() {
                    match ui
                        .push_id(("approval", id, req.remote_id), |ui| {
                            approval::show(
                                ui,
                                req,
                                c.approvals.len(),
                                &agent_caption,
                                compact_request,
                                false,
                                c.busy,
                                !c.draft.is_empty(),
                            )
                        })
                        .inner
                    {
                        Some(approval::Intent::Inspect) => c.request_detail = Some(req.remote_id),
                        Some(approval::Intent::Stop) => c.stop_confirm = true,
                        Some(approval::Intent::Decide(key)) => {
                            action = Some(Action::Decision(id, req.remote_id, key))
                        }
                        None => {}
                    }
                }
            });
            if !compact_request {
                composer::show(ui, h, c, catalog, &panel, right_gutter, &mut action);
            }
        });
    // TopBottomPanel starts at the previous frame's height. A new approval
    // can otherwise paint half of the composer until the next input event.
    if !c.approvals.is_empty()
        && composer_area.response.rect.bottom() > drop_area.bottom() + 1.
        && composer_area.response.rect.height() < drop_area.height()
        && action.is_none()
    {
        ui.ctx()
            .request_discard("acomodar o pedido antes de exibir a decisão");
    }
    let timeline_height = (ui.available_height() - 5.).max(1.);
    let jumping = c.go_to_reply.is_some();
    let scroll = egui::ScrollArea::vertical()
        .id_salt(("timeline", id))
        .stick_to_bottom(!jumping)
        .animated(!jumping && !c.go_latest)
        .min_scrolled_height(1.)
        .max_height(timeline_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            view::column(ui, right_gutter, |ui| {
                if h.messages.is_empty() && h.subagent_results.is_empty() && !c.has_active_child() {
                    ui.add_space((timeline_height * 0.27).max(8.));
                    ui.vertical_centered(|ui| {
                        style::mark(ui, 38.);
                        ui.add_space(8.);
                        ui.label(
                            RichText::new("Descreva a primeira mudança")
                                .font(style::title_font(23.)),
                        );
                        ui.weak("O agente começa a trabalhar quando você envia a mensagem.");
                        ui.add_space(4.);
                        ui.label(
                            RichText::new(
                                "Ctrl+Enter para enviar    ·    / para escolher uma skill",
                            )
                            .color(style::accent(!ui.visuals().dark_mode)),
                        );
                    });
                }
                if h.discarded > 0 {
                    ui.small(format!(
                        "{} mensagens anteriores saíram do histórico local.",
                        h.discarded
                    ));
                }
                view::transcript(ui, h, c, panel.allows_aside().then_some(id), &mut action);
                if c.busy && c.approvals.is_empty() {
                    ui.weak(c.status(h).0);
                } else if !c.busy && c.has_active_child() {
                    ui.weak("Subagentes em execução em segundo plano");
                }
                if let Some(status) = &h.status
                    && !c.busy
                {
                    ui.colored_label(ui.visuals().warn_fg_color, status);
                    if let Some(family) = h.limited_family.as_deref()
                        && let Some(alternative) = catalog
                            .agents
                            .iter()
                            .filter(|a| destination(a, h))
                            .min_by_key(|a| {
                                (
                                    !(a.family == family && a.profile.is_some()),
                                    a.id != "codex",
                                )
                            })
                    {
                        ui.small("Escolha o contexto antes de mudar de perfil.");
                        if ui
                            .button(format!("Continuar com {}", alternative.caption()))
                            .clicked()
                        {
                            c.open_transfer(Some(alternative.id.clone()));
                        }
                    }
                }
                if let Some(text) = &c.diagnostic {
                    ui.label(text);
                }
                if !c.busy
                    && !c.connected()
                    && !h.messages.is_empty()
                    && task_status.group != super::task_list::Group::Finished
                    && catalog
                        .agents
                        .iter()
                        .any(|agent| agent.id == h.agent && Adapter::for_agent(agent).is_some())
                    && ui
                        .button("Retomar tarefa")
                        .on_hover_text("Continue com o histórico salvo desta conversa.")
                        .clicked()
                {
                    action = Some(Action::ContinueChat(id, h.agent.clone()));
                }
                if c.go_latest {
                    ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                }
            })
        });
    c.go_latest = false;
    c.away_from_end =
        scroll.state.offset.y + scroll.inner_rect.height() + 5. < scroll.content_size.y;
    let modal_open = c.request_detail.is_some() || c.stop_confirm || c.transfer.is_some();
    if let Some(drop) = file_drop
        && !compact_request
        && !modal_open
        && c.follow_up.is_none()
        && c.attachments.can_add()
    {
        let area = egui::Rect::from_min_max(
            drop_area.min,
            egui::pos2(drop_area.right(), composer_area.response.rect.bottom()),
        );
        if let Some(files) = drop.target(ui, area, "Solte para anexar à conversa") {
            action = Some(Action::AttachFiles(id, files));
        }
    }
    if let Some(req) = c
        .approvals
        .front()
        .filter(|r| c.request_detail == Some(r.remote_id))
    {
        let modal = style::modal(ui.ctx(), ("inspect-approval", id)).show(ui.ctx(), |ui| {
            style::dialog_width(ui, 600.);
            style::dialog_title(ui, "Pedido da CLI", style::Icon::Alert);
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(ui.ctx().screen_rect().height() * 0.55)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(&req.detail).monospace()).wrap());
                });
            style::dialog_actions(ui, |ui| {
                if ui.add(style::secondary("Voltar à decisão")).clicked() {
                    c.request_detail = None;
                }
            });
        });
        if modal.should_close() {
            c.request_detail = None;
        }
    } else {
        c.request_detail = None;
    }
    if c.stop_confirm && c.busy {
        let modal = style::modal(ui.ctx(), ("stop-chat", id)).show(ui.ctx(), |ui| {
            style::dialog_width(ui, 420.);
            style::dialog_title(ui, "Interromper esta execução?", style::Icon::Alert);
            ui.label(format!("O processo de {} desta tarefa e seus subprocessos locais serão encerrados. O texto recebido ficará na conversa.", h.caption));
            style::dialog_actions(ui, |ui| {
                if style::destructive(ui, "Interromper tarefa").clicked() {
                    c.stop_confirm = false;
                    action = Some(Action::CancelChat(id));
                }
                if ui.add(style::secondary("Continuar executando")).clicked() {
                    c.stop_confirm = false;
                }
            });
        });
        if modal.should_close() {
            c.stop_confirm = false;
        }
    } else {
        c.stop_confirm = false;
    }
    if c.models.open {
        models::show(
            ui.ctx(),
            id,
            h,
            &mut c.models,
            &mut c.focus_draft,
            &mut action,
        );
    }
    if c.usage.open {
        usage::show(ui.ctx(), id, h, c, &mut action);
    }
    if c.skills_open {
        let claude = catalog
            .agents
            .iter()
            .any(|a| a.id == h.agent && a.family == "claude");
        skills::show(ui.ctx(), id, c, claude);
    }
    if c.transfer.is_some() {
        transfer::show(ui.ctx(), &panel, h, c, catalog, &mut action);
    }
    action
}
fn destination(a: &Agent, h: &History) -> bool {
    a.id != h.agent && super::delegation::can_execute(a, h)
}
// Desktop and remote clients address the same queue. CLI request IDs can
// repeat after a reconnect, so only use them on the wire.
fn resolve_once(
    approvals: &mut VecDeque<Approval>,
    request: u64,
    choice: String,
    send: impl FnOnce(Command) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let current = approvals
        .front()
        .filter(|r| r.remote_id == request)
        .ok_or_else(|| {
            std::io::Error::other("O pedido de aprovação já mudou. Confira a conversa.")
        })?;
    if !current.choices.iter().any(|(id, _)| *id == choice) {
        return Err(std::io::Error::other(
            "A escolha não faz parte deste pedido.",
        ));
    }
    send(Command::Decide(current.id.clone(), choice))?;
    approvals.pop_front();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracked_history() -> History {
        use crate::team::skill::workflow::{Progress, Route, Stage};
        let route = Route {
            title: "Implementar".into(),
            references: vec![],
            finish: String::new(),
            ordered: true,
            stages: vec![
                Stage {
                    title: "Validar".into(),
                    detail: String::new()
                };
                5
            ],
        };
        let mut progress = Progress::default();
        progress.routes = vec![route; 5];
        History {
            caption: "Orquestrador".into(),
            skill_progress: Some(progress),
            ..History::default()
        }
    }

    const REPORTS: &str = "Escopo confirmado.\n\n[[fluxo 5 2 concluida]] (coleta já feita) [[fluxo 5 3 concluida]] (fila de 1 tarefa)\n\n[[fluxo 5 4 concluida]] — pasta preparada.\n\n[[fluxo 5 5 iniciada]] (em andamento)";
    const VISIBLE: &str = "Escopo confirmado.\n\n**Etapa 2 concluída** (coleta já feita)  \n**Etapa 3 concluída** (fila de 1 tarefa)\n\n**Etapa 4 concluída** — pasta preparada.\n\n**Etapa 5 iniciada** (em andamento)";

    #[test]
    fn inline_reports_survive_every_stream_boundary_and_update_only_on_confirmation() {
        use crate::team::skill::workflow::Phase;
        let mut h = tracked_history();
        let mut c = Conversation {
            family: "claude".into(),
            busy: true,
            ..Default::default()
        };
        for ch in REPORTS.chars() {
            c.append_preview(&h, &ch.to_string());
            assert!(
                !c.team_preview().contains("[[fluxo"),
                "{}",
                c.team_preview()
            );
        }
        assert_eq!(c.team_preview(), VISIBLE);
        assert_eq!(h.skill_progress.as_ref().unwrap().last, None);
        c.clear_preview();
        assert!(c.team_preview().is_empty());
        for ch in REPORTS.chars() {
            c.append_confirmed(&mut h, &ch.to_string());
            assert!(
                !c.team_preview().contains("[[fluxo"),
                "{}",
                c.team_preview()
            );
        }
        assert_eq!(c.team_preview(), VISIBLE);
        let progress = h.skill_progress.as_ref().unwrap();
        assert_eq!(progress.last, Some((4, 4)));
        for step in 1..=3 {
            assert_eq!(progress.phase(4, step), Some(Phase::Done));
        }
        assert_eq!(progress.phase(4, 4), Some(Phase::Running));
        c.commit_text(&mut h, true);
        assert_eq!(h.messages.len(), 1);
        assert_eq!(h.messages[0].text, VISIBLE);
        c.append_confirmed(&mut h, "Pronto.");
        c.commit_text(&mut h, true);
        assert_eq!(h.messages[1].text, "Pronto.");
    }

    #[test]
    fn discarded_preview_does_not_advance_progress_and_claude_interruption_keeps_text() {
        let mut h = tracked_history();
        let mut c = Conversation::default();
        c.append_preview(&h, REPORTS);
        c.clear_preview();
        c.append_confirmed(&mut h, "Nova resposta.");
        c.commit_text(&mut h, true);
        assert_eq!(h.messages[0].text, "Nova resposta.");
        assert_eq!(h.skill_progress.as_ref().unwrap().last, None);
        c.family = "claude".into();
        c.append_preview(&h, REPORTS);
        c.commit_text(&mut h, false);
        assert_eq!(h.messages[1].text, VISIBLE);
        assert_eq!(h.skill_progress.as_ref().unwrap().last, Some((4, 4)));
    }

    #[test]
    fn old_skill_replies_are_projected_without_replaying_or_editing_user_examples() {
        let mut h = tracked_history();
        h.append_user(REPORTS.into(), None);
        h.append_reply(REPORTS.into(), None, None);
        assert_eq!(h.visible_message(&h.messages[0]), REPORTS);
        assert_eq!(h.visible_message(&h.messages[1]), VISIBLE);
        assert_eq!(h.messages[1].text, REPORTS);
        assert_eq!(h.skill_progress.as_ref().unwrap().last, None);
        let mut plain = History::default();
        let mut c = Conversation::default();
        c.append_confirmed(&mut plain, REPORTS);
        c.commit_text(&mut plain, true);
        assert_eq!(plain.visible_message(&plain.messages[0]), REPORTS);
    }

    #[test]
    fn markdown_examples_and_invalid_reports_stay_literal() {
        let mut h = tracked_history();
        let mut c = Conversation::default();
        let examples = concat!(
            "Exemplo `[[fluxo 5 2 iniciada]]`.\n\n",
            "~~~txt\n[[fluxo 5 3 bloqueada]]\n~~~\n\n",
            "> [[fluxo 5 4 dispensada]]\n\n",
            "[[fluxo 5 4 concluida]](https://example.org)\n\n",
            "\\[[fluxo 5 1 iniciada]]\n[[fluxo 5 6 concluida]] (inválida)\n",
            "[[fluxo 5 4 desconhecida]]\n[[fluxo 0 4 bloqueada]]\n[[fluxo 5 2 inici",
        );
        assert!(!c.append_confirmed(&mut h, examples));
        c.commit_text(&mut h, true);
        assert_eq!(h.messages[0].text, examples);
        assert_eq!(h.skill_progress.as_ref().unwrap().last, None);
    }

    #[test]
    fn scheduled_disconnect_requires_an_idle_conversation() {
        let mut chat = Conversation::default();
        assert!(chat.idle_for_schedule());
        chat.busy = true;
        assert!(!chat.idle_for_schedule());
        chat.busy = false;
        chat.compaction = ContextCompaction::Running { refreshed: false };
        assert!(!chat.idle_for_schedule());
        chat.compaction = ContextCompaction::Idle;
        chat.native_composers.insert(
            "worker".into(),
            NativeComposer {
                sending: true,
                ..Default::default()
            },
        );
        assert!(!chat.idle_for_schedule());
        chat.native_composers.clear();
        assert!(chat.idle_for_schedule());
    }

    #[test]
    fn interrupted_delegation_retains_current_request_and_reported_operations() {
        use crate::chat::activity::OperationKind;
        use crate::workspace::{AgentRun, Meta, Project};

        let mut project = Project::new("/p".into());
        let mut parent = Meta::new(
            "Principal".into(),
            AgentRun {
                agent: "codex".into(),
                tool: "Codex".into(),
            },
        );
        parent.chat = Some(History::default());
        let mut worker = parent.clone();
        project.sessions.insert(1, parent);
        worker.name = "Conferência".into();
        worker.parent_task = Some(1);
        let history = worker.chat.as_mut().unwrap();
        history.append_user("Instrução antiga".into(), None);
        history.append_reply("Executada".into(), None, None);
        history.append_user(
            concat!(
                "Conferir o resultado",
                "\n\nContexto salvo no ai-memory da conversa principal:\n",
                "Use este trecho como referência para a instrução acima.\n\n",
                "Contexto volátil"
            )
            .into(),
            None,
        );
        let mut conversation = Conversation {
            busy: true,
            reply_started_at: Some(Instant::now()),
            ..Default::default()
        };
        conversation.activity(
            1,
            Activity::new("old", "Terminal", "comando antigo", State::Done),
        );
        conversation.activity(
            3,
            Activity::new("current", "Arquivos", "entrada privada", State::Running),
        );

        let memory = Memory::new("/nonexistent-clodagy-history-test".into());
        let result = conversation.cancel_task(&mut worker, &memory).unwrap();
        assert!(result.record(&mut project));
        assert!(conversation.cancel_task(&mut worker, &memory).is_none());

        let history = project.sessions[&1].chat.as_ref().unwrap();
        let stored = serde_json::to_string(history).unwrap();
        assert!(!stored.contains("entrada privada"));
        assert!(!stored.contains("Contexto volátil"));
        assert!(!stored.contains("Instrução antiga"));
        let restored: History = serde_json::from_str(&stored).unwrap();
        assert_eq!(
            Conversation::saved_status(&restored).0,
            "Histórico de subagentes"
        );
        let result = &restored.subagent_results[0];
        assert!(result.outcome == Outcome::Interrupted);
        let details = result.details.as_ref().unwrap();
        assert_eq!(details.source, SubagentSource::Clodagy);
        assert_eq!(details.instruction.as_deref(), Some("Conferir o resultado"));
        assert!(details.duration_ms.is_some());
        assert_eq!(details.operations.len(), 1);
        assert_eq!(details.operations[0].kind, OperationKind::Files);
        assert_eq!(details.operations[0].state, State::Unknown);
    }

    #[test]
    fn remote_and_desktop_cannot_answer_the_same_request_twice() {
        let mut chat = Conversation::default();
        let history = History::default();
        for remote_id in [10, 11] {
            chat.approvals.push_back(Approval {
                execution: None,
                id: serde_json::json!(41),
                remote_id,
                description: "pwd".into(),
                detail: String::new(),
                choices: vec![("decline".into(), "Recusar".into())],
            });
        }
        let answer = |command| {
            assert!(matches!(command, Command::Decide(id, key) if id == 41 && key == "decline"));
            Ok(())
        };
        assert!(resolve_once(&mut chat.approvals, 10, "invalid".into(), |_| panic!()).is_err());
        assert!(chat.decide(10, "decline".into()).is_err()); // No link. Keep both requests.
        assert_eq!(chat.approvals.len(), 2);
        resolve_once(&mut chat.approvals, 10, "decline".into(), answer).unwrap();
        assert!(resolve_once(&mut chat.approvals, 10, "decline".into(), |_| panic!()).is_err());
        assert_eq!(chat.status(&history).1, State::Decision);
        resolve_once(&mut chat.approvals, 11, "decline".into(), answer).unwrap();
        assert_ne!(chat.status(&history).1, State::Decision);
        assert!(resolve_once(&mut chat.approvals, 11, "decline".into(), |_| panic!()).is_err());
    }

    #[test]
    fn ordinary_replies_do_not_reserve_a_summary_column() {
        let mut h = History::default();
        let c = Conversation::default();
        assert!(!show_summary(&h, &c, &[]));
        h.append("Você".into(), "Revise o filtro".into());
        h.append("Codex CLI".into(), "Feito".into());
        assert!(!show_summary(&h, &c, &[]));
        h.subagent_results.push_back(
            serde_json::from_value(serde_json::json!({
                "name": "Revisor", "summary": "Concluído", "anchor": 0, "outcome": "Completed"
            }))
            .unwrap(),
        );
        assert!(!show_summary(&h, &c, &[]));
        assert!(!side_by_side(794.99));
        assert!(side_by_side(795.));
        assert!(!approval_sidebar(949.99, 650., true, false));
        assert!(!approval_sidebar(950., 559.99, true, false));
        assert!(approval_sidebar(950., 560., true, false));
        assert!(!approval_sidebar(1366., 650., false, false));
        assert!(!approval_sidebar(1366., 650., true, true));
    }

    #[test]
    fn wide_messages_stay_left_of_the_results_card() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        style::install(&ctx);
        let mut history = History::default();
        let long_link = format!("https://example.test/{}", "a".repeat(200));
        history.append(
            "CLI".into(),
            format!(
                "Introdução ao resultado.\n\n- Verificação da configuração: `{long_link}`.\n- {}\n\n> | Saída | Revisão | Relatório | Arquivo |\n> | --- | --- | --- | --- |\n> | {cell} | {cell} | {cell} | {cell} |\n\nFim da primeira resposta.",
                "Revisar as configurações do ambiente. ".repeat(10),
                cell = "coluna-extensa ".repeat(12),
            ),
        );
        history.append("Você".into(), "Pergunta após o resultado.".into());
        history.append(
            "CLI".into(),
            format!(
                "Resposta seguinte. {}",
                "Mais detalhes para o leitor. ".repeat(9)
            ),
        );
        let reviewer = super::super::delegation::Worker {
            task: 2,
            is_aside: false,
            name: "Revisor",
            profile: "codex",
            caption: "Codex CLI",
            family: "codex",
            status: "Em execução",
            state: State::Running,
            has_result: false,
            output: None,
        };
        let catalog = Catalog::default();
        let mut chat = Conversation::default();
        let mut profile_usage = std::collections::HashMap::new();
        let mut render = || {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1640., 980.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        panel(
                            ui,
                            &history,
                            &mut chat,
                            &catalog,
                            &mut profile_usage,
                            Panel {
                                id: 1,
                                name: "Revisão",
                                task_status: super::super::task_list::TaskStatus::open(),
                                workers: std::slice::from_ref(&reviewer),
                                ledger: &[],
                                parent: None,
                                dir: std::path::Path::new("/nonexistent-clodagy-layout-test"),
                                standalone: false,
                                previous_dir: None,
                                worktree: None,
                                project_tasks: &Default::default(),
                                review_dir: None,
                                pull_request_url: None,
                                preview_url: None,
                                focus: false,
                                memory: None,
                            },
                            None,
                        );
                    });
                },
            )
        };
        let _ = render();
        let output = render();
        let labels = output.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some((text, shape.clip_rect)),
            _ => None,
        });
        let (card, _) = labels
            .clone()
            .find(|(text, _)| text.galley.text() == "Resultados")
            .unwrap();
        let (start, _) = labels
            .clone()
            .find(|(text, _)| text.galley.text().contains("Introdução ao resultado"))
            .unwrap();
        for expected in [
            "Verificação",
            "coluna-extensa",
            "Pergunta após",
            "Resposta seguinte",
        ] {
            let mut matching = labels
                .clone()
                .filter(|(text, _)| text.galley.text().contains(expected))
                .peekable();
            assert!(matching.peek().is_some(), "texto ausente: {expected}");
            for (_, clip) in matching {
                assert!(
                    clip.right() <= start.pos.x + 769. && clip.right() < card.pos.x - 15.,
                    "{expected}: recorte {clip:?}; cartão em {}",
                    card.pos.x
                );
            }
        }
    }

    #[test]
    fn acknowledged_follow_up_keeps_the_time_it_was_sent() {
        let sent_at = Some(1_796_228_400);
        let started_at = Instant::now() - std::time::Duration::from_secs(2);
        let mut c = Conversation {
            follow_up: Some(FollowUp {
                text: "Como está a revisão?".into(),
                files: vec![],
                sent_at,
                started_at,
                accepted: false,
                local_draft: true,
                relay: None,
            }),
            text: "Análise em andamento.".into(),
            last_reply_text_at: Some(1_796_228_398),
            ..Default::default()
        };
        let mut history = History::default();
        assert!(c.accept_follow_up(&mut history));
        assert!(!c.accept_follow_up(&mut history));
        assert_eq!(history.messages[0].sent_at, Some(1_796_228_398));
        assert_eq!(history.messages[0].reply_duration_ms, None);
        assert_eq!(history.messages[1].sent_at, sent_at);
        assert_eq!(history.messages[1].text, "Como está a revisão?");
        assert_eq!(c.reply_started_at, Some(started_at));

        c.text = "Revisão pronta.".into();
        c.commit_text(&mut history, true);
        let reply = &history.messages[2];
        assert!(reply.sent_at.is_some());
        assert!(reply.reply_duration_ms.is_some_and(|ms| ms >= 2000));
    }

    #[test]
    fn local_unsent_follow_up_and_new_edits_restore_as_passive_text() {
        let mut saved = String::new();
        let mut chat = Conversation {
            follow_up: Some(FollowUp {
                text: "Mensagem aguardando confirmação".into(),
                files: vec![],
                sent_at: None,
                started_at: Instant::now(),
                accepted: false,
                local_draft: true,
                relay: None,
            }),
            ..Default::default()
        };
        chat.set_draft("  Outras anotações\n".into());
        assert!(chat.save_draft(&mut saved));
        assert_eq!(
            saved,
            "Mensagem aguardando confirmação\n\n  Outras anotações\n"
        );
        assert!(!chat.save_draft(&mut saved));
        let restored = Conversation::with_draft(&saved);
        assert!(!restored.connected() && !restored.busy);
        assert!(restored.follow_up.is_none() && restored.attachments.files.is_empty());
        assert_eq!(restored.draft, saved);

        let mut history = History::default();
        assert!(chat.accept_follow_up(&mut history));
        assert!(chat.save_draft(&mut saved));
        assert_eq!(saved, "  Outras anotações\n");
        assert_eq!(history.messages.len(), 1);
        assert_eq!(history.messages[0].text, "Mensagem aguardando confirmação");
        assert!(!crate::chat::memory::preview(&history).contains("Outras anotações"));
        chat.set_draft(String::new());
        assert!(chat.save_draft(&mut saved) && saved.is_empty());
    }

    #[test]
    fn revealing_saved_message_cancels_jump_to_latest() {
        let mut chat = Conversation::default();
        chat.reveal_from_notification();
        chat.reveal_message(83);
        assert!(!chat.go_latest);
        assert_eq!(chat.go_to_reply, Some(83));
    }

    #[test]
    fn worker_preview_tail_keeps_utf8_and_original_activity_offsets() {
        for (text, preview) in [
            ("resposta".to_owned(), "prévia".to_owned()),
            ("🦀ç".repeat(8_000), "próximo".to_owned()),
            ("texto".to_owned(), "áx".repeat(12_000)),
        ] {
            let combined = [text.as_str(), preview.as_str()].concat();
            let expected_start = combined.ceil_char_boundary(combined.len().saturating_sub(32_768));
            let (tail, start) = worker_text_tail(&text, &preview);
            assert_eq!(start, expected_start);
            assert_eq!(tail, combined[expected_start..]);
        }
    }

    #[test]
    fn rejected_relay_keeps_the_side_draft_and_acceptance_records_the_user_facing_request() {
        let mut chat = Conversation {
            draft: "Rascunho no chat principal".into(),
            native_composers: std::collections::HashMap::from([(
                "worker".into(),
                NativeComposer {
                    text: "Confira os testes".into(),
                    sending: true,
                    receipt: None,
                },
            )]),
            ..Default::default()
        };
        let relay = || FollowUp {
            text: relay_to_claude("worker", "Confira os testes"),
            files: vec![],
            started_at: Instant::now(),
            sent_at: None,
            accepted: false,
            local_draft: false,
            relay: Some(Relay {
                child: "worker".into(),
                note: "Para Tester\nConfira os testes".into(),
            }),
        };
        chat.follow_up = Some(relay());
        chat.restore_follow_up("A CLI recusou esta mensagem.");
        assert_eq!(chat.draft, "Rascunho no chat principal");
        assert_eq!(chat.native_composers["worker"].text, "Confira os testes");
        assert!(!chat.native_composers["worker"].sending);

        let mut history = History::default();
        chat.follow_up = Some(relay());
        assert!(chat.accept_follow_up(&mut history));
        assert_eq!(history.messages[0].text, "Para Tester\nConfira os testes");
        assert!(chat.native_composers["worker"].text.is_empty());
        assert_eq!(chat.draft, "Rascunho no chat principal");
    }

    #[test]
    fn keyboard_skill_search_selects_or_restores_literal_text() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        let mut c = Conversation {
            draft: "/".into(),
            skills: vec![
                Skill::claude("revisar", "Primeira"),
                Skill::claude("revisar-ui", "Segunda"),
                Skill::claude("medir", "Terceira"),
            ],
            skills_open: true,
            skill_focus: true,
            slash_search: true,
            ..Default::default()
        };
        let frame = |c: &mut Conversation, events: Vec<egui::Event>| {
            let raw = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| skills::show(ctx, 1, c, false));
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        for _ in 0..4 {
            frame(&mut c, vec![]);
        }
        frame(&mut c, vec![egui::Event::Text("revisar".into())]);
        assert_eq!(c.skill_filter, "revisar");
        frame(&mut c, vec![key(egui::Key::ArrowDown)]);
        frame(&mut c, vec![key(egui::Key::Enter)]);
        assert_eq!(c.selected.as_ref().unwrap().name, "revisar-ui");
        assert!(c.focus_draft && c.draft.is_empty() && !c.skills_open);
        c.skills_open = true;
        c.skill_focus = true;
        c.slash_search = true;
        for _ in 0..4 {
            frame(&mut c, vec![]);
        }
        frame(&mut c, vec![egui::Event::Text("tmp/arquivo".into())]);
        frame(&mut c, vec![key(egui::Key::Escape)]);
        assert_eq!(c.draft, "/tmp/arquivo");
        assert!(!c.skills_open);
    }

    #[test]
    fn skills_scroll_to_the_keyboard_selection_in_a_compact_window() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        let mut c = Conversation {
            skills: (0..40)
                .map(|index| Skill::claude(&format!("skill-{index:02}"), "Instrução local"))
                .collect(),
            skills_open: true,
            skill_focus: true,
            ..Default::default()
        };
        let frame = |c: &mut Conversation, event: Option<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(500., 430.),
                )),
                events: event.into_iter().collect(),
                ..Default::default()
            };
            ctx.run(input, |ctx| skills::show(ctx, 1, c, true))
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        for _ in 0..4 {
            let _ = frame(&mut c, None);
        }
        let mut output = None;
        for _ in 0..24 {
            output = Some(frame(&mut c, Some(key(egui::Key::ArrowDown))));
        }
        assert_eq!(c.skill_index, 24);
        let visible = output.unwrap().shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text == "skill-24"
                && shape.clip_rect.contains(text.pos + egui::vec2(0., text.galley.size().y - 1.)))
        });
        assert!(visible);
        let _ = frame(&mut c, Some(key(egui::Key::Enter)));
        assert_eq!(c.selected.as_ref().unwrap().name, "skill-24");
    }

    #[test]
    fn long_conversation_keeps_reading_position_and_draft_across_compact_inspector() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        let catalog = Catalog::default();
        let mut h = History {
            caption: "Codex CLI".into(),
            discarded: 60,
            ..Default::default()
        };
        for n in 0..144 {
            h.append(
                "Codex CLI".into(),
                format!("### Registro {n}\n\n- uma linha\n- outra linha\n\n```rs\nlet a = 2;\n```"),
            );
        }
        let mut c = Conversation {
            draft: "Conferir somente B".into(),
            ..Default::default()
        };
        let mut clock = 0.;
        let mut frame = |c: &mut Conversation, h: &History, events: Vec<egui::Event>| {
            clock += 0.05;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(560., 560.),
                )),
                time: Some(clock),
                events,
                ..Default::default()
            };
            ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    panel(
                        ui,
                        h,
                        c,
                        &catalog,
                        &mut std::collections::HashMap::new(),
                        Panel {
                            id: 2,
                            task_status: super::super::task_list::TaskStatus::open(),
                            workers: &[],
                            ledger: &[],
                            parent: None,
                            name: "Conferência",
                            dir: std::path::Path::new("/tmp"),
                            standalone: false,
                            previous_dir: None,
                            worktree: None,
                            project_tasks: &Default::default(),
                            review_dir: None,
                            pull_request_url: None,
                            preview_url: None,
                            focus: false,
                            memory: None,
                        },
                        None,
                    );
                });
            })
        };
        for _ in 0..7 {
            let _ = frame(&mut c, &h, vec![]);
        }
        assert_eq!(c.first_visible_message, Some(188));
        assert!(!c.away_from_end);
        let _ = frame(
            &mut c,
            &h,
            vec![
                egui::Event::PointerMoved(egui::pos2(244., 199.)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., 475.),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for _ in 0..6 {
            let _ = frame(&mut c, &h, vec![]);
        }
        assert!(c.away_from_end);
        c.review = Some(Tab::Team);
        h.append("Codex CLI".into(), "Nova resposta no fim".into());
        let _ = frame(&mut c, &h, vec![]);
        c.review = None;
        let _ = frame(&mut c, &h, vec![]);
        assert!(c.away_from_end);
        assert_eq!(c.draft, "Conferir somente B");
        c.go_latest = true;
        for _ in 0..14 {
            let _ = frame(&mut c, &h, vec![]);
        }
        assert!(!c.away_from_end);
        c.reveal_message(68);
        let _ = frame(&mut c, &h, vec![]);
        let output = frame(&mut c, &h, vec![]);
        assert!(c.away_from_end);
        assert_eq!(c.first_visible_message, Some(68));
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text == "Registro 8"
                && shape.clip_rect.contains(text.pos + egui::vec2(0., text.galley.size().y - 1.)))
        }));
    }
}
