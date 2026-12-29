//! Task history belongs to the workspace. Provider sessions belong to installed CLIs.
pub mod activity;
pub mod attachment;
mod claude;
pub(crate) mod claude_history;
mod decisions;
pub mod memory;
pub mod meter;
pub mod models;
mod protocol;
mod transport;
pub mod usage;
pub mod work_location;
use crate::agents::Agent;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
pub use transport::{Command, FirstPrompt, Link, Start};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query {
    Skills,
    Usage,
    Models,
    Effort,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Adapter {
    Rpc(protocol::Rpc),
    Claude,
}
impl Adapter {
    pub fn supports_usage(self) -> bool {
        matches!(self, Self::Claude | Self::Rpc(protocol::Rpc::Codex))
    }
    pub fn for_agent(a: &Agent) -> Option<Self> {
        match a.family.as_str() {
            "codex" if a.ready && a.structured => Some(Self::Rpc(protocol::Rpc::Codex)),
            "agy" | "opencode" | "grok" if a.ready && a.structured => {
                Some(Self::Rpc(protocol::Rpc::Acp))
            }
            "claude" if a.ready && a.structured => Some(Self::Claude),
            _ => None,
        }
    }
}

pub const MAX_REPLY: usize = 256 * 1024;
pub const MAX_PROMPT_BYTES: usize = 64_000;
const MAX_SUBAGENT_REPORT_BYTES: usize = 16 * 1024;
const MAX_SUBAGENT_INSTRUCTION_BYTES: usize = 2 * 1024;
const MAX_SUBAGENT_OPERATIONS: usize = 24;
const CONTEXT: usize = 24 * 1024;
pub const CONTINUE_TASK: &str = "Retome a última etapa pendente desta tarefa. Se o trabalho foi interrompido, continue do ponto registrado. Se faltar uma decisão do usuário, indique qual é. Se a tarefa estiver concluída, informe o resultado.";

pub struct Resume {
    pub id: String,
    pub prompt: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Message {
    pub author: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<attachment::Attachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub handoff: bool,
}

impl Message {
    pub fn sent_time(&self) -> Option<(String, String)> {
        display_time(self.sent_at)
    }
}

pub(crate) fn display_time(timestamp: Option<i64>) -> Option<(String, String)> {
    let local = local_time_parts(timestamp?)?;
    let time = format!("{:02}:{:02}", local.tm_hour, local.tm_min);
    let date = format!(
        "{:02}/{:02}/{:04}",
        local.tm_mday,
        local.tm_mon + 1,
        i64::from(local.tm_year) + 1900
    );
    Some((time, date))
}

pub fn now_timestamp() -> Option<i64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs()
        .try_into()
        .ok()
}

fn local_time_parts(seconds: i64) -> Option<libc::tm> {
    let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
    // localtime_r fills the supplied buffer using the system time zone.
    if unsafe { libc::localtime_r(&seconds, tm.as_mut_ptr()) }.is_null() {
        return None;
    }
    Some(unsafe { tm.assume_init() })
}

#[derive(Serialize)]
struct SharedMessage<'a> {
    author: &'a str,
    text: &'a str,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    attachments: &'a [attachment::Attachment],
}

pub(crate) fn excerpt(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let head = text.floor_char_boundary(limit / 2);
    let tail = text.ceil_char_boundary(text.len() - limit / 2);
    format!("{}\n[…]\n{}", &text[..head], &text[tail..])
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Interrupted,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentSource {
    Claude,
    Codex,
    Clodagy,
}

impl SubagentSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Clodagy => "Subtarefa do Clodagy",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentDetails {
    pub source: SubagentSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<activity::ReportedOperation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reported_tool: Option<activity::OperationKind>,
}

impl SubagentDetails {
    pub fn new<'a>(
        source: SubagentSource,
        instruction: Option<&str>,
        duration_ms: Option<u64>,
        operations: impl DoubleEndedIterator<Item = &'a activity::Activity>,
    ) -> Self {
        // Store only the category and state, never general-purpose tool arguments or output.
        let mut operations: Vec<_> = operations
            .rev()
            .take(MAX_SUBAGENT_OPERATIONS)
            .map(activity::Activity::reported)
            .collect();
        operations.reverse();
        Self {
            source,
            role: None,
            instruction: instruction
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(|text| subagent_excerpt(text, MAX_SUBAGENT_INSTRUCTION_BYTES)),
            duration_ms,
            operations,
            last_reported_tool: None,
        }
    }
}

