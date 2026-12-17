//! A project flow retains its original identity. Reading it never starts a
//! second session, copies receipts into a room, or grants a new permission.
use super::super::timeline::{Author, Entry};
use super::*;
use crate::{
    chat::History,
    team::{Receipt, history},
    workspace::Project,
};

impl App {
    pub(in crate::ui::teams::page) fn teams_home(&mut self, ui: &mut Ui, e: &mut Editor) {
        let wide = ui.available_width() >= 805.;
        if wide {
            self.group_rail(ui, e, None);
            if e.room.is_some() || e.show_run || e.setup.is_some() {
                return;
            }
        }
        let margin = egui::Margin::symmetric(if wide { 21 } else { 10 }, 12);
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                if ui
                    .small_button("Biblioteca")
                    .on_hover_text("Editar, importar e exportar equipes")
                    .clicked()
                {
                    e.library = true;
                }
                if !wide {
                    e.overview.button(ui);
                }
                if !wide && ui.small_button("Grupos e agentes").clicked() {
                    e.workspace.groups_open = !e.workspace.groups_open;
                }
                if ui.small_button("Gerenciar equipes").clicked() {
                    e.managing = true;
                }
                e.machines.button(ui);
                if self
                    .state
                    .projects
                    .get(self.state.current)
                    .is_some_and(|p| !p.team_history.is_empty())
                    && ui.small_button("Histórico").clicked()
                {
                    e.show_history = true;
                }
            });
            if !wide && e.workspace.groups_open {
                self.team_rail(ui, e, None, true);
                if e.room.is_some() || e.show_run || e.setup.is_some() {
                    return;
                }
            }
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .id_salt("teams-home")
                .show(ui, |ui| self.home_actions(ui, e));
        });
    }

    fn home_actions(&self, ui: &mut Ui, e: &mut Editor) {
        ui.add_space(10.);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Equipes").font(style::title_font(24.)));
            if style::primary(ui, "Chat de equipe", self.scan.is_none()).clicked() {
                self.setup_group(e, None);
            }
            if ui.button("Executar fluxo").clicked() {
                self.setup_room(e, false);
            }
        });
        ui.weak(
            "Abra uma conversa ou crie uma sala para distribuir o trabalho e acompanhar o quadro.",
        );
        ui.add_space(15.);
        if self.scan.is_some() && e.template.steps.is_empty() {
            ui.spinner();
            return;
        }
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.strong("Equipe");
                egui::ComboBox::from_id_salt("home-team")
                    .selected_text(excerpt(&e.template.name, 72))
                    .width((ui.available_width() - 90.).clamp(120., 350.))
                    .truncate()
                    .show_ui(ui, |ui| {
                        for (i, team) in self.state.teams.iter().enumerate() {
                            if ui
                                .selectable_label(e.selected == Some(i), &team.name)
                                .clicked()
                            {
                                e.load(Some(i), team.clone());
                                e.focus_step = None;
                            }
                        }
                        if self.state.teams.is_empty() {
                            ui.weak("Salve outras equipes na biblioteca.");
                        }
                    });
                if ui.button("Editar equipe").clicked() {
                    e.library = true;
                }
            });
            ui.add_space(8.);
            if !e.template.steps.is_empty() {
                let i = e.focus_step.get_or_insert(0);
                *i = (*i).min(e.template.steps.len() - 1);
                roles(ui, &e.template, i);
            }
        });
        ui.add_space(12.);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Criar sala com quadro").clicked() {
                self.setup_board(e);
            }
            ui.weak("Organize cartões e revise lotes em Autonomia.");
        });
    }

    fn setup_board(&self, e: &mut Editor) {
        self.setup_group(e, None);
        if let Some(setup) = &mut e.setup {
            setup.open_board = true;
        }
    }

    pub(super) fn project_board(&mut self, ui: &mut Ui, e: &mut Editor) {
        let index = self.state.current;
        let project = &self.state.projects[index];
        ui.add_space(8.);
        ui.label(RichText::new("Quadros do projeto").font(style::title_font(21.)));
        ui.weak("Cada sala guarda seus cartões e lotes. Abrir um quadro mantém a execução e seu histórico.");
        ui.add_space(8.);
        let mut open = None;
        for (&id, meta) in project.sessions.iter().rev() {
            let Some(room) = meta.team_chat.as_ref() else {
                continue;
            };
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&meta.name);
                    ui.weak(format!(
                        "{} · {} cartões",
                        room.team.name,
                        room.board.cards.len()
                    ));
                    if ui.button("Abrir quadro").clicked() {
                        open = Some(id);
                    }
                });
            });
        }
        if let Some(id) = open {
            self.enter_room(e, index, id, true);
            e.tab = Tab::Board;
            e.focus_chat = false;
            return;
        }
        let native = project
            .team_run
            .as_ref()
            .is_some_and(|r| r.plan.iter().any(|s| s.skill_entry.is_some()));
        if style::primary(ui, "Criar sala com quadro", self.scan.is_none()).clicked() {
            self.setup_board(e);
        }
        if native {
            ui.weak("A skill é executada com revisão manual. Para usar lotes automáticos, escolha uma equipe com papéis independentes.");
        }
    }

    pub(super) fn new_project_run(&mut self, e: &mut Editor) {
        let Some(run) = self.state.projects[self.state.current].team_run.as_ref() else {
            return;
        };
        match self.prepare_relaunch(run) {
            Ok(draft) => {
                e.relaunch = Some(draft);
                e.show_run = false;
                e.review = None;
                e.share = false;
                e.error = None;
                e.workspace.reset_selection();
            }
            Err(error) => self.notice = Some(error),
        }
    }

    // A follow-up has its own turn, while the original receipts stay completed.
    pub(super) fn conversation_status(&self, run: &Run) -> (&'static str, State) {
        let status = history::status(&run.steps);
        if status.1 == State::Done
            && run
                .steps
                .iter()
                .filter_map(|step| step.task)
                .any(|task| self.chats.get(&task).is_some_and(|chat| chat.busy))
        {
            ("Respondendo", State::Running)
        } else {
            status
        }
    }

    pub(super) fn project_reply_busy(&self, run: &Run) -> bool {
        run.steps
            .iter()
            .filter_map(|s| s.task)
            .any(|id| self.chats.get(&id).is_some_and(|c| c.directory_in_use()))
    }

    pub(super) fn project_conversation(&mut self, ui: &mut Ui, e: &mut Editor, id: u64) {
        let project = &self.state.projects[self.state.current];
        let Some(run) = project.team_run.as_ref().filter(|run| run.parent == id) else {
            return;
        };
        let mut entries = vec![Entry {
            attachments: vec![],
            author: Author::User,
            name: "Você".into(),
            text: run.goal.clone(),
            task: None,
            state: None,
            time: run.info.started_at,
        }];
        let mut targets = Vec::new();
        let mut waiting = None;
        for (index, step) in run.steps.iter().enumerate() {
            let task = step.task.filter(|t| project.sessions.contains_key(t));
            let chat = task.and_then(|t| project.sessions.get(&t)?.chat.as_ref());
            let current = task.and_then(|t| self.chats.get(&t));
            let busy = current.is_some_and(|c| c.busy);
            let reply = reply_session(project, run, index);
            if let Some((task, chat)) = reply {
                targets.push(ReplyTarget {
                    task,
                    role: &step.role,
                    history: chat,
                });
            }
            let first = entries.len();
            if let Some((_, chat)) = reply.or_else(|| step_session(project, run, step)) {
                append_transcript(&mut entries, step, chat);
            }
            if entries.len() == first && !busy {
                entries.push(Entry {
                    attachments: vec![],
                    author: Author::Member,
                    name: step.role.clone(),
                    text: step_fallback(step, chat),
                    task,
                    state: Some(step.state),
                    time: chat.and_then(|h| h.messages.last()?.sent_at),
                });
            }
            if let Some(current) = current.filter(|_| busy) {
                let preview = current.team_preview();
                entries.push(Entry {
                    attachments: vec![],
                    author: Author::Member,
                    name: step.role.clone(),
                    text: if preview.is_empty() {
                        "Aguardando resposta…".into()
                    } else {
                        preview
                    },
                    task,
                    state: Some(State::Running),
                    time: None,
                });
            }
            if current.is_some_and(|c| c.approval_description().is_some()) {
                waiting = task;
            }
        }

        let closed = project.sessions.get(&id).is_some_and(|m| m.team_finished());
        let active = run.active() || self.check_round_idle(id, None).is_err();
        let busy = self.project_reply_busy(run);
        let selected = targets
            .iter()
            .find(|target| Some(target.task) == e.workspace.reply_task)
            .or_else(|| targets.last())
            .filter(|_| !active && waiting.is_none());
        let stacked = ui.available_width() < 530.
            || (targets.len() > 1
                && selected.is_some_and(|t| t.history.machine.is_some())
                && ui.available_width() < 770.);
        let reserve = selected.map_or(65., |target| {
            let attachments = self
                .chats
                .get(&target.task)
                .map_or(0., |c| c.team_reply.extra_height());
            130. + attachments + if stacked { 36. } else { 0. }
        });
        let extra = if e.error.is_some() { 46. } else { 0. };
        let reserve = if closed { 0. } else { reserve + extra };
        let height = (ui.available_height() - reserve).max(48.);
        if let Some(action) = timeline::show(
            ui,
            id,
            &entries,
            height,
            &mut e.workspace.markdown,
            timeline::View::Paginated,
        ) {
            action.apply(self, ui.ctx());
            return;
        }
        if closed {
            return;
        }
        if busy || active {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(400));
        }
        ui.add_space(6.);
        if let Some(task) = waiting {
            if ui
                .button("Abrir conversa para responder à solicitação da CLI")
                .clicked()
            {
                self.open_inbox_task(task);
            }
            return;
        }
        let Some(target) = selected else {
            let (label, state) = history::status(&run.steps);
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(state_color(ui, state), label);
                if !active {
                    ui.weak("Nenhuma conversa de etapa disponível para continuar.");
                }
                if ui.button("Ver fluxo").clicked() {
                    e.tab = Tab::Flow;
                }
            });
            return;
        };
        let task = target.task;
        let chat = self.chats.entry(task).or_default();
        let enabled = !busy && self.scan.is_none();
        let history = target.history;
        let local = history.machine.is_none();
        let mut send = false;
        let mut paste = false;
        let mut action = None;
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let edit = chat.team_reply.edit(ui, task, local, &mut paste);
            if e.focus_chat {
                edit.request_focus();
                e.focus_chat = false;
            }
            if edit.changed() {
                e.error = None;
            }
            let shortcut = edit.has_focus()
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
            ui.horizontal(|ui| {
                let valid = enabled && chat.team_reply.ready();
                send = style::primary(ui, "Enviar", valid)
                    .on_hover_text("Ctrl+Enter")
                    .clicked()
                    || (shortcut && valid);
                if history.file_sync.is_some() && ui.small_button("Arquivos da etapa").clicked() {
                    e.machines.files(task);
                }
                paste |= chat.team_reply.paste_button(ui, local);
                let remaining = |ui: &Ui| {
                    if stacked {
                        ui.available_width()
                    } else {
                        (ui.available_width() - 226.).max(48.)
                    }
                };
                if let Some(m) = &history.machine {
                    let width = remaining(ui).min(175.);
                    ui.allocate_ui(egui::vec2(width, 20.), |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(format!("SSH · {}", m.host)).strong())
                                .truncate(),
                        )
                        .on_hover_text(format!(
                            "{} · {} · Somente texto",
                            target.role, m.directory
                        ));
                    });
                }
                let space = remaining(ui);
                if busy || targets.len() == 1 {
                    if local || (busy && space > 100.) {
                        let detail = format!("Na mesma conversa · {}", target.role);
                        let label = if busy {
                            "Aguardando resposta…"
                        } else if space < 300. {
                            "Na mesma conversa"
                        } else {
                            &detail
                        };
                        ui.allocate_ui(egui::vec2(space, 20.), |ui| {
                            ui.add(egui::Label::new(RichText::new(label).weak()).truncate())
                                .on_hover_text(&detail);
                        });
                    }
                } else {
                    egui::ComboBox::from_id_salt(("reply-target", id))
                        .selected_text(target.role)
                        .truncate()
                        .width(space.min(190.))
                        .show_ui(ui, |ui| {
                            for recipient in &targets {
                                if ui
                                    .selectable_label(recipient.task == task, recipient.role)
                                    .clicked()
                                {
                                    e.workspace.reply_task = Some(recipient.task);
                                    e.focus_chat = true;
                                    e.error = None;
                                }
                            }
                        });
                }
                if !stacked {
                    chat.reply_controls(ui, task, history, &mut e.focus_chat, &mut action);
                }
            });
            if stacked {
                ui.horizontal(|ui| {
                    chat.reply_controls(ui, task, history, &mut e.focus_chat, &mut action)
                });
            }
        });
        if let Some(action) = action {
            self.act(action, ui.ctx());
        } else if paste {
            self.paste_clipboard(task, InputSource::TeamReply, ui.ctx());
            e.focus_chat = true;
            e.error = None;
        } else if send {
            let text = chat.team_reply.text.trim().to_owned();
            let agent = history.agent.to_owned();
            e.error = self
                .send_message(task, &agent, Some(&text), InputSource::TeamReply, ui.ctx())
                .err();
            e.focus_chat = true;
            ui.ctx().request_repaint();
        }
    }
}

