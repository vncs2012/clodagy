use super::{Action, Catalog, Conversation, History, Panel, destination, style};
use crate::{chat::MAX_PROMPT_BYTES, git};
use eframe::egui;
use std::{collections::BTreeSet, path::Path, sync::mpsc, thread};

const MESSAGE_EXCERPT_BYTES: usize = 4096;

#[derive(Default)]
pub(super) struct Form {
    target: String,
    objective: String,
    summary: String,
    memory_read: Option<MemoryRead>,
    decisions: String,
    tests: String,
    messages: BTreeSet<usize>,
    include_skill: bool,
    task_context: Option<String>,
    include_task: bool,
    include_opening: bool,
    diff: Option<Diff>,
    advanced: bool,
    review: Option<String>,
}

enum MemoryRead {
    Loading(mpsc::Receiver<std::io::Result<String>>),
    Ready,
    Local,
    Failed,
}

#[derive(serde::Deserialize)]
struct SavedMessage {
    author: String,
    text: String,
}

fn saved_messages(raw: &str) -> impl Iterator<Item = SavedMessage> + '_ {
    raw.lines()
        .filter_map(|line| serde_json::from_str::<SavedMessage>(line).ok())
        .filter(|msg| summary_message(&msg.author, &msg.text))
}

fn summary_message(author: &str, text: &str) -> bool {
    author != "Clodagy"
        && !text.trim().is_empty()
        && !(author == "Você"
            && ["Contexto revisado enviado para ", "Contexto enviado para "]
                .iter()
                .any(|prefix| text.starts_with(prefix)))
}

fn summary_from_checkpoint(raw: &str, history: &History) -> Option<String> {
    // Checkpoints have no reliable boundary to distinguish the new profile's turns.
    if history.transferred() {
        return None;
    }
    let messages: Vec<_> = saved_messages(raw).collect();
    (!messages.is_empty()).then(|| summarize_history(history, &messages))
}

fn local_summary(history: &History) -> String {
    summarize_history(history, &[])
}

fn summarize_history(history: &History, checkpoint: &[SavedMessage]) -> String {
    let boundary = history.transfer_boundary();
    let start = boundary.map_or(0, |(sequence, _)| {
        sequence.saturating_sub(history.discarded)
    });
    let opening: Vec<_> = if boundary.is_none() && history.discarded > 0 {
        saved_messages(&history.opening).collect()
    } else {
        Vec::new()
    };
    let sources = opening
        .iter()
        .chain(checkpoint)
        .map(|msg| (msg.author.as_str(), msg.text.as_str()))
        .chain(
            history
                .messages
                .iter()
                .skip(start)
                .filter(|msg| !msg.handoff)
                .map(|msg| (msg.author.as_str(), msg.text.as_str())),
        );
    let messages: Vec<_> = sources
        .filter(|(author, text)| summary_message(author, text))
        .collect();
    summarize(&messages, history)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fact {
    Restriction,
    Tests,
    Files,
    Next,
    Pending,
}

impl Fact {
    const ALL: [(Self, &'static str, &[&'static str]); 5] = [
        (
            Self::Restriction,
            "Restrições registradas",
            &[
                "restrição",
                "restrições",
                "restrições registradas",
                "restriction",
                "restrictions",
                "constraint",
                "constraints",
            ],
        ),
        (
            Self::Tests,
            "Testes relatados",
            &[
                "testes",
                "testes executados",
                "testes relatados",
                "evidências de testes",
                "validação",
                "tests",
                "test results",
                "verification",
            ],
        ),
        (
            Self::Files,
            "Arquivos alterados relatados",
            &[
                "arquivos alterados",
                "arquivos modificados",
                "arquivos alterados relatados",
                "changed files",
                "files changed",
                "modified files",
            ],
        ),
        (
            Self::Next,
            "Próximos passos",
            &[
                "próximo passo",
                "próximos passos",
                "proximo passo",
                "proximos passos",
                "next step",
                "next steps",
            ],
        ),
        (
            Self::Pending,
            "Pendências a verificar",
            &[
                "pendência",
                "pendências",
                "pendencia",
                "pendencias",
                "pendências a verificar",
                "a fazer",
                "pending",
                "blocked",
                "blockers",
                "bloqueios",
            ],
        ),
    ];

    fn label(label: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find_map(|(kind, _, labels)| labels.contains(&label).then_some(*kind))
    }

    fn statement(lower: &str, user: bool) -> Option<Self> {
        if ["rodei ", "executei ", "i ran "]
            .iter()
            .any(|cue| lower.starts_with(cue))
            && ["teste", "test", "pytest", "spec"]
                .iter()
                .any(|term| lower.contains(term))
        {
            return Some(Self::Tests);
        }
        if [
            "alterei ",
            "modifiquei ",
            "editei ",
            "i changed ",
            "i modified ",
        ]
        .iter()
        .any(|cue| lower.starts_with(cue))
            && (lower.contains("arquivo") || lower.contains(" file") || lower.contains('/'))
        {
            return Some(Self::Files);
        }
        let cues: &[(Self, &[&str])] = &[
            (
                Self::Next,
                &["próximo passo ", "proximo passo ", "next step "],
            ),
            (
                Self::Pending,
                &[
                    "falta ",
                    "faltam ",
                    "bloqueado ",
                    "bloqueada ",
                    "pendente ",
                    "blocked by ",
                ],
            ),
            (
                Self::Tests,
                &[
                    "testei ",
                    "testes passaram",
                    "testes falharam",
                    "não executei os testes",
                    "não rodei os testes",
                    "tests passed",
                    "tests failed",
                ],
            ),
            (Self::Files, &["atualizei o arquivo "]),
        ];
        if user
            && [
                "não ", "nao ", "sem ", "don’t ", "don't ", "do not ", "without ",
            ]
            .iter()
            .any(|cue| lower.starts_with(cue))
        {
            return Some(Self::Restriction);
        }
        cues.iter().find_map(|(kind, prefixes)| {
            prefixes
                .iter()
                .any(|prefix| lower.starts_with(prefix))
                .then_some(*kind)
        })
    }
}