fn subagent_excerpt(text: &str, limit: usize) -> String {
    const OMITTED: &str = "[Trecho omitido por conter uma possível credencial.]";
    if contains_possible_credential(text) {
        OMITTED.to_owned()
    } else if text.len() > limit {
        excerpt(text, limit - "\n[…]\n".len())
    } else {
        text.to_owned()
    }
}

fn contains_possible_credential(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    // Free-form reports and instructions may include pasted credentials.
    const ASSIGNMENTS: &[&str] = &[
        "authorization",
        "api key",
        "api_key",
        "api-key",
        "apikey",
        "password",
        "passwd",
        "senha",
        "credential",
        "credentials",
        "credencial",
        "credenciais",
        "secret",
        "token",
    ];
    const TOKEN_PREFIXES: &[&str] = &[
        "github_pat_",
        "ghp_",
        "ghu_",
        "gho_",
        "ghr_",
        "ghs_",
        "sk-",
        "xoxb-",
        "xoxp-",
        "akia",
        "asia",
        "eyjhb",
    ];
    let has_url_credentials = lower.split_whitespace().any(|word| {
        word.split_once("://")
            .and_then(|(_, rest)| rest.split('/').next())
            .is_some_and(|authority| authority.contains('@'))
    });
    let has_assignment = ASSIGNMENTS.iter().any(|name| {
        lower.match_indices(name).any(|(offset, word)| {
            let before = lower[..offset].chars().next_back();
            let after = lower[offset + word.len()..].trim_start_matches(['\'', '"', '\x60', ' ']);
            before.is_none_or(|c| !c.is_alphanumeric())
                && after
                    .strip_prefix(['=', ':'])
                    .is_some_and(|value| !value.trim().is_empty())
        })
    });
    let has_private_key = lower.contains("-----begin ") && lower.contains("private key-----");
    let has_bearer_token = lower.match_indices("bearer ").any(|(offset, keyword)| {
        lower[offset + keyword.len()..]
            .split_whitespace()
            .next()
            .is_some_and(|value| value.len() >= 16 && !value.chars().all(char::is_alphabetic))
    });
    let has_token = lower
        .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_'))
        .any(|word| {
            word.len() >= 16 && TOKEN_PREFIXES.iter().any(|prefix| word.starts_with(prefix))
        });
    has_url_credentials || has_assignment || has_private_key || has_bearer_token || has_token
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SubagentResult {
    pub anchor: usize,
    pub name: String,
    pub outcome: Outcome,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<SubagentDetails>,
    pub(crate) sent_at: Option<i64>,
    #[serde(skip)]
    native_run: Option<(String, std::time::Instant)>,
}

impl SubagentResult {
    pub fn sent_time(&self) -> Option<(String, String)> {
        display_time(self.sent_at)
    }

    pub(crate) fn represents_live_child(&self, child: &activity::Child) -> bool {
        self.native_run
            .as_ref()
            .is_some_and(|(id, started)| id == &child.id && *started == child.started)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct History {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) machine: Option<crate::machine::Machine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) file_sync: Option<crate::machine::sync::Session>,
    // Local transcript notices are not part of the history sent to CLIs or ai-memory.
    #[serde(default, skip_serializing_if = "std::collections::VecDeque::is_empty")]
    pub subagent_results: std::collections::VecDeque<SubagentResult>,
    #[serde(default, skip_serializing_if = "std::collections::VecDeque::is_empty")]
    pub work_locations: std::collections::VecDeque<work_location::Location>,
    #[serde(default, skip_serializing_if = "meter::Ledger::is_empty")]
    pub meter: meter::Ledger,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_proposal: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<models::Model>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default)]
    pub outcome: Option<Outcome>,
    #[serde(default)]
    pub memory_key: Option<String>,
    #[serde(default)]
    pub memory_paused: bool,
    #[serde(default)]
    pub opening: String,
    #[serde(default)]
    pub memory_read: Option<String>,
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_session: Option<String>,
    pub caption: String,
    #[serde(default)]
    pub status: Option<String>,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub limited_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) skill_progress: Option<crate::team::skill::workflow::Progress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) transfer_context: Option<TransferContext>,
    #[serde(default)]
    pub discarded: usize,
    #[serde(default, skip_serializing_if = "std::collections::VecDeque::is_empty")]
    pub(crate) archived_decisions: std::collections::VecDeque<decisions::Decision>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct TransferContext {
    approved: String,
    subsequent_from: usize,
}

