use super::{
    Approval, Event, Query, Resume, Skill,
    activity::{Activity, Children},
    work_location::{self, Evidence, Location},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Rpc {
    Codex,
    Acp,
}

/// ACP clients that negotiate session loading and cancellation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SessionAcp {
    OpenCode,
    Grok,
}

pub trait Wire {
    fn cancel_frames(&mut self) -> Vec<Value> {
        Vec::new()
    }
    fn ready(&self) -> bool;
    fn initialize(&self) -> Value;
    fn prompt(&mut self, text: String) -> io::Result<Value>;
    fn follow_up(&mut self, text: String, urgent: bool) -> io::Result<Value>;
    fn child_prompt(&mut self, _child: &str, _text: String) -> io::Result<Value> {
        Err(error(
            "Esta conexão não recebe mensagens diretas para subagentes.",
        ))
    }
    fn meter_details(&mut self) -> Option<Value> {
        None
    }
    fn compact_context(&mut self) -> io::Result<Value>;
    fn selected_prompt(&mut self, text: String, skill: Option<&Skill>) -> io::Result<Value> {
        self.prompt(skill.map_or_else(|| text.clone(), |s| s.invocation(&text)))
    }
    fn model_prompt(
        &mut self,
        text: String,
        skill: Option<&Skill>,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> io::Result<Value>;
    fn decide(&mut self, id: Value, choice: String) -> io::Result<Value>;
    fn receive(&mut self, frame: Value) -> io::Result<Step>;
}

pub struct Exchange {
    pub(super) session_acp: Option<SessionAcp>,
    initialized: bool,
    load_session: bool,
    opening_commands: Option<Value>,
    adapter: Rpc,
    cwd: String,
    thread_directory: Option<PathBuf>,
    session: String,
    first: Option<String>,
    file_change: Option<(String, String)>,
    skills: std::collections::BTreeMap<String, Skill>,
    children: Children,
    pub first_skill: Option<Skill>,
    pub first_model: Option<String>,
    pub first_effort: Option<String>,
    pub resume: Option<Resume>,
    profile_effort: Option<String>,
    custom_effort: bool,
    reset_effort: Option<(String, Value)>,
    config_model_key: Option<String>,
    verify_config_value: Option<String>,
    profile_model: Option<String>,
    model_change: super::models::Change,
    model_page: Vec<super::models::Model>,
    model_cursors: Vec<String>,
    pub query: Option<Query>,
    next: u64,
    turn: Option<u64>,
    active_turn: Option<String>,
    preview_item: Option<String>,
    blocked_preview: Option<String>,
    steer: Option<(u64, String)>,
    child_messages: BTreeMap<u64, ChildRequest>,
    codex_meter: super::meter::Codex,
    acp_meter: super::meter::Acp,
    openai_provider: bool,
    metered_model: Option<String>,
    quote_pending: bool,
    compaction_available: bool,
    compacting: bool,
    pending: Vec<(Value, String, Vec<String>)>,
}

struct ChildRequest {
    thread: String,
    active_turn: Option<String>,
}

pub struct Step {
    pub frames: Vec<Value>,
    pub events: Vec<Event>,
    pub stop: bool,
    pub retry_fresh: bool,
}
impl Step {
    pub(super) fn new() -> Self {
        Self {
            frames: vec![],
            events: vec![],
            stop: false,
            retry_fresh: false,
        }
    }
    pub(super) fn fail(&mut self, msg: &str, limited: bool) {
        self.events.push(Event::Failure {
            message: msg.chars().take(1800).collect(),
            limited,
        });
        self.stop = true;
    }
}
fn error(msg: &str) -> io::Error {
    io::Error::other(msg)
}
fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}
fn quota(v: &Value) -> bool {
    matches!(
        v.as_str(),
        Some(
            "usageLimitExceeded"
                | "rateLimitExceeded"
                | "sessionBudgetExceeded"
                | "apiKeySpendLimitExceeded"
                | "projectSpendLimitExceeded"
                | "organizationSpendLimitExceeded"
        )
    )
}
impl Exchange {
    fn model_list() -> Value {
        json!({"jsonrpc":"2.0","id":"models","method":"model/list","params":{"limit":100}})
    }
    pub fn new(adapter: Rpc, cwd: &Path, first: String) -> io::Result<Self> {
        Ok(Self {
            session_acp: None,
            initialized: false,
            load_session: false,
            opening_commands: None,
            thread_directory: None,
            adapter,
            cwd: cwd
                .to_str()
                .ok_or(error("O protocolo requer uma pasta com nome UTF-8."))?
                .into(),
            session: String::new(),
            first: Some(first),
            file_change: None,
            skills: Default::default(),
            children: Default::default(),
            first_skill: None,
            first_model: None,
            first_effort: None,
            resume: None,
            profile_effort: None,
            custom_effort: false,
            reset_effort: None,
            config_model_key: None,
            verify_config_value: None,
            profile_model: None,
            model_change: Default::default(),
            model_page: Vec::new(),
            model_cursors: Vec::new(),
            query: None,
            next: 3,
            turn: None,
            active_turn: None,
            preview_item: None,
            blocked_preview: None,
            steer: None,
            child_messages: BTreeMap::new(),
            codex_meter: Default::default(),
            acp_meter: Default::default(),
            openai_provider: false,
            metered_model: None,
            quote_pending: false,
            compaction_available: false,
            compacting: false,
            pending: Vec::new(),
        })
    }
    fn approval(&mut self, step: &mut Step, id: &Value, method: &str, p: &Value) {
        let mut choices = vec![];
        let changes = self
            .file_change
            .as_ref()
            .filter(|(id, _)| p["itemId"] == id.as_str() && p["grantRoot"].is_null())
            .map(|(_, s)| s.as_str());
        let file_request = method == "item/fileChange/requestApproval" && changes.is_some();
        let correct_session = match self.adapter {
            Rpc::Codex => &p["threadId"],
            Rpc::Acp => &p["sessionId"],
        } == self.session.as_str();
        let child = self.children.name(p["threadId"].as_str().unwrap_or(""));
        let child_command = self.adapter == Rpc::Codex
            && child.is_some()
            && method == "item/commandExecution/requestApproval";
        if (correct_session || child_command)
            && self.turn.is_some()
            && self.pending.len() < 16
            && self.pending.iter().all(|(key, _, _)| key != id)
        {
            match (self.adapter, method) {
                (Rpc::Codex, name)
                    if (name == "item/commandExecution/requestApproval"
                        && p["command"].as_str().is_some())
                        || file_request =>
                {
                    let offered = p["availableDecisions"].as_array();
                    for (key, label) in [
                        ("accept", "Permitir uma vez"),
                        ("decline", "Recusar"),
                        ("cancel", "Cancelar pedido"),
                    ] {
                        if offered.map_or(key != "cancel", |list| {
                            list.iter().any(|value| value == key)
                        }) {
                            choices.push((key.into(), label.into()));
                        }
                    }
                }
                (Rpc::Acp, "session/request_permission") => {
                    if let Some(opts) = p["options"].as_array() {
                        for opt in opts {
                            if matches!(opt["kind"].as_str(), Some("allow_once" | "reject_once"))
                                && let (Some(id), Some(name)) =
                                    (opt["optionId"].as_str(), opt["name"].as_str())
                                && !id.is_empty()
                            {
                                choices.push((id.into(), name.to_owned()));
                            }
                        }
                    }
                    choices.push((String::new(), "Cancelar pedido".into()));
                }
                _ => {}
            }
        }
        let mut detail = serde_json::to_string_pretty(p).unwrap();
        if file_request && let Some(diff) = changes {
            detail.push('\n');
            detail.push_str(diff);
        }
        if choices.is_empty() || detail.len() > 24000 {
            step.frames.push(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Interação indisponível no chat. Use o terminal oficial."}}));
            step.events.push(Event::Notice(format!(
                "Pedido sem suporte no chat: {method}. Use o terminal oficial."
            )));
        } else {
            self.pending.push((
                id.clone(),
                p["threadId"].as_str().unwrap_or(&self.session).to_owned(),
                choices.iter().map(|(key, _)| key.clone()).collect(),
            ));
            let (description, execution) = match self.adapter {
                Rpc::Codex if file_request => (
                    format!(
                        "Alterar arquivos em {}. Veja a lista de mudanças no pedido completo.",
                        self.cwd
                    ),
                    None,
                ),
                Rpc::Codex => {
                    let cmd = super::ApprovalCommand {
                        source: child.unwrap_or("Agente principal").to_owned(),
                        directory: p["cwd"].as_str().unwrap_or(&self.cwd).to_owned(),
                        command: p["command"].as_str().unwrap_or_default().to_owned(),
                    };
                    let text = format!("{}\n{}\n{}", cmd.source, cmd.directory, cmd.command);
                    (text, Some(Box::new(cmd)))
                }
                Rpc::Acp => (
                    p["toolCall"]["title"]
                        .as_str()
                        .unwrap_or("A ferramenta solicita autorização. Confira o pedido.")
                        .into(),
                    None,
                ),
            };
            step.events.push(Event::Approval(Approval {
                id: id.clone(),
                remote_id: Approval::remote_id(),
                description,
                execution,
                detail,
                choices,
            }));
        }
    }

    fn finish_compaction(&mut self, step: &mut Step, result: Result<(), String>) {
        self.compacting = false;
        self.turn = None;
        self.active_turn = None;
        self.pending.clear();
        step.events.push(Event::CompactionFinished(result));
    }
}
impl Wire for Exchange {
    fn cancel_frames(&mut self) -> Vec<Value> {
        if self.session_acp.is_none() || self.turn.is_none() || self.session.is_empty() {
            return Vec::new();
        }
        let mut frames = vec![
            json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":self.session}}),
        ];
        frames.extend(self.pending.drain(..).map(|(id, _, _)|
            json!({"jsonrpc":"2.0","id":id,"result":{"outcome":{"outcome":"cancelled"}}})));
        frames
    }
    fn compact_context(&mut self) -> io::Result<Value> {
        if !self.ready() || self.turn.is_some() {
            return Err(error("Aguarde o turno atual para compactar o contexto."));
        }
        let frame = match self.adapter {
            Rpc::Codex => {
                let id = self.next;
                self.next += 1;
                self.turn = Some(id);
                request(id, "thread/compact/start", json!({"threadId":self.session}))
            }
            Rpc::Acp if self.compaction_available => self.prompt("/compact".into())?,
            Rpc::Acp => return Err(error("A CLI não oferece compactação nesta conversa.")),
        };
        self.compacting = true;
        Ok(frame)
    }

