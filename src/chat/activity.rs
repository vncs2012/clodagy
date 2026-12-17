//! Visible CLI events. Keep tool inputs out of saved and shared model history.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

pub fn handback_reference(summary: &str) -> Option<&str> {
    let (id, suffix) = summary
        .trim()
        .strip_prefix("This agent's report was delivered to you as a message from \"")?
        .split_once('"')?;
    suffix
        .starts_with(" (its SubagentHandback call).")
        .then_some(id)
}

pub fn display_summary(summary: &str) -> &str {
    if handback_reference(summary).is_some() {
        "O relatório do subagente ainda não está disponível no chat."
    } else {
        summary
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Starting,
    Running,
    Waiting,
    Decision,
    Done,
    Failed,
    Stopped,
    Unknown,
}
impl State {
    pub fn active(self) -> bool {
        matches!(self, Self::Starting | Self::Running)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Starting => "Iniciando",
            Self::Running => "Em execução",
            Self::Waiting => "Em espera",
            Self::Decision => "Aguarda decisão",
            Self::Done => "Concluído",
            Self::Failed => "Falhou",
            Self::Stopped => "Encerrado",
            Self::Unknown => "Sem atualização",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "pending" | "pendingInit" => Self::Starting,
            "running" | "inProgress" | "in_progress" | "active" => Self::Running,
            "idle" => Self::Waiting,
            "completed" => Self::Done,
            "failed" | "errored" | "systemError" => Self::Failed,
            "interrupted" | "declined" | "shutdown" | "killed" | "stopped" => Self::Stopped,
            "notFound" | "notLoaded" => Self::Unknown,
            _ => return None,
        })
    }
}
pub fn short(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(260).collect()
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub id: String,
    pub kind: &'static str,
    pub detail: String,
    pub state: State,
    child_run: Option<std::time::Instant>,
}
impl Activity {
    pub fn new(id: &str, kind: &'static str, detail: &str, state: State) -> Self {
        Self {
            id: short(id),
            kind,
            detail: short(detail),
            state,
            child_run: None,
        }
    }
    pub fn codex(item: &Value, finished: bool) -> Option<Self> {
        let (kind, detail) = match item["type"].as_str()? {
            "commandExecution" => ("Terminal", item["command"].as_str()),
            "fileChange" => ("Arquivos", item["changes"][0]["path"].as_str()),
            "mcpToolCall" => ("Ferramenta MCP", item["tool"].as_str()),
            "collabAgentToolCall" => (
                "Delegação",
                Some(match item["tool"].as_str()? {
                    "spawnAgent" => "Iniciar subagente",
                    "wait" => "Aguardar subagente",
                    "closeAgent" => "Encerrar subagente",
                    "sendInput" | "sendMessage" => "Enviar mensagem",
                    "resumeAgent" | "followupTask" => "Continuar tarefa",
                    "listAgents" => "Consultar subagentes",
                    "interruptAgent" => "Interromper subagente",
                    _ => return None,
                }),
            ),
            _ => return None,
        };
        let state = item["status"]
            .as_str()
            .and_then(State::parse)
            .unwrap_or(if finished {
                State::Unknown
            } else {
                State::Running
            });
        Some(Self::new(
            item["id"].as_str()?,
            kind,
            detail.unwrap_or(""),
            state,
        ))
    }
    pub fn acp(u: &Value) -> Option<Self> {
        Some(Self::new(
            u["toolCallId"].as_str()?,
            "Ferramenta",
            u["title"].as_str().unwrap_or(""),
            u["status"]
                .as_str()
                .and_then(State::parse)
                .unwrap_or(State::Unknown),
        ))
    }

    fn claude(tool: &Value) -> Option<Self> {
        let name = tool["name"].as_str()?;
        let input = &tool["input"];
        let detail = match name {
            "Bash" | "Agent" | "Task" => input["description"].as_str(),
            "Read" | "Write" | "Edit" | "MultiEdit" => input["file_path"].as_str(),
            "NotebookEdit" => input["notebook_path"].as_str(),
            "Glob" | "Grep" => input["pattern"].as_str(),
            "Skill" => input["skill"].as_str(),
            _ => None,
        };
        Some(Self::new(
            tool["id"].as_str()?,
            OperationKind::claude(name).label(),
            detail
                .filter(|text| !text.trim().is_empty())
                .unwrap_or(name),
            State::Running,
        ))
    }