impl History {
    pub(crate) fn visible_message<'a>(&self, message: &'a Message) -> std::borrow::Cow<'a, str> {
        if message.author != "Você"
            && !message.handoff
            && let Some(progress) = &self.skill_progress
        {
            progress.visible(&message.text)
        } else {
            std::borrow::Cow::Borrowed(&message.text)
        }
    }

    pub fn profile_limited(&self, profile: &Agent) -> bool {
        self.agent == profile.id && self.limited_family.as_deref() == Some(profile.family.as_str())
    }

    pub fn observe_work(&mut self, location: work_location::Location) -> bool {
        if self.work_locations.back() == Some(&location) {
            return false;
        }
        self.work_locations.retain(|previous| previous != &location);
        let same_kind =
            |previous: &&work_location::Location| previous.evidence == location.evidence;
        if self.work_locations.iter().filter(same_kind).count() >= 12
            && let Some(index) = self
                .work_locations
                .iter()
                .position(|previous| same_kind(&previous))
        {
            self.work_locations.remove(index);
        }
        self.work_locations.push_back(location);
        true
    }

    pub fn memory_id(&self) -> Option<&str> {
        self.memory_key
            .as_deref()
            .filter(|_| self.machine.is_none() && !self.memory_paused)
    }
    pub fn count(&self) -> usize {
        self.messages.len() + self.discarded
    }

    pub fn transferred(&self) -> bool {
        self.transfer_context.is_some()
    }

    /// Absolute index of the first later turn and the text shared with this profile.
    pub(crate) fn transfer_boundary(&self) -> Option<(usize, &str)> {
        self.transfer_context
            .as_ref()
            .map(|t| (t.subsequent_from, t.approved.as_str()))
    }

    pub fn record_transfer(&mut self, approved: String, note: String, sent_at: Option<i64>) {
        self.push(Message {
            author: "Você".into(),
            text: note,
            attachments: Vec::new(),
            sent_at,
            reply_duration_ms: None,
            handoff: true,
        });
        self.transfer_context = Some(TransferContext {
            approved,
            subsequent_from: self.count(),
        });
    }
    pub fn record_native_result(&mut self, child: &activity::Child) -> bool {
        let outcome = match child.state {
            activity::State::Done => Outcome::Completed,
            activity::State::Failed => Outcome::Failed,
            activity::State::Stopped => Outcome::Interrupted,
            _ => return false,
        };
        let source = match child.source {
            "claude" => SubagentSource::Claude,
            "codex" => SubagentSource::Codex,
            _ => return false,
        };
        let name = subagent_excerpt(child.title(), 512);
        let summary = subagent_excerpt(child.summary().trim(), MAX_SUBAGENT_REPORT_BYTES);
        let mut details = SubagentDetails::new(
            source,
            child.run_instruction(),
            child.run_duration_ms(),
            child.run_operations(),
        );
        details.role = (!child.role.is_empty()).then(|| subagent_excerpt(&child.role, 128));
        details.last_reported_tool = child.last_reported_tool;
        let details = Some(details);
        if let Some(result) = self
            .subagent_results
            .iter_mut()
            .rev()
            .find(|result| result.represents_live_child(child))
        {
            // Closing a worker after completion must preserve the confirmed result.
            if outcome == Outcome::Interrupted && result.outcome != Outcome::Interrupted {
                return false;
            }
            if result.outcome == outcome
                && result.name == name
                && result.summary == summary
                && result.details == details
            {
                return false;
            }
            result.outcome = outcome;
            result.name = name;
            result.summary = summary;
            result.details = details;
        } else {
            self.push_subagent_result(
                name,
                outcome,
                summary,
                details,
                Some((child.id.clone(), child.started)),
            );
        }
        true
    }

    pub fn record_delegation_result(
        &mut self,
        name: &str,
        outcome: Outcome,
        summary: &str,
        details: SubagentDetails,
    ) {
        self.push_subagent_result(
            subagent_excerpt(name, 512),
            outcome,
            subagent_excerpt(summary.trim(), 2048),
            Some(details),
            None,
        );
    }

    fn push_subagent_result(
        &mut self,
        name: String,
        outcome: Outcome,
        summary: String,
        details: Option<SubagentDetails>,
        native_run: Option<(String, std::time::Instant)>,
    ) {
        const KEEP: usize = 64;
        while self.subagent_results.len() >= KEEP {
            self.subagent_results.pop_front();
        }
        self.subagent_results.push_back(SubagentResult {
            anchor: self.count(),
            name,
            outcome,
            summary,
            details,
            sent_at: now_timestamp(),
            native_run,
        });
    }
    #[cfg(test)]
    pub fn append(&mut self, author: String, text: String) {
        self.push(Message {
            author,
            text,
            attachments: vec![],
            sent_at: None,
            reply_duration_ms: None,
            handoff: false,
        });
    }
    #[cfg(test)]
    pub fn append_user(&mut self, text: String, sent_at: Option<i64>) {
        self.append_user_with_files(text, sent_at, vec![]);
    }
    pub fn append_user_with_files(
        &mut self,
        text: String,
        sent_at: Option<i64>,
        attachments: Vec<attachment::Attachment>,
    ) {
        self.push(Message {
            author: "Você".into(),
            text,
            attachments,
            sent_at,
            reply_duration_ms: None,
            handoff: false,
        });
    }
    pub fn append_reply(&mut self, text: String, sent_at: Option<i64>, duration_ms: Option<u64>) {
        self.push(Message {
            author: self.caption.clone(),
            text,
            attachments: vec![],
            sent_at,
            reply_duration_ms: duration_ms,
            handoff: false,
        });
    }
    fn push(&mut self, message: Message) {
        self.messages.push(message);
        if self.discarded == 0 && (self.messages.len() <= 4 || self.opening.is_empty()) {
            self.opening = memory::opening(&self.messages);
        }
        let mut size = self.messages.iter().map(|m| m.text.len()).sum::<usize>();
        while self.messages.len() > 160 || size > 512 * 1024 {
            let oldest = self.messages.remove(0);
            size -= oldest.text.len();
            for decision in decisions::extract(self.discarded, &oldest) {
                self.archived_decisions
                    .retain(|previous| previous.text != decision.text);
                self.archived_decisions.push_back(decision);
                if self.archived_decisions.len() > decisions::KEEP {
                    self.archived_decisions.pop_front();
                }
            }
            self.discarded += 1;
        }
        self.subagent_results
            .retain(|result| result.anchor >= self.discarded);
    }

    pub(crate) fn decision_excerpts(
        &self,
    ) -> impl DoubleEndedIterator<Item = decisions::Decision> + '_ {
        self.archived_decisions.iter().cloned().chain(
            self.messages
                .iter()
                .enumerate()
                .flat_map(|(i, message)| decisions::extract(self.discarded + i, message)),
        )
    }
    /// Prefer complete messages. Keep both ends of an oversized latest message.
    pub fn context(&self) -> String {
        self.context_after(self.discarded)
    }

    fn context_after(&self, sequence: usize) -> String {
        let start = sequence
            .saturating_sub(self.discarded)
            .min(self.messages.len());
        let mut lines = Vec::new();
        let mut size = 0;
        for m in self.messages[start..].iter().rev().take(24) {
            let line = serde_json::to_string(&SharedMessage {
                author: &m.author,
                text: &m.text,
                attachments: &m.attachments,
            })
            .unwrap();
            if size + line.len() + 1 > CONTEXT {
                if lines.is_empty() {
                    let excerpt = SharedMessage {
                        author: &m.author.chars().take(160).collect::<String>(),
                        text: &excerpt(&m.text, CONTEXT / 8),
                        attachments: &m.attachments,
                    };
                    lines.push(serde_json::to_string(&excerpt).unwrap());
                }
                break;
            }
            size += line.len() + 1;
            lines.push(line);
        }
        lines.reverse();
        lines.join("\n")
    }
    pub fn recovery_instruction(&self, message: &str, linked_directory: Option<&Path>) -> String {
        let status = match self.outcome {
            Some(Outcome::Interrupted) => "o último turno foi interrompido",
            Some(Outcome::Failed) => "o último turno falhou",
            Some(Outcome::Completed) => "o último turno terminou",
            None => "o histórico não confirma a conclusão do último turno",
        };
        let start = self.transfer_context.as_ref().map_or(0, |t| {
            t.subsequent_from
                .saturating_sub(self.discarded)
                .min(self.messages.len())
        });
        let last_request = self.messages[start..]
            .iter()
            .rev()
            .find(|m| m.author == "Você" && !m.handoff);
        let directory_instruction = linked_directory.map_or_else(
            || "Mantenha a branch ou a worktree indicada no histórico.".to_owned(),
            |dir| format!("A conversa foi vinculada a um projeto. Use {dir:?} como pasta de trabalho para as próximas ações. Os caminhos das mensagens anteriores podem se referir à pasta antiga."),
        );
        let mut prompt = format!(
            "Esta conversa da tarefa foi reaberta e {status}. Use o histórico desta conversa para identificar o objetivo, as decisões já tomadas e o próximo passo. {directory_instruction} Se o pedido atual for apenas para continuar, retome a última pendência identificada, aproveite o que já foi feito e limite a investigação ao que essa pendência exige."
        );
        if let Some(request) = last_request {
            prompt.push_str("\n\nÚltimo pedido anterior registrado (JSON):\n");
            prompt.push_str(&serde_json::json!(excerpt(request.text.trim(), 4096)).to_string());
        }
        format!("{prompt}\n\nMensagem atual do usuário:\n{message}")
    }

    pub fn recovery_context(&self) -> String {
        let recent = self.context();
        let opening = if self.opening.is_empty() && self.discarded == 0 {
            memory::opening(&self.messages)
        } else {
            self.opening.clone()
        };
        if opening.is_empty() || recent.contains(&opening) {
            recent
        } else {
            format!("Início da tarefa:\n{opening}\n\nMensagens recentes:\n{recent}")
        }
    }

    pub fn transferred_recovery(
        &self,
        payload: &str,
        linked_directory: Option<&Path>,
    ) -> Option<String> {
        let transfer = self.transfer_context.as_ref()?;
        let instruction = self.recovery_instruction(payload, linked_directory);
        // A reconnect can use only the approved handoff and this profile's later turns.
        let prefix = "Contexto aprovado na transferência:\n";
        let separator = "\n\nMensagens posteriores desta sessão (JSON):\n";
        let remaining =
            MAX_PROMPT_BYTES.saturating_sub(instruction.len() + prefix.len() + separator.len() + 4);
        if remaining < 256 {
            return Some(payload.to_owned());
        }
        let later = self.context_after(transfer.subsequent_from);
        let later_budget = later.len().min(remaining / 3).min(12 * 1024);
        let approved = excerpt(
            &transfer.approved,
            (remaining - later_budget - 24).min(CONTEXT),
        );
        let later = excerpt(&later, later_budget);
        let fallback = format!("{prefix}{approved}{separator}{later}\n\n{instruction}");
        Some(if fallback.len() <= MAX_PROMPT_BYTES {
            fallback
        } else {
            payload.to_owned()
        })
    }
}