fn list_text(line: &str) -> Option<&str> {
    let (marker, text) = line.split_once(' ')?;
    let numeric = marker.strip_suffix(['.', ')']).is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    });
    (numeric || matches!(marker, "-" | "*" | "+")).then_some(text.trim_start())
}

fn plain_line(line: &str) -> &str {
    let line = line.trim();
    list_text(line)
        .unwrap_or(line.trim_start_matches('#'))
        .trim()
        .trim_matches(['*', '_', '`'])
        .trim()
}

fn extract_facts(text: &str, user: bool) -> Vec<(Fact, &str)> {
    use pulldown_cmark::{Event, Parser, Tag};
    let mut ignored = Parser::new(text)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(event, Event::Start(Tag::CodeBlock(_) | Tag::BlockQuote(_))).then_some(range)
        })
        .peekable();
    let mut section = None;
    let mut facts = Vec::new();
    let mut offset = 0;
    for raw in text.split_inclusive('\n') {
        let start = offset;
        offset += raw.len();
        while ignored.peek().is_some_and(|range| range.end <= start) {
            ignored.next();
        }
        if ignored.peek().is_some_and(|range| range.start < offset) {
            continue;
        }

        let line = raw.trim();
        let statement = plain_line(line);
        if statement.is_empty() {
            continue;
        }
        let lower = statement.to_lowercase();
        let (label, body) = lower.split_once(':').unwrap_or((&lower, ""));
        if let Some(kind) = Fact::label(plain_line(label)) {
            section = Some(kind);
            if !plain_line(body).is_empty() {
                facts.push((kind, line));
            }
        } else if let Some(kind) = section.filter(|_| list_text(line).is_some()) {
            facts.push((kind, line));
        } else if let Some(kind) = Fact::statement(&lower, user) {
            section = None;
            facts.push((kind, line));
        } else if line.starts_with('#') || list_text(line).is_none() {
            section = None;
        }
    }
    facts
}

fn summary_excerpt(text: &str, limit: usize) -> String {
    crate::chat::excerpt(text, limit - "\n[…]\n".len())
}

fn summarize(messages: &[(&str, &str)], history: &History) -> String {
    let mut sections = Vec::new();
    let mut shown = BTreeSet::new();
    let mut add = |label: &str, text: &str, limit| {
        if !text.trim().is_empty() {
            let excerpt = summary_excerpt(text.trim(), limit);
            shown.extend(excerpt.lines().map(|line| plain_line(line).to_lowercase()));
            sections.push(format!("{label}\n{excerpt}"));
        }
    };
    let approved = history.transfer_boundary().map(|(_, approved)| approved);
    if let Some(approved) = approved {
        let approved = approved
            .strip_prefix("Resumo da retomada\n")
            .unwrap_or(approved);
        let blocks = approved.split("\n\n").filter_map(|part| {
            let part = part.strip_prefix("Resumo da retomada\n").unwrap_or(part);
            part.split_once('\n')
        });
        for (title, headings) in [
            (
                "Objetivo aprovado",
                &[
                    "Objetivo",
                    "Objetivo registrado",
                    "Objetivo aprovado",
                    "Primeiro pedido após a transferência",
                    "Contexto aprovado",
                ][..],
            ),
            (
                "Último pedido aprovado",
                &["Último pedido", "Último pedido aprovado"][..],
            ),
        ] {
            if let Some(text) = headings.iter().find_map(|heading| {
                blocks
                    .clone()
                    .find_map(|(name, text)| (name == *heading).then_some(text))
            }) {
                add(title, text, 600);
            }
        }
        let mut decisions_seen = BTreeSet::new();
        let decisions = blocks
            .filter(|(title, _)| matches!(*title, "Decisões" | "Decisões aprovadas"))
            .flat_map(|(_, text)| text.lines())
            .filter(|line| decisions_seen.insert(plain_line(line).to_lowercase()))
            .collect::<Vec<_>>()
            .join("\n");
        add("Decisões aprovadas", &decisions, 1000);
        if !approved.contains('\n') {
            add("Contexto aprovado", approved, 600);
        }
    }
    let mut requests = messages.iter().filter(|(author, _)| *author == "Você");
    if let Some((_, opening)) = requests.next() {
        let heading = if approved.is_some() {
            "Primeiro pedido após a transferência"
        } else {
            "Objetivo registrado"
        };
        add(heading, opening, 600);
        if let Some((_, latest)) = requests.next_back()
            && latest.trim() != opening.trim()
        {
            add("Último pedido", latest, 600);
        }
    }
    if !history.transferred()
        && let Some(progress) = &history.skill_progress
        && let Some((mode, step)) = progress.last
        && let Some(route) = progress.routes.get(mode)
        && let Some(stage) = route.stages.get(step)
    {
        use crate::team::skill::workflow::Phase;
        let state = match progress.phase(mode, step) {
            Some(Phase::Running) => "iniciada",
            Some(Phase::Done) => "concluída",
            Some(Phase::Blocked) => "bloqueada",
            Some(Phase::Skipped) => "dispensada",
            None => "estado a confirmar",
        };
        add(
            "Última etapa registrada",
            &format!("{} · {} ({state})", route.title, stage.title),
            400,
        );
    }

    let facts: Vec<_> = messages
        .iter()
        .rev()
        .map(|(author, text)| extract_facts(text, *author == "Você"))
        .chain(approved.map(|text| extract_facts(text, false)))
        .collect();
    for (kind, title, _) in Fact::ALL {
        let mut items = Vec::new();
        for facts in &facts {
            let mut found = false;
            for &(_, line) in facts.iter().filter(|(fact, _)| *fact == kind) {
                found = true;
                if shown.insert(plain_line(line).to_lowercase()) {
                    let line = summary_excerpt(list_text(line).unwrap_or(line), 280);
                    items.push(format!("- {line}"));
                    if items.len() == 4 {
                        break;
                    }
                }
            }
            // Handoffs should use the newest report of open work.
            if items.len() == 4 || (found && matches!(kind, Fact::Next | Fact::Pending)) {
                break;
            }
        }
        if !items.is_empty() {
            sections.push(format!("{title}\n{}", items.join("\n")));
        }
    }
    if let Some((_, reply)) = messages.iter().rev().find(|(author, _)| *author != "Você") {
        let reply = reply
            .lines()
            .filter(|line| {
                let lower = plain_line(line).to_lowercase();
                !shown.contains(&lower) && Fact::label(lower.trim_end_matches(':')).is_none()
            })
            .collect::<Vec<_>>()
            .join("\n");
        if !reply.trim().is_empty() {
            sections.push(format!(
                "Último retorno\n{}",
                summary_excerpt(reply.trim(), 1500)
            ));
        }
    }
    sections.join("\n\n")
}

