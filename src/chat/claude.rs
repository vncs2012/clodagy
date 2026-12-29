//! The installed Claude Code executable owns authentication, tools and billing.
//! Its bidirectional stream is newline-delimited JSON, distinct from JSON-RPC.
use super::protocol::{Step, Wire};
use super::{
    Approval, Event, Query, Skill,
    activity::{Activity, Children, State},
    work_location::{self, Evidence, Location},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

const INIT: &str = "clodagy-init";

pub fn valid_session_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, byte)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}
struct Pending {
    id: String,
    input: Value,
    question: Option<String>,
    answers: Vec<(String, String)>,
}
struct FollowUp {
    uuid: String,
    echoed: bool,
}

struct Compaction {
    uuid: String,
    confirmed: bool,
    detail: Option<String>,
}

fn user_frame(text: String) -> io::Result<Value> {
    let key = super::memory::new_key()?;
    let uuid = format!(
        "{}-{}-4{}-8{}-{}",
        &key[..8],
        &key[8..12],
        &key[13..16],
        &key[17..20],
        &key[20..]
    );
    Ok(
        json!({"type":"user","uuid":uuid,"session_id":"","parent_tool_use_id":null,"message":{"role":"user","content":text}}),
    )
}

pub struct Claude {
    first: Option<String>,
    pub query: Option<Query>,
    pub first_model: Option<String>,
    pub first_effort: Option<String>,
    pub resume_session: Option<String>,
    effort_change: super::models::Change,
    model_change: super::models::Change,
    children: Children,
    pub cwd: Option<PathBuf>,
    work_edits: BTreeMap<String, Location>,
    initialized: bool,
    busy: bool,
    background_turn: bool,
    wrote_text: bool,
    preview_block: Option<u64>,
    limited: bool,
    pending: Vec<Pending>,
    follow_up: Option<FollowUp>,
    compaction_available: bool,
    compaction: Option<Compaction>,
    pub meter: super::meter::Claude,
}
impl Claude {
    pub const ARGS: &[&str] = &[
        "--print",
        "--verbose",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--replay-user-messages",
        "--permission-prompts",
        "host",
        "--permission-prompt-tool",
        "stdio",
    ];
    pub fn new(first: String) -> Self {
        Self {
            first: Some(first),
            query: None,
            first_model: None,
            first_effort: None,
            resume_session: None,
            effort_change: Default::default(),
            model_change: Default::default(),
            children: Default::default(),
            cwd: None,
            work_edits: BTreeMap::new(),
            initialized: false,
            busy: false,
            background_turn: false,
            wrote_text: false,
            preview_block: None,
            limited: false,
            pending: Vec::new(),
            follow_up: None,
            compaction_available: false,
            compaction: None,
            meter: Default::default(),
        }
    }
    fn response(id: &str, value: Value) -> Value {
        json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":value}})
    }

    fn observe_work(&mut self, frame: &Value, step: &mut Step) {
        let emit_directory = |step: &mut Step, path: &Value, evidence| {
            if let Some(location) = path
                .as_str()
                .and_then(|path| Location::new(Path::new(path), evidence))
            {
                step.events.push(Event::WorkLocation(location));
            }
        };
        if frame["type"] == "system" {
            match frame["subtype"].as_str() {
                Some("init") => {
                    if let Some(location) = frame["cwd"].as_str().map(Path::new).and_then(|cwd| {
                        let evidence = if self.cwd.as_deref().is_some_and(|launch| launch != cwd) {
                            Evidence::Command
                        } else {
                            Evidence::Session
                        };
                        Location::new(cwd, evidence)
                    }) {
                        self.cwd = Some(location.directory.clone());
                        step.events.push(Event::WorkLocation(location));
                    }
                }
                Some("task_started")
                    if matches!(
                        frame["task_type"].as_str(),
                        Some("local_agent" | "remote_agent")
                    ) =>
                {
                    emit_directory(step, &frame["cwd"], Evidence::Command);
                }
                _ => {}
            }
            return;
        }
        let main = frame["agent_id"].is_null() && frame["parent_tool_use_id"].is_null();
        if !main && !self.children.knows_claude_message(frame) {
            return;
        }
        let parts = frame["message"]["content"].as_array().into_iter().flatten();
        if frame["type"] == "assistant" {
            for tool in parts.filter(|part| part["type"] == "tool_use") {
                let cwd = frame["cwd"]
                    .as_str()
                    .map(Path::new)
                    .or(self.cwd.as_deref().filter(|_| main));
                if let Some(location) = work_location::claude_tool(tool, cwd) {
                    if location.evidence == Evidence::Edit {
                        if self.work_edits.len() < 128
                            && let Some(id) = tool["id"].as_str()
                        {
                            self.work_edits.insert(id.to_owned(), location);
                        }
                    } else {
                        step.events.push(Event::WorkLocation(location));
                    }
                }
            }
        } else if frame["type"] == "user" {
            for result in parts.filter(|part| part["type"] == "tool_result") {
                if let Some(id) = result["tool_use_id"].as_str()
                    && let Some(location) = self.work_edits.remove(id)
                    && result["is_error"] != true
                {
                    step.events.push(Event::WorkLocation(location));
                }
            }
            let result = &frame["tool_use_result"];
            emit_directory(step, &result["worktreePath"], Evidence::Edit);
            emit_directory(step, &result["backgroundCwdHint"], Evidence::Command);
        }
    }

    fn stream_text(&mut self, event: &Value, step: &mut Step) {
        if event["type"] == "message_start" && self.preview_block.take().is_some() {
            step.events.push(Event::TextConfirmed(None));
        }
        let text = match event["type"].as_str() {
            Some("content_block_start") if event["content_block"]["type"] == "text" => {
                event["content_block"]["text"].as_str()
            }
            Some("content_block_delta") if event["delta"]["type"] == "text_delta" => {
                event["delta"]["text"].as_str()
            }
            _ => None,
        };
        if let Some(text) = text.filter(|text| !text.is_empty())
            && let Some(index) = event["index"].as_u64()
        {
            let new_block = self.preview_block != Some(index);
            let separator = new_block && (self.wrote_text || self.preview_block.is_some());
            self.preview_block = Some(index);
            step.events.push(Event::TextPreview(if separator {
                format!("\n\n{text}")
            } else {
                text.to_owned()
            }));
        }
    }

    fn confirm_text(&mut self, text: &str, step: &mut Step) {
        let text = if self.wrote_text {
            format!("\n\n{text}")
        } else {
            text.to_owned()
        };
        self.wrote_text = true;
        step.events.push(if self.preview_block.take().is_some() {
            Event::TextConfirmed(Some(text))
        } else {
            Event::Text(text)
        });
    }