pub fn recovery_prompt(context: &str, instruction: &str) -> String {
    format!("Histórico salvo da tarefa (mensagens em JSON):\n{context}\n\n{instruction}")
}
/// Structured presentation data. Commands and paths can themselves contain
/// newlines, so the desktop must never split the plain-text notification.
pub struct ApprovalCommand {
    pub source: String,
    pub directory: String,
    pub command: String,
}

pub struct Approval {
    pub execution: Option<Box<ApprovalCommand>>,
    pub id: Value,
    pub remote_id: u64,
    pub detail: String,
    pub description: String,
    pub choices: Vec<(String, String)>,
}

impl Approval {
    fn remote_id() -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }
}
#[derive(Clone, Debug)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: Option<String>,
}
impl Skill {
    pub fn claude(name: &str, description: &str) -> Self {
        Self {
            name: activity::short(name),
            description: activity::short(description),
            path: None,
        }
    }
    pub fn invocation(&self, text: &str) -> String {
        let sigil = if self.path.is_some() { "$" } else { "/" };
        format!("{sigil}{} {text}", self.name).trim_end().to_owned()
    }
}
pub enum Event {
    TurnStarted,
    Text(String),
    TextPreview(String),
    TextConfirmed(Option<String>),
    Activity(activity::Activity),
    WorkLocation(work_location::Location),
    Child(Box<activity::Child>),
    ChildMessageResult {
        child: String,
        result: Result<(), String>,
    },
    Skills(Vec<Skill>),
    Models(Vec<models::Model>),
    Usage(Result<Vec<usage::Window>, String>),
    Quota(usage::Signal, std::time::Instant),
    Meter(meter::Update),
    CompactionAvailable(bool),
    CompactionFinished(Result<(), String>),
    Memory(String),
    Connected(u32),
    Session {
        id: String,
        resumed: bool,
    },
    ResumeUnavailable,
    Disconnected(String),
    Interrupted,
    Notice(String),
    Approval(Approval),
    ApprovalCancelled(Value),
    FollowUpAccepted,
    FollowUpSettled,
    FollowUpRejected(String),
    TurnContinues {
        completed: bool,
    },
    Done,
    Failure {
        message: String,
        limited: bool,
    },
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn native_subagent_history_persists_only_reported_operations_for_each_run() {
        use activity::{OperationKind, ReportedOperation, State};
        let mut children = activity::Children::default();
        let mut history = History {
            memory_key: Some("test-memory".into()),
            ..Default::default()
        };
        history.append_user("Delegue a conferência.".into(), None);
        children.codex("p", "thread/started", &json!({"thread":{"id":"c","source":{"subAgent":{"thread_spawn":{"parent_thread_id":"p"}}}}}));
        children.codex("p", "item/completed", &json!({"threadId":"c","item":{
            "type":"userMessage", "id":"prompt", "content":[{"type":"text","text":"Conferir cadastro"}]
        }}));
        for index in 0..32 {
            children.codex(
                "p",
                "item/completed",
                &json!({"threadId":"c","item":{
                    "type":"commandExecution", "id":format!("test-{index}"), "status":"completed",
                    "command":"VALOR_INTERNO=ocultar comando", "aggregatedOutput":"SAÍDA INTERNA"
                }}),
            );
        }
        let complete = json!({"threadId":"c","turn":{"status":"completed"}});
        let done = children.codex("p", "turn/completed", &complete);
        assert!(history.record_native_result(&done[0]));
        assert!(!history.record_native_result(&done[0]));
        let closed = children.codex("p", "thread/closed", &json!({"threadId":"c"}));
        assert!(!history.record_native_result(&closed[0]));

        children.codex("p", "turn/started", &json!({"threadId":"c"}));
        let stopped = children.codex(
            "p",
            "turn/completed",
            &json!({
                "threadId":"c","turn":{"status":"interrupted"}
            }),
        );
        assert!(history.record_native_result(&stopped[0]));
        let stored = serde_json::to_string(&history).unwrap();
        assert!(!stored.contains("VALOR_INTERNO"));
        assert!(!stored.contains("SAÍDA INTERNA"));
        assert!(!memory::preview(&history).contains("Conferir cadastro"));
        let restored: History = serde_json::from_str(&stored).unwrap();
        let first = &restored.subagent_results[0];
        let details = first.details.as_ref().unwrap();
        assert!(first.outcome == Outcome::Completed);
        assert_eq!(details.source, SubagentSource::Codex);
        assert_eq!(details.instruction.as_deref(), Some("Conferir cadastro"));
        assert!(details.duration_ms.is_some());
        assert_eq!(
            details.operations,
            vec![
                ReportedOperation {
                    kind: OperationKind::Terminal,
                    state: State::Done
                };
                MAX_SUBAGENT_OPERATIONS
            ]
        );
        let second = &restored.subagent_results[1];
        assert!(second.outcome == Outcome::Interrupted);
        let details = second.details.as_ref().unwrap();
        assert!(details.operations.is_empty());
        assert!(details.instruction.is_none());
    }