struct ReplyTarget<'a> {
    task: u64,
    role: &'a str,
    history: &'a History,
}

// Never substitute the project parent, another room or a newly launched task
// for an unavailable worker. The original task owns the native CLI session.
fn reply_session<'a>(project: &'a Project, run: &Run, index: usize) -> Option<(u64, &'a History)> {
    let step = run.steps.get(index)?;
    let (task, chat) = step_session(project, run, step)?;
    (step.state == State::Done
        && run
            .plan
            .get(index)
            .is_none_or(|worker| worker.agent == chat.agent))
    .then_some((task, chat))
}

fn step_session<'a>(project: &'a Project, run: &Run, step: &Receipt) -> Option<(u64, &'a History)> {
    let task = step.task?;
    let meta = project.sessions.get(&task)?;
    let chat = meta.chat.as_ref()?;
    (task != run.parent
        && meta.parent_task == Some(run.parent)
        && meta.team_chat.is_none()
        && !chat.messages.is_empty())
    .then_some((task, chat))
}

fn step_fallback(step: &Receipt, history: Option<&History>) -> String {
    if let Some(error) = &step.error {
        return error.clone();
    }
    history
        .and_then(|history| {
            delegation::last_answer(history)?;
            let text = history.visible_message(history.messages.last()?);
            (!text.trim().is_empty()).then_some(text)
        })
        .map_or_else(|| step.state.label().to_owned(), |text| text.into_owned())
}

