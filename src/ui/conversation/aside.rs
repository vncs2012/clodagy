use super::{App, Conversation, History, InputSource, displayed_text};
use crate::chat::activity::Activity;
use crate::ui::{Dialog, TaskFocus, claude_trust::Folder, delegation, new_task, style};
use eframe::egui;
use std::path::PathBuf;

const EXCERPT_BYTES: usize = 4096;
const RECENT_ENTRIES: usize = 6;
const DRAFT_CHARS: usize = 16_000;
const CONTEXT_HEADER: &str = "\n\nTrechos selecionados da conversa principal:\n";

pub(in crate::ui) struct Form {
    parent: u64,
    target: String,
    directory: PathBuf,
    folder: Folder,
    profile: Option<u64>,
    excerpts: Vec<Excerpt>,
    context: String,
    question: String,
    error: Option<String>,
}

struct Excerpt {
    label: String,
    text: String,
}

fn message_text(author: &str, text: &str) -> String {
    format!(
        "{author}\n{}",
        crate::chat::excerpt(text.trim(), EXCERPT_BYTES - "\n[…]\n".len())
    )
}

fn activity_text(item: &Activity) -> String {
    if item.detail.is_empty() {
        format!("{} · {}", item.kind, item.state.label())
    } else {
        format!("{} · {}\n{}", item.kind, item.state.label(), item.detail)
    }
}

pub(super) fn open_button(ui: &mut egui::Ui, parent: u64, action: &mut Option<super::Action>) {
    if ui.small_button("Conversa lateral…").clicked() {
        *action = Some(super::Action::OpenAside(parent, None));
    }
}

pub(super) fn message_button(
    ui: &mut egui::Ui,
    parent: u64,
    action: &mut Option<super::Action>,
    author: &str,
    text: &str,
) {
    if !text.trim().is_empty()
        && ui
            .small_button("Perguntar sobre este trecho…")
            .on_hover_text("Revisar o trecho em uma conversa lateral")
            .clicked()
    {
        *action = Some(super::Action::OpenAside(
            parent,
            Some(message_text(author, text)),
        ));
    }
}

pub(super) fn activity_button(
    ui: &mut egui::Ui,
    parent: u64,
    action: &mut Option<super::Action>,
    item: &Activity,
) {
    if ui.small_button("Perguntar sobre esta atividade…").clicked() {
        *action = Some(super::Action::OpenAside(parent, Some(activity_text(item))));
    }
}

fn recent(history: &History, chat: Option<&Conversation>) -> Vec<Excerpt> {
    let mut excerpts = Vec::new();
    if let Some(chat) = chat {
        let text = displayed_text(&chat.text, &chat.preview_text);
        if !text.trim().is_empty() {
            excerpts.push(Excerpt {
                label: "Resposta em andamento".into(),
                text: message_text(&history.caption, &text),
            });
        }
    }
    excerpts.extend(
        history
            .messages
            .iter()
            .rev()
            .filter(|message| !message.text.trim().is_empty())
            .take(RECENT_ENTRIES)
            .map(|message| Excerpt {
                label: format!("Mensagem · {}", message.author),
                text: message_text(&message.author, &message.text),
            }),
    );
    if let Some(chat) = chat {
        excerpts.extend(
            chat.activity
                .iter()
                .rev()
                .take(RECENT_ENTRIES)
                .map(|row| Excerpt {
                    label: format!("Atividade · {}", row.item.kind),
                    text: activity_text(&row.item),
                }),
        );
    }
    excerpts
}

fn prompt(question: &str, context: &str) -> Result<String, &'static str> {
    let question = question.trim();
    if question.is_empty() {
        return Err("Escreva uma pergunta.");
    }
    let context = context.trim();
    let text = if context.is_empty() {
        question.to_owned()
    } else {
        format!("{question}{CONTEXT_HEADER}{context}")
    };
    if text.len() > crate::chat::MAX_PROMPT_BYTES || text.chars().count() > DRAFT_CHARS {
        return Err("A pergunta e o contexto devem somar até 16.000 caracteres e 64 kB.");
    }
    Ok(text)
}

impl Conversation {
    pub(in crate::ui) fn close_worker(&mut self) {
        self.inspected_member = None;
        self.review = None;
    }
}

