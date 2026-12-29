use super::{Adapter, App, Conversation, InputSource, Panel};
use crate::{
    agents::Agent,
    team::Run,
    workspace::{Project, QueueTarget, QueuedMessage},
};
use eframe::egui;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::mpsc::{Receiver, TryRecvError},
};

pub(in crate::ui) enum QueueAction {
    Add(String),
    Edit(usize, String),
    Move(usize, bool),
    Remove(usize),
    Restore(usize),
    Rebind(usize),
    Arm,
    Pause,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Paused,
    Waiting,
    Ready,
}

#[derive(PartialEq, Eq)]
enum Check {
    Store,
    Arm,
    Dispatch,
}

#[derive(Default)]
pub(super) struct Runtime {
    mode: Mode,
    saving: Option<Receiver<Result<(), String>>>,
    sending: bool,
    issue: Option<String>,
    expanded: bool,
    editor: Option<Editor>,
}

struct Editor {
    index: Option<usize>,
    text: String,
}

impl Runtime {
    pub(super) fn pending(&self) -> bool {
        self.mode != Mode::Paused || self.saving.is_some() || self.sending || self.editor.is_some()
    }

    fn arm(&mut self, busy: bool) {
        self.mode = if busy { Mode::Waiting } else { Mode::Ready };
        self.issue = None;
    }

    pub(super) fn pause(&mut self, reason: Option<&str>) {
        if self.mode != Mode::Paused {
            self.issue = reason.map(str::to_owned);
        }
        self.mode = Mode::Paused;
    }

    pub(super) fn interrupted(&mut self) {
        self.pause(Some("A fila foi pausada porque um turno foi interrompido."));
        self.sending = false;
    }

    pub(super) fn disconnect(&mut self) {
        self.pause(Some("A fila foi pausada porque a conexão foi encerrada."));
        self.sending = false;
    }

    pub(super) fn completed(&mut self, messages: &mut Vec<QueuedMessage>) {
        if std::mem::take(&mut self.sending)
            && messages.first().is_some_and(|message| message.unconfirmed)
        {
            messages.remove(0);
        }
        if messages.is_empty() {
            self.pause(None);
        } else if self.mode == Mode::Waiting {
            self.mode = Mode::Ready;
        }
    }

    pub(super) fn discard_reservation(&mut self, messages: &mut [QueuedMessage]) -> bool {
        if self.saving.take().is_some()
            && let Some(message) = messages.first_mut()
        {
            message.unconfirmed = false;
            return true;
        }
        false
    }

    fn editable(&self, index: usize) -> bool {
        self.mode == Mode::Paused && self.saving.is_none() && !(self.sending && index == 0)
    }
}

fn validate_text(text: String) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        Err("Escreva a mensagem antes de guardar.".into())
    } else if text.len() > crate::chat::MAX_PROMPT_BYTES {
        Err("A mensagem excede 64 kB.".into())
    } else {
        Ok(text.to_owned())
    }
}

pub(in crate::ui) fn profile_identity(agent: &Agent) -> u64 {
    // Detect changes to a launcher or its settings without storing launch arguments.
    let mut hash = DefaultHasher::new();
    agent.family.hash(&mut hash);
    agent.profile.hash(&mut hash);
    agent.exe.hash(&mut hash);
    agent.target.hash(&mut hash);
    agent.args.hash(&mut hash);
    agent
        .config_home
        .as_ref()
        .map(|home| (home.variable(), home.path()))
        .hash(&mut hash);
    hash.finish()
}

fn reserved_for_team(project: &Project, id: u64) -> bool {
    let in_round = |run: &Run| {
        if !run.active() {
            return false;
        }
        let mut id = id;
        // Stop on malformed parent links in an older workspace.
        for _ in 0..project.sessions.len() {
            if run.parent == id || run.steps.iter().any(|step| step.task == Some(id)) {
                return true;
            }
            let Some(parent) = project.sessions.get(&id).and_then(|meta| meta.parent_task) else {
                break;
            };
            id = parent;
        }
        false
    };
    project.team_run.as_ref().is_some_and(in_round)
        || project.sessions.values().any(|meta| {
            meta.team_chat
                .as_ref()
                .and_then(|room| room.run.as_ref())
                .is_some_and(in_round)
        })
}