enum Diff {
    Loading(mpsc::Receiver<Result<String, String>>),
    Ready(String),
    Failed(String),
}

fn local_diff(dir: &Path) -> Result<String, String> {
    let mut command = git::command(dir);
    command.args([
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=all",
        "HEAD",
        "--",
        ".",
    ]);
    let (status, bytes) = git::capture(command, MAX_PROMPT_BYTES)?;
    if !status.success() {
        return Err("Não foi possível comparar a pasta da tarefa com o commit atual.".into());
    }
    if bytes.is_empty() {
        return Err("Nenhuma alteração em arquivos rastreados nesta pasta.".into());
    }
    String::from_utf8(bytes).map_err(|_| "O diff contém texto fora do formato UTF-8.".into())
}

impl Diff {
    fn start(dir: &Path, ctx: &egui::Context) -> Self {
        let dir = dir.to_owned();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(local_diff(&dir));
            ctx.request_repaint();
        });
        Self::Loading(rx)
    }

    fn poll(&mut self) {
        let Self::Loading(job) = self else { return };
        *self = match job.try_recv() {
            Ok(Ok(text)) => Self::Ready(text),
            Ok(Err(error)) => Self::Failed(error),
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Self::Failed("Leitura interrompida.".into()),
        };
    }
}

impl Conversation {
    pub(in crate::ui) fn open_transfer(&mut self, target: Option<String>) {
        self.open_transfer_with_objective(target, String::new());
    }

    pub(in crate::ui) fn open_transfer_with_objective(
        &mut self,
        target: Option<String>,
        objective: String,
    ) {
        if !self.busy && self.transfer.is_none() {
            self.review = None;
            self.transfer = Some(Box::new(Form {
                target: target.unwrap_or_default(),
                objective,
                ..Default::default()
            }));
        }
    }
}

impl Form {
    fn seed(&mut self, history: &History, task_context: String) {
        self.task_context = Some(task_context);
        self.include_task = true;
        self.include_skill = history
            .skill_progress
            .as_ref()
            .is_some_and(|p| p.entry.is_some());
        self.include_skill &= !history.transferred();
        self.summary = local_summary(history);
        let boundary = history
            .transfer_boundary()
            .map_or(0, |(sequence, _)| sequence);
        let mut seen = BTreeSet::new();
        let mut decisions = history
            .decision_excerpts()
            .rev()
            .filter(|decision| {
                decision.message >= boundary
                    && !self.summary.contains(&decision.text)
                    && seen.insert(decision.text.to_lowercase())
            })
            .take(12)
            .map(|decision| {
                format!(
                    "- {} (mensagem {}): {}",
                    decision.author,
                    decision.message + 1,
                    decision.text
                )
            })
            .collect::<Vec<_>>();
        decisions.reverse();
        self.decisions = decisions.join("\n");
    }

