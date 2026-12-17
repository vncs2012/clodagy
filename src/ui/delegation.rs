pub(super) mod model_picker;

use super::{App, Dialog, Page, claude_trust, new_task::Mode, style};
use crate::agents::Agent;
use crate::chat::activity::State;
use crate::chat::models::Model;
use crate::chat::{Adapter, History, MAX_PROMPT_BYTES, Outcome};
use crate::{
    git,
    workspace::Project,
    worktree::{Base, Worktree},
};
use eframe::egui;
use std::{io, path::Path, sync::mpsc, thread};

const PROPOSE: &str = "Proponha uma única subtarefa para outro agente CLI. Escreva uma instrução autônoma e curta, com o objetivo e o resultado esperado. A pasta de trabalho será escolhida na revisão. Aguarde minha aprovação antes de executar a proposta.";
const LEGACY_PROPOSE: &str = "Proponha uma única subtarefa para outro agente CLI que vai trabalhar na mesma pasta. Escreva uma instrução autônoma, curta, com o objetivo e o resultado esperado. Aguarde minha revisão antes de executar a proposta.";
const MAX_CHARS: usize = 16000;
const MAX_MEMORY_BYTES: usize = 4096;

fn memory_excerpt(text: &str) -> String {
    let text = text.trim();
    if text.len() <= MAX_MEMORY_BYTES {
        text.to_owned()
    } else {
        crate::chat::excerpt(text, MAX_MEMORY_BYTES - "\n[…]\n".len())
    }
}

const SHARED_CONTEXT_SEPARATOR: &str = "\n\nContexto salvo no ai-memory da conversa principal:\nUse este trecho como referência para a instrução acima.\n\n";

pub(super) fn instruction_for_history(prompt: &str) -> &str {
    prompt
        .split_once(SHARED_CONTEXT_SEPARATOR)
        .map_or(prompt, |(instruction, _)| instruction)
}

fn delegation_prompt(instruction: &str, memory: Option<&str>) -> Result<String, String> {
    let prompt = match memory {
        Some(context) => format!("{instruction}{SHARED_CONTEXT_SEPARATOR}{context}"),
        None => instruction.to_owned(),
    };
    if prompt.len() > MAX_PROMPT_BYTES {
        return Err("A mensagem excede 64 kB. Reduza a instrução ou desmarque o ai-memory.".into());
    }
    Ok(prompt)
}

pub(super) fn last_answer(h: &History) -> Option<&str> {
    let last = h.messages.last()?;
    (h.outcome == Some(Outcome::Completed)
        && last.author == h.caption
        && !last.text.trim().is_empty())
    .then_some(last.text.as_str())
}

fn proposal(h: &History) -> Option<&str> {
    if h.used_proposal == Some(h.count()) {
        return None;
    }
    let request = h.messages.iter().rev().nth(1)?;
    (request.author == "Você"
        && matches!(
            request.text.split("\n\n").next(),
            Some(PROPOSE | LEGACY_PROPOSE)
        ))
    .then(|| last_answer(h))
    .flatten()
}

fn other_open_tasks<'a>(projects: &'a [Project], parent: u64, dir: &Path) -> Vec<&'a str> {
    projects
        .iter()
        .flat_map(|project| {
            project.dock.iter_all_tabs().filter_map(move |(_, &id)| {
                let task = project.sessions.get(&id)?;
                (id != parent && task.directory(&project.dir) == dir).then_some(task.name.as_str())
            })
        })
        .collect()
}

pub(super) fn can_execute(agent: &Agent, parent: &History) -> bool {
    let Some(adapter) = Adapter::for_agent(agent) else {
        return false;
    };
    if parent.profile_limited(agent) {
        return false;
    }
    // Session arguments can reattach a new child to another conversation.
    adapter != Adapter::Claude
        || !agent.args.iter().any(|arg| {
            matches!(
                arg.as_str(),
                "--resume" | "--continue" | "-r" | "-c" | "--session-id"
            ) || arg.starts_with("--resume=")
                || arg.starts_with("--session-id=")
        })
}

struct LocalGit {
    branch: Option<String>,
    base: Result<(Base, bool), String>,
}