impl App {
    fn queue_target(&self, project: usize, id: u64, check: Check) -> Result<QueueTarget, String> {
        let project = self
            .state
            .projects
            .get(project)
            .ok_or("Projeto indisponível.")?;
        let meta = project.sessions.get(&id).ok_or("Tarefa indisponível.")?;
        let history = meta.chat.as_ref().ok_or("Conversa indisponível.")?;
        if meta.team_chat.is_some() {
            return Err("A fila está disponível em conversas individuais.".into());
        }
        let folder = super::super::claude_trust::Folder::resolve(meta.directory(&project.dir))
            .map_err(|error| format!("Pasta de trabalho indisponível ({error})."))?;
        let profile = self
            .catalog
            .agents
            .iter()
            .find(|agent| agent.id == history.agent);
        let profile_identity = profile.map(profile_identity);
        if check != Check::Store {
            if reserved_for_team(project, id) {
                return Err("A tarefa faz parte de uma rodada de equipe em andamento.".into());
            }
            if self.remote.is_some() || self.scan.is_some() {
                return Err("A execução local do perfil está indisponível.".into());
            }
            let chat = self.chats.get(&id).ok_or("Conversa indisponível.")?;
            if chat.compacting() || !chat.approvals.is_empty() {
                return Err("Resolva a operação pendente antes de iniciar a fila.".into());
            }
            if check == Check::Dispatch && chat.directory_in_use() {
                return Err("A conversa ainda tem uma execução em andamento.".into());
            }
            if chat.connected() && chat.connection_folder.as_ref() != Some(&folder) {
                return Err("A conexão usa outra pasta. Retome a conversa na pasta atual.".into());
            }
            if chat.connected() && chat.connection_profile != profile_identity {
                return Err(
                    "O perfil da conexão mudou. Retome a conversa com as configurações atuais."
                        .into(),
                );
            }
            if meta.runs(id).any(|(run, _)| {
                self.sessions
                    .get(&run)
                    .is_some_and(|session| session.status().running())
            }) || meta
                .persistent
                .values()
                .any(|key| self.persistence.pid(key).is_some())
            {
                return Err("A tarefa está em execução no terminal.".into());
            }
            let adapter = profile
                .and_then(Adapter::for_agent)
                .ok_or("O perfil está indisponível para conversa.")?;
            if adapter == Adapter::Claude && !self.claude_trusted.contains(&folder) {
                return Err(format!(
                    "{} Envie uma mensagem pela conversa para poder autorizar a pasta.",
                    super::super::claude_trust::REQUIRED,
                ));
            }
        }
        Ok(QueueTarget {
            agent: history.agent.clone(),
            project: project.dir.clone(),
            directory: folder.path().to_owned(),
            folder_identity: folder.confirmation(id, &history.agent),
            profile_identity,
        })
    }