    fn add_recent(&mut self, history: &History) {
        self.include_opening = history.discarded > 0 && !saved_opening(history).is_empty();
        if history.discarded == 0
            && let Some(i) = history
                .messages
                .iter()
                .position(|m| m.author == "Você" && !m.handoff && !m.text.trim().is_empty())
        {
            self.messages.insert(i);
        }
        self.messages.extend(
            history
                .messages
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, m)| {
                    !m.text.trim().is_empty() && (!m.handoff || m.text.contains("\n\n"))
                })
                .take(5)
                .map(|(i, _)| history.discarded + i),
        );
    }

    fn poll_memory(&mut self, history: &History, ctx: &egui::Context) {
        let Some(MemoryRead::Loading(rx)) = &self.memory_read else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(raw)) => {
                if let Some(summary) = summary_from_checkpoint(&raw, history) {
                    self.summary = summary;
                    self.memory_read = Some(MemoryRead::Ready);
                } else {
                    self.memory_read = Some(MemoryRead::Local);
                }
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(120))
            }
            _ => self.memory_read = Some(MemoryRead::Failed),
        }
    }

    fn notes(&self) -> Vec<String> {
        [
            ("Objetivo", &self.objective),
            ("Decisões", &self.decisions),
            ("Evidências de testes", &self.tests),
        ]
        .into_iter()
        .filter(|(_, text)| !text.trim().is_empty())
        .map(|(title, text)| format!("{title}\n{}", text.trim()))
        .collect()
    }

    fn local_note(&self, profile: &str) -> String {
        let mut note = format!("Contexto enviado para {profile}.");
        let notes = self.notes().join("\n\n");
        if !notes.is_empty() {
            note.push_str("\n\n");
            note.push_str(&crate::chat::excerpt(&notes, 4096));
        }
        note
    }

    fn prompt(&self, history: &History) -> Result<String, &'static str> {
        let mut sections = self.notes();
        if !self.summary.trim().is_empty() {
            sections.insert(0, format!("Resumo da retomada\n{}", self.summary.trim()));
        }
        if self.include_opening {
            let opening = saved_opening(history);
            if !opening.is_empty() {
                sections.push(format!("Início salvo da tarefa\n{opening}"));
            }
        }
        for &index in &self.messages {
            let message = index
                .checked_sub(history.discarded)
                .and_then(|i| history.messages.get(i))
                .ok_or("O histórico mudou. Reabra a transferência.")?;
            sections.push(format!(
                "{}\n{}",
                message.author,
                crate::chat::excerpt(message.text.trim(), MESSAGE_EXCERPT_BYTES)
            ));
        }
        match &self.diff {
            Some(Diff::Ready(text)) => sections.push(format!("Diff local\n{}", text.trim_end())),
            Some(Diff::Loading(_)) => return Err("Lendo o diff local…"),
            Some(Diff::Failed(_)) => return Err("Desmarque o diff ou tente carregá-lo novamente."),
            None => {}
        }
        if self.include_skill
            && let Some(context) = history.skill_progress.as_ref().and_then(|p| p.handoff())
        {
            sections.push(context);
        }
        if self.include_task
            && let Some(task) = &self.task_context
        {
            sections.insert(0, task.clone());
        }
        let prompt = sections.join("\n\n");
        if prompt.is_empty() {
            return Err("Escreva uma orientação ou selecione o que incluir.");
        }
        if prompt.len() > MAX_PROMPT_BYTES {
            return Err("O contexto ultrapassa 64 kB. Reduza a seleção.");
        }
        Ok(prompt)
    }

    fn memory_status(&mut self, ui: &mut egui::Ui) {
        match self.memory_read {
            Some(MemoryRead::Loading(_)) => {
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    ui.weak("Consultando o ai-memory desta tarefa…");
                    if ui.small_button("Usar resumo local").clicked() {
                        self.memory_read = Some(MemoryRead::Local);
                    }
                });
            }
            Some(MemoryRead::Ready) => {
                ui.weak("Origem do resumo · ai-memory");
            }
            Some(MemoryRead::Failed) => {
                ui.weak("Origem do resumo · histórico da tarefa (erro ao ler o ai-memory)");
            }
            _ => {
                ui.weak("Origem do resumo · histórico da tarefa");
            }
        }
    }

    fn fields(&mut self, ui: &mut egui::Ui, history: &History, dir: &Path) {
        ui.strong("Resumo da retomada");
        ui.add_enabled(
            !matches!(self.memory_read, Some(MemoryRead::Loading(_))),
            egui::TextEdit::multiline(&mut self.summary)
                .desired_width(f32::INFINITY)
                .desired_rows(7)
                .hint_text("Objetivo, última etapa e pendências"),
        );
        if !history.messages.is_empty()
            && ui
                .small_button("Incluir início e mensagens recentes")
                .clicked()
        {
            self.add_recent(history);
        }
        ui.checkbox(
            &mut self.include_task,
            "Incluir nome, pasta e referência da tarefa",
        );
        if history.discarded > 0 && !saved_opening(history).is_empty() {
            ui.checkbox(&mut self.include_opening, "Incluir início salvo da tarefa");
        }
        if history
            .skill_progress
            .as_ref()
            .is_some_and(|p| p.entry.is_some())
        {
            ui.checkbox(
                &mut self.include_skill,
                "Incluir instruções para retomar pela skill instalada",
            );
        }
        for (field, hint) in [
            (&mut self.objective, "Objetivo da próxima etapa"),
            (&mut self.tests, "Evidências de testes"),
        ] {
            ui.add(
                egui::TextEdit::multiline(field)
                    .desired_rows(1)
                    .desired_width(f32::INFINITY)
                    .hint_text(hint),
            );
        }
        ui.label("Decisões a levar");
        let decision_rows = if self.decisions.is_empty() { 1 } else { 3 };
        ui.add(
            egui::TextEdit::multiline(&mut self.decisions)
                .desired_rows(decision_rows)
                .desired_width(f32::INFINITY)
                .hint_text("Edite os trechos sugeridos ou escreva uma decisão."),
        );
        let mut include = self.diff.is_some();
        if ui
            .checkbox(&mut include, "Incluir diff local dos arquivos rastreados")
            .changed()
        {
            self.diff = include.then(|| Diff::start(dir, ui.ctx()));
        }
        if let Some(diff) = &mut self.diff {
            diff.poll();
            match diff {
                Diff::Ready(text) => {
                    ui.weak(format!(
                        "{} bytes · Alterações na pasta em relação a HEAD.",
                        text.len()
                    ));
                }
                Diff::Loading(_) => {
                    ui.spinner();
                }
                Diff::Failed(error) => {
                    ui.colored_label(ui.visuals().warn_fg_color, error.as_str());
                }
            }
        }
        if !history.messages.is_empty() {
            ui.separator();
            ui.strong("Complementar com mensagens");
            ui.weak("Você também pode selecionar trechos individuais.");
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            for (i, message) in history.messages.iter().enumerate() {
                if message.text.trim().is_empty() {
                    continue;
                }
                let index = history.discarded + i;
                let mut selected = self.messages.contains(&index);
                let summary = message
                    .text
                    .split_whitespace()
                    .take(16)
                    .collect::<Vec<_>>()
                    .join(" ");
                let label = format!(
                    "{} · {}",
                    message.author,
                    crate::chat::excerpt(&summary, 160).replace('\n', " ")
                );
                if ui.checkbox(&mut selected, label).changed() {
                    if selected {
                        self.messages.insert(index);
                    } else {
                        self.messages.remove(&index);
                    }
                }
            }
        }
    }

    fn overview(&self, ui: &mut egui::Ui, panel: &Panel<'_>, history: &History) {
        if self.include_task {
            ui.weak(format!("Tarefa · {}", panel.name));
            ui.weak(format!("Pasta · {}", panel.dir.display()));
            if let Some(worktree) = panel.worktree {
                ui.weak(format!("Branch · {}", worktree.branch));
            }
            if let Some((_, parent)) = panel.parent {
                ui.weak(format!("Tarefa principal · {parent}"));
            }
        }
        if self.include_skill
            && let Some(progress) = &history.skill_progress
            && progress.handoff().is_some()
        {
            ui.weak("Inclui instruções para retomar pela skill.");
        }
        if !self.objective.trim().is_empty() {
            ui.strong("Orientação");
            ui.label(crate::chat::excerpt(self.objective.trim(), 240));
        }
        if !self.summary.trim().is_empty() {
            ui.strong("Resumo da retomada");
            ui.label(crate::chat::excerpt(self.summary.trim(), 420));
        }
        if !self.decisions.trim().is_empty() {
            ui.weak("Inclui decisões registradas na tarefa.");
        }
    }
}