    fn acknowledge_follow_up(&mut self, id: &Value, step: &mut Step) {
        if let Some(follow_up) = &mut self.follow_up
            && !follow_up.echoed
            && id == follow_up.uuid.as_str()
        {
            follow_up.echoed = true;
            self.preview_block = None;
            step.events.push(Event::FollowUpAccepted);
        }
    }
    fn begin_turn(&mut self, background: bool) {
        self.busy = true;
        self.background_turn = background;
        self.wrote_text = false;
        self.preview_block = None;
        self.limited = false;
    }

    fn queue_follow_up(&mut self, text: String, priority: &str) -> io::Result<Value> {
        let mut frame = user_frame(text)?;
        frame["priority"] = json!(priority);
        frame["origin"] = json!({"kind":"human"});
        self.follow_up = Some(FollowUp {
            uuid: frame["uuid"].as_str().unwrap().to_owned(),
            echoed: false,
        });
        Ok(frame)
    }

    fn deny(id: &str, reason: &str) -> Value {
        Self::response(id, json!({"behavior":"deny","message":reason}))
    }
    fn tool_request(&mut self, frame: &Value, step: &mut Step) -> io::Result<()> {
        let id = frame["request_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| io::Error::other("Pedido da CLI sem identificador."))?;
        let req = &frame["request"];
        if req["subtype"] != "can_use_tool" {
            step.frames.push(json!({"type":"control_response","response":{"subtype":"error","request_id":id,"error":"Interação não suportada pelo Clodagy."}}));
            step.events.push(Event::Notice(
                "A CLI solicitou uma interação sem suporte neste chat.".into(),
            ));
            return Ok(());
        }
        let input = &req["input"];
        let detail = serde_json::to_string_pretty(req)?;
        let name = req["tool_name"].as_str().unwrap_or("");
        if !self.busy
            || self.pending.len() >= 16
            || self.pending.iter().any(|p| p.id == id)
            || !input.is_object()
            || name.is_empty()
            || detail.len() > 24000
        {
            step.frames.push(Self::deny(
                id,
                "O aplicativo não conseguiu apresentar este pedido integralmente.",
            ));
            step.events.push(Event::Notice(
                "Um pedido da CLI foi recusado porque não pôde ser apresentado por inteiro.".into(),
            ));
            return Ok(());
        }
        let mut choices = Vec::new();
        let mut answers = Vec::new();
        let mut question_name = None;
        let description = if name == "AskUserQuestion" {
            // Other question shapes are returned to the agent to ask in ordinary chat.
            let question = input["questions"]
                .as_array()
                .filter(|qs| qs.len() == 1)
                .map(|qs| &qs[0]);
            let Some(q) = question.filter(|q| q["multiSelect"] != true) else {
                step.frames.push(Self::deny(
                    id,
                    "Faça as perguntas na conversa, uma de cada vez.",
                ));
                return Ok(());
            };
            let title = q["question"].as_str().unwrap_or("");
            question_name = Some(title.to_owned());
            if let Some(opts) = q["options"].as_array() {
                for (index, opt) in opts.iter().enumerate() {
                    if let Some(label) = opt["label"].as_str() {
                        let key = format!("option-{index}");
                        answers.push((key.clone(), label.to_owned()));
                        choices.push((key, label.to_owned()));
                    }
                }
            }
            title.to_owned()
        } else {
            choices.push(("allow".into(), "Permitir uma vez".into()));
            let summary = input["command"]
                .as_str()
                .or(input["file_path"].as_str())
                .or(req["description"].as_str());
            summary.map_or_else(|| name.to_owned(), |s| format!("{name} · {s}"))
        };
        choices.push(("deny".into(), "Recusar".into()));
        self.pending.push(Pending {
            id: id.into(),
            input: input.clone(),
            question: question_name,
            answers,
        });
        step.events.push(Event::Approval(Approval {
            execution: None,
            id: json!(id),
            remote_id: Approval::remote_id(),
            description,
            detail,
            choices,
        }));
        Ok(())
    }
}
impl Wire for Claude {
    fn compact_context(&mut self) -> io::Result<Value> {
        if !self.compaction_available {
            return Err(io::Error::other(
                "O Claude não oferece compactação nesta conversa.",
            ));
        }
        if !self.ready() || self.busy || self.follow_up.is_some() {
            return Err(io::Error::other(
                "Aguarde o turno atual para compactar o contexto.",
            ));
        }
        let frame = user_frame("/compact".into())?;
        self.begin_turn(false);
        self.compaction = Some(Compaction {
            uuid: frame["uuid"].as_str().unwrap().into(),
            confirmed: false,
            detail: None,
        });
        Ok(frame)
    }