#[derive(Default)]
pub(super) struct Form {
    parent: u64,
    git_job: Option<mpsc::Receiver<LocalGit>>,
    git: Option<Box<LocalGit>>,
    isolated: bool,
    worktree_job: Option<mpsc::Receiver<Result<Worktree, String>>>,
    created: Option<Box<Worktree>>,
    target: String,
    model_catalog: model_picker::Catalog,
    model: Option<Model>,
    effort: Option<String>,
    instruction: String,
    objective: String,
    ask: bool,
    error: Option<String>,
    parent_memory: Option<ParentMemory>,
    include_memory: bool,
}

enum ParentMemory {
    Loading(mpsc::Receiver<io::Result<String>>),
    Ready(String),
    Unavailable,
}

impl Form {
    pub(super) fn creating_worktree(&self) -> bool {
        self.worktree_job.is_some()
    }

    fn poll_git(&mut self) {
        let Some(job) = &self.git_job else { return };
        self.git = Some(Box::new(match job.try_recv() {
            Ok(git) => git,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => LocalGit {
                branch: None,
                base: Err("A consulta ao Git foi interrompida.".into()),
            },
        }));
        self.git_job = None;
    }

    fn poll_memory(&mut self) {
        let Some(ParentMemory::Loading(rx)) = &self.parent_memory else {
            return;
        };
        self.parent_memory = Some(match rx.try_recv() {
            Ok(Ok(text)) if !text.trim().is_empty() => ParentMemory::Ready(memory_excerpt(&text)),
            Err(mpsc::TryRecvError::Empty) => return,
            _ => {
                self.include_memory = false;
                ParentMemory::Unavailable
            }
        });
    }

    fn shared_context(&self) -> Option<&str> {
        match &self.parent_memory {
            Some(ParentMemory::Ready(text)) if self.include_memory => Some(text),
            _ => None,
        }
    }

    fn set_target(&mut self, target: &str) {
        if self.target != target {
            self.target = target.to_owned();
            self.model = None;
            self.effort = None;
            self.error = None;
        }
    }

    fn apply_executor_options(&self, history: &mut History) {
        history.model.clone_from(&self.model);
        history.effort.clone_from(&self.effort);
    }
}

pub(super) struct Worker<'a> {
    pub task: u64,
    pub is_aside: bool,
    pub name: &'a str,
    pub profile: &'a str,
    pub caption: &'a str,
    pub family: &'a str,
    pub status: &'static str,
    pub state: State,
    pub has_result: bool,
    pub output: Option<super::conversation::WorkerOutput<'a>>,
}