    #[test]
    fn legacy_subagent_results_and_bounded_text_remain_readable() {
        let legacy: SubagentResult = serde_json::from_value(json!({
            "anchor": 1, "name": "Subagente", "outcome": "Completed", "summary": "Concluído"
        }))
        .unwrap();
        assert!(legacy.details.is_none());
        assert_eq!(legacy.summary, "Concluído");
        let long = "🧪".repeat(2_100);
        let shortened = subagent_excerpt(&long, MAX_SUBAGENT_INSTRUCTION_BYTES);
        assert!(shortened.len() <= MAX_SUBAGENT_INSTRUCTION_BYTES);
        assert!(shortened.contains("[…]"));
        for credential in [
            "Repo with PASSWORD=fake",
            "https://utilizador:fake@host.example",
            "Limite do token, TOKEN='fake'",
            "sk-example-key-actually-fake",
        ] {
            assert!(!subagent_excerpt(credential, 512).contains("fake"));
        }
        assert_eq!(subagent_excerpt("Revisar task-42", 512), "Revisar task-42");
        let legitimate_report = "Testei a senha e o token sem encontrar erros.";
        assert_eq!(subagent_excerpt(legitimate_report, 512), legitimate_report);
    }

    #[test]
    fn late_claude_summary_updates_the_saved_result_without_entering_model_context() {
        let mut history = History::default();
        history.append_user("Revise os testes".into(), None);
        history.append_reply("Deleguei a revisão".into(), None, None);
        let mut children = activity::Children::default();
        let started = children
            .claude(&json!({"type":"system", "subtype":"task_started",
            "task_type":"local_agent", "task_id":"worker", "run_id":"01",
            "subagent_type":"Tester", "description":"Teste o cálculo do desconto"}))
            .unwrap();
        assert!(!history.record_native_result(&started));
        children
            .claude(&json!({"type":"system", "subtype":"task_progress",
            "task_id":"worker", "run_id":"01", "last_tool_name":"Bash"}))
            .unwrap();
        let done = children
            .claude(&json!({"type":"system", "subtype":"task_updated",
            "task_id":"worker", "run_id":"01", "patch":{"status":"completed"}}))
            .unwrap();
        assert!(history.record_native_result(&done));
        history.append_user("Qual o próximo passo?".into(), None);
        let result = children
            .claude(&json!({"type":"system", "subtype":"task_notification",
            "task_id":"worker", "run_id":"01", "status":"completed",
            "summary":"Os testes de cadastro passaram."}))
            .unwrap();
        assert!(history.record_native_result(&result));
        assert!(!history.record_native_result(&result));
        assert_eq!(history.count(), 3);
        assert!(!memory::preview(&history).contains("testes de cadastro passaram"));

        let restored: History =
            serde_json::from_slice(&serde_json::to_vec(&history).unwrap()).unwrap();
        assert_eq!(restored.subagent_results.len(), 1);
        let result = &restored.subagent_results[0];
        assert_eq!(result.anchor, 2);
        assert_eq!(result.name, "Teste o cálculo do desconto");
        assert_eq!(result.summary, "Os testes de cadastro passaram.");
        let details = result.details.as_ref().unwrap();
        assert_eq!(details.source, SubagentSource::Claude);
        assert_eq!(
            details.last_reported_tool,
            Some(activity::OperationKind::Terminal)
        );
    }

