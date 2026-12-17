//! Switch the local CLI attached to a task. The tab always keeps its own identity.
use super::{App, Dialog, style};
use crate::{
    session::{Session, Status},
    workspace::AgentRun,
};
use eframe::egui;

const NOTE_LIMIT: usize = 12000;
pub(super) struct Transfer {
    task: u64,
    source: u64,
    target: String,
    summary: String,
    error: Option<String>,
    starting: Option<(Session, AgentRun)>,
}

impl App {
    pub(super) fn open_transfer(&mut self, task: u64) {
        let Some(meta) = self
            .state
            .projects
            .get(self.state.current)
            .and_then(|p| p.sessions.get(&task))
        else {
            return;
        };
        let (source, _) = meta.active_run(task);
        self.dialog = Some(Dialog::Switch(Transfer {
            task,
            source,
            target: String::new(),
            summary: String::new(),
            error: None,
            starting: None,
        }));
    }
    fn finish_transfer(
        &mut self,
        form: &mut Transfer,
        new: Option<(Session, AgentRun)>,
        existing: Option<u64>,
    ) {
        let run = existing.unwrap_or_else(|| self.state.id());
        let p = &mut self.state.projects[self.state.current];
        let meta = p.sessions.get_mut(&form.task).unwrap();
        if let Some((session, agent)) = new {
            meta.add_run(run, agent);
            self.sessions.insert(run, session);
        } else {
            meta.select_run(form.task, run);
        }
        if !form.summary.trim().is_empty() {
            self.notes.insert(run, std::mem::take(&mut form.summary));
        }
        p.select(form.task);
        self.focus = Some(form.task);
        self.dirty = true;
        self.notice = None;
    }
    pub(super) fn transfer_form(&mut self, ui: &mut egui::Ui, form: &mut Transfer) -> bool {
        let project = &self.state.projects[self.state.current];
        let Some(meta) = project.sessions.get(&form.task) else {
            return true;
        };
        let (source, runner) = meta.active_run(form.task);
        let source_agent = runner.agent.clone();
        if source != form.source {
            return true;
        }
        ui.label(egui::RichText::new(&meta.name).font(style::title_font(18.)));
        let dir = meta.directory(&project.dir).to_path_buf();
        ui.weak(format!("{}  ·  {}", runner.tool, dir.display()));
        if let Some((s, _)) = &form.starting {
            match s.status() {
                Status::Starting | Status::Stopping => {
                    ui.label("Iniciando o terminal de destino…");
                    return ui.button("Cancelar troca").clicked();
                }
                Status::Failed(e) => {
                    form.error = Some(e);
                    form.starting = None;
                }
                Status::Ended(code) if code != 0 => {
                    form.error = Some(format!(
                        "A CLI encerrou durante a abertura (código {code}). {}",
                        crate::terminal::excerpt(s)
                            .chars()
                            .take(340)
                            .collect::<String>()
                    ));
                    form.starting = None;
                }
                Status::Live(_) | Status::Ended(_) => {
                    let ready = form.starting.take();
                    self.finish_transfer(form, ready, None);
                    return true;
                }
            }
        }
        ui.add_space(5.);
        let mut found = false;
        ui.strong("Continuar com");
        let mut picked = None;
        egui::ScrollArea::vertical()
            .id_salt("destinations")
            .max_height(116.)
            .show(ui, |ui| {
                for a in self
                    .catalog
                    .agents
                    .iter()
                    .filter(|a| a.ready && a.id != source_agent)
                {
                    found = true;
                    let caption = format!("{}  ·  {}", a.name, a.profile_label());
                    if ui
                        .selectable_label(form.target == a.id, caption)
                        .on_hover_text(
                            a.exe
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_default(),
                        )
                        .clicked()
                    {
                        picked = Some(a.id.clone());
                    }
                }
            });
        if let Some(target) = picked {
            form.target = target;
            form.error = None;
        }
        if !found {
            ui.label(if self.scan.is_some() {
                "Verificando as CLIs locais…"
            } else {
                "Cadastre outra CLI ou perfil em Agentes locais."
            });
        }
        let reusable = meta
            .runs(form.task)
            .filter(|(id, r)| {
                r.agent == form.target
                    && self
                        .sessions
                        .get(id)
                        .is_some_and(|s| matches!(s.status(), Status::Live(_)))
            })
            .map(|(id, _)| id)
            .last();
        if reusable.is_some() {
            ui.weak("O terminal deste perfil já está aberto nesta tarefa.");
        }
        ui.add_space(4.);
        ui.strong("Resumo para o próximo agente (opcional)");
        ui.label("Os arquivos da pasta já estão disponíveis. Escolha o contexto da conversa que deseja levar.");
        if let Some(s) = self.sessions.get(&source)
            && ui
                .small_button("Incluir trecho do terminal anterior")
                .on_hover_text("Usa a seleção ou as últimas 60 linhas disponíveis para revisão.")
                .clicked()
        {
            let text = crate::terminal::excerpt(s);
            let left = NOTE_LIMIT.saturating_sub(form.summary.chars().count());
            if left > 1 && !text.is_empty() {
                if !form.summary.is_empty() {
                    form.summary.push('\n');
                }
                form.summary.extend(text.chars().take(left - 1));
            }
        }
        ui.add(
            egui::TextEdit::multiline(&mut form.summary)
                .desired_width(f32::INFINITY)
                .desired_rows(3)
                .char_limit(NOTE_LIMIT)
                .hint_text("Objetivo, o que já foi feito e o próximo passo…"),
        );
        let chat_target = self
            .catalog
            .agents
            .iter()
            .find(|a| a.id == form.target && crate::chat::Adapter::for_agent(a).is_some());
        if let Some(a) = chat_target {
            let caption = a.caption();
            let target = a.id.clone();
            let review = meta
                .chat
                .as_ref()
                .is_some_and(|h| h.count() > 0 && h.agent != target);
            if review {
                ui.label("Confira a seleção de mensagens e o trecho do terminal antes de continuar nesta tarefa.");
            }
            let label = if review {
                format!("Revisar contexto para {caption}")
            } else if form.summary.trim().is_empty() {
                format!("Abrir conversa com {caption}")
            } else {
                format!("Enviar trecho para {caption}")
            };
            if style::primary(ui, &label, self.scan.is_none()).clicked() {
                if review {
                    self.visit_chat(form.task);
                    self.chats
                        .entry(form.task)
                        .or_default()
                        .open_transfer_with_objective(
                            Some(target),
                            std::mem::take(&mut form.summary),
                        );
                    return true;
                }
                match self.send_chat(form.task, &target, Some(&form.summary), ui.ctx()) {
                    Ok(()) => return true,
                    Err(e) => form.error = Some(e),
                }
            }
        } else {
            ui.weak("O terminal anterior continua disponível. Você escolhe quando colar o resumo no destino.");
        }
        if let Some(err) = &form.error {
            ui.colored_label(ui.visuals().error_fg_color, err);
        }
        let ready = self.scan.is_none()
            && self
                .catalog
                .agents
                .iter()
                .any(|a| a.ready && a.id == form.target && a.id != source_agent);
        let (go, cancel) = ui
            .horizontal(|ui| {
                (
                    ui.add_enabled(ready, egui::Button::new("Continuar no terminal"))
                        .clicked(),
                    ui.button("Cancelar").clicked(),
                )
            })
            .inner;
        if go {
            if let Some(id) = reusable {
                self.finish_transfer(form, None, Some(id));
                return true;
            }
            match self.spawn_agent(ui.ctx(), &form.target, false, &dir) {
                Ok(run) => {
                    form.starting = Some(run);
                    ui.ctx().request_repaint();
                }
                Err(e) => form.error = Some(e),
            }
        }
        cancel
    }
    pub(super) fn review_note(&mut self, ui: &mut egui::Ui, run: u64, text: &mut String) -> bool {
        ui.label("Quando a CLI estiver no campo de mensagem, cole o resumo. Confira o texto no terminal e use Enter para enviar.");
        egui::ScrollArea::vertical()
            .id_salt("summary-editor")
            .max_height(155.)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(text)
                        .desired_width(f32::INFINITY)
                        .desired_rows(5)
                        .char_limit(NOTE_LIMIT),
                )
            });
        let ready = self
            .sessions
            .get(&run)
            .is_some_and(|s| matches!(s.status(), Status::Live(_)))
            && !text.trim().is_empty();
        let (paste, discard) = ui
            .horizontal(|ui| {
                (
                    style::primary(ui, "Colar no terminal", ready).clicked(),
                    ui.button("Descartar resumo").clicked(),
                )
            })
            .inner;
        if paste && let Some(s) = self.sessions.get(&run) {
            match crate::terminal::insert_note(s, text) {
                Ok(()) => {
                    self.notes.remove(&run);
                    let project = &mut self.state.projects[self.state.current];
                    let task = project
                        .sessions
                        .iter()
                        .find(|(id, m)| m.active_run(**id).0 == run)
                        .map(|(id, _)| *id);
                    if let Some(id) = task {
                        project.select(id);
                        self.focus = Some(id);
                        self.dirty = true;
                    }
                    return true;
                }
                Err(e) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            }
        }
        if discard {
            self.notes.remove(&run);
            return true;
        }
        // Keep the edited draft if the user returns to the terminal to complete login.
        if self.notes.get(&run) != Some(text) {
            self.notes.insert(run, text.clone());
        }
        ui.button("Voltar ao terminal").clicked()
    }
}