    pub(super) fn reported(&self) -> ReportedOperation {
        let kind = match self.kind {
            "Terminal" => OperationKind::Terminal,
            "Arquivos" => OperationKind::Files,
            "Leitura" => OperationKind::Read,
            "Edição" => OperationKind::Edit,
            "Busca" => OperationKind::Search,
            "Delegação" | "Subagente" => OperationKind::Delegation,
            "Ferramenta MCP" => OperationKind::Mcp,
            "Skill" => OperationKind::Skill,
            _ => OperationKind::Tool,
        };
        let state = if self.state.active() {
            State::Unknown
        } else {
            self.state
        };
        ReportedOperation { kind, state }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    Terminal,
    Files,
    Read,
    Edit,
    Search,
    Delegation,
    Mcp,
    Skill,
    Tool,
}

impl OperationKind {
    fn claude(name: &str) -> Self {
        match name {
            "Bash" => Self::Terminal,
            "Read" => Self::Read,
            "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => Self::Edit,
            "Glob" | "Grep" => Self::Search,
            "Agent" | "Task" => Self::Delegation,
            "Skill" => Self::Skill,
            _ if name.starts_with("mcp__") => Self::Mcp,
            _ => Self::Tool,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Terminal => "Terminal",
            Self::Files => "Arquivos",
            Self::Read => "Leitura",
            Self::Edit => "Edição",
            Self::Search => "Busca",
            Self::Delegation => "Delegação",
            Self::Mcp => "Ferramenta MCP",
            Self::Skill => "Skill",
            Self::Tool => "Ferramenta",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportedOperation {
    pub kind: OperationKind,
    pub state: State,
}

fn child_state(kind: &str) -> Option<State> {
    match kind {
        "started" => Some(State::Running),
        "completed" => Some(State::Done),
        "interrupted" => Some(State::Stopped),
        _ => None,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaker {
    Sender,
    Agent,
    Progress,
}

#[derive(Clone, Debug)]
pub struct ChildMessage {
    id: Option<String>,
    pub speaker: Speaker,
    pub text: Arc<str>,
    pub sent_at: Option<i64>,
}

#[derive(Clone, Debug)]
pub enum ChildEntry {
    Message(ChildMessage),
    Tool(Activity),
}

#[derive(Clone, Debug)]
pub struct Child {
    pub source: &'static str,
    pub id: String,
    pub name: String,
    pub state: State,
    pub parent: Option<String>,
    claude_foreground: bool,
    claude_spawn_tool: Option<String>,
    pub role: String,
    pub task: String,
    task_run: Option<std::time::Instant>,
    pub transcript: VecDeque<ChildEntry>,
    pub reported_activity: String,
    pub(super) last_reported_tool: Option<OperationKind>,
    pub output: String,
    claude_report: Option<String>,
    claude_handback: Option<String>,
    pub started: std::time::Instant,
    observed_start: bool,
    pub ended: Option<std::time::Instant>,
    pub active_turn: Option<String>,
    pub directory: Option<PathBuf>,
    preview_item: Option<String>,
    pub preview: String,
    run: String,
}
impl Child {
    pub fn display_labels(&self) -> (&str, &str) {
        let name = if self.source == "claude" && !self.role.is_empty() {
            &self.role
        } else {
            &self.name
        };
        let summary = if self.task.is_empty() {
            &self.role
        } else {
            &self.task
        };
        (name, summary)
    }

    pub fn title(&self) -> &str {
        // Claude can assign the same role (such as Explore) to multiple workers.
        if self.name == self.role && !self.task.is_empty() {
            &self.task
        } else {
            &self.name
        }
    }

    pub fn blocks_parent(&self) -> bool {
        self.claude_foreground && self.parent.is_none() && self.state.active()
    }

    pub fn can_message_codex(&self) -> bool {
        self.source == "codex"
            && (self.active_turn.is_some()
                || matches!(self.state, State::Waiting | State::Done | State::Failed))
    }

    pub fn summary(&self) -> &str {
        if self.state != State::Done {
            return &self.output;
        }
        self.claude_report
            .as_deref()
            .or_else(|| {
                (handback_reference(&self.output) == Some(&self.id))
                    .then_some(self.claude_handback.as_deref())
                    .flatten()
            })
            .unwrap_or(&self.output)
    }

    pub(super) fn run_operations(&self) -> impl DoubleEndedIterator<Item = &Activity> {
        self.transcript.iter().filter_map(|entry| match entry {
            ChildEntry::Tool(tool) if tool.child_run == Some(self.started) => Some(tool),
            _ => None,
        })
    }

    pub(super) fn run_instruction(&self) -> Option<&str> {
        (self.task_run == Some(self.started)).then_some(self.task.as_str())
    }

    fn set_task(&mut self, task: &str) -> bool {
        let task = short(task);
        let changed = self.run_instruction() != Some(task.as_str());
        self.task = task;
        self.task_run = Some(self.started);
        changed
    }

    pub(super) fn run_duration_ms(&self) -> Option<u64> {
        let ended = self.ended.filter(|_| self.observed_start)?;
        ended
            .saturating_duration_since(self.started)
            .as_millis()
            .try_into()
            .ok()
    }

    fn clear_result(&mut self) {
        self.output.clear();
        self.claude_report = None;
        self.claude_handback = None;
    }

    fn record(&mut self, mut activity: Activity) -> bool {
        activity.child_run = Some(self.started);
        if let Some(previous) = self.tool_mut(&activity.id) {
            if *previous == activity {
                return false;
            }
            *previous = activity;
        } else {
            self.push_entry(ChildEntry::Tool(activity));
        }
        true
    }

    fn tool_mut(&mut self, id: &str) -> Option<&mut Activity> {
        self.transcript
            .iter_mut()
            .rev()
            .find_map(|entry| match entry {
                ChildEntry::Tool(tool) if tool.id == id => Some(tool),
                _ => None,
            })
    }

    fn message(&mut self, id: Option<String>, speaker: Speaker, text: &str) -> bool {
        let text = text.trim();
        if text.is_empty() {
            return false;
        }
        let text = &text[..text.floor_char_boundary(text.len().min(8192))];
        let existing = if let Some(id) = &id {
            self.transcript
                .iter_mut()
                .rev()
                .find_map(|entry| match entry {
                    ChildEntry::Message(m) if m.speaker == speaker && m.id.as_ref() == Some(id) => {
                        Some(m)
                    }
                    _ => None,
                })
        } else {
            let previous = self.transcript.iter().rev().find(|entry| {
                speaker != Speaker::Progress
                    || matches!(entry, ChildEntry::Message(m) if m.speaker == speaker)
            });
            match previous {
                Some(ChildEntry::Message(m)) if m.speaker == speaker && m.text.as_ref() == text => {
                    return false;
                }
                _ => None,
            }
        };
        if let Some(existing) = existing {
            if existing.text.as_ref() == text {
                return false;
            }
            existing.text = text.into();
        } else {
            self.push_entry(ChildEntry::Message(ChildMessage {
                id,
                speaker,
                text: text.into(),
                sent_at: super::now_timestamp(),
            }));
        }
        true
    }

    fn push_entry(&mut self, entry: ChildEntry) {
        // Tool-heavy runs should retain the conversation even when old tool rows rotate out.
        let same_kind =
            |other: &&ChildEntry| std::mem::discriminant(*other) == std::mem::discriminant(&entry);
        if self.transcript.iter().filter(same_kind).count() >= 40
            && let Some(index) = self.transcript.iter().position(|other| same_kind(&other))
        {
            self.transcript.remove(index);
        }
        self.transcript.push_back(entry);
    }

    fn close_activities(&mut self) {
        for entry in &mut self.transcript {
            if let ChildEntry::Tool(tool) = entry
                && tool.state.active()
            {
                tool.state = State::Unknown;
            }
        }
    }

    pub fn stale(&mut self) {
        self.clear_preview();
        if self.ended.is_none() {
            self.state = State::Unknown;
            self.ended = Some(std::time::Instant::now());
            self.close_activities();
        }
    }

    fn clear_preview(&mut self) -> bool {
        self.preview_item = None;
        !std::mem::take(&mut self.preview).is_empty()
    }
    fn set_state(&mut self, next: State) {
        if self.ended.is_some()
            && (matches!(next, State::Waiting | State::Unknown)
                || (matches!(self.state, State::Failed | State::Stopped) && next == State::Done))
        {
            return;
        }
        if matches!(next, State::Starting | State::Running) && self.ended.take().is_some() {
            self.started = std::time::Instant::now();
            self.clear_result();
            self.last_reported_tool = None;
        }
        if next.active() && !self.observed_start {
            self.started = std::time::Instant::now();
            self.observed_start = true;
        }
        self.state = next;
        if matches!(next, State::Done | State::Failed | State::Stopped) {
            self.ended.get_or_insert_with(std::time::Instant::now);
            self.close_activities();
        }
    }
}
#[derive(Default)]
pub struct Children {
    known: BTreeMap<String, Child>,
}
impl Children {
    fn update(
        &mut self,
        source: &'static str,
        id: &str,
        name: &str,
        run: &str,
        state: State,
    ) -> Option<&mut Child> {
        if id.is_empty() || id.len() > 256 {
            return None;
        }
        if self.known.len() >= 128 && !self.known.contains_key(id) {
            let old = self
                .known
                .values()
                .filter(|c| c.ended.is_some())
                .min_by_key(|c| c.ended)?
                .id
                .clone();
            self.known.remove(&old);
        }
        let child = self.known.entry(id.to_owned()).or_insert_with(|| Child {
            source,
            id: id.to_owned(),
            name: format!(
                "Agente {}",
                &id[id.floor_char_boundary(id.len().saturating_sub(6))..]
            ),
            state,
            parent: None,
            claude_foreground: false,
            claude_spawn_tool: None,
            role: String::new(),
            task: String::new(),
            task_run: None,
            transcript: VecDeque::new(),
            reported_activity: String::new(),
            last_reported_tool: None,
            output: String::new(),
            claude_report: None,
            claude_handback: None,
            started: std::time::Instant::now(),
            observed_start: state.active(),
            ended: None,
            active_turn: None,
            directory: None,
            preview_item: None,
            preview: String::new(),
            run: String::new(),
        });
        if !run.is_empty() {
            if run < child.run.as_str() {
                return None;
            }
            if child.run != run {
                child.run = short(run);
                child.started = std::time::Instant::now();
                child.observed_start = state.active();
                child.ended = None;
                child.clear_result();
                child.close_activities();
                child.reported_activity.clear();
                child.last_reported_tool = None;
            }
        }
        if !name.is_empty() {
            child.name = short(name);
        }
        child.set_state(state);
        Some(child)
    }
    pub fn get(&self, id: &str) -> Option<&Child> {
        self.known.get(id)
    }
    pub fn name(&self, id: &str) -> Option<&str> {
        self.get(id).map(|c| c.name.as_str())
    }
    pub fn knows_claude_message(&self, frame: &Value) -> bool {
        if let Some(agent) = frame["agent_id"].as_str() {
            self.get(agent)
                .is_some_and(|child| child.source == "claude")
        } else {
            frame["parent_tool_use_id"].as_str().is_some_and(|tool| {
                self.known.values().any(|child| {
                    child.source == "claude" && child.claude_spawn_tool.as_deref() == Some(tool)
                })
            })
        }
    }
    pub fn blocks_parent(&self) -> bool {
        self.known.values().any(Child::blocks_parent)
    }
    pub fn codex(&mut self, parent: &str, method: &str, p: &Value) -> Vec<Child> {
        let mut changes = Vec::new();
        if parent.is_empty() {
            return changes;
        }
        let thread = &p["thread"];
        let spawn = &thread["source"]["subAgent"]["thread_spawn"];
        if method == "thread/started"
            && let Some(from) = spawn["parent_thread_id"].as_str()
            && (from == parent || self.known.contains_key(from))
        {
            let id = thread["id"].as_str().unwrap_or("");
            let name = thread["agentNickname"]
                .as_str()
                .or_else(|| spawn["agent_nickname"].as_str())
                .unwrap_or("");
            let state = thread["status"]["type"]
                .as_str()
                .and_then(State::parse)
                .unwrap_or(State::Starting);
            if let Some(c) = self.update("codex", id, name, "", state) {
                c.parent = (from != parent).then(|| from.to_owned());
                c.directory = thread["cwd"].as_str().map(PathBuf::from);
                c.role = short(
                    thread["agentRole"]
                        .as_str()
                        .or_else(|| spawn["agent_role"].as_str())
                        .unwrap_or(""),
                );
                changes.push(c.clone());
            }
        }
        let id = p["threadId"].as_str().unwrap_or("");
        if let Some(child) = self.get(id) {
            let state = match method {
                "turn/started" => Some(State::Running),
                "turn/completed"
                    if !matches!((child.active_turn.as_deref(), p["turn"]["id"].as_str()),
                    (Some(active), Some(completed)) if active != completed) =>
                {
                    p["turn"]["status"].as_str().and_then(State::parse)
                }
                "thread/status/changed"
                    if p["status"]["activeFlags"].as_array().is_some_and(|v| {
                        v.iter()
                            .any(|f| f == "waitingOnApproval" || f == "waitingOnUserInput")
                    }) =>
                {
                    Some(State::Decision)
                }
                "thread/status/changed" => p["status"]["type"].as_str().and_then(State::parse),
                "thread/closed" => Some(State::Stopped),
                _ => None,
            };
            if let Some(state) = state
                && let Some(c) = self.update("codex", id, "", "", state)
            {
                match method {
                    "turn/started" => {
                        let turn = p["turn"]["id"].as_str().map(str::to_owned);
                        if c.active_turn != turn {
                            c.clear_preview();
                        }
                        c.active_turn = turn;
                    }
                    "turn/completed" | "thread/closed" => {
                        c.active_turn = None;
                        c.clear_preview();
                    }
                    _ => {}
                }
                if let Some(reason) = p["turn"]["error"]["message"].as_str() {
                    c.output = short(reason);
                }
                changes.push(c.clone());
            }
        }
        let item = &p["item"];
        if method == "item/agentMessage/delta"
            && let Some(c) = self.known.get_mut(id)
            && c.active_turn.as_deref().is_some_and(|id| p["turnId"] == id)
            && let (Some(id), Some(delta)) = (p["itemId"].as_str(), p["delta"].as_str())
            && c.preview_item.as_deref().is_none_or(|open| open == id)
        {
            let remaining = 8192usize.saturating_sub(c.preview.len());
            let delta = &delta[..delta.floor_char_boundary(remaining.min(delta.len()))];
            if !delta.is_empty() {
                c.preview_item.get_or_insert_with(|| id.to_owned());
                c.preview.push_str(delta);
                changes.push(c.clone());
            }
        }
        if let Some(c) = self.known.get_mut(id)
            && matches!(method, "item/completed" | "item/started")
        {
            if item["type"] == "userMessage"
                && let Some(text) = item["content"]
                    .as_array()
                    .and_then(|a| a.iter().find(|v| v["type"] == "text"))
                    .and_then(|v| v["text"].as_str())
            {
                let changed_task = c.set_task(text);
                if c.message(item["id"].as_str().map(short), Speaker::Sender, text) || changed_task
                {
                    changes.push(c.clone());
                }
            } else if method == "item/completed" && item["type"] == "agentMessage" {
                let item_id = item["id"].as_str();
                let mut changed =
                    item_id.is_some() && c.preview_item.as_deref() == item_id && c.clear_preview();
                if item["moderation"].is_null()
                    && let Some(text) = item["text"].as_str()
                {
                    c.output = text.chars().take(2048).collect();
                    changed |= c.message(item_id.map(short), Speaker::Agent, text);
                }
                if changed {
                    changes.push(c.clone());
                }
            } else if let Some(operation) = Activity::codex(item, method == "item/completed")
                && c.record(operation)
            {
                changes.push(c.clone());
            }
        }
        if matches!(method, "item/started" | "item/completed")
            && item["type"] == "subAgentActivity"
            && let Some(child) = item["agentThreadId"].as_str()
            && (id == parent || self.known.contains_key(id))
            && child != parent
            && !child.is_empty()
            && let Some(state) = item["kind"].as_str().and_then(child_state)
            && let Some(c) = self.update(
                "codex",
                child,
                item["agentPath"].as_str().unwrap_or(""),
                "",
                state,
            )
        {
            if child != id {
                c.parent = (id != parent).then(|| id.to_owned());
            }
            changes.push(c.clone());
        }
        if (id == parent || self.known.contains_key(id))
            && matches!(method, "item/started" | "item/completed")
            && item["type"] == "collabAgentToolCall"
            && item["senderThreadId"] == id
            && let Some(receivers) = item["receiverThreadIds"].as_array()
        {
            let sender = id;
            for id in receivers.iter().filter_map(Value::as_str).take(128) {
                if id == parent || id == sender {
                    continue;
                }
                let state = item["agentsStates"][id]["status"]
                    .as_str()
                    .and_then(State::parse);
                if let Some(state) = state
                    && let Some(c) = self.update("codex", id, "", "", state)
                {
                    if item["tool"] == "spawnAgent" {
                        c.parent = (sender != parent).then(|| sender.to_owned());
                        if let Some(prompt) = item["prompt"].as_str() {
                            c.set_task(prompt);
                        }
                    }
                    if let Some(msg) = item["agentsStates"][id]["message"].as_str() {
                        c.output = msg.chars().take(2048).collect();
                    }
                    changes.push(c.clone());
                }
            }
        }
        changes
    }
    pub fn claude(&mut self, v: &Value) -> Option<Child> {
        if matches!(v["type"].as_str(), Some("assistant" | "user")) {
            if v["type"] == "user"
                && let Some(child) = self.claude_report(v)
            {
                return Some(child);
            }
            return self.claude_message(v);
        }
        if v["type"] != "system" || v["ambient"] == true {
            return None;
        }
        let id = v["task_id"].as_str()?;
        let run = v["run_id"].as_str().unwrap_or("");
        match v["subtype"].as_str()? {
            "task_started"
                if matches!(
                    v["task_type"].as_str(),
                    Some("local_agent" | "remote_agent")
                ) =>
            {
                let c = self.update(
                    "claude",
                    id,
                    v["subagent_type"].as_str().unwrap_or(""),
                    run,
                    State::Running,
                )?;
                c.role = short(v["subagent_type"].as_str().unwrap_or(""));
                c.parent = v["parent_task_id"].as_str().map(short);
                c.claude_foreground = v["is_backgrounded"] == false
                    && v["spawn_depth"].as_u64().is_none_or(|depth| depth == 1);
                c.claude_spawn_tool = v["tool_use_id"].as_str().map(short);
                c.set_task(v["description"].as_str().unwrap_or(""));
                Some(c.clone())
            }
            "task_progress" if self.known.get(id).is_some_and(|child| child.state.active()) => {
                let c = self.update("claude", id, "", run, State::Running)?;
                if let Some(role) = v["subagent_type"].as_str() {
                    c.role = short(role);
                }
                if let Some(summary) = v["summary"].as_str().filter(|s| !s.trim().is_empty()) {
                    c.message(None, Speaker::Progress, summary);
                }
                if let Some(tool) = v["last_tool_name"].as_str().filter(|tool| !tool.is_empty()) {
                    c.last_reported_tool = Some(OperationKind::claude(tool));
                }
                if let Some(detail) = v["description"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty() && *s != c.task)
                    .or_else(|| v["last_tool_name"].as_str())
                {
                    c.reported_activity = short(detail);
                }
                Some(c.clone())
            }
            "task_notification" | "task_updated" => {
                let previous = self.known.get(id)?;
                let backgrounded = v["patch"]["is_backgrounded"].as_bool();
                let state = v["status"]
                    .as_str()
                    .or_else(|| v["patch"]["status"].as_str())
                    .and_then(State::parse)
                    .or_else(|| backgrounded.map(|_| previous.state))?;
                let c = self.update("claude", id, "", run, state)?;
                if let Some(backgrounded) = backgrounded {
                    c.claude_foreground = !backgrounded;
                }
                if let Some(msg) = v["summary"]
                    .as_str()
                    .filter(|text| !text.trim().is_empty())
                    .or_else(|| v["patch"]["error"].as_str())
                    .filter(|text| !text.trim().is_empty())
                {
                    c.output = msg.chars().take(2048).collect();
                }
                Some(c.clone())
            }
            _ => None,
        }
    }

    fn claude_report(&mut self, v: &Value) -> Option<Child> {
        let result = &v["tool_use_result"];
        let origin = &v["origin"];
        let completed = result["status"] == "completed";
        let (id, handback) = if completed {
            (
                result["agentId"].as_str()?,
                result["handbackReport"]["text"].as_str(),
            )
        } else if origin["kind"] == "peer" && origin["handback"] == true {
            (
                origin["senderTaskId"]
                    .as_str()
                    .or_else(|| origin["from"].as_str())?,
                Some(origin["handbackReportText"].as_str()?),
            )
        } else {
            return None;
        };
        let c = self.known.get_mut(id)?;
        if c.source != "claude"
            || matches!(c.state, State::Failed | State::Stopped)
            || v["run_id"]
                .as_str()
                .is_some_and(|run| !c.run.is_empty() && run != c.run)
        {
            return None;
        }
        if completed
            && let Some(spawn) = &c.claude_spawn_tool
            && let Some(parts) = v["message"]["content"].as_array()
            && parts.iter().any(|part| part["type"] == "tool_result")
            && !parts.iter().any(|part| {
                part["type"] == "tool_result"
                    && part["tool_use_id"] == spawn.as_str()
                    && part["is_error"] != true
            })
        {
            return None;
        }
        let text = if let Some(report) = handback.filter(|text| !text.trim().is_empty()) {
            super::excerpt(report.trim(), super::MAX_SUBAGENT_REPORT_BYTES)
        } else {
            if c.claude_report.is_some() {
                return None;
            }
            let parts = result["content"].as_array()?;
            let text = parts
                .iter()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
                .map(str::trim)
                .filter(|text| !text.is_empty() && handback_reference(text).is_none())
                .collect::<Vec<_>>()
                .join("\n\n");
            super::excerpt(&text, super::MAX_SUBAGENT_REPORT_BYTES)
        };
        if text.is_empty()
            || (c.claude_report.as_deref() == Some(&text) && (!completed || c.state == State::Done))
        {
            return None;
        }
        c.claude_report = Some(text);
        if completed {
            c.set_state(State::Done);
        }
        Some(c.clone())
    }

    fn claude_message(&mut self, v: &Value) -> Option<Child> {
        let kind = v["type"].as_str()?;
        let c = if let Some(agent) = v["agent_id"].as_str() {
            self.known.get_mut(agent)?
        } else {
            let tool = v["parent_tool_use_id"].as_str()?;
            let mut matches = self
                .known
                .values_mut()
                .filter(|child| child.claude_spawn_tool.as_deref() == Some(tool));
            let child = matches.next()?;
            // Some versions reuse the same tool reference for parallel workers.
            if matches.next().is_some() {
                return None;
            }
            child
        };
        if c.source != "claude"
            || v["run_id"]
                .as_str()
                .is_some_and(|run| !run.is_empty() && !c.run.is_empty() && run != c.run)
        {
            return None;
        }
        let message = &v["message"];
        let speaker = if kind == "assistant" {
            Speaker::Agent
        } else {
            Speaker::Sender
        };
        let id = v["uuid"]
            .as_str()
            .or_else(|| message["id"].as_str())
            .map(short);
        if let Some(text) = message["content"].as_str() {
            return c.message(id, speaker, text).then(|| c.clone());
        }
        let mut changed = false;
        for (index, part) in message["content"].as_array()?.iter().enumerate() {
            match (kind, part["type"].as_str().unwrap_or("")) {
                ("assistant", "tool_use") => {
                    if part["name"] == "SubagentHandback"
                        && let Some(text) = part["input"]["message"]
                            .as_str()
                            .map(str::trim)
                            .filter(|text| !text.is_empty())
                    {
                        c.claude_handback =
                            Some(super::excerpt(text, super::MAX_SUBAGENT_REPORT_BYTES));
                        changed = true;
                    }
                    if let Some(mut operation) = Activity::claude(part) {
                        if c.ended.is_some() {
                            operation.state = State::Unknown;
                        }
                        changed |= c.record(operation);
                    }
                }
                ("assistant" | "user", "text") => {
                    if let Some(text) = part["text"].as_str() {
                        changed |=
                            c.message(id.as_ref().map(|id| format!("{id}/{index}")), speaker, text);
                    }
                }
                ("user", "tool_result") => {
                    if let Some(id) = part["tool_use_id"].as_str()
                        && let Some(entry) = c.tool_mut(id)
                    {
                        let state = if part["is_error"] == true {
                            State::Failed
                        } else {
                            State::Done
                        };
                        changed |= entry.state != state;
                        entry.state = state;
                    }
                }
                _ => {}
            }
        }
        changed.then(|| c.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn children_are_scoped_to_parent_and_events_can_finish_after_parent_turn() {
        let mut children = Children::default();
        let thread = json!({"thread":{"id":"child","agentNickname":"Atlas","source":{"subAgent":{"thread_spawn":{"parent_thread_id":"ours"}}},"status":{"type":"active"}}});
        assert!(
            children
                .codex("other", "thread/started", &thread)
                .is_empty()
        );
        let child = children
            .codex("ours", "thread/started", &thread)
            .pop()
            .unwrap();
        assert_eq!(
            (child.name.as_str(), child.state),
            ("Atlas", State::Running)
        );
        assert!(
            children
                .codex(
                    "ours",
                    "turn/completed",
                    &json!({"threadId":"foreign","turn":{"status":"completed"}})
                )
                .is_empty()
        );
        assert_eq!(
            children.codex(
                "ours",
                "turn/completed",
                &json!({"threadId":"child","turn":{"status":"completed"}})
            )[0]
            .state,
            State::Done
        );
    }
    #[test]
    fn codex_child_activity_uses_reported_kind_even_when_spawn_item_is_completed() {
        let mut c = Children::default();
        let mut p = json!({"threadId":"p","item":{"id":"op","type":"subAgentActivity","kind":"started","agentThreadId":"kid","agentPath":"/root/check"}});
        assert_eq!(c.codex("p", "item/completed", &p)[0].state, State::Running);
        p["threadId"] = json!("foreign");
        assert!(c.codex("p", "item/completed", &p).is_empty());
        p["threadId"] = json!("kid");
        p["item"]["kind"] = json!("completed");
        assert_eq!(c.codex("p", "item/completed", &p)[0].state, State::Done);
    }
    #[test]
    fn spawn_tool_completion_is_not_child_completion() {
        let event = json!({"threadId":"p","item":{"type":"collabAgentToolCall","tool":"spawnAgent","status":"completed","senderThreadId":"p","receiverThreadIds":["c"],"agentsStates":{"c":{"status":"running"}}}});
        let mut c = Children::default();
        assert_eq!(
            c.codex("p", "item/completed", &event)[0].state,
            State::Running
        );
        assert!(c.codex("q", "item/completed", &event).is_empty());
    }
    #[test]
    fn descendants_keep_their_parent_and_only_report_observed_work() {
        let mut cs = Children::default();
        let member = |parent: &str, child: &str| json!({"threadId":parent,"item":{"type":"subAgentActivity","agentThreadId":child,"kind":"started"}});
        cs.codex("root", "item/completed", &member("root", "a"));
        let node = cs
            .codex("root", "item/completed", &member("a", "b"))
            .pop()
            .unwrap();
        assert_eq!(node.parent.as_deref(), Some("a"));
        let state = cs.codex(
            "root",
            "thread/status/changed",
            &json!({"threadId":"b","status":{"type":"active","activeFlags":["waitingOnApproval"]}}),
        );
        assert_eq!(state[0].state, State::Decision);
        let result = |thread: &str| json!({"threadId":thread,"item":{"type":"agentMessage","text":"Conferido"}});
        assert!(
            cs.codex("root", "item/completed", &result("other"))
                .is_empty()
        );
        let updated = cs.codex("root", "item/completed", &result("b"));
        assert_eq!(updated[0].output, "Conferido");
        assert_eq!(updated[0].parent.as_deref(), Some("a"));
    }
    #[test]
    fn claude_ignores_shell_tasks_and_notifications_from_older_runs() {
        let mut cs = Children::default();
        let mut item = json!({"type":"system","subtype":"task_started","task_type":"local_bash","task_id":"t","run_id":"02","description":"Conferência"});
        assert!(cs.claude(&item).is_none());
        item["task_type"] = json!("local_agent");
        assert_eq!(cs.claude(&item).unwrap().state, State::Running);
        item["subtype"] = json!("task_notification");
        item["status"] = json!("completed");
        item["run_id"] = json!("01");
        assert!(cs.claude(&item).is_none());
        item["run_id"] = json!("02");
        assert_eq!(cs.claude(&item).unwrap().state, State::Done);
    }

    #[test]
    fn claude_progress_uses_the_reported_description_when_tool_messages_are_missing() {
        let mut c = Children::default();
        c.claude(
            &json!({"type":"system", "subtype":"task_started", "task_type":"local_agent",
            "task_id":"tester", "description":"Revisar testes"}),
        )
        .unwrap();
        let progress = json!({"type":"system", "subtype":"task_progress", "task_id":"tester",
            "last_tool_name":"Bash", "description":"Running Conferir testes de cadastro",
            "summary":"A revisão dos testes de integração começou."});
        let child = c.claude(&progress).unwrap();
        assert_eq!(child.task, "Revisar testes");
        assert_eq!(
            child.reported_activity,
            "Running Conferir testes de cadastro"
        );
        assert_eq!(child.transcript.len(), 1);
        assert!(matches!(&child.transcript[0], ChildEntry::Message(message)
            if message.speaker == Speaker::Progress && message.text.as_ref() == "A revisão dos testes de integração começou."));

        c.claude(&json!({"type":"system", "subtype":"task_notification",
            "task_id":"tester", "status":"completed", "summary":"Revisão concluída."}))
            .unwrap();
        assert!(c.claude(&progress).is_none());
    }

    #[test]
    fn claude_tool_traffic_keeps_prior_child_messages_and_filters_private_blocks() {
        let mut children = Children::default();
        children
            .claude(
                &json!({"type":"system","subtype":"task_started","task_type":"local_agent",
            "task_id":"worker","tool_use_id":"agent-tool"}),
            )
            .unwrap();
        let request = json!({"type":"user","parent_tool_use_id":"agent-tool","message":{
            "id":"u1","content":"Revise o cadastro."}});
        assert!(children.claude(&request).is_some());
        assert!(children.claude(&request).is_none());
        let response = json!({"type":"assistant","parent_tool_use_id":"agent-tool","message":{
            "id":"a1","content":[{"type":"text","text":"Vou validar a entrada."},
            {"type":"thinking","thinking":"Privado"}]}});
        assert!(children.claude(&response).is_some());
        assert!(children.claude(&response).is_none());
        for n in 0..50 {
            children
                .claude(&json!({"type":"assistant","agent_id":"worker","message":{
                "content":[{"type":"tool_use","id":format!("tool-{n}"),"name":"Bash"}]}}))
                .unwrap();
        }
        let output = children
            .claude(&json!({"type":"assistant","agent_id":"worker","message":{
            "content":[{"type":"text","text":"Os testes passaram."}]}}))
            .unwrap();
        assert_eq!(output.transcript.len(), 43);
        let messages = output
            .transcript
            .iter()
            .filter_map(|entry| match entry {
                ChildEntry::Message(message) => Some((message.speaker, message.text.as_ref())),
                ChildEntry::Tool(_) => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            messages,
            [
                (Speaker::Sender, "Revise o cadastro."),
                (Speaker::Agent, "Vou validar a entrada."),
                (Speaker::Agent, "Os testes passaram.")
            ]
        );
    }
}