fn append_transcript(entries: &mut Vec<Entry>, step: &Receipt, history: &History) {
    // The initial CLI request contains the generated instructions. Its
    // user-facing counterpart is the goal already displayed above the steps.
    let skip = usize::from(
        history.discarded == 0 && history.messages.first().is_some_and(|m| m.author == "Você"),
    );
    for message in history.messages.iter().skip(skip) {
        let text = history.visible_message(message);
        if text.trim().is_empty() && message.attachments.is_empty() {
            continue;
        }
        let user = message.author == "Você";
        entries.push(Entry {
            attachments: message.attachments.clone(),
            author: if user { Author::User } else { Author::Member },
            name: if user {
                message.author.clone()
            } else {
                step.role.clone()
            },
            text: text.into_owned(),
            task: if user { None } else { step.task },
            state: None,
            time: message.sent_at,
        });
    }
    if step.error.is_some()
        || matches!(
            history.outcome,
            Some(Outcome::Failed | Outcome::Interrupted)
        )
    {
        entries.push(Entry {
            attachments: vec![],
            author: Author::Notice,
            name: "Conversa".into(),
            text: step
                .error
                .clone()
                .or_else(|| history.status.clone())
                .unwrap_or_else(|| "Resposta interrompida.".into()),
            task: step.task,
            state: (step.state != State::Done).then_some(step.state),
            time: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{AgentRun, Meta};

    fn saved() -> (Project, Run) {
        let mut project = Project::new(PathBuf::from("/example"));
        let mut team = starter("codex");
        team.steps.truncate(1);
        let mut run = Run::new(1, &team, "Analisar o cadastro", false).unwrap();
        run.steps[0].state = State::Done;
        run.steps[0].task = Some(2);
        let mut meta = Meta::new(
            "Orquestrador".into(),
            AgentRun {
                agent: "codex".into(),
                tool: "Codex CLI".into(),
            },
        );
        meta.parent_task = Some(1);
        let mut chat = History {
            agent: "codex".into(),
            caption: "Codex CLI".into(),
            native_session: Some("original".into()),
            ..History::default()
        };
        chat.append_user("Instruções de execução".into(), Some(10));
        chat.append_reply("Levantamento concluído".into(), Some(11), None);
        meta.chat = Some(chat);
        project.sessions.insert(2, meta);
        (project, run)
    }

    #[test]
    fn continuation_requires_the_worker_of_the_completed_step() {
        let (mut project, mut run) = saved();
        let (task, history) = reply_session(&project, &run, 0).unwrap();
        assert_eq!(task, 2);
        assert_eq!(history.native_session.as_deref(), Some("original"));
        run.steps[0].state = State::AwaitingVerdict;
        assert!(reply_session(&project, &run, 0).is_none());
        assert_eq!(step_session(&project, &run, &run.steps[0]).unwrap().0, 2);
        run.steps[0].state = State::Done;
        run.parent = 3;
        assert!(reply_session(&project, &run, 0).is_none());
        assert!(step_session(&project, &run, &run.steps[0]).is_none());
        run.parent = 1;
        project
            .sessions
            .get_mut(&2)
            .unwrap()
            .chat
            .as_mut()
            .unwrap()
            .agent = "another".into();
        assert!(reply_session(&project, &run, 0).is_none());
        project.sessions.clear();
        assert!(reply_session(&project, &run, 0).is_none());
    }

    #[test]
    fn a_pasted_image_stays_visible_after_an_image_only_reply() {
        let (project, run) = saved();
        let mut chat = project.sessions[&2].chat.clone().unwrap();
        let image = crate::chat::attachment::Attachment {
            name: "print-1.png".into(),
            path: PathBuf::from("/example/print-1.png"),
        };
        chat.append_user_with_files(String::new(), Some(15), vec![image.clone()]);
        let mut entries = Vec::new();
        append_transcript(&mut entries, &run.steps[0], &chat);
        assert_eq!(entries.len(), 2);
        assert!(entries[0].attachments.is_empty());
        assert!(matches!(entries[1].author, Author::User));
        assert_eq!(entries[1].attachments, [image]);
    }

    #[test]
    fn original_instruction_stays_hidden_but_followups_and_replies_remain_visible() {
        let (project, run) = saved();
        let mut chat = project.sessions[&2].chat.clone().unwrap();
        chat.append_user("Continue".into(), Some(12));
        chat.append_reply("Próximo passo".into(), Some(13), None);
        let mut messages = Vec::new();
        append_transcript(&mut messages, &run.steps[0], &chat);
        assert_eq!(
            messages
                .iter()
                .map(|message| message.text.as_str())
                .collect::<Vec<_>>(),
            ["Levantamento concluído", "Continue", "Próximo passo"]
        );
        assert!(matches!(messages[1].author, Author::User));
        assert_eq!(messages[2].task, Some(2));
        chat.messages.drain(0..2);
        chat.discarded = 2;
        messages.clear();
        append_transcript(&mut messages, &run.steps[0], &chat);
        assert_eq!(messages[0].text, "Continue");
    }

    #[test]
    fn reading_a_long_stage_keeps_the_first_response_and_its_file_context() {
        let (project, run) = saved();
        let mut chat = project.sessions[&2].chat.clone().unwrap();
        let text = "**Consulte** `src/pedido.rs:12`";
        chat.append_reply(text.to_owned(), Some(12), None);
        for i in 0..45 {
            chat.append_user(format!("Pergunta {i}"), None);
            chat.append_reply(format!("Resposta {i}"), None, None);
        }
        let mut entries = Vec::new();
        append_transcript(&mut entries, &run.steps[0], &chat);
        assert_eq!(entries.len(), 92);
        assert_eq!(entries[0].text, "Levantamento concluído");
        assert_eq!(entries[1].text, text);
        assert_eq!(entries[1].task, Some(2));
        assert_eq!(entries[1].time, Some(12));
        assert_eq!(entries[2].text, "Pergunta 0");
        assert_eq!(entries[91].text, "Resposta 44");
    }
}