    fn meter_details(&mut self) -> Option<Value> {
        if self.adapter != Rpc::Codex
            || !self.codex_meter.subscription
            || !self.openai_provider
            || self.session.is_empty()
            || self.quote_pending
        {
            return None;
        }
        self.quote_pending = true;
        Some(
            json!({"jsonrpc":"2.0","id":"clodagy-meter-billing","method":"account/usage/read","params":{"threadId":self.session}}),
        )
    }
    fn ready(&self) -> bool {
        !self.session.is_empty() && !self.model_change.waiting() && self.reset_effort.is_none()
    }
    fn initialize(&self) -> Value {
        let client =
            json!({"name":"clodagy","title":"Clodagy","version":env!("CARGO_PKG_VERSION")});
        request(
            1,
            "initialize",
            match self.adapter {
                Rpc::Codex => json!({"clientInfo":client,"capabilities":{}}),
                Rpc::Acp => {
                    json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":client})
                }
            },
        )
    }
    fn prompt(&mut self, text: String) -> io::Result<Value> {
        if !self.ready() || self.turn.is_some() {
            return Err(error("A CLI ainda está ocupada."));
        }
        self.file_change = None;
        self.active_turn = None;
        let id = self.next;
        self.next += 1;
        self.turn = Some(id);
        self.preview_item = None;
        self.blocked_preview = None;
        let mut body = vec![json!({"type":"text","text":text})];
        if self.adapter == Rpc::Codex
            && let Some(name) = text
                .split_whitespace()
                .next()
                .and_then(|s| s.strip_prefix('$'))
            && let Some(path) = self.skills.get(name).and_then(|s| s.path.as_ref())
        {
            body.push(json!({"type":"skill","name":name,"path":path}));
        }
        Ok(match self.adapter {
            Rpc::Codex => request(
                id,
                "turn/start",
                json!({"threadId":self.session,"input":body}),
            ),
            Rpc::Acp => request(
                id,
                "session/prompt",
                json!({"sessionId":self.session,"prompt":body}),
            ),
        })
    }
    fn follow_up(&mut self, text: String, _: bool) -> io::Result<Value> {
        let active = self
            .active_turn
            .as_ref()
            .filter(|_| self.adapter == Rpc::Codex && self.turn.is_some() && self.steer.is_none())
            .ok_or(error(
                "O Codex ainda não confirmou um turno que aceite mensagens.",
            ))?;
        let id = self.next;
        self.next += 1;
        self.steer = Some((id, active.clone()));
        Ok(request(
            id,
            "turn/steer",
            json!({
                "threadId": self.session,
                "input": [{"type":"text", "text": text}],
                "expectedTurnId": active,
            }),
        ))
    }
    fn child_prompt(&mut self, child: &str, text: String) -> io::Result<Value> {
        let target = self
            .children
            .get(child)
            .filter(|target| self.adapter == Rpc::Codex && target.can_message_codex())
            .ok_or(error(
                "O Codex ainda não confirmou uma conversa que aceite esta mensagem.",
            ))?;
        if self
            .child_messages
            .values()
            .any(|pending| pending.thread == child)
        {
            return Err(error("Aguarde a confirmação da mensagem anterior."));
        }
        let id = self.next;
        self.next += 1;
        self.child_messages.insert(
            id,
            ChildRequest {
                thread: child.to_owned(),
                active_turn: target.active_turn.clone(),
            },
        );
        let input = json!([{"type":"text","text":text}]);
        Ok(if let Some(turn) = &target.active_turn {
            request(
                id,
                "turn/steer",
                json!({"threadId": child, "expectedTurnId": turn, "input": input}),
            )
        } else {
            request(id, "turn/start", json!({"threadId": child, "input": input}))
        })
    }
    fn selected_prompt(&mut self, text: String, skill: Option<&Skill>) -> io::Result<Value> {
        let text = if self.session_acp.is_some() {
            skill.map_or(text.clone(), |command| command.invocation(&text))
        } else {
            text
        };
        let mut request = self.prompt(text)?;
        if self.adapter == Rpc::Codex
            && let Some(skill) = skill
            && let Some(path) = &skill.path
        {
            request["params"]["input"]
                .as_array_mut()
                .unwrap()
                .retain(|v| v["type"] != "skill");
            request["params"]["input"]
                .as_array_mut()
                .unwrap()
                .push(json!({"type":"skill","name":skill.name,"path":path}));
        }
        Ok(request)
    }
    fn model_prompt(
        &mut self,
        text: String,
        skill: Option<&Skill>,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> io::Result<Value> {
        let mut prompt = self.selected_prompt(text, skill)?;
        let base = model.or(self.profile_model.as_deref());
        if self.adapter == Rpc::Codex {
            self.metered_model = base.map(str::to_owned);
            if model.is_some() || self.model_change.applied.is_some() {
                prompt["params"]["model"] =
                    json!(base.ok_or_else(|| error("Modelo inicial indisponível."))?);
            }
            self.model_change.applied = model.map(str::to_owned);
            let reset = self.custom_effort && effort.is_none();
            self.custom_effort = effort.is_some();
            if let Some(level) = effort {
                prompt["params"]["effort"] = json!(level);
            } else if reset {
                let model =
                    base.ok_or_else(|| error("Modelo indisponível para restaurar o esforço."))?;
                if Some(model) == self.profile_model.as_deref()
                    && let Some(level) = &self.profile_effort
                {
                    prompt["params"]["effort"] = json!(level);
                } else {
                    self.model_page.clear();
                    self.model_cursors.clear();
                    self.reset_effort = Some((model.into(), prompt));
                    return Ok(Self::model_list());
                }
            }
            return Ok(prompt);
        }
        // ACP applies effort through an exact model variant offered by this session.
        let requested = if let Some(level) = effort {
            let family = self
                .model_page
                .iter()
                .find(|m| Some(m.id.as_str()) == base)
                .and_then(|m| m.variant.as_ref())
                .map(|(f, _)| f);
            let variant = self
                .model_page
                .iter()
                .find(|m| {
                    m.variant
                        .as_ref()
                        .is_some_and(|(f, l)| Some(f) == family && l == level)
                })
                .ok_or_else(|| error("A CLI não ofereceu este esforço para o modelo da sessão."))?;
            Some(variant.id.as_str())
        } else {
            model
        };
        if self.model_change.applied.as_deref() == requested {
            return Ok(prompt);
        }
        let target = requested
            .or(self.profile_model.as_deref())
            .ok_or_else(|| error("Modelo inicial indisponível."))?;
        let control = if let Some(key) = &self.config_model_key {
            if requested.is_some() && !self.model_page.iter().any(|item| item.id == target) {
                return Err(error(
                    "O modelo escolhido não foi oferecido pela CLI nesta sessão.",
                ));
            }
            self.verify_config_value = Some(target.to_owned());
            json!({"jsonrpc":"2.0","id":"set-model","method":"session/set_config_option","params":{"sessionId":self.session,"configId":key,"value":target}})
        } else {
            json!({"jsonrpc":"2.0","id":"set-model","method":"session/set_model","params":{"sessionId":self.session,"modelId":target}})
        };
        Ok(self.model_change.request(requested, prompt, control))
    }
    fn decide(&mut self, id: Value, choice: String) -> io::Result<Value> {
        let Some(index) = self.pending.iter().position(|(key, _, _)| *key == id) else {
            return Err(error("Pedido de permissão expirado."));
        };
        if !self.pending[index].2.contains(&choice) {
            return Err(error("Decisão inválida."));
        }
        self.pending.remove(index);
        let result = match self.adapter {
            Rpc::Codex => json!({"decision":choice}),
            Rpc::Acp if choice.is_empty() => json!({"outcome":{"outcome":"cancelled"}}),
            Rpc::Acp => json!({"outcome":{"outcome":"selected","optionId":choice}}),
        };
        Ok(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
    fn receive(&mut self, v: Value) -> io::Result<Step> {
        let mut step = Step::new();
        if self.session_acp.is_some() && v["jsonrpc"] != "2.0" {
            return Err(error(
                "Resposta JSON-RPC incompatível. Use o terminal oficial.",
            ));
        }
        let p = &v["params"];
        let result = &v["result"];
        if v["id"] == "clodagy-meter-account" && self.adapter == Rpc::Codex {
            self.codex_meter.account_api = result["account"]["type"] == "apiKey";
            self.codex_meter.subscription = result["account"]["type"] == "chatgpt";
            return Ok(step);
        }
        if v["id"] == "clodagy-meter-billing" && self.adapter == Rpc::Codex {
            self.quote_pending = false;
            let usage = &result["threadUsage"];
            if usage["threadId"] == self.session.as_str() && self.codex_meter.subscription {
                let usd = usage["nativeUsageUsdMicros"]
                    .as_u64()
                    .or_else(|| usage["estimatedUsageUsdMicros"].as_u64());
                let credits = usage["estimatedUsageCreditsMicros"].as_u64();
                if usd.is_some() || credits.is_some() {
                    step.events
                        .push(Event::Meter(super::meter::Update::Quote { usd, credits }));
                }
            }
            return Ok(step);
        }
        if v["method"].is_null() && v["id"] == "set-model" && self.model_change.waiting() {
            let config_matches = self.verify_config_value.take().is_none_or(|value| {
                super::models::acp_model_config(result).is_some_and(|(key, current, _)| {
                    Some(key) == self.config_model_key.as_deref() && current == value
                })
            });
            if v.get("error").is_some() || !result.is_object() || !config_matches {
                step.fail("A CLI recusou a seleção de modelo. Escolha outro modelo para enviar a mensagem.", false);
            } else if let Some(prompt) = self.model_change.confirm() {
                step.frames.push(prompt);
            }
            return Ok(step);
        }
        if (matches!(self.query, Some(Query::Models | Query::Effort))
            || self.reset_effort.is_some())
            && v["id"] == "models"
            && v["method"].is_null()
        {
            if !result["data"].is_array() {
                step.fail(
                    "O Codex não disponibilizou o catálogo de modelos para este perfil.",
                    false,
                );
                return Ok(step);
            }
            for mut model in super::models::list(&result["data"], "model", "displayName") {
                model.current = Some(model.id.as_str()) == self.profile_model.as_deref();
                if !self.model_page.iter().any(|m| m.id == model.id) {
                    self.model_page.push(model);
                }
            }
            if let Some(cursor) = result["nextCursor"].as_str().filter(|s| !s.is_empty()) {
                if self.model_cursors.len() >= 8 || self.model_cursors.iter().any(|c| c == cursor) {
                    step.fail("O catálogo do Codex não concluiu a paginação.", false);
                } else {
                    self.model_cursors.push(cursor.to_owned());
                    step.frames.push(json!({"jsonrpc":"2.0","id":"models","method":"model/list","params":{"limit":100,"cursor":cursor}}));
                }
            } else if let Some((target, mut prompt)) = self.reset_effort.take() {
                let model = self.model_page.iter().find(|m| m.id == target);
                let level = model.and_then(|m| {
                    self.profile_effort
                        .as_ref()
                        .filter(|e| m.efforts.contains(e))
                        .or(m.default_effort.as_ref())
                });
                if let Some(level) = level {
                    prompt["params"]["effort"] = json!(level);
                    step.frames.push(prompt);
                } else {
                    step.fail("A CLI não informou o esforço padrão do modelo.", false);
                }
            } else {
                step.events
                    .push(Event::Models(std::mem::take(&mut self.model_page)));
                step.stop = true;
            }
            return Ok(step);
        }
        if self.adapter == Rpc::Codex
            && self.query == Some(Query::Usage)
            && v["id"] == "usage"
            && v["method"].is_null()
        {
            let result = if v.get("error").is_some() {
                Err("O Codex não conseguiu consultar os limites deste perfil.".into())
            } else {
                Ok(super::usage::codex(result))
            };
            step.events.push(Event::Usage(result));
            step.stop = true;
            return Ok(step);
        }
        if self.adapter == Rpc::Codex && v["id"] == "skills" {
            self.skills.clear();
            if let Some(groups) = result["data"].as_array() {
                for item in groups
                    .iter()
                    .filter(|g| g["cwd"] == self.cwd)
                    .filter_map(|g| g["skills"].as_array())
                    .flatten()
                    .filter(|s| s["enabled"] == true)
                    .take(2048)
                {
                    if let (Some(name), Some(path)) = (item["name"].as_str(), item["path"].as_str())
                    {
                        self.skills.entry(name.into()).or_insert_with(|| Skill {
                            name: name.into(),
                            description: super::activity::short(
                                item["description"].as_str().unwrap_or(""),
                            ),
                            path: Some(path.into()),
                        });
                    }
                }
            }
            step.events
                .push(Event::Skills(self.skills.values().cloned().collect()));
            step.stop = self.query == Some(Query::Skills);
            if v.get("error").is_some() {
                step.events.push(Event::Notice(
                    "O Codex recusou a consulta de skills.".into(),
                ));
            }
            return Ok(step);
        }
        if let Some(method) = v["method"].as_str() {
            if !v["id"].is_null() {
                self.approval(&mut step, &v["id"], method, p);
                return Ok(step);
            }
            if self.session_acp.is_some()
                && self.initialized
                && self.session.is_empty()
                && method == "session/update"
                && p["update"]["sessionUpdate"] == "available_commands_update"
                && p["sessionId"]
                    .as_str()
                    .is_some_and(|id| !id.is_empty() && id.len() <= 512)
            {
                // A loading agent can announce commands before it returns the session.
                // Keep only the latest command list. Never buffer replayed conversation content.
                self.opening_commands = Some(v);
                return Ok(step);
            }
            if self.adapter == Rpc::Codex && method == "serverRequest/resolved" {
                if let Some(index) = self.pending.iter().position(|(id, thread, _)| {
                    p["requestId"] == *id && p["threadId"] == thread.as_str()
                }) {
                    let (id, _, _) = self.pending.remove(index);
                    step.events.push(Event::ApprovalCancelled(id));
                }
                return Ok(step);
            }
            if self.adapter == Rpc::Codex {
                if method == "account/rateLimits/updated" {
                    if self.turn.is_some()
                        && let Some(signal) = super::usage::codex_signal(&p["rateLimits"])
                    {
                        step.events
                            .push(Event::Quota(signal, std::time::Instant::now()));
                    }
                    return Ok(step);
                }
                step.events.extend(
                    self.children
                        .codex(&self.session, method, p)
                        .into_iter()
                        .map(|child| Event::Child(Box::new(child))),
                );
                let launch_dir = Path::new(&self.cwd);
                if method == "thread/started"
                    && let Some(id) = p["thread"]["id"].as_str()
                    && (id == self.session || self.children.get(id).is_some())
                    && let Some(path) = p["thread"]["cwd"].as_str().map(Path::new)
                    && let Some(location) = Location::new(
                        path,
                        if path == launch_dir {
                            Evidence::Session
                        } else {
                            Evidence::Command
                        },
                    )
                {
                    step.events.push(Event::WorkLocation(location));
                }
                if let Some(thread) = p["threadId"].as_str()
                    && (thread == self.session || self.children.get(thread).is_some())
                    && (method == "item/completed"
                        || (method == "item/started" && p["item"]["type"] == "commandExecution"))
                    && p["item"]["status"] != "failed"
                    && p["item"]["status"] != "declined"
                {
                    let cwd = if thread == self.session {
                        self.thread_directory.as_deref().or(Some(launch_dir))
                    } else {
                        self.children
                            .get(thread)
                            .and_then(|child| child.directory.as_deref())
                    };
                    step.events.extend(
                        work_location::codex_item(&p["item"], cwd, launch_dir)
                            .map(Event::WorkLocation),
                    );
                }
                if method == "model/rerouted" && p["threadId"] == self.session {
                    self.metered_model = p["toModel"].as_str().map(str::to_owned);
                }
                if let Some(thread) = p["threadId"].as_str() {
                    let primary = thread == self.session;
                    let child = self.children.name(thread);
                    if primary && method == "thread/tokenUsage/updated" {
                        step.events
                            .push(Event::Meter(super::meter::Codex::context(p)));
                    }
                    if (primary || child.is_some())
                        && let Some(update) = self.codex_meter.observe(
                            method,
                            p,
                            child,
                            (primary && self.openai_provider)
                                .then_some(self.metered_model.as_deref())
                                .flatten(),
                        )
                    {
                        step.events.push(Event::Meter(update));
                    }
                }
            }
            if self.adapter == Rpc::Acp
                && method == "session/update"
                && p["sessionId"] == self.session
            {
                let update = &p["update"];
                if update["sessionUpdate"] == "available_commands_update" {
                    let available =
                        update["availableCommands"]
                            .as_array()
                            .is_some_and(|commands| {
                                commands.iter().any(|command| command["name"] == "compact")
                            });
                    if self.session_acp.is_some() {
                        let list = update["availableCommands"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .take(256)
                            .filter_map(|item| {
                                let name = item["name"].as_str()?;
                                (!name.is_empty()
                                    && name.len() <= 100
                                    && !name.chars().any(|c| c.is_control() || c.is_whitespace()))
                                .then(|| {
                                    Skill::claude(name, item["description"].as_str().unwrap_or(""))
                                })
                            })
                            .collect();
                        step.events.push(Event::Skills(list));
                    }
                    if available != self.compaction_available {
                        self.compaction_available = available;
                        step.events.push(Event::CompactionAvailable(available));
                    }
                }
                step.events.extend(
                    self.acp_meter
                        .observe(self.turn, update)
                        .into_iter()
                        .map(Event::Meter),
                );
            }
            if self.adapter == Rpc::Codex
                && matches!(method, "item/started" | "item/completed")
                && let Some(thread) = p["threadId"].as_str()
                && let Some(name) = self.children.name(thread)
                && self.turn.is_some()
                && p["item"]["type"] != "subAgentActivity"
                && let Some(mut activity) = Activity::codex(&p["item"], method == "item/completed")
            {
                activity.id = format!("{thread}/{}", activity.id);
                activity.detail = super::activity::short(&format!("{name} · {}", activity.detail));
                activity.kind = "Subagente";
                step.events.push(Event::Activity(activity));
            }
            if self.turn.is_none() {
                return Ok(step);
            }
            match (self.adapter, method) {
                (Rpc::Codex, "turn/started") if p["threadId"] == self.session => {
                    self.active_turn = p["turn"]["id"].as_str().map(str::to_owned);
                }
                (Rpc::Codex, "item/agentMessage/delta")
                    if p["threadId"] == self.session
                        && self
                            .active_turn
                            .as_deref()
                            .is_some_and(|id| p["turnId"] == id) =>
                {
                    if let (Some(item), Some(delta)) = (p["itemId"].as_str(), p["delta"].as_str())
                        && !delta.is_empty()
                        && self.blocked_preview.as_deref() != Some(item)
                        && self.preview_item.as_deref().is_none_or(|open| open == item)
                    {
                        self.preview_item.get_or_insert_with(|| item.to_owned());
                        step.events.push(Event::TextPreview(delta.to_owned()));
                    }
                }
                (Rpc::Codex, "item/completed") if p["threadId"] == self.session => {
                    let item = &p["item"];
                    if let Some(activity) = Activity::codex(item, true) {
                        step.events.push(Event::Activity(activity));
                    }
                    if item["type"] == "agentMessage" {
                        let id = item["id"].as_str();
                        let text = item["text"]
                            .as_str()
                            .filter(|_| item["moderation"].is_null())
                            .map(|text| format!("{text}\n\n"));
                        if id.is_some() && self.preview_item.as_deref() == id {
                            self.preview_item = None;
                            step.events.push(Event::TextConfirmed(text));
                        } else if let Some(text) = text {
                            step.events.push(Event::Text(text));
                        }
                        if self.blocked_preview.as_deref() == id {
                            self.blocked_preview = None;
                        }
                    }
                }
                (Rpc::Codex, "item/started") if p["threadId"] == self.session => {
                    let item = &p["item"];
                    if item["type"] == "agentMessage" && !item["moderation"].is_null() {
                        self.blocked_preview = item["id"].as_str().map(str::to_owned);
                    }
                    if item["type"] == "fileChange" {
                        self.file_change = item["id"].as_str().and_then(|id| {
                            let changes = item["changes"].as_array().filter(|v| !v.is_empty())?;
                            let text = serde_json::to_string_pretty(changes).ok()?;
                            (text.len() <= 20000).then(|| (id.to_owned(), text))
                        });
                    }
                    if let Some(activity) = Activity::codex(item, false) {
                        step.events.push(Event::Activity(activity));
                    }
                }
                (Rpc::Codex, "error")
                    if !self.compacting
                        && p["threadId"] == self.session
                        && p["willRetry"] == false =>
                {
                    let e = &p["error"];
                    step.fail(
                        e["message"]
                            .as_str()
                            .unwrap_or("A CLI interrompeu o turno."),
                        quota(&e["codexErrorInfo"]),
                    );
                }
                (Rpc::Codex, "turn/completed") if p["threadId"] == self.session => {
                    let turn = &p["turn"];
                    if self.compacting {
                        if self
                            .active_turn
                            .as_deref()
                            .is_none_or(|id| turn["id"] == id)
                        {
                            let result = if turn["status"] == "completed" {
                                Ok(())
                            } else {
                                Err(super::activity::short(
                                    turn["error"]["message"].as_str().unwrap_or(
                                        "O Codex encerrou a compactação antes de concluí-la.",
                                    ),
                                ))
                            };
                            self.finish_compaction(&mut step, result);
                        }
                        return Ok(step);
                    }
                    if self.preview_item.take().is_some() {
                        step.events.push(Event::TextConfirmed(None));
                    }
                    self.blocked_preview = None;
                    self.turn = None;
                    self.active_turn = None;
                    self.pending.clear();
                    if turn["status"] == "completed" {
                        step.events.push(Event::Done);
                    } else if turn["status"] == "interrupted" {
                        step.events.push(Event::Interrupted);
                    } else {
                        let e = &turn["error"];
                        step.fail(
                            e["message"]
                                .as_str()
                                .unwrap_or("Turno interrompido pela CLI."),
                            quota(&e["codexErrorInfo"]),
                        );
                    }
                }
                (Rpc::Acp, "session/update") if p["sessionId"] == self.session => {
                    let u = &p["update"];
                    match u["sessionUpdate"].as_str() {
                        Some("agent_message_chunk")
                            if !self.compacting
                                && (self.session_acp.is_none() || self.turn.is_some())
                                && u["content"]["type"] == "text" =>
                        {
                            if let Some(t) = u["content"]["text"].as_str() {
                                step.events.push(Event::Text(t.into()));
                            }
                        }
                        Some("tool_call" | "tool_call_update") => {
                            if let Some(a) = Activity::acp(u) {
                                step.events.push(Event::Activity(a));
                            }
                            if u["kind"] == "edit" && u["status"] != "failed" {
                                let cwd = Some(Path::new(&self.cwd));
                                step.events.extend(
                                    u["locations"]
                                        .as_array()
                                        .into_iter()
                                        .flatten()
                                        .take(48)
                                        .filter_map(|entry| {
                                            Location::file(entry["path"].as_str()?, cwd)
                                        })
                                        .map(Event::WorkLocation),
                                );
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            return Ok(step);
        }
        let Some(id) = v["id"].as_u64() else {
            return Ok(step);
        };
        if let Some(child) = self.child_messages.remove(&id) {
            let confirmed_turn = match &child.active_turn {
                Some(turn) => result["turnId"] == turn.as_str(),
                None => result["turn"]["id"].as_str().is_some(),
            };
            let delivered = v.get("error").is_none() && confirmed_turn;
            let result = if delivered {
                Ok(())
            } else {
                let reason = v["error"]["message"]
                    .as_str()
                    .unwrap_or("resposta inesperada");
                Err(format!(
                    "O Codex recusou a mensagem: {}",
                    super::activity::short(reason)
                ))
            };
            step.events.push(Event::ChildMessageResult {
                child: child.thread,
                result,
            });
            return Ok(step);
        }
        if self
            .steer
            .as_ref()
            .is_some_and(|(pending, _)| *pending == id)
        {
            let (_, turn_id) = self.steer.take().unwrap();
            if v.get("error").is_none() && result["turnId"] == turn_id.as_str() {
                step.events.push(Event::FollowUpAccepted);
                step.events.push(Event::FollowUpSettled);
            } else {
                let reason = v["error"]["message"]
                    .as_str()
                    .unwrap_or("o turno deixou de aceitar mensagens");
                step.events.push(Event::FollowUpRejected(format!(
                    "O Codex recusou a mensagem: {}",
                    super::activity::short(reason)
                )));
            }
            return Ok(step);
        }
        if id != 1 && id != 2 && self.turn != Some(id) {
            return Ok(step);
        }
        if self.compacting && self.turn == Some(id) {
            if let Some(e) = v.get("error") {
                let message = e["message"]
                    .as_str()
                    .unwrap_or("A CLI recusou a compactação.");
                self.finish_compaction(&mut step, Err(super::activity::short(message)));
            } else if self.adapter == Rpc::Acp {
                let result = if result["stopReason"] == "end_turn" {
                    Ok(())
                } else {
                    Err("A CLI encerrou a compactação antes de concluí-la.".into())
                };
                self.finish_compaction(&mut step, result);
            }
            return Ok(step);
        }
        if self.session_acp.is_some()
            && ((id == 1 && self.initialized)
                || (id == 2 && (!self.initialized || !self.session.is_empty())))
        {
            return Err(error(
                "Resposta ACP fora de sequência. Use o terminal oficial.",
            ));
        }
        if self.session_acp.is_some()
            && let Some(err) = v.get("error")
            && err["code"] == -32000
        {
            if self.session_acp == Some(SessionAcp::Grok) {
                step.fail("O Grok Build requer autenticação. Execute grok login no terminal e retome a tarefa.", false);
                return Ok(step);
            }
            step.fail("O OpenCode requer autenticação. Abra Terminal e digite /connect, ou execute opencode auth login no seu shell. Depois, retome a tarefa.", false);
            return Ok(step);
        }
        if id == 2
            && self.adapter == Rpc::Codex
            && let Some(resume) = &self.resume
            && (v.get("error").is_some() || result["thread"]["id"] != resume.id)
        {
            self.resume = None;
            step.events.push(Event::ResumeUnavailable);
            step.frames.push(request(
                2,
                "thread/start",
                json!({"cwd":self.cwd,"ephemeral":false}),
            ));
            return Ok(step);
        }
        if self.session_acp.is_some()
            && id == 2
            && self.resume.is_some()
            && (matches!(v["error"]["code"].as_i64(), Some(-32002 | -32601 | -32602))
                // OpenCode 1.19.6 reports an unavailable saved ID as a session-service failure.
                || (self.session_acp == Some(SessionAcp::OpenCode) && v["error"]["code"] == -32603 && v["error"]["data"]["service"] == "session"))
        {
            self.resume = None;
            step.events.push(Event::ResumeUnavailable);
            step.frames.push(request(
                2,
                "session/new",
                json!({"cwd":self.cwd,"mcpServers":[]}),
            ));
            return Ok(step);
        }
        if let Some(e) = v.get("error") {
            step.fail(
                e["message"]
                    .as_str()
                    .unwrap_or("A CLI recusou a solicitação."),
                self.adapter == Rpc::Codex && quota(&e["data"]["codexErrorInfo"]),
            );
        } else if id == 1 {
            if self.adapter == Rpc::Acp && result["protocolVersion"] != 1 {
                return Err(error("Versão ACP incompatível. Use o terminal oficial."));
            }
            if self.session_acp.is_some() {
                if !result["agentCapabilities"].is_object() {
                    return Err(error(
                        "A CLI não anunciou as capacidades ACP. Use o terminal oficial.",
                    ));
                }
                self.initialized = true;
                if matches!(self.query, Some(Query::Skills | Query::Usage)) {
                    step.events.push(if self.query == Some(Query::Skills) {
                        Event::Skills(Vec::new())
                    } else {
                        Event::Usage(Err("A CLI não anunciou limites de conta via ACP.".into()))
                    });
                    step.stop = true;
                    return Ok(step);
                }
                self.load_session = result["agentCapabilities"]["loadSession"] == true;
                if !self.load_session && self.resume.take().is_some() {
                    step.events.push(Event::ResumeUnavailable);
                }
            }
            if self.adapter == Rpc::Codex {
                step.frames
                    .push(json!({"jsonrpc":"2.0","method":"initialized"}));
                if self.query == Some(Query::Models) {
                    step.frames.push(Self::model_list());
                    return Ok(step);
                }
                if self.query == Some(Query::Usage) {
                    step.frames.push(json!({"jsonrpc":"2.0","id":"usage","method":"account/rateLimits/read","params":{"excludeResetCreditDetails":true}}));
                    return Ok(step);
                }
                if self.query == Some(Query::Effort) {
                    step.frames.push(request(
                        2,
                        "thread/start",
                        json!({"cwd":self.cwd,"ephemeral":true}),
                    ));
                    return Ok(step);
                }
                step.frames.push(json!({"jsonrpc":"2.0","id":"skills","method":"skills/list","params":{"cwds":[self.cwd]}}));
                if self.query == Some(Query::Skills) {
                    return Ok(step);
                }
                step.frames.push(json!({"jsonrpc":"2.0","id":"clodagy-meter-account","method":"account/read","params":{"refreshToken":false}}));
                step.frames.push(if let Some(resume) = &self.resume {
                    request(
                        2,
                        "thread/resume",
                        json!({
                            "threadId":resume.id,"cwd":self.cwd,"excludeTurns":true
                        }),
                    )
                } else {
                    request(2, "thread/start", json!({"cwd":self.cwd,"ephemeral":false}))
                });
            } else if let Some(resume) = &self.resume {
                step.frames.push(request(
                    2,
                    "session/load",
                    json!({"cwd":self.cwd, "sessionId":resume.id, "mcpServers":[]}),
                ));
            } else {
                step.frames.push(request(
                    2,
                    "session/new",
                    json!({"cwd":self.cwd,"mcpServers":[]}),
                ));
            }
        } else if id == 2 {
            if self.adapter == Rpc::Acp {
                self.model_page = super::models::acp(result);
                if self.session_acp.is_some()
                    && let Some((key, current, models)) = super::models::acp_model_config(result)
                {
                    self.config_model_key = Some(key.into());
                    self.profile_model = Some(current.into());
                    self.model_page = models;
                }
                if matches!(self.query, Some(Query::Models | Query::Effort)) {
                    step.events
                        .push(Event::Models(std::mem::take(&mut self.model_page)));
                    step.stop = true;
                    return Ok(step);
                }
            }
            self.profile_effort = result["reasoningEffort"].as_str().map(str::to_owned);
            self.openai_provider = result["modelProvider"] == "openai"
                || result["thread"]["modelProvider"] == "openai";
            if self.config_model_key.is_none() {
                self.profile_model = match self.adapter {
                    Rpc::Codex => &result["model"],
                    Rpc::Acp => &result["models"]["currentModelId"],
                }
                .as_str()
                .map(str::to_owned);
            }
            let sid = match self.adapter {
                Rpc::Codex => result["thread"]["id"].as_str(),
                Rpc::Acp if self.session_acp.is_some() && self.resume.is_some() => {
                    let saved = &self.resume.as_ref().unwrap().id;
                    if !result.is_object()
                        || result
                            .get("sessionId")
                            .is_some_and(|id| id != saved.as_str())
                    {
                        return Err(error(
                            "A CLI não confirmou a sessão solicitada. Use o terminal oficial.",
                        ));
                    }
                    Some(saved.as_str())
                }
                Rpc::Acp => result["sessionId"].as_str(),
            };
            self.session = sid
                .filter(|id| !id.is_empty() && id.len() <= 512 && !id.chars().any(char::is_control))
                .ok_or(error("A CLI não abriu uma conversa."))?
                .into();
            if let Some(commands) = self.opening_commands.take()
                && commands["params"]["sessionId"] == self.session
            {
                step.events.extend(self.receive(commands)?.events);
            }
            if self.query == Some(Query::Effort) {
                step.frames.push(Self::model_list());
                return Ok(step);
            }
            let mut first = self
                .first
                .take()
                .ok_or(error("Resposta de abertura repetida."))?;
            if self.adapter == Rpc::Codex {
                let resume = self.resume.take();
                let resumed = resume.is_some();
                if let Some(resume) = resume {
                    first = resume.prompt;
                    self.codex_meter.resumed_thread = Some(self.session.clone());
                }
                step.events.push(Event::Session {
                    id: self.session.clone(),
                    resumed,
                });
                if let Some(location) =
                    result["thread"]["cwd"]
                        .as_str()
                        .map(Path::new)
                        .and_then(|path| {
                            let evidence = if path == Path::new(&self.cwd) {
                                Evidence::Session
                            } else {
                                Evidence::Command
                            };
                            Location::new(path, evidence)
                        })
                {
                    self.thread_directory = Some(location.directory.clone());
                    step.events.push(Event::WorkLocation(location));
                }
            }
            if self.session_acp.is_some() && self.load_session {
                let resume = self.resume.take();
                let resumed = resume.is_some();
                if let Some(resume) = resume {
                    first = resume.prompt;
                }
                step.events.push(Event::Session {
                    id: self.session.clone(),
                    resumed,
                });
            }
            let skill = self.first_skill.take();
            let model = self.first_model.take();
            let effort = self.first_effort.take();
            step.frames.push(self.model_prompt(
                first,
                skill.as_ref(),
                model.as_deref(),
                effort.as_deref(),
            )?);
        } else if self.adapter == Rpc::Acp {
            self.turn = None;
            self.pending.clear();
            match result["stopReason"].as_str() {
                Some("end_turn") => step.events.push(Event::Done),
                Some("cancelled") => step.events.push(Event::Interrupted),
                Some(reason) => step.fail(&format!("A CLI encerrou este turno ({reason})."), false),
                None => return Err(error("Resposta ACP sem motivo de encerramento.")),
            }
        } else if let Some(active) = result["turn"]["id"].as_str() {
            self.active_turn = Some(active.to_owned());
        }
        Ok(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnecting_codex_prefers_the_saved_thread_and_falls_back_before_the_first_prompt() {
        for available in [true, false] {
            let mut e =
                Exchange::new(Rpc::Codex, Path::new("/task"), "histórico salvo".into()).unwrap();
            e.resume = Some(Resume {
                id: "thread-task".into(),
                prompt: "retome a pendência".into(),
            });
            let opening = e.receive(json!({"id":1,"result":{}})).unwrap();
            let resume = opening.frames.last().unwrap();
            assert_eq!(resume["method"], "thread/resume");
            assert_eq!(resume["params"]["threadId"], "thread-task");
            assert_eq!(resume["params"]["excludeTurns"], true);

            let thread = if available {
                "thread-task"
            } else {
                let retry = e
                    .receive(json!({"id":2,"error":{"message":"missing thread"}}))
                    .unwrap();
                assert!(matches!(&retry.events[..], [Event::ResumeUnavailable]));
                assert_eq!(retry.frames.len(), 1);
                assert_eq!(retry.frames[0]["method"], "thread/start");
                assert_eq!(retry.frames[0]["params"]["ephemeral"], false);
                "new-thread"
            };
            let ready = e
                .receive(json!({"id":2,"result":{"thread":{"id":thread}}}))
                .unwrap();
            assert!(
                matches!(&ready.events[..], [Event::Session { id, resumed }] if id == thread && *resumed == available)
            );
            assert_eq!(ready.frames[0]["params"]["threadId"], thread);
            assert_eq!(
                ready.frames[0]["params"]["input"][0]["text"],
                if available {
                    "retome a pendência"
                } else {
                    "histórico salvo"
                }
            );
        }
    }

    fn open(adapter: Rpc) -> Exchange {
        let mut e = Exchange::new(adapter, Path::new("/tmp"), "primeira".into()).unwrap();
        let start = e
            .receive(json!({"id":1,"result":{"protocolVersion":1}}))
            .unwrap();
        assert_eq!(start.frames.last().unwrap()["params"]["cwd"], "/tmp");
        let result = if adapter == Rpc::Codex {
            json!({"thread":{"id":"s"}})
        } else {
            json!({"sessionId":"s"})
        };
        let prompt = e.receive(json!({"id":2,"result":result})).unwrap();
        assert_eq!(prompt.frames.len(), 1);
        assert_eq!(prompt.frames[0]["id"], 3);
        e
    }

    #[test]
    fn codex_context_only_tracks_the_primary_thread_and_can_shrink() {
        let mut exchange = open(Rpc::Codex);
        for (thread, used, size, expected) in [
            ("s", 84_000, Some(200_000), Some(Some((84_000, 200_000)))),
            ("child", 50_000, Some(200_000), None),
            ("s", 16_000, Some(200_000), Some(Some((16_000, 200_000)))),
            ("s", 16_000, None, Some(None)),
        ] {
            let step = exchange
                .receive(json!({"method":"thread/tokenUsage/updated","params":{
                    "threadId":thread,"turnId":"turn", "tokenUsage":{
                        "last":{"totalTokens":used}, "modelContextWindow":size,
                        "total":{"inputTokens":1_000_000,"outputTokens":2000}
                    }
                }}))
                .unwrap();
            let actual = step.events.iter().find_map(|event| match event {
                Event::Meter(super::super::meter::Update::Context(context)) => Some(*context),
                _ => None,
            });
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn codex_compaction_waits_for_its_turn_and_recovers_after_rejection() {
        let mut exchange = open(Rpc::Codex);
        assert!(exchange.compact_context().is_err());
        exchange
            .receive(json!({"method":"turn/completed","params":{
                "threadId":"s", "turn":{"id":"normal","status":"completed"}
            }}))
            .unwrap();
        let rejected = exchange.compact_context().unwrap();
        assert_eq!(rejected["method"], "thread/compact/start");
        assert_eq!(rejected["params"], json!({"threadId":"s"}));
        let declined = exchange
            .receive(json!({"id":rejected["id"],"error":{"message":"Indisponível"}}))
            .unwrap();
        assert!(matches!(
            &declined.events[..],
            [Event::CompactionFinished(Err(_))]
        ));

        let frame = exchange.compact_context().unwrap();
        let ack = exchange
            .receive(json!({"id":frame["id"],"result":{}}))
            .unwrap();
        assert!(ack.events.is_empty());
        exchange
            .receive(json!({"method":"turn/started","params":{
                "threadId":"s", "turn":{"id":"compact"}
            }}))
            .unwrap();
        let stale = exchange
            .receive(json!({"method":"turn/completed","params":{
                "threadId":"s", "turn":{"id":"normal","status":"completed"}
            }}))
            .unwrap();
        assert!(stale.events.is_empty());
        assert!(exchange.prompt("segunda".into()).is_err());
        let completed = exchange
            .receive(json!({"method":"turn/completed","params":{
                "threadId":"s", "turn":{"id":"compact","status":"completed"}
            }}))
            .unwrap();
        assert!(matches!(
            &completed.events[..],
            [Event::CompactionFinished(Ok(()))]
        ));
        assert!(exchange.prompt("segunda".into()).is_ok());
    }

    #[test]
    fn acp_compaction_uses_only_the_advertised_command() {
        let mut exchange = open(Rpc::Acp);
        exchange
            .receive(json!({"id":3,"result":{"stopReason":"end_turn"}}))
            .unwrap();
        assert!(exchange.compact_context().is_err());
        let advertised = exchange
            .receive(json!({"method":"session/update","params":{
                "sessionId":"s","update":{"sessionUpdate":"available_commands_update",
                    "availableCommands":[{"name":"compact"}]}
            }}))
            .unwrap();
        assert!(matches!(
            &advertised.events[..],
            [Event::CompactionAvailable(true)]
        ));
        let frame = exchange.compact_context().unwrap();
        assert_eq!(frame["method"], "session/prompt");
        assert_eq!(frame["params"]["sessionId"], "s");
        assert_eq!(frame["params"]["prompt"][0]["text"], "/compact");
        let completed = exchange
            .receive(json!({"id":frame["id"],"result":{"stopReason":"end_turn"}}))
            .unwrap();
        assert!(matches!(
            &completed.events[..],
            [Event::CompactionFinished(Ok(()))]
        ));
    }

    #[test]
    fn codex_reconciles_live_text_and_discards_unpublished_items() {
        let mut e = open(Rpc::Codex);
        e.receive(json!({"id":3,"result":{"turn":{"id":"turno"}}}))
            .unwrap();
        let delta = |thread: &str, item: &str, text: &str| {
            json!({"method":"item/agentMessage/delta",
            "params":{"threadId":thread,"turnId":"turno","itemId":item,"delta":text}})
        };
        let item = |id: &str, text: &str, moderation: Value| {
            json!({"method":"item/completed",
            "params":{"threadId":"s","turnId":"turno","item":{"type":"agentMessage","id":id,"text":text,"moderation":moderation}}})
        };
        assert!(
            e.receive(delta("outro", "a", "ignorar"))
                .unwrap()
                .events
                .is_empty()
        );
        assert!(
            matches!(&e.receive(delta("s", "a", "Olá")).unwrap().events[..],
            [Event::TextPreview(text)] if text == "Olá")
        );
        assert!(
            matches!(&e.receive(item("a", "Olá, mundo!", Value::Null)).unwrap().events[..],
            [Event::TextConfirmed(Some(text))] if text == "Olá, mundo!\n\n")
        );
        assert!(matches!(
            &e.receive(delta("s", "b", "provisório")).unwrap().events[..],
            [Event::TextPreview(_)]
        ));
        assert!(matches!(
            &e.receive(item("b", "provisório", json!({"mode":"hide"})))
                .unwrap()
                .events[..],
            [Event::TextConfirmed(None)]
        ));
    }
    #[test]
    fn codex_steers_only_its_active_turn_and_handles_rejection_without_stopping() {
        let mut e = open(Rpc::Codex);
        assert!(e.follow_up("cedo".into(), false).is_err());
        e.receive(json!({"id":3,"result":{"turn":{"id":"turno"}}}))
            .unwrap();
        e.receive(
            json!({"method":"turn/started","params":{"threadId":"filho","turn":{"id":"outro"}}}),
        )
        .unwrap();
        let sent = e.follow_up("pergunta".into(), false).unwrap();
        assert_eq!(sent["method"], "turn/steer");
        assert_eq!(sent["params"]["threadId"], "s");
        assert_eq!(sent["params"]["expectedTurnId"], "turno");
        let rejected = e
            .receive(json!({"id":sent["id"],"error":{"code":-32600,"message":"ocupado"}}))
            .unwrap();
        assert!(!rejected.stop);
        assert!(
            matches!(&rejected.events[..], [Event::FollowUpRejected(reason)] if reason.contains("ocupado"))
        );
        let sent = e.follow_up("pergunta".into(), false).unwrap();
        let accepted = e
            .receive(json!({"id":sent["id"],"result":{"turnId":"turno"}}))
            .unwrap();
        assert!(matches!(
            &accepted.events[..],
            [Event::FollowUpAccepted, Event::FollowUpSettled]
        ));
        assert!(e.turn.is_some());
    }

    #[test]
    fn native_child_send_targets_its_thread_without_replacing_the_main_turn() {
        let mut e = open(Rpc::Codex);
        e.receive(json!({"id":3,"result":{"turn":{"id":"turno-principal"}}}))
            .unwrap();
        let notice = |method, params| json!({"method":method,"params":params});
        e.receive(notice(
            "thread/started",
            json!({"thread":{"id":"filho","source":{"subAgent":{
            "thread_spawn":{"parent_thread_id":"s"}}},"status":{"type":"active"}}}),
        ))
        .unwrap();
        assert!(e.child_prompt("filho", "cedo".into()).is_err());
        assert!(e.child_prompt("s", "não é filho".into()).is_err());
        e.receive(notice(
            "turn/started",
            json!({"threadId":"filho","turn":{"id":"turno-filho"}}),
        ))
        .unwrap();
        let steer = e.child_prompt("filho", "Uma pergunta".into()).unwrap();
        assert_eq!(steer["method"], "turn/steer");
        assert_eq!(steer["params"]["threadId"], "filho");
        assert_eq!(steer["params"]["expectedTurnId"], "turno-filho");
        assert!(e.child_prompt("filho", "duplicado".into()).is_err());
        let failed = e
            .receive(json!({"id":steer["id"],"result":{"turnId":"outro"}}))
            .unwrap();
        assert!(
            matches!(&failed.events[..], [Event::ChildMessageResult { child, result: Err(_) }] if child == "filho")
        );
        let steer = e.child_prompt("filho", "Uma pergunta".into()).unwrap();
        let sent = e
            .receive(json!({"id":steer["id"],"result":{"turnId":"turno-filho"}}))
            .unwrap();
        assert!(
            matches!(&sent.events[..], [Event::ChildMessageResult { child, result: Ok(()) }] if child == "filho")
        );
        e.receive(notice(
            "turn/completed",
            json!({"threadId":"filho","turn":{"id":"turno-filho","status":"completed"}}),
        ))
        .unwrap();
        let start = e.child_prompt("filho", "Outra pergunta".into()).unwrap();
        assert_eq!(start["method"], "turn/start");
        assert_eq!(start["params"]["threadId"], "filho");
        assert_eq!(e.active_turn.as_deref(), Some("turno-principal"));
    }
    #[test]
    fn codex_effort_uses_configured_model_and_resets_the_sticky_turn_override() {
        let mut e = Exchange::new(Rpc::Codex, Path::new("/tmp"), "um".into()).unwrap();
        e.query = Some(Query::Effort);
        let init = e.receive(json!({"id":1,"result":{}})).unwrap();
        assert_eq!(init.frames.last().unwrap()["method"], "thread/start");
        let started = json!({"id":2,"result":{"model":"meu","reasoningEffort":null,"thread":{"id":"sessao"}}});
        let listing = e.receive(started.clone()).unwrap();
        assert_eq!(listing.frames[0]["method"], "model/list");
        let page = json!({"id":"models","result":{"data":[{"model":"publico","isDefault":true},
            {"model":"meu","defaultReasoningEffort":"medium","supportedReasoningEfforts":[{"reasoningEffort":"medium"},{"reasoningEffort":"ultra"}]}]}});
        let menu = e.receive(page.clone()).unwrap();
        assert!(
            menu.frames.is_empty()
                && menu.stop
                && matches!(&menu.events[..], [Event::Models(ms)] if !ms[0].current && ms[1].current && ms[1].efforts==["medium","ultra"])
        );

        let mut e = Exchange::new(Rpc::Codex, Path::new("/tmp"), "um".into()).unwrap();
        e.first_effort = Some("ultra".into());
        assert_eq!(
            e.receive(started).unwrap().frames[0]["params"]["effort"],
            "ultra"
        );
        e.receive(json!({"method":"turn/completed","params":{"threadId":"sessao","turn":{"status":"completed"}}})).unwrap();
        let lookup = e.model_prompt("dois".into(), None, None, None).unwrap();
        assert_eq!(lookup["method"], "model/list");
        let reset = e.receive(page).unwrap();
        assert_eq!(reset.frames[0]["params"]["effort"], "medium");
        assert_eq!(reset.frames[0]["params"]["threadId"], "sessao");
    }

    #[test]
    fn agy_selects_only_reported_variants_of_the_base_model() {
        let opened = json!({"id":2,"result":{"sessionId":"s","models":{"currentModelId":"a-high","availableModels":[
            {"modelId":"a-high","name":"A (High)"},{"modelId":"a-low","name":"A (Low)"},{"modelId":"b-max","name":"B (Max)"}]},
            "configOptions":[{"category":"model","type":"select","options":[{"value":"a","name":"A"},{"value":"b","name":"B"}]}]}});
        let mut e = Exchange::new(Rpc::Acp, Path::new("/tmp"), "um".into()).unwrap();
        e.first_effort = Some("low".into());
        let step = e.receive(opened.clone()).unwrap();
        assert_eq!(step.frames[0]["params"]["modelId"], "a-low");
        assert_eq!(e.model_page[0].efforts, ["low", "high"]);
        let sent = e.receive(json!({"id":"set-model","result":{}})).unwrap();
        assert_eq!(sent.frames[0]["method"], "session/prompt");
        e.receive(json!({"id":3,"result":{"stopReason":"end_turn"}}))
            .unwrap();
        assert_eq!(
            e.model_prompt("dois".into(), None, None, None).unwrap()["params"]["modelId"],
            "a-high"
        );
        let mut e = Exchange::new(Rpc::Acp, Path::new("/tmp"), "um".into()).unwrap();
        e.first_effort = Some("max".into());
        assert!(e.receive(opened).is_err());
    }
    #[test]
    fn codex_models_use_visible_wire_names_across_pages_and_preserve_thread_default() {
        let mut ex = Exchange::new(Rpc::Codex, Path::new("/tmp"), String::new()).unwrap();
        ex.query = Some(Query::Models);
        let init = ex.receive(json!({"id":1,"result":{}})).unwrap();
        assert_eq!(
            init.frames
                .iter()
                .map(|v| v["method"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["initialized", "model/list"]
        );
        let page = ex.receive(json!({"id":"models","result":{"data":[{"id":"registry","model":"wire","displayName":"Nome"},{"model":"oculto","hidden":true}],"nextCursor":"abc"}})).unwrap();
        assert_eq!(page.frames[0]["params"]["cursor"], "abc");
        let last = ex
            .receive(json!({"id":"models","result":{"data":[{"model":"dois"}]}}))
            .unwrap();
        assert!(
            last.stop
                && matches!(&last.events[..], [Event::Models(list)] if list.iter().map(|m|m.id.as_str()).collect::<Vec<_>>() == ["wire","dois"])
        );

        let mut ex = Exchange::new(Rpc::Codex, Path::new("/tmp"), "um".into()).unwrap();
        ex.first_model = Some("wire".into());
        let first = ex
            .receive(json!({"id":2,"result":{"model":"personalizado","thread":{"id":"s"}}}))
            .unwrap();
        assert_eq!(first.frames[0]["params"]["model"], "wire");
        ex.receive(json!({"method":"turn/completed","params":{"threadId":"s","turn":{"status":"completed"}}})).unwrap();
        let next = ex.model_prompt("dois".into(), None, None, None).unwrap();
        assert_eq!(next["params"]["threadId"], "s");
        assert_eq!(next["params"]["model"], "personalizado");
    }
    #[test]
    fn acp_inspection_sends_no_prompt_and_model_changes_wait_for_ack() {
        let mut ex = Exchange::new(Rpc::Acp, Path::new("/tmp"), "turno".into()).unwrap();
        let opened = json!({"id":2,"result":{"sessionId":"s","models":{"currentModelId":"inicio","availableModels":[{"modelId":"outro","name":"Outro"}]}}});
        ex.query = Some(Query::Models);
        let catalog = ex.receive(opened.clone()).unwrap();
        assert!(
            catalog.stop
                && catalog.frames.is_empty()
                && matches!(&catalog.events[..],[Event::Models(list)] if list[0].id == "outro")
        );
        ex.query = None;
        ex.first_model = Some("outro".into());
        let selection = ex.receive(opened).unwrap();
        assert_eq!(selection.frames[0]["method"], "session/set_model");
        assert_eq!(selection.frames[0]["params"]["modelId"], "outro");
        let prompt = ex.receive(json!({"id":"set-model","result":{}})).unwrap();
        assert_eq!(prompt.frames[0]["params"]["prompt"][0]["text"], "turno");
        ex.receive(json!({"id":3,"result":{"stopReason":"end_turn"}}))
            .unwrap();
        let reset = ex.model_prompt("nova".into(), None, None, None).unwrap();
        assert_eq!(reset["params"]["modelId"], "inicio");
        let rejected = ex
            .receive(json!({"id":"set-model","error":{"code":-32602}}))
            .unwrap();
        assert!(rejected.stop && rejected.frames.is_empty());
    }
    #[test]
    fn catalog_query_never_creates_a_thread_or_turn() {
        let mut e = Exchange::new(Rpc::Codex, Path::new("/tmp"), String::new()).unwrap();
        e.query = Some(Query::Skills);
        let step = e.receive(json!({"id":1,"result":{}})).unwrap();
        assert_eq!(
            step.frames
                .iter()
                .filter_map(|v| v["method"].as_str())
                .collect::<Vec<_>>(),
            ["initialized", "skills/list"]
        );
        assert!(
            e.receive(json!({"id":"skills","result":{"data":[]}}))
                .unwrap()
                .stop
        );
    }
    #[test]
    fn querying_codex_usage_only_reads_account_limits() {
        let mut e = Exchange::new(Rpc::Codex, Path::new("/tmp"), String::new()).unwrap();
        e.query = Some(Query::Usage);
        let init = e.receive(json!({"id":1,"result":{}})).unwrap();
        let methods: Vec<_> = init
            .frames
            .iter()
            .map(|f| f["method"].as_str().unwrap())
            .collect();
        assert_eq!(methods, ["initialized", "account/rateLimits/read"]);
        let step = e
            .receive(json!({"id":"usage","result":{"rateLimits":{"primary":{"usedPercent":32}}}}))
            .unwrap();
        assert!(step.stop && step.frames.is_empty());
        assert!(
            matches!(&step.events[..], [Event::Usage(Ok(list))] if list.len()==1 && list[0].used==32.)
        );
        let error = e
            .receive(json!({"id":"usage","error":{"code":-32601}}))
            .unwrap();
        assert!(matches!(&error.events[..], [Event::Usage(Err(_))]));
    }

    #[test]
    fn codex_reports_spontaneous_limits_only_during_a_turn_without_sending_frames() {
        let mut exchange = Exchange::new(Rpc::Codex, Path::new("/tmp"), String::new()).unwrap();
        let update = json!({
            "method": "account/rateLimits/updated",
            "params": {"rateLimits": {"limitId": "codex", "primary": {"usedPercent": 96}}}
        });
        assert!(exchange.receive(update.clone()).unwrap().events.is_empty());
        exchange.turn = Some(8);
        let step = exchange.receive(update).unwrap();
        assert!(!step.stop && step.frames.is_empty());
        assert!(matches!(&step.events[..], [Event::Quota(signal, _)]
            if signal.used == Some(96.) && !signal.warning && !signal.exhausted));
    }
    #[test]
    fn selected_skill_is_attached_to_first_turn_with_history() {
        let mut e = Exchange::new(
            Rpc::Codex,
            Path::new("/tmp"),
            "Histórico e mensagem atual".into(),
        )
        .unwrap();
        e.first_skill = Some(Skill {
            name: "teste".into(),
            path: Some("/tmp/teste/SKILL.md".into()),
            description: String::new(),
        });
        let step = e
            .receive(json!({"id":2,"result":{"thread":{"id":"own"}}}))
            .unwrap();
        assert_eq!(
            step.frames[0]["params"]["input"],
            json!([
            {"type":"text","text":"Histórico e mensagem atual"},
            {"type":"skill","name":"teste","path":"/tmp/teste/SKILL.md"}])
        );
    }
    #[test]
    fn codex_skills_are_enabled_scoped_to_cwd_and_sent_as_native_input() {
        let mut e = open(Rpc::Codex);
        e.receive(json!({"id":"skills","result":{"data":[
            {"cwd":"/other","skills":[{"name":"foreign","enabled":true,"path":"/other/SKILL.md"}]},
            {"cwd":"/tmp","skills":[{"name":"local","enabled":true,"path":"/tmp/local/SKILL.md"},
                {"name":"old","enabled":false,"path":"/tmp/old/SKILL.md"}]}]}}))
            .unwrap();
        assert_eq!(e.skills.len(), 1);
        e.receive(json!({"method":"turn/completed","params":{"threadId":"s","turn":{"status":"completed"}}})).unwrap();
        let v = e.prompt("$local verificar".into()).unwrap();
        assert_eq!(
            v["params"]["input"][1],
            json!({"type":"skill","name":"local","path":"/tmp/local/SKILL.md"})
        );
    }
    #[test]
    fn codex_preserves_session_and_requires_an_explicit_permission_choice() {
        let mut e = open(Rpc::Codex);
        let req = json!({"method":"item/commandExecution/requestApproval","id":70,"params":{"threadId":"s","command":"pwd","cwd":"/tmp"}});
        let step = e.receive(req).unwrap();
        assert!(step.frames.is_empty());
        assert!(matches!(&step.events[0], Event::Approval(_)));
        assert_eq!(
            e.decide(json!(70), "decline".into()).unwrap()["result"]["decision"],
            "decline"
        );
        assert!(e.decide(json!(70), "accept".into()).is_err());
        let done=e.receive(json!({"method":"turn/completed","params":{"threadId":"s","turn":{"status":"completed"}}})).unwrap();
        assert!(matches!(done.events[0], Event::Done));
        let next = e.prompt("segunda".into()).unwrap();
        assert_eq!(next["params"]["threadId"], "s");
        assert_eq!(next["id"], 4);
        assert!(e.prompt("duplicada".into()).is_err());
    }
    #[test]
    fn concurrent_decisions_remain_scoped_after_withdrawal() {
        let mut e = open(Rpc::Codex);
        for id in [40, 41] {
            let step=e.receive(json!({"method":"item/commandExecution/requestApproval","id":id,"params":{"threadId":"s","command":"pwd"}})).unwrap();
            assert!(matches!(step.events[0], Event::Approval(_)));
        }
        let resolved = |thread: &str| json!({"method":"serverRequest/resolved","params":{"threadId":thread,"requestId":40}});
        assert!(e.receive(resolved("foreign")).unwrap().events.is_empty());
        assert!(
            matches!(&e.receive(resolved("s")).unwrap().events[0],Event::ApprovalCancelled(id) if id==40)
        );
        assert!(e.decide(json!(40), "accept".into()).is_err());
        assert_eq!(e.decide(json!(41), "decline".into()).unwrap()["id"], 41);
    }
    #[test]
    fn no_routing_or_retries_after_quota_and_no_parsing_user_text_for_limits() {
        let mut e = open(Rpc::Codex);
        let step=e.receive(json!({"method":"item/completed","params":{"threadId":"s","item":{"type":"agentMessage","text":"usageLimitExceeded"}}})).unwrap();
        assert!(matches!(step.events[0], Event::Text(_)));
        let stop=e.receive(json!({"method":"turn/completed","params":{"threadId":"s","turn":{"status":"failed","error":{"message":"Limite","codexErrorInfo":"usageLimitExceeded"}}}})).unwrap();
        assert!(stop.stop && stop.frames.is_empty());
        assert!(matches!(
            stop.events[0],
            Event::Failure { limited: true, .. }
        ));
    }
    #[test]
    fn acp_never_grants_persistent_permissions_and_ignores_hidden_thoughts() {
        let mut e = open(Rpc::Acp);
        let step=e.receive(json!({"method":"session/request_permission","id":"r","params":{"sessionId":"s","toolCall":{"title":"Ler arquivo"},"options":[{"kind":"allow_always","optionId":"always","name":"Sempre"},{"kind":"allow_once","optionId":"once","name":"Uma vez"}]}})).unwrap();
        let Event::Approval(a) = &step.events[0] else {
            panic!()
        };
        assert!(!a.choices.iter().any(|(k, _)| k == "always"));
        assert_eq!(
            e.decide(json!("r"), String::new()).unwrap()["result"]["outcome"]["outcome"],
            "cancelled"
        );
        let hidden=e.receive(json!({"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"privado"}}}})).unwrap();
        assert!(hidden.events.is_empty());
        let rejected = e
            .receive(json!({"method":"fs/read_text_file","id":8,"params":{"sessionId":"s"}}))
            .unwrap();
        assert_eq!(rejected.frames[0]["error"]["code"], -32601);
        let txt=e.receive(json!({"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"resposta"}}}})).unwrap();
        assert!(matches!(&txt.events[0],Event::Text(s) if s=="resposta"));
    }
}

#[cfg(test)]
mod opencode_tests;