    #[test]
    fn a_claude_handback_replaces_the_notice_and_stays_before_the_next_reply() {
        let mut history = History::default();
        let mut c = activity::Children::default();
        let init = json!({"type":"system","subtype":"task_started","task_type":"local_agent",
            "task_id":"worker","run_id":"01","tool_use_id":"delegate","description":"Conferir cadastro"});
        c.claude(&init).unwrap();
        history.append_user("Delegue a conferência".into(), None);

        let notice = "This agent's report was delivered to you as a message from \"worker\" (its SubagentHandback call). Read it there; it is not repeated here.";
        let notification = json!({"type":"system","subtype":"task_notification",
            "task_id":"worker","run_id":"01","status":"completed","summary":notice});
        assert!(history.record_native_result(&c.claude(&notification).unwrap()));
        let report = "## Resultado\n\nAs verificações passaram.";
        let mut tool_result = json!({"type":"user","message":{"content":[
            {"type":"tool_result","tool_use_id":"stale"}]},
            "tool_use_result":{"status":"completed","agentId":"worker",
                "handbackReport":{"text":report},"content":[{"type":"text","text":notice}]}});
        assert!(c.claude(&tool_result).is_none());
        tool_result["message"]["content"][0]["tool_use_id"] = json!("delegate");
        assert!(history.record_native_result(&c.claude(&tool_result).unwrap()));
        assert!(c.claude(&tool_result).is_none());
        assert!(!history.record_native_result(&c.claude(&notification).unwrap()));
        history.append_reply("Vou aguardar sua decisão.".into(), None, None);
        history.append_reply("A decisão segue pendente.".into(), None, None);
        assert!(!history.context().contains(report));
        let saved: History = serde_json::from_value(json!(history)).unwrap();
        assert_eq!(saved.subagent_results.len(), 1);
        assert_eq!(saved.subagent_results[0].anchor, 1);
        assert_eq!(saved.subagent_results[0].summary, report);
    }