    pub(in crate::ui) fn change_message_queue(
        &mut self,
        id: u64,
        action: QueueAction,
    ) -> Result<(), String> {
        let project = self.state.current;
        let Some(meta) = self
            .state
            .projects
            .get(project)
            .and_then(|p| p.sessions.get(&id))
        else {
            return Err("Tarefa indisponível.".into());
        };
        if meta.chat.is_none() || meta.team_chat.is_some() {
            return Err("A fila está disponível em conversas individuais.".into());
        }
        if matches!(action, QueueAction::Arm) {
            let message = meta.message_queue.first().ok_or("A fila está vazia.")?;
            let chat = self.chats.get(&id).ok_or("Conversa indisponível.")?;
            if message.unconfirmed || chat.queue.saving.is_some() || chat.queue.sending {
                return Err(
                    "Confira a mensagem com envio pendente antes de iniciar a fila.".into(),
                );
            }
            let target = self.queue_target(project, id, Check::Arm)?;
            if let Err(reason) = match_target(&message.target, &target) {
                self.chats.get_mut(&id).unwrap().queue.issue = Some(reason.clone());
                return Err(reason);
            }
            let chat = self.chats.get_mut(&id).unwrap();
            chat.queue.arm(chat.busy);
            chat.queue.editor = None;
            return Ok(());
        }
        let target = matches!(action, QueueAction::Add(_) | QueueAction::Rebind(_))
            .then(|| self.queue_target(project, id, Check::Store))
            .transpose()?;
        let chat = self.chats.entry(id).or_default();
        if matches!(action, QueueAction::Pause) {
            chat.queue.pause(None);
            return Ok(());
        }

        let messages = &mut self.state.projects[project]
            .sessions
            .get_mut(&id)
            .unwrap()
            .message_queue;
        if let QueueAction::Add(text) = action {
            if chat.queue.mode != Mode::Paused || chat.queue.saving.is_some() {
                return Err("Pause a fila para guardar outra mensagem.".into());
            }
            messages.push(QueuedMessage {
                text: validate_text(text)?,
                target: target.unwrap(),
                unconfirmed: false,
            });
        } else {
            let index = match action {
                QueueAction::Edit(index, _)
                | QueueAction::Remove(index)
                | QueueAction::Restore(index)
                | QueueAction::Rebind(index)
                | QueueAction::Move(index, _) => index,
                QueueAction::Add(_) | QueueAction::Arm | QueueAction::Pause => unreachable!(),
            };
            if !chat.queue.editable(index) {
                return Err("Pause a fila e aguarde o envio em andamento.".into());
            }
            let message = messages.get_mut(index).ok_or("Mensagem indisponível.")?;
            match action {
                QueueAction::Restore(_) => message.unconfirmed = false,
                QueueAction::Remove(_) => {
                    messages.remove(index);
                }
                _ if message.unconfirmed => {
                    return Err("Confira o envio anterior antes de alterar a mensagem.".into());
                }
                QueueAction::Edit(_, text) => message.text = validate_text(text)?,
                QueueAction::Rebind(_) => message.target = target.unwrap(),
                QueueAction::Move(_, down) => {
                    let other = if down {
                        index.checked_add(1)
                    } else {
                        index.checked_sub(1)
                    };
                    if let Some(other) = other.filter(|&other| other < messages.len()) {
                        if !chat.queue.editable(other) || messages[other].unconfirmed {
                            return Err("A mensagem ao lado está com o envio pendente.".into());
                        }
                        messages.swap(index, other);
                    }
                }
                _ => unreachable!(),
            }
        }
        chat.queue.editor = None;
        chat.queue.issue = None;
        self.dirty = true;
        Ok(())
    }

    pub(in crate::ui) fn process_message_queues(&mut self, ctx: &egui::Context) {
        if !self
            .chats
            .values()
            .any(|chat| chat.queue.mode == Mode::Ready || chat.queue.saving.is_some())
        {
            return;
        }
        let ready: Vec<_> = self
            .state
            .projects
            .iter()
            .enumerate()
            .flat_map(|(project, p)| p.sessions.keys().map(move |&id| (project, id)))
            .filter(|&(_, id)| {
                self.chats.get(&id).is_some_and(|chat| {
                    chat.queue.mode == Mode::Ready || chat.queue.saving.is_some()
                })
            })
            .collect();
        for (project, id) in ready {
            self.advance_message_queue(project, id, ctx);
        }
    }

    fn advance_message_queue(&mut self, project: usize, id: u64, ctx: &egui::Context) {
        let queue = &self.chats[&id].queue;
        if queue.mode == Mode::Paused {
            self.cancel_queue_save(project, id, None);
            return;
        }
        if self.quit || self.dialog.is_some() || ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        let messages = &self.state.projects[project].sessions[&id].message_queue;
        let Some(message) = messages.first() else {
            self.cancel_queue_save(project, id, None);
            return;
        };
        if message.unconfirmed != queue.saving.is_some() || queue.sending {
            self.cancel_queue_save(
                project,
                id,
                Some("Confira a mensagem com envio pendente.".into()),
            );
            return;
        }

        if let Some(receipt) = &queue.saving {
            match receipt.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.cancel_queue_save(
                        project,
                        id,
                        Some("O salvamento da fila não foi confirmado.".into()),
                    );
                    return;
                }
                Ok(Err(reason)) => {
                    self.cancel_queue_save(
                        project,
                        id,
                        Some(format!("Falha ao salvar a fila: {reason}")),
                    );
                    return;
                }
                Ok(Ok(())) => {}
            }
        }
        let target = self
            .queue_target(project, id, Check::Dispatch)
            .and_then(|target| {
                match_target(&message.target, &target)?;
                Ok(target)
            });
        let target = match target {
            Ok(target) => target,
            Err(reason) => {
                self.cancel_queue_save(project, id, Some(reason));
                return;
            }
        };
        if queue.saving.is_some() {
            let text = message.text.clone();
            self.chats.get_mut(&id).unwrap().queue.saving = None;
            let result = self.send_message_in(
                project,
                id,
                &target.agent,
                Some(&text),
                InputSource::Queued,
                ctx,
            );
            let chat = self.chats.get_mut(&id).unwrap();
            match result {
                Ok(()) if chat.busy => {
                    chat.queue.sending = true;
                    chat.queue.arm(true);
                }
                Ok(()) => {
                    chat.queue.mode = Mode::Paused;
                    chat.queue.issue = Some("O início do envio não foi confirmado.".into());
                }
                Err(reason) => {
                    // The CLI transport can fail after accepting a command.
                    chat.queue.mode = Mode::Paused;
                    chat.queue.issue = Some(format!("Envio sem confirmação: {reason}"));
                }
            }
        } else {
            self.state.projects[project]
                .sessions
                .get_mut(&id)
                .unwrap()
                .message_queue[0]
                .unconfirmed = true;
            let ctx = ctx.clone();
            let receipt = self.submit_confirmed_workspace(move || ctx.request_repaint());
            self.chats.get_mut(&id).unwrap().queue.saving = Some(receipt);
        }
    }

    fn cancel_queue_save(&mut self, project: usize, id: u64, reason: Option<String>) {
        let queue = &mut self.chats.get_mut(&id).unwrap().queue;
        queue.mode = Mode::Paused;
        if reason.is_some() {
            queue.issue = reason;
        }
        let messages = &mut self.state.projects[project]
            .sessions
            .get_mut(&id)
            .unwrap()
            .message_queue;
        self.dirty |= queue.discard_reservation(messages);
    }
}