    fn ready(&self) -> bool {
        self.initialized && !self.model_change.waiting() && !self.effort_change.waiting()
    }
    fn initialize(&self) -> Value {
        json!({"type":"control_request","request_id":INIT,"request":{"subtype":"initialize"}})
    }
    fn prompt(&mut self, text: String) -> io::Result<Value> {
        if self.background_turn && self.follow_up.is_none() {
            // A draft can be submitted just before the UI sees the native turn start.
            return self.queue_follow_up(text, "next");
        }
        if !self.initialized || self.busy {
            return Err(io::Error::other(
                "O Claude ainda não está pronto para receber outra mensagem.",
            ));
        }
        let frame = user_frame(text)?;
        self.begin_turn(false);
        Ok(frame)
    }
    fn follow_up(&mut self, text: String, urgent: bool) -> io::Result<Value> {
        if !self.ready() || !self.busy || self.follow_up.is_some() {
            return Err(io::Error::other(
                "O Claude não está em um turno que aceite outra mensagem.",
            ));
        }
        if urgent && !self.pending.is_empty() {
            return Err(io::Error::other(
                "Responda ao pedido de aprovação antes de priorizar a mensagem.",
            ));
        }
        // A next-priority message would wait behind a foreground subagent.
        let urgent = urgent || (self.pending.is_empty() && self.children.blocks_parent());
        self.queue_follow_up(text, if urgent { "now" } else { "next" })
    }
    fn model_prompt(
        &mut self,
        text: String,
        skill: Option<&Skill>,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> io::Result<Value> {
        let mut prompt = self.selected_prompt(text, skill)?;
        if effort != self.effort_change.applied.as_deref()
            || (effort.is_some() && model != self.model_change.applied.as_deref())
        {
            let control = json!({"type":"control_request","request_id":"clodagy-effort","request":{"subtype":"apply_flag_settings","settings":{"effortLevel":effort}}});
            prompt = self.effort_change.request(effort, prompt, control);
        }
        if model == self.model_change.applied.as_deref() {
            return Ok(prompt);
        }
        let control = json!({"type":"control_request","request_id":"clodagy-model","request":{"subtype":"set_model","model":model}});
        Ok(self.model_change.request(model, prompt, control))
    }
    fn decide(&mut self, id: Value, choice: String) -> io::Result<Value> {
        let index = self
            .pending
            .iter()
            .position(|p| id == p.id)
            .ok_or_else(|| io::Error::other("Pedido de permissão expirado."))?;
        let request = &self.pending[index];
        if choice != "deny"
            && !((request.question.is_none() && choice == "allow")
                || request.answers.iter().any(|(key, _)| key == &choice))
        {
            return Err(io::Error::other("Opção inválida."));
        }
        let pending = self.pending.remove(index);
        if choice == "deny" {
            return Ok(Self::deny(&pending.id, "Recusado pelo usuário."));
        }
        let mut input = pending.input;
        if let Some(question) = pending.question {
            let (_, label) = pending
                .answers
                .into_iter()
                .find(|(key, _)| *key == choice)
                .ok_or_else(|| io::Error::other("Opção inválida."))?;
            input["answers"] = json!({(question):label});
        } else if choice != "allow" {
            return Err(io::Error::other("Decisão inválida."));
        }
        Ok(Self::response(
            &pending.id,
            json!({"behavior":"allow","updatedInput":input}),
        ))
    }
    fn receive(&mut self, v: Value) -> io::Result<Step> {
        let mut s = Step::new();
        if v["type"] == "result"
            && v["is_error"] == true
            && let Some(id) = &self.resume_session
            && v["errors"].as_array().is_some_and(|errors| {
                errors.iter().any(|reason| {
                    reason
                        .as_str()
                        .and_then(|reason| {
                            reason.strip_prefix("No conversation found with session ID: ")
                        })
                        .is_some_and(|missing| missing.trim() == id)
                })
            })
        {
            s.retry_fresh = true;
            return Ok(s);
        }
        if self.query == Some(Query::Usage)
            && v["type"] == "control_response"
            && v["response"]["request_id"] == "clodagy-usage"
        {
            let result = if v["response"]["subtype"] == "success" {
                Ok(super::usage::claude(&v["response"]["response"]))
            } else {
                Err("Este perfil do Claude não disponibilizou a consulta de uso.".into())
            };
            s.events.push(Event::Usage(result));
            s.stop = true;
            return Ok(s);
        }
        if v["type"] == "control_response"
            && v["response"]["request_id"] == "clodagy-model"
            && self.model_change.waiting()
        {
            if v["response"]["subtype"] != "success" {
                s.fail(
                    "O Claude recusou o modelo escolhido. Selecione outro para enviar a mensagem.",
                    false,
                );
            } else if let Some(prompt) = self.model_change.confirm() {
                s.frames.push(prompt);
            }
            return Ok(s);
        }
        if v["type"] == "control_response"
            && v["response"]["request_id"] == "clodagy-effort"
            && self.effort_change.waiting()
            && !self.model_change.waiting()
        {
            if v["response"]["subtype"] != "success" {
                s.fail(
                    "O Claude recusou a escolha de esforço. Confira o modelo e o perfil.",
                    false,
                );
            } else if let Some(prompt) = self.effort_change.confirm() {
                s.frames.push(prompt);
            }
            return Ok(s);
        }
        if let Some(child) = self.children.claude(&v) {
            s.events.push(Event::Child(Box::new(child)));
        }
        if self.query.is_none() {
            self.observe_work(&v, &mut s);
        }
        let kind = v["type"].as_str();
        let main = v["parent_tool_use_id"].is_null() && v["agent_id"].is_null();
        // A task notification may only update its card. An injected message or
        // the start of Claude's response is what opens a new turn in the chat.
        if !self.busy
            && self.query.is_none()
            && self.ready()
            && main
            && match kind {
                Some("user") => {
                    v["isReplay"] == true
                        && matches!(v["origin"]["kind"].as_str(), Some("peer" | "channel"))
                }
                Some("stream_event") => v["event"]["type"] == "message_start",
                Some("assistant") => v["isReplay"] != true,
                _ => false,
            }
        {
            self.begin_turn(true);
            s.events.push(Event::TurnStarted);
        }
        match kind {
            Some("control_response")
                if !self.initialized && v["response"]["request_id"] == INIT =>
            {
                if v["response"]["subtype"] != "success" {
                    s.fail(
                        "O perfil recusou a inicialização do chat Claude Code.",
                        false,
                    );
                } else {
                    self.initialized = true;
                    self.meter.subscription =
                        v["response"]["response"]["account"]["subscriptionType"]
                            .as_str()
                            .is_some_and(|plan| !matches!(plan, "" | "none" | "api" | "unknown"));
                    if matches!(self.query, Some(Query::Models | Query::Effort)) {
                        let mut models = super::models::list(
                            &v["response"]["response"]["models"],
                            "value",
                            "displayName",
                        );
                        if self.query == Some(Query::Models) {
                            models.retain(|m| m.id != "default");
                        }
                        s.events.push(Event::Models(models));
                        s.stop = true;
                        return Ok(s);
                    }
                    if self.query == Some(Query::Usage) {
                        s.frames.push(json!({"type":"control_request","request_id":"clodagy-usage","request":{"subtype":"get_usage","skip_behaviors":true}}));
                        return Ok(s);
                    }
                    if self.query == Some(Query::Skills) {
                        let mut skills = Vec::new();
                        if let Some(commands) = v["response"]["response"]["commands"].as_array() {
                            for c in commands.iter().take(2048) {
                                if let Some(n) = c["name"].as_str() {
                                    skills.push(Skill::claude(
                                        n,
                                        c["description"].as_str().unwrap_or(""),
                                    ));
                                }
                            }
                        }
                        skills.sort_by(|a, b| a.name.cmp(&b.name));
                        s.events.push(Event::Skills(skills));
                        s.stop = true;
                        return Ok(s);
                    }
                    self.compaction_available = v["response"]["response"]["commands"]
                        .as_array()
                        .is_some_and(|commands| {
                            commands.iter().any(|command| {
                                command["name"] == "compact" && command["builtin"] != false
                            })
                        });
                    if self.compaction_available {
                        s.events.push(Event::CompactionAvailable(true));
                    }
                    let first = self
                        .first
                        .take()
                        .ok_or_else(|| io::Error::other("Resposta de abertura repetida."))?;
                    let model = self.first_model.take();
                    let effort = self.first_effort.take();
                    s.frames.push(self.model_prompt(
                        first,
                        None,
                        model.as_deref(),
                        effort.as_deref(),
                    )?);
                }
            }
            Some("system") if v["subtype"] == "init" => {
                if self.query.is_none()
                    && let Some(id) = v["session_id"].as_str().filter(|id| valid_session_id(id))
                {
                    let resume = self.resume_session.take();
                    if resume.as_deref().is_some_and(|expected| expected != id) {
                        s.fail(
                            "O Claude devolveu outro identificador ao retomar a conversa.",
                            false,
                        );
                        return Ok(s);
                    }
                    s.events.push(Event::Session {
                        id: id.to_owned(),
                        resumed: resume.is_some(),
                    });
                }
                self.meter.subscription = match v["apiKeySource"].as_str() {
                    Some("ANTHROPIC_API_KEY" | "apiKeyHelper" | "/login managed key") => false,
                    Some("oauth") => true,
                    _ => self.meter.subscription,
                };
                if let Some(entries) = v["skills"].as_array() {
                    let mut skills: Vec<String> = entries
                        .iter()
                        .filter_map(Value::as_str)
                        .take(2048)
                        .map(str::to_owned)
                        .collect();
                    skills.sort();
                    skills.dedup();
                    s.events.push(Event::Skills(
                        skills.iter().map(|n| Skill::claude(n, "")).collect(),
                    ));
                }
            }
            Some("system") if main && v["subtype"] == "compact_boundary" => {
                let metadata = &v["compact_metadata"];
                if let Some(compaction) = &mut self.compaction {
                    compaction.confirmed |= metadata["trigger"] == "manual";
                }
                s.events.push(Event::Meter(
                    self.meter
                        .compacted_context(metadata["post_tokens"].as_u64()),
                ));
            }
            Some("user") if self.busy && main => {
                if v["isReplay"] == true {
                    self.acknowledge_follow_up(&v["uuid"], &mut s);
                }
                if let Some(parts) = v["message"]["content"].as_array() {
                    for part in parts.iter().filter(|p| p["type"] == "tool_result") {
                        if let Some(id) = part["tool_use_id"].as_str() {
                            let state = if part["is_error"] == true {
                                State::Failed
                            } else {
                                State::Done
                            };
                            s.events.push(Event::Activity(Activity::new(
                                id,
                                "Ferramenta",
                                "",
                                state,
                            )));
                        }
                    }
                }
            }
            Some("control_request") => self.tool_request(&v, &mut s)?,
            Some("control_cancel_request") => {
                if let Some(i) = self.pending.iter().position(|p| v["request_id"] == p.id) {
                    self.pending.remove(i);
                    s.events
                        .push(Event::ApprovalCancelled(v["request_id"].clone()));
                }
            }
            Some("stream_event") if self.busy && main => {
                if self.compaction.is_none() {
                    self.acknowledge_follow_up(&v["user_message_uuid"], &mut s);
                    self.stream_text(&v["event"], &mut s);
                }
            }
            Some("assistant") if self.busy && main && v["isReplay"] != true => {
                if let Some(compaction) = &mut self.compaction {
                    if let Some(text) = v["message"]["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|part| part["type"] == "text")
                        .filter_map(|part| part["text"].as_str())
                        .find(|text| !text.trim().is_empty())
                    {
                        compaction.detail = Some(super::activity::short(text));
                    }
                    return Ok(s);
                }
                self.acknowledge_follow_up(&v["user_message_uuid"], &mut s);
                if let Some(kind) = v["error"].as_str() {
                    let reason = v["message"]["content"]
                        .as_array()
                        .and_then(|parts| parts.iter().find(|p| p["type"] == "text"))
                        .and_then(|p| p["text"].as_str())
                        .unwrap_or("A CLI informou uma falha no turno.");
                    s.fail(reason, kind == "rate_limit" || self.limited);
                    return Ok(s);
                }
                if let Some(context) = self.meter.assistant_context(&v["message"]) {
                    s.events.push(Event::Meter(context));
                }
                if let Some(parts) = v["message"]["content"].as_array() {
                    for part in parts {
                        match part["type"].as_str() {
                            Some("text") => {
                                if let Some(t) = part["text"].as_str().filter(|s| !s.is_empty()) {
                                    self.confirm_text(t, &mut s);
                                }
                            }
                            Some("tool_use") => {
                                if let (Some(name), Some(id)) =
                                    (part["name"].as_str(), part["id"].as_str())
                                {
                                    let input = &part["input"];
                                    let detail = ["command", "file_path", "skill", "description"]
                                        .iter()
                                        .find_map(|k| input[*k].as_str())
                                        .unwrap_or(name);
                                    let kind = match name {
                                        "Bash" => "Terminal",
                                        "Read" | "Write" | "Edit" => "Arquivos",
                                        "Agent" | "Task" => "Delegação",
                                        "Skill" => "Skill",
                                        _ => "Ferramenta",
                                    };
                                    s.events.push(Event::Activity(Activity::new(
                                        id,
                                        kind,
                                        detail,
                                        State::Running,
                                    )));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            Some("rate_limit_event") if self.busy => {
                let info = &v["rate_limit_info"];
                self.limited = info["status"] == "rejected";
                if let Some(signal) = super::usage::claude_signal(info) {
                    s.events
                        .push(Event::Quota(signal, std::time::Instant::now()));
                }
            }
            Some("result") if self.busy && main => {
                if let Some(compaction) = &self.compaction {
                    let matches_request = if let Some(ids) = v["user_message_uuids"]
                        .as_array()
                        .filter(|ids| !ids.is_empty())
                    {
                        ids.iter().any(|id| id == compaction.uuid.as_str())
                    } else {
                        v["user_message_uuid"]
                            .as_str()
                            .is_none_or(|id| id == compaction.uuid)
                    };
                    if matches_request {
                        let compaction = self.compaction.take().unwrap();
                        self.busy = false;
                        self.pending.clear();
                        if let Some(usage) = self.meter.result(&v) {
                            s.events.push(Event::Meter(usage));
                        }
                        let result = if compaction.confirmed
                            && v["subtype"] == "success"
                            && v["is_error"] != true
                        {
                            Ok(())
                        } else {
                            let message = v["errors"]
                                .as_array()
                                .and_then(|errors| errors.first()?.as_str())
                                .or(compaction.detail.as_deref())
                                .or_else(|| {
                                    v["result"].as_str().filter(|text| !text.trim().is_empty())
                                })
                                .unwrap_or("O Claude não confirmou a compactação do contexto.");
                            Err(super::activity::short(message))
                        };
                        s.events.push(Event::CompactionFinished(result));
                    }
                    return Ok(s);
                }
                self.background_turn = false;
                if let Some(context) = self.meter.result_context(&v) {
                    s.events.push(Event::Meter(context));
                }
                let usage = self.meter.result(&v);
                self.pending.clear();
                let follow_up_answered = self.follow_up.as_ref().is_some_and(|follow_up| {
                    if let Some(ids) = v["user_message_uuids"]
                        .as_array()
                        .filter(|ids| !ids.is_empty())
                    {
                        ids.iter().any(|id| id == follow_up.uuid.as_str())
                    } else if let Some(id) = v["user_message_uuid"].as_str() {
                        id == follow_up.uuid
                    } else {
                        follow_up.echoed && v["queued_turn_count"].as_u64().unwrap_or(0) == 0
                    }
                });
                if follow_up_answered && let Some(follow_up) = self.follow_up.take() {
                    if !follow_up.echoed {
                        s.events.push(Event::FollowUpAccepted);
                        self.preview_block = None;
                    }
                    s.events.push(Event::FollowUpSettled);
                }
                if let Some(usage) = usage {
                    s.events.push(Event::Meter(usage));
                }
                // The CLI can move an unanswered follow-up into its next turn.
                if self.follow_up.is_some() && !self.limited {
                    let success = v["subtype"] == "success";
                    if success
                        && !self.wrote_text
                        && let Some(text) = v["result"].as_str().filter(|text| !text.is_empty())
                    {
                        self.confirm_text(text, &mut s);
                    }
                    self.wrote_text = false;
                    self.preview_block = None;
                    s.events.push(Event::TurnContinues {
                        completed: success && v["is_error"] != true,
                    });
                    return Ok(s);
                }
                self.busy = false;
                if self.limited || v["is_error"] == true || v["subtype"] != "success" {
                    let detail = v["result"]
                        .as_str()
                        .or_else(|| v["errors"].as_array()?.first()?.as_str())
                        .unwrap_or("O Claude encerrou o turno.");
                    s.fail(detail, self.limited);
                } else {
                    if !self.wrote_text
                        && let Some(t) = v["result"].as_str().filter(|s| !s.is_empty())
                    {
                        self.confirm_text(t, &mut s);
                    }
                    self.preview_block = None;
                    s.events.push(Event::Done);
                }
            }
            _ => {}
        }
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::activity::{ChildEntry, Speaker};

    #[test]
    fn native_handback_resumes_the_main_chat_without_sending_a_prompt() {
        let mut c = start();
        c.receive(json!({
            "type":"system", "subtype":"task_started", "task_type":"local_agent",
            "task_id":"tester", "is_backgrounded":true
        }))
        .unwrap();
        let done = json!({"type":"result", "subtype":"success"});
        let first = c
            .receive(json!({"type":"result", "subtype":"success", "result":"Deleguei os testes."}))
            .unwrap();
        assert!(matches!(&first.events[..], [Event::Text(_), Event::Done]));
        let report = c
            .receive(json!({
                "type":"system", "subtype":"task_notification", "task_id":"tester",
                "status":"completed", "summary":"Resultado entregue ao agente principal."
            }))
            .unwrap();
        assert!(matches!(&report.events[..], [Event::Child(child)] if child.state == State::Done));
        assert!(!c.busy && report.frames.is_empty());
        let notice = c
            .receive(json!({"type":"user","isReplay":true,"origin":{"kind":"task-notification"}}))
            .unwrap();
        assert!(!c.busy && notice.events.is_empty());

        let start = c
            .receive(json!({
                "type":"user", "isReplay":true, "origin":{"kind":"peer"},
                "message":{"role":"user","content":"Os testes passaram."}
            }))
            .unwrap();
        assert!(matches!(&start.events[..], [Event::TurnStarted]));
        assert!(start.frames.is_empty() && c.busy);
        let response = c
            .receive(json!({"type":"assistant","message":{"content":[
                {"type":"text","text":"Os testes passaram. O QA visual aguarda sua decisão."}
            ]}}))
            .unwrap();
        assert!(
            matches!(&response.events[..], [Event::Text(text)] if text.starts_with("Os testes"))
        );
        let settled = c.receive(done.clone()).unwrap();
        assert!(matches!(&settled.events[..], [Event::Done]));
        assert!(!c.busy && c.receive(done).unwrap().events.is_empty());
    }

    #[test]
    fn resumes_from_root_streaming_or_final_text_without_a_replay() {
        for streaming in [true, false] {
            let mut c = start();
            c.receive(json!({"type":"result", "subtype":"success"}))
                .unwrap();
            let mut assistant = json!({"type":"assistant","message":{"content":[
                {"type":"text","text":"Relatório disponível."}
            ]}});
            assistant["agent_id"] = json!("tester");
            assert!(c.receive(assistant.clone()).unwrap().events.is_empty() && !c.busy);
            assistant["agent_id"] = Value::Null;
            if streaming {
                let started = c
                    .receive(json!({"type":"stream_event","event":{"type":"message_start"}}))
                    .unwrap();
                assert!(matches!(&started.events[..], [Event::TurnStarted]));
                let part = c
                    .receive(json!({"type":"stream_event","event":{
                        "type":"content_block_delta","index":0,
                        "delta":{"type":"text_delta","text":"Relatório"}
                    }}))
                    .unwrap();
                assert!(
                    matches!(&part.events[..], [Event::TextPreview(text)] if text == "Relatório")
                );
            }
            let step = c.receive(assistant).unwrap();
            if streaming {
                assert!(
                    matches!(&step.events[..], [Event::TextConfirmed(Some(text))] if text == "Relatório disponível.")
                );
            } else {
                assert!(
                    matches!(&step.events[..], [Event::TurnStarted, Event::Text(text)] if text == "Relatório disponível.")
                );
            }
        }
    }

    #[test]
    fn a_prompt_racing_with_a_native_turn_stays_queued_in_the_same_session() {
        let mut c = start();
        c.receive(json!({"type":"result", "subtype":"success"}))
            .unwrap();
        c.receive(json!({
            "type":"user", "isReplay":true, "origin":{"kind":"peer"}, "uuid":"report"
        }))
        .unwrap();
        let queued = c
            .model_prompt("Aguarde minha decisão.".into(), None, None, None)
            .unwrap();
        assert_eq!(queued["priority"], "next");
        let done = c
            .receive(json!({
                "type":"result", "subtype":"success", "user_message_uuid":"report",
                "result":"Os testes passaram."
            }))
            .unwrap();
        assert!(matches!(
            &done.events[..],
            [Event::Text(_), Event::TurnContinues { completed: true }]
        ));
        let answered = c
            .receive(json!({
                "type":"result", "subtype":"success", "user_message_uuid":queued["uuid"],
                "result":"Vou aguardar."
            }))
            .unwrap();
        assert!(matches!(
            &answered.events[..],
            [
                Event::FollowUpAccepted,
                Event::FollowUpSettled,
                Event::Text(_),
                Event::Done
            ]
        ));
    }

    #[test]
    fn observes_successful_edits_from_a_native_subagent_after_the_main_turn() {
        let mut c = start();
        c.receive(
            json!({"type":"system","subtype":"task_started","task_type":"local_agent",
            "task_id":"worker","tool_use_id":"child-tool","is_backgrounded":true}),
        )
        .unwrap();
        c.receive(json!({"type":"result","subtype":"success","is_error":false}))
            .unwrap();
        let operation = |id: &str| {
            json!({"type":"assistant","agent_id":"worker","message":{"content":[{
            "type":"tool_use","name":"Edit","id":id,"input":{"file_path":"/opt/sources/GALES-22/src/test.php"}}]}})
        };
        let result = |id: &str, is_error| {
            json!({"type":"user","agent_id":"worker","message":{"content":[{
            "type":"tool_result","tool_use_id":id,"is_error":is_error}]}})
        };
        let before = c.receive(operation("failed")).unwrap();
        assert!(
            !before
                .events
                .iter()
                .any(|event| matches!(event, Event::WorkLocation(_)))
        );
        let failed = c.receive(result("failed", true)).unwrap();
        assert!(
            !failed
                .events
                .iter()
                .any(|event| matches!(event, Event::WorkLocation(_)))
        );
        c.receive(operation("worked")).unwrap();
        let succeeded = c.receive(result("worked", false)).unwrap();
        assert!(succeeded.events.iter().any(|event| matches!(event, Event::WorkLocation(location)
            if location.directory == Path::new("/opt/sources/GALES-22/src") && location.evidence == Evidence::Edit)));
    }

    #[test]
    fn streams_claude_text_then_confirms_the_same_block_once() {
        let mut c = start();
        let delta = |text: &str| {
            json!({"type":"stream_event","parent_tool_use_id":null,"event":{
            "type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":text}}})
        };
        let mut child = delta("texto de outro agente");
        child["parent_tool_use_id"] = json!("child-task");
        assert!(c.receive(child).unwrap().events.is_empty());
        for text in ["Primeiro ", "trecho."] {
            let step = c.receive(delta(text)).unwrap();
            assert!(matches!(&step.events[..], [Event::TextPreview(piece)] if piece == text));
        }
        let finished = c
            .receive(json!({"type":"assistant","message":{"content":[
            {"type":"text","text":"Primeiro trecho."}]}}))
            .unwrap();
        assert!(
            matches!(&finished.events[..], [Event::TextConfirmed(Some(text))] if text == "Primeiro trecho.")
        );
        let next = c.receive(delta("Segundo")).unwrap();
        assert!(matches!(&next.events[..], [Event::TextPreview(text)] if text == "\n\nSegundo"));
    }

    #[test]
    fn a_missing_claude_session_can_retry_without_replaying_a_live_turn() {
        let id = "02690302-1357-4def-8544-4c09c8e5392e";
        let mut c = Claude::new("retome a pendência".into());
        c.resume_session = Some(id.into());
        let missing = json!({
            "type":"result","subtype":"error_during_execution","is_error":true,
            "errors":[format!("No conversation found with session ID: {id}")]
        });
        let failed = c.receive(missing.clone()).unwrap();
        assert!(failed.retry_fresh && failed.frames.is_empty() && failed.events.is_empty());

        let confirms = c
            .receive(json!({"type":"system","subtype":"init","session_id":id}))
            .unwrap();
        assert!(
            matches!(&confirms.events[..], [Event::Session { id: actual, resumed: true }] if actual == id)
        );
        assert!(!c.receive(missing).unwrap().retry_fresh);
    }

    fn start() -> Claude {
        let mut c = Claude::new("primeira".into());
        assert!(c.prompt("cedo".into()).is_err());
        assert!(c.initialize().get("message").is_none());
        let step=c.receive(json!({"type":"control_response","response":{"request_id":INIT,"subtype":"success","response":{}}})).unwrap();
        assert_eq!(step.frames[0]["message"]["content"], "primeira");
        c
    }
    fn request(tool: &str, input: Value) -> Value {
        json!({"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","tool_name":tool,"input":input}})
    }

    #[test]
    fn follow_up_keeps_the_session_active_until_its_own_result() {
        let mut c = start();
        let sent = c.follow_up("Como está a tarefa?".into(), true).unwrap();
        let uuid = &sent["uuid"];
        assert_eq!(sent["priority"], "now");
        assert_eq!(sent["origin"]["kind"], "human");
        assert!(c.follow_up("outra".into(), false).is_err());
        let previous = c
            .receive(json!({
                "type":"result", "subtype":"error_during_execution",
                "user_message_uuids":["anterior"], "queued_turn_count":1
            }))
            .unwrap();
        assert!(matches!(
            &previous.events[..],
            [Event::TurnContinues { completed: false }]
        ));
        assert!(!previous.stop);

        let replay = json!({"type":"user","isReplay":true,"uuid":uuid});
        let accepted = c.receive(replay.clone()).unwrap();
        assert!(matches!(&accepted.events[..], [Event::FollowUpAccepted]));
        assert!(c.receive(replay).unwrap().events.is_empty());
        let result = c.receive(json!({
            "type":"result", "subtype":"success", "user_message_uuids":[uuid], "result":"Andamento confirmado."
        })).unwrap();
        assert!(matches!(
            &result.events[..],
            [Event::FollowUpSettled, Event::Text(_), Event::Done]
        ));
        assert!(c.prompt("depois".into()).is_ok());
    }

    #[test]
    fn ordinary_follow_up_can_be_consumed_by_the_current_claude_turn() {
        let mut c = start();
        let sent = c.follow_up("Pergunta".into(), false).unwrap();
        assert_eq!(sent["priority"], "next");
        let result = c.receive(json!({
            "type":"result", "subtype":"success", "user_message_uuids":["anterior", sent["uuid"]]
        })).unwrap();
        assert!(matches!(
            &result.events[..],
            [Event::FollowUpAccepted, Event::FollowUpSettled, Event::Done]
        ));
    }

    #[test]
    fn sending_during_foreground_delegation_moves_the_subagent_to_the_background() {
        let mut c = start();
        let started = json!({
            "type":"system", "subtype":"task_started", "task_id":"child",
            "task_type":"local_agent", "is_backgrounded":false
        });
        let event = c.receive(started).unwrap();
        assert!(matches!(&event.events[..], [Event::Child(child)] if child.blocks_parent()));

        let frame = c.follow_up("Como estamos?".into(), false).unwrap();
        assert_eq!(frame["priority"], "now");
        let moved = c
            .receive(json!({
                "type":"system", "subtype":"task_updated", "task_id":"child",
                "patch":{"is_backgrounded":true}
            }))
            .unwrap();
        assert!(matches!(&moved.events[..], [Event::Child(child)]
            if child.state == State::Running && !child.blocks_parent()));

        let done = c
            .receive(json!({
                "type":"result", "subtype":"success", "user_message_uuids":[frame["uuid"]]
            }))
            .unwrap();
        assert!(matches!(
            &done.events[..],
            [Event::FollowUpAccepted, Event::FollowUpSettled, Event::Done]
        ));
        assert!(c.prompt("Outra pergunta".into()).is_ok());
        assert_eq!(
            c.follow_up("Posso ajudar?".into(), false).unwrap()["priority"],
            "next"
        );
    }

    #[test]
    fn background_subagent_keeps_reporting_its_own_tools_after_the_parent_turn() {
        let mut c = start();
        let spawn = |id| {
            json!({
                "type":"system", "subtype":"task_started", "task_type":"local_agent",
                "task_id":id, "tool_use_id":"shared-tool", "is_backgrounded":true
            })
        };
        c.receive(spawn("reviewer")).unwrap();
        c.receive(spawn("tester")).unwrap();
        let mut message = json!({
            "type":"assistant", "parent_tool_use_id":"shared-tool", "message":{"content":[
                {"type":"thinking", "thinking":"Internal reasoning"},
                {"type":"text", "text":"Vou conferir o cadastro."},
                {"type":"tool_use", "name":"Read", "id":"read", "input":{"file_path":"src/cadastro.rs"}}
            ]}
        });
        assert!(c.receive(message.clone()).unwrap().events.is_empty());
        c.receive(json!({"type":"result", "subtype":"success"}))
            .unwrap();
        message["agent_id"] = json!("reviewer");
        let step = c.receive(message).unwrap();
        assert!(matches!(&step.events[..], [Event::Child(child)]
            if child.id == "reviewer" && child.transcript.len() == 2
                && matches!(&child.transcript[0], ChildEntry::Message(message)
                    if message.speaker == Speaker::Agent && message.text.as_ref() == "Vou conferir o cadastro.")
                && matches!(&child.transcript[1], ChildEntry::Tool(tool)
                    if tool.detail == "src/cadastro.rs" && tool.state == State::Running)));

        let result = |id| {
            json!({
                "type":"user", "agent_id":id, "parent_tool_use_id":"shared-tool",
                "message":{"content":[{"type":"tool_result","tool_use_id":"read",
                    "content":"File contents", "is_error":true}]}
            })
        };
        assert!(c.receive(result("tester")).unwrap().events.is_empty());
        let step = c.receive(result("reviewer")).unwrap();
        assert!(matches!(&step.events[..], [Event::Child(child)]
            if matches!(child.transcript.back(), Some(ChildEntry::Tool(tool)) if tool.state == State::Failed)
                && child.output.is_empty()));
    }
    #[test]
    fn claude_waits_for_model_then_effort_before_sending_the_user_message() {
        let mut c = Claude::new("um".into());
        c.first_model = Some("novo".into());
        c.first_effort = Some("high".into());
        let init = json!({"type":"control_response","response":{"request_id":INIT,"subtype":"success","response":{}}});
        assert_eq!(
            c.receive(init).unwrap().frames[0]["request"]["subtype"],
            "set_model"
        );
        let ack = |id| json!({"type":"control_response","response":{"request_id":id,"subtype":"success"}});
        assert!(c.receive(ack("clodagy-effort")).unwrap().frames.is_empty());
        let apply = c.receive(ack("clodagy-model")).unwrap();
        assert_eq!(
            apply.frames[0]["request"],
            json!({"subtype":"apply_flag_settings","settings":{"effortLevel":"high"}})
        );
        let send = c.receive(ack("clodagy-effort")).unwrap();
        assert_eq!(send.frames[0]["message"]["content"], "um");
        c.receive(json!({"type":"result","subtype":"success","is_error":false}))
            .unwrap();
        let reset = c
            .model_prompt("dois".into(), None, Some("novo"), None)
            .unwrap();
        assert_eq!(reset["request"]["settings"], json!({"effortLevel":null}));
        let denied = c.receive(json!({"type":"control_response","response":{"request_id":"clodagy-effort","subtype":"error"}})).unwrap();
        assert!(denied.stop && denied.frames.is_empty());
    }
    #[test]
    fn profile_models_are_inspected_without_inference_and_change_in_the_same_session() {
        let init = json!({"type":"control_response","response":{"request_id":INIT,"subtype":"success","response":{"models":[{"value":"default","displayName":"Default"},{"value":"alias","displayName":"Modelo"}]}}});
        let mut query = Claude::new(String::new());
        query.query = Some(Query::Models);
        let catalog = query.receive(init.clone()).unwrap();
        assert!(
            catalog.stop
                && catalog.frames.is_empty()
                && matches!(&catalog.events[..], [Event::Models(list)] if list.len()==1 && list[0].id=="alias")
        );

        let mut cli = Claude::new("Olá".into());
        cli.first_model = Some("alias".into());
        let start = cli.receive(init).unwrap();
        assert_eq!(start.frames.len(), 1);
        assert_eq!(
            start.frames[0]["request"],
            json!({"subtype":"set_model","model":"alias"})
        );
        let ack = json!({"type":"control_response","response":{"request_id":"clodagy-model","subtype":"success","response":{"model":"resolvido"}}});
        let sent = cli.receive(ack).unwrap();
        assert_eq!(sent.frames[0]["message"]["content"], "Olá");
        cli.receive(json!({"type":"result","subtype":"success","is_error":false}))
            .unwrap();
        let reset = cli
            .model_prompt("segunda".into(), None, None, None)
            .unwrap();
        assert_eq!(
            reset["request"],
            json!({"subtype":"set_model","model":null})
        );
        let failed=cli.receive(json!({"type":"control_response","response":{"request_id":"clodagy-model","subtype":"error"}})).unwrap();
        assert!(failed.stop && failed.frames.is_empty());
    }
    #[test]
    fn querying_claude_usage_never_opens_a_turn() {
        let mut c = Claude::new(String::new());
        c.query = Some(Query::Usage);
        let init = c.receive(json!({"type":"control_response","response":{"request_id":INIT,"subtype":"success","response":{}}})).unwrap();
        assert_eq!(init.frames.len(), 1);
        assert_eq!(
            init.frames[0]["request"],
            json!({"subtype":"get_usage","skip_behaviors":true})
        );
        let step = c.receive(json!({"type":"control_response","response":{"request_id":"clodagy-usage","subtype":"success","response":{"rate_limits":{"five_hour":{"utilization":8}}}}})).unwrap();
        assert!(step.stop && step.frames.is_empty());
        assert!(
            matches!(&step.events[..], [Event::Usage(Ok(list))] if list.len()==1 && list[0].used==8.)
        );
    }
    #[test]
    fn claude_context_pairs_the_latest_main_input_with_that_models_window() {
        use super::super::meter::Update;

        let mut c = start();
        let assistant = |model: &str, cache_read, parent| {
            json!({"type":"assistant","parent_tool_use_id":parent,"message":{
                "model":model,"usage":{"input_tokens":5000,"cache_read_input_tokens":cache_read,
                    "cache_creation_input_tokens":3000,"output_tokens":900},"content":[]
            }})
        };
        c.receive(assistant("sonnet", 76_000, None::<&str>))
            .unwrap();
        let child = c
            .receive(assistant("haiku", 122_000, Some("other")))
            .unwrap();
        assert!(!child.events.iter().any(|e| matches!(e, Event::Meter(_))));
        let result = c
            .receive(json!({"type":"result","subtype":"success","modelUsage":{
                "haiku":{"contextWindow":100_000,"inputTokens":300_000,"outputTokens":4},
                "sonnet":{"contextWindow":200_000,"inputTokens":600_000,"outputTokens":9}
            }}))
            .unwrap();
        assert!(result.frames.is_empty());
        assert!(
            result
                .events
                .iter()
                .any(|e| matches!(e, Event::Meter(Update::Context(Some((84_000, 200_000))))))
        );

        c.prompt("Próximo turno".into()).unwrap();
        let compact = c
            .receive(json!({"type":"system","subtype":"compact_boundary"}))
            .unwrap();
        assert!(matches!(
            &compact.events[..],
            [Event::Meter(Update::Context(None))]
        ));
        let after = c.receive(assistant("sonnet", 8000, None)).unwrap();
        assert!(matches!(
            &after.events[..],
            [Event::Meter(Update::Context(Some((16_000, 200_000))))]
        ));
        let new_model = c.receive(assistant("opus", 9000, None)).unwrap();
        assert!(matches!(
            &new_model.events[..],
            [Event::Meter(Update::Context(None))]
        ));
    }

    #[test]
    fn claude_compaction_requires_the_native_command_and_boundary() {
        let mut c = Claude::new("primeira".into());
        assert!(c.compact_context().is_err());
        let opened = c.receive(json!({"type":"control_response","response":{
            "request_id":INIT,"subtype":"success","response":{"commands":[{"name":"compact","builtin":true}]}
        }})).unwrap();
        assert!(matches!(
            &opened.events[..],
            [Event::CompactionAvailable(true)]
        ));
        c.receive(json!({"type":"result","subtype":"success"}))
            .unwrap();

        let request = c.compact_context().unwrap();
        assert_eq!(request["message"]["content"], "/compact");
        let stale = c
            .receive(json!({"type":"result","subtype":"success","user_message_uuid":"outro"}))
            .unwrap();
        assert!(stale.events.is_empty());
        let response = c
            .receive(json!({"type":"assistant","message":{"content":[{
            "type":"text","text":"Sessão curta demais para compactar"}]}}))
            .unwrap();
        assert!(response.events.is_empty());
        let declined = c
            .receive(
                json!({"type":"result","subtype":"success","user_message_uuid":request["uuid"]}),
            )
            .unwrap();
        assert!(matches!(
            &declined.events[..],
            [Event::CompactionFinished(Err(_))]
        ));

        let request = c.compact_context().unwrap();
        c.receive(json!({"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"manual"}})).unwrap();
        let done = c
            .receive(
                json!({"type":"result","subtype":"success","user_message_uuid":request["uuid"]}),
            )
            .unwrap();
        assert!(matches!(
            &done.events[..],
            [Event::CompactionFinished(Ok(()))]
        ));
        assert!(c.prompt("segunda".into()).is_ok());
    }

    #[test]
    fn streams_only_user_facing_text_and_reuses_cli_for_the_next_turn() {
        let mut c = start();
        let step=c.receive(json!({"type":"assistant","message":{"content":[{"type":"thinking","thinking":"interno"},{"type":"text","text":"Olá"}]}})).unwrap();
        assert!(matches!(&step.events[..],[Event::Text(t)] if t=="Olá"));
        let done = c
            .receive(json!({"type":"result","subtype":"success","is_error":false,"result":"Olá"}))
            .unwrap();
        assert!(matches!(&done.events[..], [Event::Done]));
        assert_eq!(
            c.prompt("segunda".into()).unwrap()["message"]["content"],
            "segunda"
        );
    }
    #[test]
    fn a_permission_is_scoped_to_exact_input_and_can_be_denied_or_cancelled() {
        let mut c = start();
        let input = json!({"command":"pwd"});
        let req = request("Bash", input.clone());
        let step = c.receive(req.clone()).unwrap();
        assert!(step.frames.is_empty() && matches!(&step.events[..], [Event::Approval(_)]));
        let allow = c.decide(json!("r"), "allow".into()).unwrap();
        assert_eq!(
            allow["response"]["response"],
            json!({"behavior":"allow","updatedInput":input})
        );
        assert!(c.decide(json!("r"), "allow".into()).is_err());
        c.receive(req.clone()).unwrap();
        assert_eq!(
            c.decide(json!("r"), "deny".into()).unwrap()["response"]["response"]["behavior"],
            "deny"
        );
        c.receive(req).unwrap();
        let stopped = c
            .receive(json!({"type":"control_cancel_request","request_id":"r"}))
            .unwrap();
        assert!(matches!(&stopped.events[..], [Event::ApprovalCancelled(_)]));
        assert!(c.decide(json!("r"), "allow".into()).is_err());
    }
    #[test]
    fn accepts_only_the_selected_answer_and_keeps_working_after_rate_limit_warnings() {
        let mut c = start();
        let s=c.receive(request("AskUserQuestion",json!({"questions":[{"question":"Qual?","options":[{"label":"Azul"},{"label":"Verde"}]}]}))).unwrap();
        assert!(s.frames.is_empty());
        let answer = c.decide(json!("r"), "option-1".into()).unwrap();
        assert_eq!(
            answer["response"]["response"]["updatedInput"]["answers"],
            json!({"Qual?":"Verde"})
        );
        let warn = c
            .receive(
                json!({"type":"rate_limit_event","rate_limit_info":{"status":"allowed_warning"}}),
            )
            .unwrap();
        assert!(!warn.stop && warn.frames.is_empty());
        assert!(matches!(&warn.events[..], [Event::Quota(signal, _)]
            if signal.warning && signal.used.is_none() && !signal.exhausted));
        assert!(!c.limited);
        let rejected = c
            .receive(json!({"type":"rate_limit_event","rate_limit_info":{
                "status":"rejected","utilization":1.0
            }}))
            .unwrap();
        assert!(!rejected.stop && rejected.frames.is_empty());
        assert!(matches!(&rejected.events[..], [Event::Quota(signal, _)]
            if signal.exhausted && signal.used == Some(100.)));
        let stop=c.receive(json!({"type":"assistant","error":"rate_limit","message":{"content":[{"type":"text","text":"cota esgotada"}]}})).unwrap();
        assert!(
            stop.stop
                && stop.frames.is_empty()
                && matches!(&stop.events[..], [Event::Failure { limited: true, .. }])
        );
    }
}