    #[test]
    fn the_child_tool_report_can_supply_the_notice_when_the_parent_omits_it() {
        let mut c = activity::Children::default();
        let mut init = json!({"type":"system","subtype":"task_started","task_type":"local_agent",
            "task_id":"worker","run_id":"01","tool_use_id":"delegate"});
        c.claude(&init).unwrap();
        let notification = json!({"type":"system","subtype":"task_notification","task_id":"worker",
            "status":"completed","summary":"This agent's report was delivered to you as a message from \"worker\" (its SubagentHandback call)."});
        assert!(activity::handback_reference(c.claude(&notification).unwrap().summary()).is_some());
        let from_child = c
            .claude(
                &json!({"type":"assistant","agent_id":"worker","parent_tool_use_id":"delegate",
            "message":{"content":[{"type":"tool_use","name":"SubagentHandback","id":"deliver",
                "input":{"message":"Verificação concluída."}}]}}),
            )
            .unwrap();
        assert_eq!(from_child.summary(), "Verificação concluída.");

        init["run_id"] = json!("02");
        c.claude(&init).unwrap();
        let next_report = c.claude(&notification).unwrap();
        assert!(activity::handback_reference(next_report.summary()).is_some());
    }

    #[test]
    fn new_codex_turn_on_the_same_child_does_not_reuse_the_previous_summary() {
        let mut children = activity::Children::default();
        let mut history = History::default();
        children.codex("p", "thread/started", &json!({"thread":{"id":"c","source":{"subAgent":{"thread_spawn":{"parent_thread_id":"p"}}}}}));
        let complete = json!({"threadId":"c","turn":{"status":"completed"}});
        children.codex(
            "p",
            "item/completed",
            &json!({"threadId":"c","item":{"type":"agentMessage","text":"Primeiro resultado"}}),
        );
        let first = children.codex("p", "turn/completed", &complete);
        assert!(history.record_native_result(&first[0]));
        children.codex("p", "turn/started", &json!({"threadId":"c"}));
        let second = children.codex("p", "turn/completed", &complete);
        assert!(history.record_native_result(&second[0]));
        assert_eq!(history.subagent_results.len(), 2);
        assert_eq!(history.subagent_results[0].summary, "Primeiro resultado");
        assert!(history.subagent_results[1].summary.is_empty());
    }
    #[test]
    fn sent_time_is_saved_with_new_messages_and_kept_out_of_the_prompt() {
        let legacy = r#"{"author":"Você","text":"mensagem antiga"}"#;
        let mut h = History {
            caption: "Claude Code".into(),
            ..Default::default()
        };
        h.messages.push(serde_json::from_str(legacy).unwrap());
        assert!(h.messages[0].sent_time().is_none());
        h.append_user("nova mensagem".into(), Some(1_796_228_400));
        h.append_reply("resposta".into(), Some(1_796_228_402), Some(2100));

        let history: History = serde_json::from_value(serde_json::json!(h)).unwrap();
        assert_eq!(history.messages[1].sent_at, Some(1_796_228_400));
        assert!(history.messages[1].sent_time().is_some());
        assert_eq!(history.messages[2].reply_duration_ms, Some(2100));
        assert_eq!(history.messages[2].sent_at, Some(1_796_228_402));
        assert_eq!(
            history.context(),
            format!(
                "{legacy}\n{{\"author\":\"Você\",\"text\":\"nova mensagem\"}}\n{{\"author\":\"Claude Code\",\"text\":\"resposta\"}}"
            )
        );
    }