fn match_target(saved: &QueueTarget, current: &QueueTarget) -> Result<(), String> {
    if saved != current {
        Err(
            "O perfil ou a pasta da mensagem mudou. Confira seu destino antes de iniciar a fila."
                .into(),
        )
    } else {
        Ok(())
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    chat: &mut Conversation,
    panel: &Panel<'_>,
    available: bool,
    action: &mut Option<super::Action>,
) {
    let id = panel.id;
    let Some(meta) = panel
        .project_tasks
        .get(&id)
        .filter(|meta| meta.team_chat.is_none())
    else {
        return;
    };
    let messages = &meta.message_queue;
    let queue = &mut chat.queue;
    let mut change = None;
    let label = if messages.is_empty() {
        "Fila de mensagens".to_owned()
    } else {
        format!("Fila de mensagens ({})", messages.len())
    };
    ui.push_id(("message-queue", id), |ui| {
        ui.horizontal_wrapped(|ui| {
            if ui.add(egui::Button::new(label).selected(queue.expanded))
                .on_hover_text("Guardar e ordenar mensagens para os próximos turnos desta conversa")
                .clicked() {
                queue.expanded = !queue.expanded;
            }
            if queue.mode != Mode::Paused {
                let status = if queue.saving.is_some() { "Salvando antes do envio…" } else if queue.sending {
                    "Turno da fila em andamento"
                } else if queue.mode == Mode::Waiting {
                    "Agendada para depois do turno"
                } else {
                    "Preparando envio…"
                };
                ui.weak(status);
                if ui.small_button("Pausar").clicked() {
                    change = Some(QueueAction::Pause);
                }
            } else if queue.sending {
                ui.weak("Pausada · turno da fila em andamento");
            } else if !messages.is_empty() {
                ui.weak("Pausada");
            }
        });
        if !queue.expanded {
            return;
        }

        if let Some(issue) = &queue.issue {
            ui.weak(issue);
        }
        ui.horizontal_wrapped(|ui| {
            let paused = queue.mode == Mode::Paused && queue.saving.is_none();
            if ui.add_enabled(paused && queue.editor.is_none(), egui::Button::new("Nova mensagem")).clicked() {
                queue.editor = Some(Editor { index: None, text: String::new() });
            }
            let can_arm = paused && available && !queue.sending && queue.editor.is_none()
                && chat.approvals.is_empty() && messages.first().is_some_and(|message| !message.unconfirmed);
            if !messages.is_empty() && paused && ui.add_enabled(
                can_arm, egui::Button::new(if chat.busy { "Enviar após o turno" } else { "Iniciar fila" })
            ).clicked() {
                change = Some(QueueAction::Arm);
            }
        });
        if let Some(editor) = &mut queue.editor {
            let cancel = ui.vertical(|ui| {
                egui::ScrollArea::vertical().id_salt("editor").max_height(86.)
                    .auto_shrink([false, true]).show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut editor.text)
                                .hint_text("Mensagem de texto para a fila")
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .char_limit(super::composer::MAX_DRAFT_CHARS),
                        );
                    });
                ui.horizontal(|ui| {
                    if ui.add_enabled(!editor.text.trim().is_empty(), egui::Button::new("Guardar")).clicked() {
                        change = Some(match editor.index {
                            Some(index) => QueueAction::Edit(index, editor.text.clone()),
                            None => QueueAction::Add(editor.text.clone()),
                        });
                    }
                    ui.small_button("Cancelar").clicked()
                }).inner
            }).inner;
            if cancel {
                queue.editor = None;
            }
        }
        // The composer's column starts at zero height. Reserve room for
        // multiple rows before auto-shrinking to the actual queue length.
        let list_height = if ui.ctx().screen_rect().height() < 650. { 82. } else { 164. };
        egui::ScrollArea::vertical().id_salt("mensagens").auto_shrink([false, true])
            .min_scrolled_height(list_height).max_height(list_height).show(ui, |ui| {
            for (index, message) in messages.iter().enumerate() {
                ui.push_id(index, |ui| {
                    let processing = index == 0 && (queue.sending || queue.saving.is_some());
                    let editable = queue.editor.is_none() && queue.editable(index);
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(format!("{:02}", index + 1));
                        ui.add(egui::Label::new(message.text.lines().next().unwrap_or("")).truncate())
                            .on_hover_text(&message.text);
                    });
                    ui.horizontal_wrapped(|ui| {
                        if processing {
                            ui.weak(if queue.sending { "Turno em andamento" } else { "Aguardando salvamento" });
                        } else if message.unconfirmed {
                            ui.weak("Envio anterior sem confirmação");
                            if ui.add_enabled(editable, egui::Button::new("Recolocar na fila").small())
                                .on_hover_text("Confira a conversa antes de permitir um novo envio desta mensagem.").clicked()
                            {
                                change = Some(QueueAction::Restore(index));
                            }
                        } else {
                            for (name, down) in [("Subir", false), ("Descer", true)] {
                                let can_move = if down { index + 1 < messages.len() && !messages[index + 1].unconfirmed }
                                    else { index > 0 && !messages[index - 1].unconfirmed };
                                if ui.add_enabled(editable && can_move, egui::Button::new(name).small()).clicked() {
                                    change = Some(QueueAction::Move(index, down));
                                }
                            }
                            if ui.add_enabled(editable, egui::Button::new("Editar").small()).clicked() {
                                queue.editor = Some(Editor { index: Some(index), text: message.text.clone() });
                            }
                            let agent_changed = meta.chat.as_ref().is_some_and(|history| history.agent != message.target.agent);
                            if editable && (agent_changed || message.target.directory != panel.dir || queue.issue.is_some())
                                && ui.small_button("Atualizar destino").on_hover_text(format!("Destino guardado: {} · {}", message.target.agent, message.target.directory.display())).clicked()
                            {
                                change = Some(QueueAction::Rebind(index));
                            }
                        }
                        if ui.add_enabled(editable, egui::Button::new("Excluir").small()).clicked() {
                            change = Some(QueueAction::Remove(index));
                        }
                    });
                    ui.separator();
                });
            }
        });
    });
    if let Some(change) = change {
        *action = Some(super::Action::ChangeQueue(id, change));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{AgentRun, Meta, Workspace};
    use std::{path::PathBuf, sync::mpsc};

    fn message(text: &str, unconfirmed: bool) -> QueuedMessage {
        QueuedMessage {
            text: text.into(),
            target: QueueTarget {
                agent: "codex-a".into(),
                project: PathBuf::from("/projeto"),
                directory: PathBuf::from("/projeto/tarefa"),
                folder_identity: "identidade".into(),
                profile_identity: Some(101),
            },
            unconfirmed,
        }
    }

    fn task() -> Meta {
        Meta::new(
            "Tarefa".into(),
            AgentRun {
                agent: "codex-a".into(),
                tool: "codex".into(),
            },
        )
    }

    #[test]
    fn advances_only_on_completion_and_removes_the_confirmed_head_once() {
        let mut queue = Runtime::default();
        let mut messages = vec![message("primeira", false), message("segunda", false)];
        queue.arm(true);
        assert!(queue.mode == Mode::Waiting);
        assert!(!queue.editable(0));

        queue.completed(&mut messages);
        assert!(queue.mode == Mode::Ready);
        assert_eq!(messages.len(), 2);

        messages[0].unconfirmed = true;
        queue.arm(true);
        queue.sending = true;
        queue.completed(&mut messages);
        queue.completed(&mut messages);
        assert!(queue.mode == Mode::Ready);
        assert_eq!(messages, vec![message("segunda", false)]);
    }

    #[test]
    fn pause_halts_dispatch_and_waits_for_an_in_flight_result() {
        let mut queue = Runtime::default();
        let mut messages = vec![message("primeira", true), message("segunda", false)];
        queue.arm(true);
        queue.sending = true;
        queue.pause(None);
        assert!(queue.mode == Mode::Paused);
        assert!(!queue.editable(0));
        assert!(queue.editable(1));
        queue.completed(&mut messages);
        assert!(queue.mode == Mode::Paused);
        assert_eq!(messages, vec![message("segunda", false)]);
    }

    #[test]
    fn cancels_a_reservation_but_keeps_an_interrupted_send_unconfirmed() {
        let mut queue = Runtime::default();
        let mut messages = vec![message("primeira", true)];
        let (_commit, receipt) = mpsc::channel();
        queue.arm(false);
        queue.saving = Some(receipt);
        queue.pause(None);
        assert!(queue.discard_reservation(&mut messages));
        assert!(!messages[0].unconfirmed);

        messages[0].unconfirmed = true;
        queue.arm(true);
        queue.sending = true;
        queue.interrupted();
        assert!(!queue.discard_reservation(&mut messages));
        queue.completed(&mut messages);
        assert!(queue.mode == Mode::Paused);
        assert_eq!(messages, vec![message("primeira", true)]);
    }

    #[test]
    fn serialized_workspace_keeps_order_and_uncertain_receipt_while_restoring_paused() {
        let mut project = Project::new(PathBuf::from("/projeto"));
        let mut owner = task();
        owner.draft = "rascunho".into();
        owner.message_queue = vec![message("primeira", true), message("segunda", false)];
        project.sessions.insert(5, owner);
        project.sessions.insert(6, task());
        let workspace = Workspace {
            projects: vec![project],
            ..Default::default()
        };
        let json = serde_json::to_string(&workspace).unwrap();
        let mut restored: Workspace = serde_json::from_str(&json).unwrap();
        restored.interrupt_on_restore();
        assert_eq!(restored.projects[0].sessions[&5].draft, "rascunho");
        assert_eq!(
            restored.projects[0].sessions[&5].message_queue,
            vec![message("primeira", true), message("segunda", false)]
        );
        assert!(restored.projects[0].sessions[&6].message_queue.is_empty());
        assert!(Runtime::default().mode == Mode::Paused);
    }

    #[test]
    fn target_must_keep_its_profile_project_and_directory_identity() {
        let saved = message("texto", false).target;
        let mut current = saved.clone();
        assert!(match_target(&saved, &current).is_ok());
        current.agent = "codex-b".into();
        assert!(match_target(&saved, &current).is_err());
        current = saved.clone();
        current.project = "/outro-projeto".into();
        assert!(match_target(&saved, &current).is_err());
        current = saved.clone();
        current.folder_identity = "pasta substituída no mesmo caminho".into();
        assert!(match_target(&saved, &current).is_err());
        current = saved.clone();
        current.profile_identity = Some(102);
        assert!(match_target(&saved, &current).is_err());
    }

    #[test]
    fn active_team_blocks_its_members_and_descendants_only() {
        use crate::team::{State, Step, Template};

        let mut project = Project::new(PathBuf::from("/projeto"));
        project.sessions.extend((1..=4).map(|id| (id, task())));
        project.sessions.get_mut(&3).unwrap().parent_task = Some(2);
        let template = Template {
            name: "Equipe".into(),
            steps: vec![Step {
                role: "Agente".into(),
                agent: "codex-a".into(),
                instruction: "Revise a tarefa.".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut run = Run::new(1, &template, "Objetivo", false).unwrap();
        run.steps[0].task = Some(2);
        run.steps[0].state = State::Running;
        project.team_run = Some(run);

        for id in [1, 2, 3] {
            assert!(reserved_for_team(&project, id));
        }
        assert!(!reserved_for_team(&project, 4));
        project.team_run.as_mut().unwrap().steps[0].state = State::Done;
        assert!(!reserved_for_team(&project, 3));
    }
}
