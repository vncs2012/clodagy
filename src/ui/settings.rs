use super::*;
use style::Icon;

impl App {
    pub(super) fn creating_worktree(&self) -> bool {
        self.creating_team_checkout()
            || matches!(&self.dialog, Some(Dialog::New(form)) if form.creating_worktree())
            || matches!(&self.dialog, Some(Dialog::Delegate(form)) if form.creating_worktree())
            || matches!(&self.dialog, Some(Dialog::HistoryGit(form)) if form.writing())
            || self.comparison.creating_worktree()
    }

    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let (title, icon, width) = match &dialog {
            Dialog::Project(_) => ("Abrir projeto", Some(Icon::Folder), 530.),
            Dialog::LinkProject(_) => ("Vincular a projeto", Some(Icon::Folder), 530.),
            Dialog::TrustClaude { .. } => ("Confiar nesta pasta?", Some(Icon::Alert), 420.),
            Dialog::Rename { .. } => ("Renomear tarefa", Some(Icon::Edit), 420.),
            Dialog::Preview { .. } => ("Preview da tarefa", Some(Icon::Preview), 460.),
            Dialog::HistoryGit(_) => ("Histórico Git da tarefa", Some(Icon::Clock), 790.),
            Dialog::Source(_) => ("Código da tarefa", Some(Icon::Folder), 970.),
            Dialog::AttachmentImage(_) => ("Imagem anexada", Some(Icon::Preview), 990.),
            Dialog::Attachment { .. } => ("Anexar arquivo", Some(Icon::Folder), 530.),
            Dialog::TerminalFile { .. } => {
                ("Inserir caminho no terminal", Some(Icon::Folder), 530.)
            }
            Dialog::Close(_) => ("Fechar esta aba?", Some(Icon::Alert), 420.),
            Dialog::Quit => ("Encerrar o Clodagy?", Some(Icon::Alert), 420.),
            Dialog::Recipes(_) => ("Receitas do projeto", Some(Icon::Agents), 540.),
            Dialog::Ports(_) => ("Portas do servidor", Some(Icon::Preview), 440.),
            Dialog::Switch(_) => ("Trocar agente", Some(Icon::Agents), 478.),
            Dialog::New(_) => ("Nova tarefa", None, 482.),
            Dialog::RegisterCli(form) => (form.title(), Some(Icon::Agents), 520.),
            Dialog::Aside(_) => ("Conversa lateral", None, 520.),
            Dialog::Delegate(_) => ("Delegar subtarefa", None, 460.),
            Dialog::Note(_, _) => ("Resumo da tarefa", Some(Icon::Chat), 420.),
            Dialog::Stop(_) => ("Encerrar este processo?", Some(Icon::Alert), 420.),
            Dialog::StopPersistent(_) => {
                ("Encerrar terminal persistente?", Some(Icon::Alert), 440.)
            }
        };
        let response = style::modal(ctx, title).show(ctx, |ui| {
            if !matches!(dialog, Dialog::New(_)) {
                style::dialog_width(ui, width);
                if let Some(icon) = icon {
                    style::dialog_title(ui, title, icon);
                } else {
                    ui.heading(title);
                }
                ui.add_space(4.);
            }
            self.show_dialog(ui, &mut dialog)
        });
        let creating_worktree = matches!(&dialog, Dialog::New(form) if form.creating_worktree())
            || matches!(&dialog, Dialog::Delegate(form) if form.creating_worktree())
            || matches!(&dialog, Dialog::HistoryGit(form) if form.writing());
        if !response.inner && (creating_worktree || !response.should_close()) {
            self.dialog = Some(dialog);
        }
    }

    fn show_dialog(&mut self, ui: &mut egui::Ui, dialog: &mut Dialog) -> bool {
        let ctx = ui.ctx().clone();
        match dialog {
            Dialog::Project(picker) => match picker.show(ui) {
                Some(folder::Choice::Open(dir)) => {
                    self.state.select_directory(dir);
                    self.dirty = true;
                    self.notice = None;
                    self.page = Page::Work;
                    true
                }
                Some(folder::Choice::Cancel) => true,
                None => false,
            },
            Dialog::LinkProject(form) => self.link_project_form(ui, form),
            Dialog::TrustClaude {
                project,
                task,
                target,
                text,
                folder,
                query,
                source,
            } => {
                ui.label(super::claude_trust::DESCRIPTION);
                ui.add(egui::Label::new(egui::RichText::new(folder.display()).monospace()).wrap());
                let mut confirmed = false;
                let mut cancelled = false;
                style::dialog_actions(ui, |ui| {
                    let label = if query.is_some() {
                        "Confiar e consultar"
                    } else {
                        "Confiar e enviar"
                    };
                    confirmed = style::primary(ui, label, true).clicked();
                    cancelled = ui.add(style::secondary("Cancelar")).clicked();
                });
                if confirmed {
                    let current = self.state.projects.get(*project).and_then(|project| {
                        let meta = project.sessions.get(task)?;
                        super::claude_trust::Folder::resolve(meta.directory(&project.dir)).ok()
                    });
                    if current.as_ref() == Some(folder) {
                        self.claude_trusted.insert(folder.clone());
                        let result = if let Some(query) = *query {
                            self.inspect_cli_in(*project, *task, query, &ctx)
                        } else {
                            self.send_message_in(
                                *project,
                                *task,
                                target,
                                text.as_deref(),
                                source.clone(),
                                &ctx,
                            )
                        };
                        if let Err(error) = result {
                            self.notice = Some(error);
                        }
                    } else {
                        self.notice = Some(super::claude_trust::CHANGED.into());
                    }
                }
                confirmed || cancelled
            }
            Dialog::Switch(form) => {
                egui::ScrollArea::vertical()
                    .id_salt("transfer-scroll")
                    .max_height((ctx.screen_rect().height() - 108.).clamp(230., 500.))
                    .auto_shrink([false, true])
                    .show(ui, |ui| self.transfer_form(ui, form))
                    .inner
            }
            Dialog::New(form) => self.new_task_form(ui, form),
            Dialog::RegisterCli(form) => self.registration_form(ui, form),
            Dialog::Delegate(form) => self.delegation_form(ui, form),
            Dialog::Aside(form) => self.aside_form(ui, form),
            Dialog::Recipes(form) => self.recipes_form(ui, form),
            Dialog::Ports(form) => self.ports_form(ui, form),
            Dialog::Note(run, text) => self.review_note(ui, *run, text),
            Dialog::Preview { id, url, focus } => self.preview_form(ui, *id, url, focus),
            Dialog::HistoryGit(form) => self.git_history_form(ui, form),
            Dialog::Source(viewer) => viewer.show(ui),
            Dialog::AttachmentImage(viewer) => viewer.show(ui),
            Dialog::Attachment { task, picker } => match picker.show_for(
                ui,
                "Selecione o arquivo que será anexado à mensagem.",
                "Anexar arquivo",
            ) {
                Some(folder::Choice::Open(path)) => {
                    self.attach_files(*task, super::file_drop::Files::Paths(vec![path]), &ctx);
                    true
                }
                Some(folder::Choice::Cancel) => true,
                None => false,
            },
            Dialog::TerminalFile { task, run, picker } => match picker.show_for(
                ui,
                "Selecione um arquivo para inserir o caminho no terminal.",
                "Inserir caminho",
            ) {
                Some(folder::Choice::Open(path)) => {
                    if let Some(session) = self.sessions.get(run)
                        && let Err(error) = crate::terminal::insert_paths(session, &[path])
                    {
                        self.notice = Some(error.into());
                    }
                    self.focus = Some(*task);
                    true
                }
                Some(folder::Choice::Cancel) => {
                    self.focus = Some(*task);
                    true
                }
                None => false,
            },
            Dialog::Rename { id, name, focus } => {
                let label = ui.strong("Nome da tarefa");
                let field = ui
                    .add(
                        egui::TextEdit::singleline(name)
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::symmetric(9, 7)),
                    )
                    .labelled_by(label.id);
                if *focus && !ui.is_sizing_pass() && ui.is_enabled() {
                    field.request_focus();
                    *focus = false;
                }
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let valid = !name.trim().is_empty();
                let mut saved = false;
                let mut cancelled = false;
                style::dialog_actions(ui, |ui| {
                    saved = style::primary(ui, "Salvar nome", valid).clicked() || (enter && valid);
                    cancelled = ui.add(style::secondary("Cancelar")).clicked();
                });
                if saved
                    && let Some(meta) = self.state.projects[self.state.current].sessions.get_mut(id)
                {
                    meta.name = name.trim().into();
                    self.dirty = true;
                }
                saved || cancelled
            }
            Dialog::Close(id) => {
                if self.state.projects[self.state.current]
                    .sessions
                    .get(id)
                    .is_some_and(|m| !m.persistent.is_empty())
                {
                    ui.label("O terminal persistente continuará no tmux e ficará disponível em Terminais persistentes. As outras sessões desta aba serão encerradas.");
                    return confirmation(ui, "Desconectar e fechar aba", "Manter aberta", || {
                        self.close(*id)
                    });
                }
                if self.state.projects[self.state.current]
                    .sessions
                    .get(id)
                    .is_some_and(|task| task.chat.is_some())
                {
                    ui.label("Os processos desta aba serão encerrados. A conversa e o histórico ficam salvos no projeto.");
                } else {
                    ui.label("Os processos deste terminal serão encerrados.");
                }
                confirmation(ui, "Encerrar e fechar aba", "Manter aberta", || {
                    self.close(*id)
                })
            }
            Dialog::Stop(run) => {
                ui.label("Os demais terminais da tarefa continuarão disponíveis.");
                confirmation(ui, "Encerrar processo", "Cancelar", || {
                    if let Some(session) = self.sessions.get(run) {
                        session.stop();
                    }
                })
            }
            Dialog::StopPersistent(key) => {
                ui.label("O tmux encerrará a sessão e os programas associados ao terminal. Para continuar depois, use Desconectar.");
                confirmation(ui, "Encerrar sessão", "Cancelar", || {
                    self.stop_persistent(key.clone(), &ctx)
                })
            }
            Dialog::Quit => {
                ui.label("As sessões comuns e o preview serão encerrados. Projetos, abas e conversas serão salvos.");
                if self
                    .state
                    .projects
                    .iter()
                    .any(|p| p.sessions.values().any(|m| !m.persistent.is_empty()))
                {
                    ui.label("Os terminais persistentes em execução continuarão no tmux.");
                }
                confirmation(ui, "Encerrar e sair", "Continuar trabalhando", || {
                    self.quit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                })
            }
        }
    }
}

fn confirmation(ui: &mut egui::Ui, confirm: &str, cancel: &str, action: impl FnOnce()) -> bool {
    let mut confirmed = false;
    let mut cancelled = false;
    style::dialog_actions(ui, |ui| {
        confirmed = style::destructive(ui, confirm).clicked();
        cancelled = ui.add(style::secondary(cancel)).clicked();
    });
    if confirmed {
        action();
    }
    confirmed || cancelled
}
