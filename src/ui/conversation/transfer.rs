use super::{Action, Catalog, Conversation, History, Panel, destination, style};
use crate::{chat::MAX_PROMPT_BYTES, git};
use eframe::egui;
use std::{collections::BTreeSet, path::Path, sync::mpsc, thread};

const MESSAGE_EXCERPT_BYTES: usize = 4096;

#[derive(Default)]
pub(super) struct Form {
    target: String,
    objective: String,
    decisions: String,
    tests: String,
    messages: BTreeSet<usize>,
    include_skill: bool,
    task_context: Option<String>,
    include_task: bool,
    include_opening: bool,
    diff: Option<Diff>,
    review: Option<String>,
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
        let opening = self.include_opening.then(|| saved_opening(history));
        let excerpts = self
            .messages
            .iter()
            .filter_map(|&i| history.messages.get(i.checked_sub(history.discarded)?))
            .map(|message| crate::chat::excerpt(message.text.trim(), MESSAGE_EXCERPT_BYTES))
            .chain(opening)
            .collect::<Vec<_>>();
        let mut seen = BTreeSet::new();
        let mut decisions = history
            .decision_excerpts()
            .rev()
            .filter(|decision| {
                !excerpts.iter().any(|text| text.contains(&decision.text))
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
        let mut note = format!("Contexto revisado enviado para {profile}.");
        let notes = self.notes().join("\n\n");
        if !notes.is_empty() {
            note.push_str("\n\n");
            note.push_str(&crate::chat::excerpt(&notes, 4096));
        }
        note
    }

    fn prompt(&self, history: &History) -> Result<String, &'static str> {
        let mut sections = self.notes();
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

    fn fields(&mut self, ui: &mut egui::Ui, history: &History, dir: &Path) {
        ui.strong("Contexto da continuidade");
        ui.weak("O contexto inicial traz o objetivo, as mensagens recentes e trechos de decisões encontrados na conversa.");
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
                "Incluir a skill instalada e a última etapa informada",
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
            ui.strong("Mensagens da conversa");
            ui.weak("Mensagens extensas aparecem em trechos na revisão do envio.");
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
    }
    let mut close = false;
    let modal = style::modal(ctx, ("chat-switch", panel.id)).show(ctx, |ui| {
        style::dialog_width(ui, 550.);
        style::dialog_title(ui, "Transferir contexto", style::Icon::Chat);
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
        let folder = panel.dir.display().to_string();
        ui.add(
            egui::Label::new(
                egui::RichText::new(format!("Acesso à mesma pasta · {folder}"))
                    .small()
                    .weak(),
            )
            .truncate(),
        )
        .on_hover_text(folder);
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt(("transfer-fields", panel.id, reviewing))
            .max_height((ctx.screen_rect().height() - 258.).clamp(110., 460.))
            .auto_shrink([false, reviewing])
            .show(ui, |ui| {
                if let Some(text) = &form.review {
                    ui.strong("Texto que será enviado");
                    ui.add(
                        egui::Label::new(egui::RichText::new(text).monospace())
                            .wrap()
                            .selectable(true),
                    );
                } else {
                    form.fields(ui, history, panel.dir);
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
                    "{} bytes · Sem anexos ou ai-memory neste envio.",
                    text.len()
                ));
            }
            Err(hint) => {
                ui.weak(*hint);
            }
        }
        let ready =
            prompt.is_ok() && agents.iter().any(|a| a.id == form.target) && !conversation.busy;
        style::dialog_actions(ui, |ui| {
            if style::primary(
                ui,
                if reviewing {
                    "Enviar e trocar"
                } else {
                    "Revisar envio"
                },
                ready,
            )
            .clicked()
                && let Ok(text) = prompt
            {
                if reviewing {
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
        history.record_transfer("Cópia já enviada".into(), "Contexto enviado.".into(), None);
        history.append("Destino".into(), "Próximo passo confirmado".into());
        let mut form = Form::default();
        form.seed(&history, "Tarefa: cadastro".into());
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