impl App {
    pub(in crate::ui) fn open_aside(&mut self, parent: u64, context: Option<String>) {
        let Some((meta, project_dir)) = self
            .state
            .projects
            .get(self.state.current)
            .and_then(|project| Some((project.sessions.get(&parent)?, &project.dir)))
        else {
            return;
        };
        if meta.team_chat.is_some() {
            self.notice =
                Some("Abra uma conversa individual para fazer uma pergunta lateral.".into());
            return;
        }
        let Some(history) = meta.chat.as_ref() else {
            return;
        };
        let directory = meta.directory(project_dir).to_owned();
        let Ok(folder) = Folder::resolve(&directory) else {
            self.notice = Some("A pasta da conversa está indisponível.".into());
            return;
        };
        let profile = self
            .catalog
            .agents
            .iter()
            .find(|agent| agent.id == history.agent)
            .map(super::queue::profile_identity);
        self.dialog = Some(Dialog::Aside(Box::new(Form {
            parent,
            target: history.agent.clone(),
            directory,
            folder,
            profile,
            excerpts: recent(history, self.chats.get(&parent)),
            context: context.unwrap_or_default(),
            question: String::new(),
            error: None,
        })));
    }

    fn aside_history(&self, form: &Form) -> Result<&History, &'static str> {
        let project = self
            .state
            .projects
            .get(self.state.current)
            .ok_or("Projeto indisponível.")?;
        let meta = project
            .sessions
            .get(&form.parent)
            .ok_or("Conversa principal indisponível.")?;
        let history = meta
            .chat
            .as_ref()
            .filter(|_| meta.team_chat.is_none())
            .ok_or("Conversa principal indisponível.")?;
        if history.agent != form.target || meta.directory(&project.dir) != form.directory {
            return Err("O perfil ou a pasta da conversa mudou. Reabra a conversa lateral.");
        }
        if self.scan.is_some() {
            return Err("Aguarde a verificação das CLIs.");
        }
        if !self
            .catalog
            .agents
            .iter()
            .any(|agent| agent.id == form.target && delegation::can_execute(agent, history))
        {
            return Err("O perfil principal está indisponível para uma nova sessão separada.");
        }
        Ok(history)
    }

    pub(in crate::ui) fn aside_form(&mut self, ui: &mut egui::Ui, form: &mut Form) -> bool {
        let available = self.aside_history(form);
        if let Ok(history) = available {
            ui.strong(&history.caption);
        }
        ui.add(egui::Label::new(form.folder.display()).wrap());
        ui.weak(
            "Uma nova sessão da CLI usa o mesmo perfil e suas permissões nesta pasta compartilhada. A pergunta e os trechos contam como tokens de entrada.",
        );

        egui::ScrollArea::vertical()
            .id_salt(("aside-form", form.parent))
            .max_height((ui.ctx().screen_rect().height() - 215.).max(120.))
            .show(ui, |ui| {
                ui.strong("Pergunta");
                ui.add(
                    egui::TextEdit::multiline(&mut form.question)
                        .id_salt("aside-question")
                        .desired_width(f32::INFINITY)
                        .desired_rows(2)
                        .char_limit(DRAFT_CHARS)
                        .hint_text("O que você quer perguntar?"),
                );
                if !form.excerpts.is_empty() {
                    ui.collapsing("Escolher trechos recentes", |ui| {
                        for (index, excerpt) in form.excerpts.iter().enumerate() {
                            ui.push_id(index, |ui| {
                                ui.horizontal(|ui| {
                                    let separation =
                                        if form.context.is_empty() { "" } else { "\n\n" };
                                    let fits = form.context.chars().count()
                                        + separation.len()
                                        + excerpt.text.chars().count()
                                        <= DRAFT_CHARS;
                                    if ui
                                        .add_enabled(fits, egui::Button::new("Incluir"))
                                        .on_hover_text(&excerpt.label)
                                        .clicked()
                                    {
                                        form.context.push_str(separation);
                                        form.context.push_str(&excerpt.text);
                                        form.error = None;
                                    }
                                    let preview =
                                        excerpt.text.lines().nth(1).unwrap_or(&excerpt.text);
                                    ui.add(
                                        egui::Label::new(format!(
                                            "{} · {}",
                                            excerpt.label, preview
                                        ))
                                        .truncate(),
                                    )
                                    .on_hover_text(&excerpt.text);
                                });
                            });
                        }
                    });
                }
                ui.strong("Contexto a enviar");
                ui.add(
                    egui::TextEdit::multiline(&mut form.context)
                        .id_salt("aside-context")
                        .desired_width(f32::INFINITY)
                        .desired_rows(4)
                        .char_limit(DRAFT_CHARS)
                        .hint_text("Opcional. Inclua trechos acima ou cole texto aqui."),
                );
            });

        let text = prompt(&form.question, &form.context);
        let problem = available.err().or_else(|| {
            (!form.question.trim().is_empty())
                .then(|| text.as_ref().err().copied())
                .flatten()
        });
        if let Some(error) = problem.or(form.error.as_deref()) {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let mut send = false;
        let mut cancel = false;
        style::dialog_actions(ui, |ui| {
            send = style::primary(
                ui,
                "Iniciar conversa lateral",
                problem.is_none() && text.is_ok(),
            )
            .clicked();
            cancel = ui.add(style::secondary("Cancelar")).clicked();
        });
        if send && let Ok(text) = text {
            match self.start_aside(form, &text, ui.ctx()) {
                Ok(()) => return true,
                Err(error) => form.error = Some(error),
            }
        }
        cancel
    }

    fn start_aside(
        &mut self,
        form: &Form,
        prompt: &str,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let parent = self.aside_history(form)?;
        let profile = self
            .catalog
            .agents
            .iter()
            .find(|agent| agent.id == form.target)
            .map(super::queue::profile_identity);
        if Folder::resolve(&form.directory).as_ref().ok() != Some(&form.folder)
            || profile != form.profile
        {
            return Err(
                "O perfil ou a pasta mudou desde a prévia. Reabra a conversa lateral.".into(),
            );
        }
        let (model, effort) = (parent.model.clone(), parent.effort.clone());
        let title = form.question.trim().lines().next().unwrap_or_default();
        let title = format!(
            "Conversa lateral · {}",
            title.chars().take(48).collect::<String>()
        );
        let project = self.state.current;
        let task = self.create_task(
            ctx,
            &form.target,
            &title,
            new_task::Mode::Chat,
            new_task::TaskLocation::Subtask {
                reserved: None,
                project,
                parent: form.parent,
                isolated: None,
            },
            TaskFocus::PreserveDesktop,
        )?;
        if let Some(meta) = self.state.projects[project].sessions.get_mut(&task) {
            meta.conversation_aside = true;
            if let Some(history) = &mut meta.chat {
                history.model = model;
                history.effort = effort;
                history.memory_key = None;
            }
        }
        self.chats
            .entry(task)
            .or_default()
            .set_draft(prompt.to_owned());
        self.close_preview(form.parent);
        self.chats.entry(form.parent).or_default().open_worker(task);
        if let Err(error) = self.send_message_in(
            project,
            task,
            &form.target,
            Some(prompt),
            InputSource::Sidebar,
            ctx,
        ) {
            self.notice = Some(error);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::activity::State;
    use crate::ui::conversation::Row;

    #[test]
    fn question_uses_only_the_reviewed_context_and_omits_an_empty_context() {
        assert_eq!(prompt("Pergunta", ""), Ok("Pergunta".into()));
        assert_eq!(
            prompt("  Pergunta   ", "Trecho editado"),
            Ok("Pergunta\n\nTrechos selecionados da conversa principal:\nTrecho editado".into()),
        );
        assert!(prompt("  ", "Trecho").is_err());
        assert!(prompt("Pergunta", &"á".repeat(DRAFT_CHARS)).is_err());
    }

    #[test]
    fn recent_context_is_bounded_and_comes_from_visible_items() {
        let mut history = History::default();
        history.append("Você".into(), "Mensagem antiga".into());
        for i in 0..RECENT_ENTRIES {
            history.append("Você".into(), format!("Mensagem recente {i}"));
        }
        let mut chat = Conversation::with_draft("Rascunho privado");
        chat.text = "Resposta até agora".into();
        std::sync::Arc::make_mut(&mut chat.activity).push_back(Row {
            anchor: history.count(),
            offset: 0,
            item: Activity::new("1", "Terminal", "Validar a tarefa", State::Running),
        });
        let excerpts = recent(&history, Some(&chat));
        assert_eq!(excerpts.len(), RECENT_ENTRIES + 2);
        assert!(excerpts[0].text.ends_with("Resposta até agora"));
        assert!(excerpts.last().unwrap().text.ends_with("Validar a tarefa"));
        assert!(excerpts.iter().all(|excerpt| {
            !excerpt.text.contains("Mensagem antiga") && !excerpt.text.contains("Rascunho privado")
        }));
        let long = message_text("Codex", &"💡".repeat(2_000));
        assert!(long.len() <= EXCERPT_BYTES + "Codex\n".len());
        assert!(long.contains("[…]"));
    }
}