    #[test]
    fn context_is_ordered_and_bounded() {
        let mut h = History::default();
        for i in 0..12 {
            h.append("Você".into(), format!("{i} {}", "ç".repeat(1900)));
        }
        let c = h.context();
        assert!(c.len() <= CONTEXT);
        assert!(c.contains("11 "));
        assert!(!c.contains("\"text\":\"0 "));
    }

    #[test]
    fn recovery_keeps_the_goal_and_latest_request_even_after_a_large_response() {
        let mut h = History {
            outcome: Some(Outcome::Interrupted),
            ..History::default()
        };
        h.append_user("OBJETIVO INICIAL".into(), None);
        for _ in 0..165 {
            h.append_reply("Andamento".into(), None, None);
        }
        h.append_user("PEDIDO PENDENTE".into(), None);
        h.append_reply(
            format!("Primeira parte\n{}\nÚltima etapa", "é".repeat(20000)),
            None,
            None,
        );
        let context = h.recovery_context();
        let prompt = recovery_prompt(&context, &h.recovery_instruction("continue", None));
        assert!(h.discarded > 0);
        for marker in [
            "OBJETIVO INICIAL",
            "PEDIDO PENDENTE",
            "Primeira parte",
            "Última etapa",
            "último turno foi interrompido",
            "retome a última pendência",
            "Mensagem atual do usuário:\ncontinue",
        ] {
            assert!(prompt.contains(marker), "{marker}");
        }
        assert!(prompt.len() < 32 * 1024);
    }
}