impl App {
    pub(super) fn open_delegation(&mut self, parent: u64, ctx: &egui::Context) {
        let Some(project) = self.state.projects.get(self.state.current) else {
            return;
        };
        let Some(meta) = project.sessions.get(&parent) else {
            return;
        };
        let Some(h) = meta.chat.as_ref() else {
            return;
        };
        let dir = meta.directory(&project.dir).to_owned();
        let standalone = project.standalone;
        let (tx, rx) = mpsc::channel();
        let repaint = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(LocalGit {
                branch: git::current_branch(&dir),
                base: if standalone {
                    Err("Vincule a tarefa a um projeto Git para criar uma worktree.".into())
                } else {
                    Base::inspect(&dir)
                },
            });
            repaint.request_repaint();
        });
        let parent_memory = (h.memory_id().is_some() && self.memory.binary.is_some()).then(|| {
            let ctx = ctx.clone();
            self.memory
                .load_for_delegation(h, move || ctx.request_repaint())
                .map_or(ParentMemory::Unavailable, ParentMemory::Loading)
        });
        let include_memory = matches!(parent_memory, Some(ParentMemory::Loading(_)));
        self.dialog = Some(Dialog::Delegate(Box::new(Form {
            parent,
            git_job: Some(rx),
            instruction: proposal(h).unwrap_or_default().to_owned(),
            parent_memory,
            include_memory,
            ..Default::default()
        })));
    }

    pub(super) fn delegation_form(&mut self, ui: &mut egui::Ui, form: &mut Form) -> bool {
        form.poll_git();
        form.poll_memory();
        if let Some(job) = &form.worktree_job {
            let result = match job.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Criando a branch e a pasta da subtarefa…");
                    });
                    return false;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err("Criação interrompida. Verifique as worktrees locais antes de tentar novamente.".into())
                }
            };
            form.worktree_job = None;
            match result {
                Ok(tree) => {
                    form.created = Some(Box::new(tree));
                    match self.delegate(form, ui.ctx()) {
                        Ok(done) => return done,
                        Err(error) => form.error = Some(error),
                    }
                }
                Err(error) => form.error = Some(error),
            }
        }
        let Some((project, meta, h)) =
            self.state
                .projects
                .get(self.state.current)
                .and_then(|project| {
                    let meta = project.sessions.get(&form.parent)?;
                    Some((project, meta, meta.chat.as_ref()?))
                })
        else {
            if let Some(tree) = &form.created {
                self.notice = Some(format!(
                    "A conversa principal foi fechada. A branch {} foi preservada em {}.",
                    tree.branch,
                    tree.dir.display(),
                ));
            }
            return true;
        };
        let parent_agent = h.agent.clone();
        let mut trust_grant = None;
        let ready = egui::ScrollArea::vertical()
            .id_salt(("delegation-fields", form.parent))
            .max_height((ui.ctx().screen_rect().height() - 206.).max(100.))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                self.delegation_fields(ui, form, project, meta, h, &mut trust_grant)
            })
            .inner;
        if let Some(folder) = trust_grant {
            self.claude_trusted.insert(folder);
        }
        if form.isolated && !form.ask {
            ui.weak("Alterações sem commit e arquivos não rastreados ou ignorados ficam de fora. Sem merge automático.");
        } else if form.ask {
            ui.weak("O agente principal vai propor a instrução. Você escolherá a pasta e o executor antes de iniciar.");
        } else {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Pasta compartilhada com a tarefa principal. Edições simultâneas podem sobrescrever arquivos.",
            );
        }
        ui.add_space(4.);
        ui.separator();
        let (submit, cancel) = ui
            .allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 36.),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let submit = style::primary(
                        ui,
                        if form.ask {
                            "Pedir proposta"
                        } else if form.isolated {
                            "Delegar em pasta própria"
                        } else {
                            "Delegar e iniciar"
                        },
                        ready,
                    )
                    .clicked();
                    (
                        submit,
                        ui.add(egui::Button::new("Cancelar").frame(false)).clicked(),
                    )
                },
            )
            .inner;
        if submit {
            let result = if form.ask {
                let mut prompt = PROPOSE.to_owned();
                if !form.objective.trim().is_empty() {
                    prompt.push_str("\n\n");
                    prompt.push_str(form.objective.trim());
                }
                self.send_message(
                    form.parent,
                    &parent_agent,
                    Some(&prompt),
                    super::conversation::InputSource::Internal,
                    ui.ctx(),
                )
                .map(|()| true)
            } else {
                self.delegate(form, ui.ctx())
            };
            match result {
                Ok(done) => return done,
                Err(e) => form.error = Some(e),
            }
        }
        cancel
    }

    fn delegation_fields(
        &self,
        ui: &mut egui::Ui,
        form: &mut Form,
        project: &Project,
        meta: &crate::workspace::Meta,
        h: &History,
        trust_grant: &mut Option<claude_trust::Folder>,
    ) -> bool {
        let busy = self.chats.get(&form.parent).is_some_and(|c| c.busy);
        ui.horizontal(|ui| {
            let family = self
                .catalog
                .agents
                .iter()
                .find(|a| a.id == h.agent)
                .map_or("", |a| a.family.as_str());
            style::cli_icon(ui, family, &h.caption);
            ui.strong(&h.caption);
            ui.add(egui::Label::new(egui::RichText::new(project.name()).weak()).truncate());
        });
        let dir = meta.directory(&project.dir);
        ui.add(egui::Label::new(egui::RichText::new(dir.display().to_string()).monospace()).wrap());
        if let Some(branch) = form.git.as_ref().and_then(|git| git.branch.as_deref()) {
            ui.label(format!("Branch · {branch}"));
        } else if let Some(tree) = &meta.worktree {
            ui.label(format!("Branch de criação · {}", tree.branch));
        }
        if !form.isolated || form.ask {
            let others = other_open_tasks(&self.state.projects, form.parent, dir);
            if others.is_empty() {
                ui.weak("Nenhuma outra aba de tarefa aberta nesta pasta.");
            } else {
                let count = others.len();
                let title = if count == 1 {
                    "1 outra aba aberta nesta pasta".to_owned()
                } else {
                    format!("{count} outras abas abertas nesta pasta")
                };
                ui.strong(title);
                ui.weak("Inclui tarefas sem processo ativo.");
                for name in others {
                    ui.add(egui::Label::new(format!("• {name}")).truncate())
                        .on_hover_text(name);
                }
            }
        }
        match form.git.as_deref().map(|git| &git.base) {
            Some(Ok(_)) if form.ask => {}
            Some(Ok((base, dirty))) => {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Base · {}", &base.commit()[..12]))
                        .on_hover_text(base.commit());
                    if *dirty {
                        ui.colored_label(ui.visuals().warn_fg_color, "Há alterações locais");
                    } else {
                        ui.weak("Sem alterações locais");
                    }
                });
                if let Some(tree) = &form.created {
                    ui.label(format!(
                        "Worktree preservada · {}\n{}",
                        tree.branch,
                        tree.dir.display()
                    ));
                } else if ui
                    .checkbox(
                        &mut form.isolated,
                        "Usar branch e pasta próprias (worktree)",
                    )
                    .changed()
                {
                    form.error = None;
                }
            }
            Some(Err(error)) => {
                ui.weak(format!("Pasta própria indisponível. {error}"));
            }
            None => {
                ui.weak("Verificando a base Git da tarefa principal…");
            }
        }
        ui.add_space(5.);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut form.ask, false, "Delegar instrução");
            if form.created.is_none() {
                ui.selectable_value(&mut form.ask, true, "Pedir proposta ao principal");
            }
        });
        ui.separator();
        let ready = if form.ask {
            ui.strong("Objetivo para o agente principal");
            ui.add(
                egui::TextEdit::multiline(&mut form.objective)
                    .char_limit(4000)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("Qual parte do trabalho você quer delegar?"),
            );
            ui.weak(format!("{} vai sugerir uma instrução nesta conversa. Você poderá editá-la e escolher o executor.",h.caption));
            let ready = !busy
                && self.scan.is_none()
                && (!h.messages.is_empty() || !form.objective.trim().is_empty());
            if busy {
                ui.weak("Aguarde o turno atual para pedir uma proposta.");
            }
            ready
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Instrução para o subagente");
                if let Some(reply) = last_answer(h)
                    && ui.small_button("Usar última resposta").clicked()
                {
                    form.instruction = reply.to_owned();
                }
            });
            egui::ScrollArea::vertical()
                .max_height(125.)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut form.instruction)
                            .char_limit(MAX_CHARS)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text("Descreva a subtarefa e o resultado esperado"),
                    );
                });
            ui.strong("CLI executora");
            let candidates = self
                .catalog
                .agents
                .iter()
                .filter(|a| can_execute(a, h))
                .collect::<Vec<_>>();
            let current = candidates.iter().copied().find(|a| a.id == form.target);
            let layer = ui.layer_id();
            egui::ComboBox::from_id_salt(("delegate-to", form.parent))
                .width(ui.available_width())
                .truncate()
                .selected_text(
                    current.map_or_else(|| "Escolher perfil instalado".into(), |a| a.caption()),
                )
                .show_ui(ui, |ui| {
                    ui.ctx().set_sublayer(layer, ui.layer_id());
                    for a in &candidates {
                        ui.horizontal(|ui| {
                            style::cli_icon(ui, &a.family, &a.caption());
                            let caption = if a.id == h.agent {
                                format!("{} · Mesmo perfil", a.caption())
                            } else {
                                a.caption()
                            };
                            if ui.selectable_label(a.id == form.target, caption).clicked() {
                                form.set_target(&a.id);
                            }
                        });
                    }
                });
            if candidates.is_empty() {
                ui.weak("Nenhum perfil compatível disponível. Confira Agentes locais.");
            }
            let current = candidates.iter().copied().find(|a| a.id == form.target);
            if current.is_some_and(|a| a.id == h.agent) {
                ui.weak("O mesmo perfil vai iniciar uma conversa independente.");
            }
            ui.weak("O executor usa as permissões da própria CLI.");
            let catalog_dir = form
                .created
                .as_deref()
                .map_or(dir, |tree| tree.dir.as_path());
            let source = current.filter(|_| self.scan.is_none()).map(|agent| {
                model_picker::Source::new(
                    agent,
                    &self.catalog.path,
                    catalog_dir,
                    &self.claude_trusted,
                )
            });
            *trust_grant = form.model_catalog.show(
                ui,
                ("delegate-options", form.parent),
                source,
                &mut form.model,
                &mut form.effort,
            );
            if matches!(
                form.parent_memory,
                Some(ParentMemory::Loading(_) | ParentMemory::Ready(_))
            ) {
                ui.checkbox(
                    &mut form.include_memory,
                    "Incluir ai-memory da conversa principal",
                );
            }
            match &form.parent_memory {
                Some(ParentMemory::Loading(_)) => {
                    ui.weak("Carregando a última memória salva…");
                }
                Some(ParentMemory::Ready(context)) if form.include_memory => {
                    ui.weak("Vai no primeiro envio e conta como tokens de entrada do executor.");
                    ui.collapsing(
                        format!("Ver trecho que será enviado · {} bytes", context.len()),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("delegation-memory-preview")
                                .max_height(112.)
                                .show(ui, |ui| {
                                    ui.add(egui::Label::new(context).wrap().selectable(true));
                                });
                        },
                    );
                }
                Some(ParentMemory::Unavailable) => {
                    ui.weak("A última memória salva não está disponível para esta delegação.");
                }
                _ => {}
            }
            let loading_memory =
                form.include_memory && matches!(form.parent_memory, Some(ParentMemory::Loading(_)));
            let fits = form.instruction.chars().count() <= MAX_CHARS;
            if !fits {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Reduza a instrução para até 16.000 caracteres.",
                );
            }
            fits && !loading_memory
                && self.scan.is_none()
                && !form.instruction.trim().is_empty()
                && candidates.iter().any(|a| a.id == form.target)
        };
        if let Some(error) = &form.error {
            let message = ui.colored_label(ui.visuals().error_fg_color, error);
            let id = message.id.with("delegation-error");
            let changed = ui.data_mut(|data| {
                if data.get_temp::<String>(id).as_ref() == Some(error) {
                    false
                } else {
                    data.insert_temp(id, error.clone());
                    true
                }
            });
            if changed {
                message.scroll_to_me(None);
            }
        }
        ready
    }

    fn delegate(&mut self, form: &mut Form, ctx: &egui::Context) -> Result<bool, String> {
        if self.scan.is_some() {
            return Err("Aguarde a verificação das CLIs.".into());
        }
        let parent = form.parent;
        let target = form.target.as_str();
        let parent_meta = self
            .state
            .projects
            .get(self.state.current)
            .and_then(|p| p.sessions.get(&parent))
            .ok_or("A conversa principal foi fechada.")?;
        let h = parent_meta
            .chat
            .as_ref()
            .ok_or("A conversa principal foi fechada.")?;
        let a = self
            .catalog
            .agents
            .iter()
            .find(|a| a.id == target && Adapter::for_agent(a).is_some())
            .ok_or("O perfil escolhido está indisponível.")?;
        if !can_execute(a, h) {
            return Err("Escolha um perfil disponível para uma conversa independente.".into());
        }
        let text = form.instruction.trim();
        if text.is_empty() || text.chars().count() > MAX_CHARS {
            return Err("Informe uma instrução de até 16.000 caracteres.".into());
        }
        let prompt = delegation_prompt(text, form.shared_context())?;
        let title = text
            .lines()
            .next()
            .unwrap_or(text)
            .chars()
            .take(48)
            .collect::<String>();
        if form.isolated && form.created.is_none() {
            let (base, _) = form
                .git
                .as_ref()
                .and_then(|git| git.base.as_ref().ok())
                .ok_or("A base Git da tarefa não está disponível.")?;
            let base = base.clone();
            let storage = self.store.root.clone();
            let repaint = ctx.clone();
            let (tx, rx) = mpsc::channel();
            form.worktree_job = Some(rx);
            form.error = None;
            thread::spawn(move || {
                let _ = tx.send(base.create(&storage, &title));
                repaint.request_repaint();
            });
            ctx.request_repaint();
            return Ok(false);
        }
        let id = self.create_task(
            ctx,
            target,
            &title,
            Mode::Chat,
            super::new_task::TaskLocation::Subtask {
                reserved: None,
                project: self.state.current,
                parent,
                isolated: form.created.as_deref().cloned(),
            },
            super::TaskFocus::OpenOnDesktop,
        )?;
        let p = &mut self.state.projects[self.state.current];
        if let Some(history) = p.sessions.get_mut(&id).and_then(|meta| meta.chat.as_mut()) {
            form.apply_executor_options(history);
        }
        if let Some(meta) = p.sessions.get_mut(&parent) {
            meta.finished = false;
            if let Some(h) = meta.chat.as_mut()
                && proposal(h).is_some()
            {
                h.used_proposal = Some(h.count());
            }
        }
        self.chats.entry(id).or_default().set_draft(prompt.clone());
        // A failed launch or a cancelled trust prompt leaves a single retryable draft in the child.
        match self.send_chat(id, target, Some(&prompt), ctx) {
            Ok(()) => self.visit_chat(parent),
            Err(e) => self.notice = Some(e),
        }
        Ok(true)
    }

    pub(super) fn visit_chat(&mut self, id: u64) {
        let Some(p) = self.state.projects.get_mut(self.state.current) else {
            return;
        };
        if p.sessions.get(&id).is_some_and(|m| m.chat.is_some()) {
            p.select(id);
            self.close_preview(id);
            self.chats.entry(id).or_default().terminal = false;
            self.focus = Some(id);
            self.page = Page::Work;
            self.dirty = true;
        }
    }

    pub(super) fn return_result(&mut self, id: u64) -> Result<(), String> {
        let p = &self.state.projects[self.state.current];
        let child = p.sessions.get(&id).ok_or("Subtarefa indisponível.")?;
        let parent = child
            .parent_task
            .filter(|id| p.sessions.get(id).is_some_and(|m| m.chat.is_some()))
            .ok_or("A conversa principal foi fechada.")?;
        let h = child.chat.as_ref().ok_or("Conversa indisponível.")?;
        let answer = last_answer(h).ok_or("Aguarde uma resposta concluída da CLI.")?;
        let is_aside = child.conversation_aside;
        let addition = if is_aside {
            format!("Sugestão da conversa lateral\n{answer}")
        } else {
            format!(
                "Resultado de {} na subtarefa «{}»\n{answer}",
                h.caption, child.name
            )
        };
        let saved = &p.sessions[&parent].draft;
        let c = self
            .chats
            .entry(parent)
            .or_insert_with(|| super::conversation::Conversation::with_draft(saved));
        c.append_to_draft(&addition).map_err(|_| {
            "A resposta e o rascunho excedem 16.000 caracteres. Peça um resumo ou reduza o rascunho."
        })?;
        if is_aside {
            c.close_worker();
        }
        self.visit_chat(parent);
        Ok(())
    }
}
pub(super) fn has_proposal(h: &History) -> bool {
    proposal(h).is_some()
}
pub(super) fn has_result(h: &History) -> bool {
    last_answer(h).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(family: &str, id: &str) -> Agent {
        Agent {
            family: family.into(),
            profile: None,
            config_home: None,
            id: id.into(),
            name: id.into(),
            exe: None,
            target: None,
            args: Vec::new(),
            resume: None,
            version: None,
            diagnostic: String::new(),
            ready: true,
            structured: true,
            claude_subagent_text: false,
            claude_streaming_text: false,
        }
    }

    #[test]
    fn independent_executor_can_match_the_parent_profile_without_bypassing_limits() {
        let mut parent = History {
            agent: "codex".into(),
            ..Default::default()
        };
        assert!(can_execute(&profile("codex", "codex"), &parent));
        let mut unsupported = profile("codex", "codex");
        unsupported.structured = false;
        assert!(!can_execute(&unsupported, &parent));
        parent.limited_family = Some("codex".into());
        assert!(!can_execute(&profile("codex", "codex"), &parent));
        assert!(can_execute(&profile("codex", "outro-codex"), &parent));
        assert!(can_execute(&profile("claude", "claude"), &parent));

        parent.agent = "claude".into();
        let mut claude = profile("claude", "claude");
        assert!(can_execute(&claude, &parent));
        claude.args.push("--resume=session-id".into());
        assert!(!can_execute(&claude, &parent));
        parent.agent = "codex".into();
        assert!(!can_execute(&claude, &parent));
    }

    #[test]
    fn executor_options_are_saved_in_the_child_and_reset_on_profile_change() {
        let mut form = Form::default();
        form.set_target("codex");
        form.model = crate::chat::models::list(
            &serde_json::json!([{
                "model":"wire-id",
                "displayName":"Modelo local",
                "supportedReasoningEfforts":["ultra"]
            }]),
            "model",
            "displayName",
        )
        .pop();
        form.effort = Some("ultra".into());
        form.set_target("codex");
        let mut child = History::default();
        form.apply_executor_options(&mut child);
        assert!(child.native_session.is_none() && child.messages.is_empty());
        let saved = serde_json::to_value(&child).unwrap();
        assert_eq!(saved["model"]["id"], "wire-id");
        assert_eq!(saved["effort"], "ultra");

        form.set_target("claude");
        assert!(form.model.is_none() && form.effort.is_none());
        assert_eq!(child.effort.as_deref(), Some("ultra"));
    }

    #[test]
    fn shared_folder_counts_open_tabs_without_processes_across_projects() {
        use crate::workspace::{AgentRun, Meta};
        let mut project = Project::new("/a".into());
        let mut other = Project::new("/b".into());
        let task = |name: &str| {
            Meta::new(
                name.into(),
                AgentRun {
                    agent: "codex".into(),
                    tool: "Codex".into(),
                },
            )
        };
        project.sessions.insert(1, task("Principal"));
        project.sessions.insert(2, task("Sem processo"));
        project.sessions.insert(3, task("Fechada"));
        let mut separate = task("Isolada");
        separate.local_dir = Some("/outra".into());
        project.sessions.insert(4, separate);
        for id in [1, 2, 4] {
            project.select(id);
        }
        let mut shared = task("Worktree");
        shared.worktree = Some(crate::worktree::Worktree {
            dir: "/a".into(),
            branch: "teste".into(),
            base_commit: None,
        });
        other.sessions.insert(5, shared);
        other.select(5);
        let projects = [project, other];
        assert_eq!(
            other_open_tasks(&projects, 1, Path::new("/a")),
            ["Sem processo", "Worktree"]
        );
        assert!(other_open_tasks(&projects, 4, Path::new("/outra")).is_empty());
    }

    #[test]
    fn delegation_uses_only_the_previewed_excerpt_when_memory_is_selected() {
        let (tx, rx) = mpsc::channel();
        let mut form = Form {
            parent: 1,
            target: "codex".into(),
            instruction: "Conferir os testes".into(),
            parent_memory: Some(ParentMemory::Loading(rx)),
            include_memory: true,
            ..Default::default()
        };
        assert!(form.shared_context().is_none());
        tx.send(Ok(format!(
            "Decisão inicial\n{}\nEtapa recente",
            "💡".repeat(2200)
        )))
        .unwrap();
        form.poll_memory();
        let context = form.shared_context().unwrap();
        assert!(context.len() <= MAX_MEMORY_BYTES);
        assert!(context.starts_with("Decisão inicial"));
        assert!(context.contains("[…]"));
        assert!(context.ends_with("Etapa recente"));
        let prompt = delegation_prompt(&form.instruction, Some(context)).unwrap();
        assert!(prompt.starts_with(&form.instruction));
        assert!(prompt.ends_with(context));
        assert!(delegation_prompt(&"💡".repeat(MAX_CHARS), Some(context)).is_err());
        form.include_memory = false;
        assert_eq!(
            delegation_prompt(&form.instruction, form.shared_context()).unwrap(),
            form.instruction
        );
    }

    #[test]
    fn review_uses_the_completed_reply_of_the_current_profile_once_per_turn() {
        let mut history = History {
            caption: "Claude Code · equipe".into(),
            ..Default::default()
        };
        history.append("Você".into(), format!("{PROPOSE}\n\nValidar cadastro"));
        history.append(history.caption.clone(), "Revisar o cadastro".into());
        history.outcome = Some(Outcome::Interrupted);
        assert!(!has_proposal(&history));
        assert!(!has_result(&history));
        history.outcome = Some(Outcome::Completed);
        assert_eq!(proposal(&history), Some("Revisar o cadastro"));
        history.messages.first_mut().unwrap().text = LEGACY_PROPOSE.into();
        assert_eq!(proposal(&history), Some("Revisar o cadastro"));
        history.used_proposal = Some(history.count());
        assert!(!has_proposal(&history));
        assert!(has_result(&history));
        history.caption = "Codex CLI".into();
        assert!(!has_result(&history));
    }
}