fn saved_opening(history: &History) -> String {
    history
        .opening
        .lines()
        .take(4)
        .filter_map(|line| {
            let value: serde_json::Value = serde_json::from_str(line).ok()?;
            Some(format!(
                "{}\n{}",
                value["author"].as_str()?,
                value["text"].as_str()?
            ))
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn task_context(panel: &Panel<'_>) -> String {
    let mut text = format!(
        "Continue a tarefa existente a partir do contexto aprovado abaixo. Confira o estado atual da pasta antes de retomar a última pendência.\nTarefa: {}\nPasta: {}",
        panel.name,
        panel.dir.display(),
    );
    if let Some(worktree) = panel.worktree {
        text.push_str(&format!("\nBranch da tarefa: {}", worktree.branch));
    }
    if let Some((_, parent)) = panel.parent {
        text.push_str(&format!("\nTarefa principal: {parent}"));
    }
    text
}

pub(super) fn show(
    ctx: &egui::Context,
    panel: &Panel<'_>,
    history: &History,
    conversation: &mut Conversation,
    catalog: &Catalog,
    action: &mut Option<Action>,
) {
    let Some(form) = &mut conversation.transfer else {
        return;
    };
    if form.task_context.is_none() {
        form.seed(history, task_context(panel));
        form.memory_read = Some(
            match panel
                .memory
                .filter(|memory| memory.binary.is_some() && !history.transferred())
                .zip(history.memory_id())
            {
                Some((memory, key)) => match memory.load(key.to_owned(), history.count()) {
                    Ok(read) => MemoryRead::Loading(read),
                    Err(_) => MemoryRead::Failed,
                },
                None => MemoryRead::Local,
            },
        );
    }
    form.poll_memory(history, ctx);
    let mut close = false;
    let modal = style::modal(ctx, ("chat-switch", panel.id)).show(ctx, |ui| {
        style::dialog_width(ui, 550.);
        style::dialog_title(ui, "Continuar tarefa em outro perfil", style::Icon::Chat);
        let agents = catalog
            .agents
            .iter()
            .filter(|a| destination(a, history))
            .collect::<Vec<_>>();
        if form.target.is_empty()
            && let [only] = agents.as_slice()
        {
            form.target.clone_from(&only.id);
        }
        let reviewing = form.review.is_some();
        let current = agents.iter().find(|a| a.id == form.target);
        ui.horizontal(|ui| {
            let layer = ui.layer_id();
            let label = ui.strong("Destino");
            if reviewing {
                ui.add(
                    egui::Label::new(
                        current.map_or_else(|| "Perfil indisponível".into(), |a| a.caption()),
                    )
                    .truncate(),
                );
            } else if agents.is_empty() {
                ui.weak("Nenhum outro perfil disponível.");
            } else {
                egui::ComboBox::from_id_salt(("transfer-profile", panel.id))
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(
                        current.map_or_else(|| "Escolher perfil".into(), |a| a.caption()),
                    )
                    .show_ui(ui, |ui| {
                        ui.ctx().set_sublayer(layer, ui.layer_id());
                        for agent in &agents {
                            ui.selectable_value(
                                &mut form.target,
                                agent.id.clone(),
                                agent.caption(),
                            );
                        }
                    })
                    .response
                    .labelled_by(label.id);
            }
        });
        if !reviewing {
            form.memory_status(ui);
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt(("transfer-fields", panel.id, form.advanced, reviewing))
            .max_height((ctx.screen_rect().height() - 280.).clamp(90., 420.))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if let Some(text) = &form.review {
                    ui.strong("Texto que será enviado");
                    ui.add(
                        egui::Label::new(egui::RichText::new(text).monospace())
                            .wrap()
                            .selectable(true),
                    );
                } else if form.advanced {
                    form.fields(ui, history, panel.dir);
                } else {
                    form.overview(ui, panel, history);
                }
            });
        let prompt = form
            .review
            .clone()
            .map(Ok)
            .unwrap_or_else(|| form.prompt(history));
        match &prompt {
            Ok(text) => {
                ui.weak(format!(
                    "{} bytes de contexto para o perfil escolhido.",
                    text.len()
                ));
            }
            Err(hint) => {
                ui.weak(*hint);
            }
        }
        let ready = prompt.is_ok()
            && current.is_some()
            && !conversation.busy
            && !matches!(form.memory_read, Some(MemoryRead::Loading(_)));
        let sending = reviewing || !form.advanced;
        if sending && current.is_some() {
            // A profile ID, provider, or config directory does not identify the signed-in account.
            ui.label("A conta de destino não pôde ser verificada. Confirme o compartilhamento do contexto com este perfil.");
        }
        style::dialog_actions(ui, |ui| {
            if style::primary(
                ui,
                if sending {
                    "Compartilhar e continuar"
                } else {
                    "Revisar envio"
                },
                ready,
            )
            .clicked()
                && let Ok(text) = prompt
            {
                if sending {
                    let name = current.map_or_else(|| form.target.clone(), |a| a.caption());
                    *action = Some(Action::TransferChat(
                        panel.id,
                        form.target.clone(),
                        text,
                        form.local_note(&name),
                    ));
                    close = true;
                } else {
                    form.review = Some(text);
                }
            }
            if reviewing && ui.add(style::secondary("Voltar")).clicked() {
                form.review = None;
            }
            if !form.advanced
                && ui.add(style::secondary("Personalizar")).clicked()
            {
                form.advanced = true;
            }
            if ui.add(style::secondary("Cancelar")).clicked() {
                close = true;
            }
        });
    });
    if close || modal.should_close() {
        conversation.transfer = None;
    }
}

#[cfg(test)]
mod tests {
    use super::super::InputSource;
    use super::*;

    #[test]
    fn compact_transfer_waits_for_the_sharing_button_before_sending() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        style::install(&ctx);
        let mut history = History {
            agent: "codex-original".into(),
            ..Default::default()
        };
        history.append("Você".into(), "Verificar importação do cadastro".into());
        let agent = |id: &str| crate::agents::Agent {
            family: "codex".into(),
            profile: Some("Trabalho".into()),
            config_home: None,
            id: id.into(),
            name: "Codex CLI".into(),
            exe: None,
            target: None,
            args: vec![],
            resume: None,
            version: None,
            diagnostic: String::new(),
            ready: true,
            structured: true,
            claude_subagent_text: false,
            claude_streaming_text: false,
        };
        let catalog = Catalog {
            agents: vec![agent("codex-original"), agent("codex-alternativo")],
            ..Default::default()
        };
        let panel = Panel {
            id: 1,
            task_status: crate::ui::task_list::TaskStatus::open(),
            workers: &[],
            ledger: &[],
            parent: None,
            name: "Importação",
            dir: Path::new("/tarefas/importacao"),
            standalone: false,
            previous_dir: None,
            worktree: None,
            project_tasks: &Default::default(),
            review_dir: None,
            pull_request_url: None,
            preview_url: None,
            focus: false,
            memory: None,
        };
        let frame = |conversation: &mut Conversation, action: &mut Option<Action>, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 700.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| show(ctx, &panel, &history, conversation, &catalog, action),
            )
        };
        let mut conversation = Conversation::default();
        conversation.open_transfer(None);
        let mut action = None;
        let _ = frame(&mut conversation, &mut action, vec![]);
        let output = frame(&mut conversation, &mut action, vec![]);
        assert!(action.is_none());
        let form = conversation.transfer.as_ref().unwrap();
        assert_eq!(form.target, "codex-alternativo");
        assert!(!form.advanced);
        assert!(form.review.is_none());
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text),
                _ => None,
            })
            .collect();
        assert!(labels.iter().any(|text| {
            text.galley
                .text()
                .contains("A conta de destino não pôde ser verificada")
        }));
        let pos = labels
            .iter()
            .find(|text| text.galley.text() == "Compartilhar e continuar")
            .map(|text| text.pos + text.galley.size() / 2.)
            .expect("the compact flow offers explicit consent on the initial screen");
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        let _ = frame(
            &mut conversation,
            &mut action,
            vec![egui::Event::PointerMoved(pos), button(true), button(false)],
        );
        assert!(matches!(
            action,
            Some(Action::TransferChat(1, target, text, _))
                if target == "codex-alternativo" && text.contains("Verificar importação do cadastro")
        ));
        assert!(conversation.transfer.is_none());
    }

    #[test]
    fn failed_memory_read_preserves_the_local_summary() {
        let (tx, rx) = mpsc::channel();
        tx.send(Err(std::io::Error::other("indisponível"))).unwrap();
        let mut form = Form {
            memory_read: Some(MemoryRead::Loading(rx)),
            summary: "Último pedido local".into(),
            ..Default::default()
        };
        form.poll_memory(&History::default(), &egui::Context::default());
        assert!(matches!(form.memory_read, Some(MemoryRead::Failed)));
        assert_eq!(form.summary, "Último pedido local");
    }

    #[test]
    fn transfer_sends_only_explicit_choices_and_disables_all_automatic_recovery() {
        let mut history = History {
            native_session: Some("session-secret".into()),
            memory_key: Some("memory-secret".into()),
            ..Default::default()
        };
        history.append("Você".into(), "Não incluir".into());
        history.append("Codex".into(), "Resposta selecionada".into());
        let mut form = Form::default();
        assert!(form.prompt(&history).is_err());
        form.objective = " Conferir cadastro ".into();
        form.decisions = "Manter API".into();
        form.tests = "cargo test".into();
        form.messages.insert(1);
        assert_eq!(
            form.prompt(&history).unwrap(),
            "Objetivo\nConferir cadastro\n\nDecisões\nManter API\n\nEvidências de testes\ncargo test\n\nCodex\nResposta selecionada"
        );
        assert!(
            InputSource::Transfer(String::new())
                .recovery_history(Some(&history))
                .is_none()
        );
        assert_eq!(
            InputSource::Chat
                .recovery_history(Some(&history))
                .unwrap()
                .native_session
                .as_deref(),
            Some("session-secret")
        );
        history.discarded = 2;
        assert!(form.prompt(&history).is_err());
    }

    #[test]
    fn pending_failed_and_oversized_diffs_cannot_bypass_review() {
        let history = History::default();
        let (tx, rx) = mpsc::channel();
        let mut form = Form {
            objective: "Conferir".into(),
            diff: Some(Diff::Loading(rx)),
            ..Default::default()
        };
        assert!(form.prompt(&history).is_err());
        tx.send(Ok("+ local\n".into())).unwrap();
        form.diff.as_mut().unwrap().poll();
        assert_eq!(
            form.prompt(&history).unwrap(),
            "Objetivo\nConferir\n\nDiff local\n+ local"
        );
        form.diff = Some(Diff::Failed("Sem Git".into()));
        assert!(form.prompt(&history).is_err());
        form.diff = Some(Diff::Ready("💡".repeat(MAX_PROMPT_BYTES / 4)));
        assert!(form.prompt(&history).is_err());
        form.diff = None;
        assert_eq!(form.prompt(&history).unwrap(), "Objetivo\nConferir");
    }

    #[test]
    fn seeded_handoff_preserves_the_opening_and_the_latest_exchange() {
        let mut history = History::default();
        history.append("Você".into(), "Objetivo original".into());
        history.append("Origem".into(), "Mensagem antiga fora da seleção".into());
        for i in 0..8 {
            history.append("Origem".into(), format!("Decisão intermediária {i}"));
        }
        history.append("Destino".into(), "Próximo passo confirmado".into());
        let mut form = Form::default();
        form.seed(&history, "Tarefa: cadastro".into());
        assert!(form.messages.is_empty());
        assert!(
            form.prompt(&history)
                .unwrap()
                .contains("Próximo passo confirmado")
        );
        form.summary.clear();
        form.add_recent(&history);
        let selected = form.prompt(&history).unwrap();
        for text in [
            "Tarefa: cadastro",
            "Objetivo original",
            "Próximo passo confirmado",
        ] {
            assert!(selected.contains(text));
        }
        for text in [
            "Mensagem antiga fora da seleção",
            "Cópia já enviada",
            "Contexto enviado.",
        ] {
            assert!(!selected.contains(text));
        }
        form.messages.remove(&0);
        assert!(!form.prompt(&history).unwrap().contains("Objetivo original"));
    }

    #[test]
    fn memory_summary_is_editable_and_excludes_checkpoint_metadata() {
        let history = History {
            skill_progress: Some(
                serde_json::from_value(serde_json::json!({
                    "routes": [{
                        "title": "Validar tarefa ou fila",
                        "stages": [{"title": "Validação independente", "detail": ""}],
                        "references": [],
                        "finish": "",
                        "ordered": true
                    }],
                    "last": [0, 0],
                    "entry": "/skills/seu-bugnaldo/SKILL.md",
                    "reports": [[[0, 0], "Blocked"]]
                }))
                .unwrap(),
            ),
            ..Default::default()
        };
        let raw = concat!(
            "{\"author\":\"Você\",\"text\":\"Validar cadastro\",\"attachments\":[{\"path\":\"arquivo privado\"}]}\n",
            "{\"author\":\"Codex\",\"text\":\"Próximo passo: conferir o ambiente de QA.\"}\n",
            "{\"author\":\"Você\",\"text\":\"Contexto revisado enviado para outro perfil.\"}\n",
        );
        let summary = summary_from_checkpoint(raw, &history).unwrap();
        assert!(summary.contains("Validar cadastro"));
        assert!(summary.contains("Validação independente (bloqueada)"));
        assert!(summary.contains("Próximos passos\n- Próximo passo: conferir o ambiente de QA."));
        assert!(!summary.contains("arquivo privado"));
        assert!(!summary.contains("Contexto revisado enviado"));
        let form = Form {
            summary: "Pendência revisada: validar ambiente B.".into(),
            ..Default::default()
        };
        assert_eq!(
            form.prompt(&history).unwrap(),
            "Resumo da retomada\nPendência revisada: validar ambiente B."
        );
    }

    #[test]
    fn transfer_offers_intermediate_decisions_after_rotation_and_reopen() {
        let mut history = History {
            caption: "Claude Code".into(),
            ..Default::default()
        };
        for _ in 0..6 {
            history.append("Você".into(), "Início da conversa".into());
        }
        history.append_reply("Decisão: manter o contrato LEGADO-17.".into(), None, None);
        for _ in 0..170 {
            history.append("Você".into(), "Andamento comum".into());
        }
        history.append("Codex".into(), "Decidimos usar o esquema NOVO-43.".into());
        for _ in 0..6 {
            history.append("Codex".into(), "Atualização intermediária".into());
        }
        history.append(
            "Codex".into(),
            "Decisão: preservar o resultado RECENTE-8.".into(),
        );
        assert!(
            !history
                .messages
                .iter()
                .any(|m| m.text.contains("LEGADO-17"))
        );
        let saved = serde_json::to_string(&history).unwrap();
        let history: History = serde_json::from_str(&saved).unwrap();
        let mut form = Form::default();
        form.seed(&history, "Tarefa".into());
        for marker in ["LEGADO-17", "NOVO-43"] {
            assert!(form.decisions.contains(marker));
        }
        assert!(form.decisions.contains("Claude Code (mensagem 7)"));
        assert!(!form.decisions.contains("Andamento comum"));
        assert!(!form.decisions.contains("RECENTE-8"));
        let reviewed = form.prompt(&history).unwrap();
        assert!(reviewed.find("LEGADO-17").unwrap() < reviewed.find("NOVO-43").unwrap());
        assert_eq!(reviewed.matches("RECENTE-8").count(), 1);

        form.decisions.clear();
        let reviewed = form.prompt(&history).unwrap();
        assert!(!reviewed.contains("LEGADO-17") && !reviewed.contains("NOVO-43"));
        assert!(reviewed.contains("RECENTE-8"));
    }

    #[test]
    fn summary_keeps_observed_work_from_intermediate_messages() {
        let mut history = History::default();
        history.append("Você".into(), "Corrija o cadastro.".into());
        history.append("Você".into(), "Não altere a API pública.".into());
        history.append(
            "Codex".into(),
            concat!(
                "Decisão: preservar o formato de cadastro.\n",
                "## Testes executados\n\n",
                "- cargo test --lib falhou no cadastro.\n",
                "## Arquivos alterados\n",
                "- src/cadastro.rs\n",
                "Pendência: conferir o ambiente antigo.\n",
                "```text\nTeste: exemplo do manual.\n```\n"
            )
            .into(),
        );
        history.append(
            "Codex".into(),
            "Testes: cargo test --lib passou.\nPróximo passo: validar o cadastro.".into(),
        );
        history.append("Codex".into(), "Pendência: aguardar liberação.".into());
        history.append("Você".into(), "Continue.".into());
        let mut form = Form::default();
        form.seed(&history, "Tarefa: cadastro".into());
        let prompt = form.prompt(&history).unwrap();
        for text in [
            "Corrija o cadastro.",
            "Continue.",
            "Não altere a API pública.",
            "preservar o formato de cadastro",
            "cargo test --lib falhou",
            "cargo test --lib passou",
            "src/cadastro.rs",
            "validar o cadastro",
            "aguardar liberação",
        ] {
            assert_eq!(prompt.matches(text).count(), 1, "{prompt}");
        }
        assert!(!prompt.contains("ambiente antigo"));
        assert!(!prompt.contains("exemplo do manual"));
    }

    #[test]
    fn restricted_summary_uses_approved_context_and_subsequent_turns() {
        let mut history = History::default();
        history.append("Você".into(), "Objetivo privado.".into());
        history.append("Codex".into(), "Decisão: restrição privada.".into());
        history.record_transfer(
            concat!(
                "Tarefa: cadastro\n\nResumo da retomada\n",
                "Objetivo registrado\nObjetivo aprovado de cadastro.\n\n",
                "Testes relatados\n- cargo test passou antes da transferência.\n\n",
                "Decisões\n- Preservar a API."
            )
            .into(),
            "Contexto enviado para novo perfil.\n\nNota excluída.".into(),
            None,
        );
        history.append("Você".into(), "Conferir o cadastro aprovado.".into());
        history.append("Codex".into(), "Falta repetir os testes.".into());
        let mut form = Form::default();
        form.seed(&history, "Tarefa: cadastro".into());
        let summary = form.prompt(&history).unwrap();
        for text in [
            "Objetivo aprovado de cadastro.",
            "Preservar a API.",
            "Conferir o cadastro aprovado.",
            "cargo test passou antes da transferência",
            "Falta repetir os testes.",
        ] {
            assert_eq!(summary.matches(text).count(), 1, "{summary}");
        }
        for text in ["Objetivo privado", "restrição privada", "Nota excluída"] {
            assert!(!summary.contains(text));
        }
        assert_eq!(summary.matches("Resumo da retomada").count(), 1);
        assert!(summary_from_checkpoint(&history.context(), &history).is_none());
    }

    #[test]
    fn summary_bounds_unicode_excerpts_and_deduplicates_history_and_checkpoint() {
        let mut history = History::default();
        history.append("Você".into(), "Atualizar cadastro".into());
        history.append("Codex".into(), "Testes: cargo test passou.".into());
        history.append("Codex".into(), "Testes: cargo test passou.".into());
        history.append("Codex".into(), format!("Pendência: {}.", "💡".repeat(5000)));
        let summary = summary_from_checkpoint(&history.context(), &history).unwrap();
        assert!(summary.len() < 2000, "{}", summary.len());
        assert_eq!(summary.matches("cargo test passou").count(), 1);
        assert!(summary.contains("Atualizar cadastro"));
    }

    #[test]
    fn restarting_the_destination_stays_within_the_approved_handoff() {
        let mut history = History::default();
        history.append("Você".into(), "Texto anterior e desmarcado".into());
        history.append("Origem".into(), "Conferência incompleta".into());
        history.record_transfer(
            "Contexto aprovado para o novo agente".into(),
            "Transferência registrada.".into(),
            None,
        );
        history.append("Você".into(), "Verificar o teste de cadastro".into());
        history.append("Destino".into(), "Falta repetir a suíte".into());
        let saved = serde_json::to_string(&history).unwrap();
        let loaded: History = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded.messages[0].text, "Texto anterior e desmarcado");
        assert_eq!(loaded.messages[2].text, "Transferência registrada.");
        let recovered = loaded.transferred_recovery("Continue", None).unwrap();
        for text in [
            "Contexto aprovado para o novo agente",
            "Verificar o teste de cadastro",
            "Falta repetir a suíte",
            "Continue",
        ] {
            assert!(recovered.contains(text));
        }
        assert!(!recovered.contains("Texto anterior e desmarcado"));
        assert!(!recovered.contains("Conferência incompleta"));
        assert!(recovered.len() <= MAX_PROMPT_BYTES);
    }
}
