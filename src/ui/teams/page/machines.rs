use super::*;
use crate::{machine::Machine, workspace::Project};
use std::thread::JoinHandle;
mod changes;
pub(super) use changes::Preparation;

#[derive(Default)]
pub(super) struct Manager {
    open: bool,
    changes: Option<changes::Review>,
    form: Machine,
    editing: Option<usize>,
    removing: Option<usize>,
    probe: Option<JoinHandle<Result<(), String>>>,
    message: Option<Result<String, String>>,
}

impl Manager {
    pub(super) fn button(&mut self, ui: &mut Ui) {
        if ui
            .small_button("Máquinas")
            .on_hover_text("Destinos SSH deste projeto")
            .clicked()
        {
            self.open = true;
        }
    }

    pub(super) fn files(&mut self, task: u64) {
        self.open = true;
        self.changes = Some(changes::Review::new(task));
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        project: &mut Project,
        busy: impl Fn(u64) -> bool,
    ) -> bool {
        if !self.open {
            return false;
        }
        if let Some(view) = &mut self.changes {
            if view.show(ctx, project, &busy) {
                *self = Self::default();
            }
            return false;
        }
        if self.probe.as_ref().is_some_and(JoinHandle::is_finished) {
            let result = self
                .probe
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Teste interrompido.".into()));
            self.message = Some(
                result.map(|_| format!("{} · Conexão, pasta e CLI verificadas.", self.form.host)),
            );
        }
        let mut close = false;
        let mut dirty = false;
        let modal = style::modal(ctx, "machines").show(ctx, |ui| {
            style::dialog_width(ui, 570.);
            style::dialog_title(ui, "Máquinas de execução", style::Icon::Workspace);
            ui.weak(format!("{} · O padrão de cada etapa é este computador.", project.name()));
            ui.add_space(8.);
            egui::ScrollArea::vertical().max_height((ctx.screen_rect().height()-200.).max(140.)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add_enabled_ui(self.probe.is_none(), |ui| {
                    if let Some(i) = self.removing {
                        ui.label("Remover este destino? As conversas ficam salvas. Novos envios a ele serão bloqueados.");
                        ui.horizontal(|ui| {
                            if style::destructive(ui,"Remover destino").clicked() {
                                project.machines.remove(i);
                                *self = Self {open:true, ..Default::default()};
                                dirty = true;
                            }
                            if ui.button("Cancelar").clicked() { self.removing = None; }
                        });
                        return;
                    }
                    if let Some(task) = changes::list(ui, project) {
                        self.files(task);
                    }
                    for (i, machine) in project.machines.iter().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.strong(machine.label());
                                if ui.small_button("Editar").clicked() {
                                    self.form = machine.clone();
                                    self.editing = Some(i);
                                    self.message = None;
                                }
                                if ui.small_button("Remover").clicked() { self.removing = Some(i); }
                            });
                            ui.weak(&machine.directory);
                        });
                    }
                    if !project.machines.is_empty() {ui.separator();}
                    ui.strong(if self.editing.is_some() {"Editar destino"} else {"Adicionar destino SSH"});
                    ui.weak("Use um host já conhecido pelo OpenSSH, com acesso sem senha interativa. Configure usuário, porta e chave em ~/.ssh/config.");
                    let before = self.form.clone();
                    egui::Grid::new("machine-fields").num_columns(2).spacing([12.,8.]).show(ui, |ui| {
                        ui.label("Host ou alias");
                        ui.add(TextEdit::singleline(&mut self.form.host).hint_text("notebook").char_limit(128).desired_width(350.));
                        ui.end_row();
                        ui.label("Pasta remota");
                        ui.add(TextEdit::singleline(&mut self.form.directory).hint_text("/home/dev/projeto").char_limit(1024).desired_width(350.));
                        ui.end_row();
                        ui.label("Agente");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut self.form.family, "codex".into(), "Codex");
                            ui.selectable_value(&mut self.form.family, "claude".into(), "Claude Code");
                        });
                        ui.end_row();
                        ui.label("Executável");
                        ui.add(TextEdit::singleline(&mut self.form.executable).hint_text("Opcional · caminho absoluto da CLI").char_limit(1024).desired_width(350.));
                        ui.end_row();
                        ui.label("Skill remota");
                        ui.add(TextEdit::singleline(&mut self.form.skill).hint_text("Opcional · /home/dev/skill/SKILL.md").char_limit(1024).desired_width(350.));
                        ui.end_row();
                    });
                    if self.form != before { self.message = None; }
                    ui.add_space(6.);
                    ui.weak("O teste verifica o acesso, a pasta, o executável e a skill informada. A CLI deve estar autenticada no destino.");
                    let valid = self.form.validate();
                    ui.horizontal_wrapped(|ui| {
                        if style::primary(ui, "Salvar destino", valid.is_ok()).clicked() {
                            if project.machines.iter().enumerate().any(|(i,m)| Some(i)!=self.editing && m.host == self.form.host && m.family == self.form.family) {
                                self.message = Some(Err("Destino já cadastrado. Use Editar para mudar a pasta ou a CLI.".into()));
                            } else {
                                let label = self.form.label();
                                if let Some(i) = self.editing.take() {
                                    project.machines[i] = std::mem::take(&mut self.form);
                                } else {
                                    project.machines.push(std::mem::take(&mut self.form));
                                }
                                self.message = Some(Ok(format!("{label} salvo. Escolha a máquina ao revisar a execução.")));
                                dirty = true;
                            }
                        }
                        if ui.add_enabled(valid.is_ok(), egui::Button::new("Testar conexão")).clicked() {
                            let machine = self.form.clone();
                            let ctx = ctx.clone();
                            self.message = None;
                            self.probe = Some(std::thread::spawn(move || {
                                let result = machine.probe();
                                ctx.request_repaint();
                                result
                            }));
                        }
                        if self.editing.is_some() && ui.button("Cancelar edição").clicked() {
                            *self = Self {open:true, ..Default::default()};
                        }
                    });
                    if let Err(error) = valid && self.form != Machine::default() {
                        ui.weak(error);
                    }
                });
                if self.probe.is_some() {
                    ui.horizontal(|ui| { ui.spinner(); ui.label("Testando conexão SSH…"); });
                }
                match &self.message {
                    Some(Ok(s)) => {ui.label(s);}
                    Some(Err(s)) => {ui.colored_label(ui.visuals().warn_fg_color, s);}
                    None => {}
                }
            });
            style::dialog_actions(ui, |ui| { close = ui.button("Fechar").clicked(); });
        });
        if modal.should_close() || close {
            *self = Self::default();
        }
        dirty
    }
}

pub(super) fn review(ui: &mut Ui, live: &mut Launch, project: &Project) {
    if project.machines.is_empty() && live.machines.is_empty() {
        return;
    }
    style::settings_card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.strong("Máquinas de execução");
        for (i, step) in live.team.steps.iter().enumerate() {
            let mut selected = live.machines.get(&i).cloned();
            ui.horizontal_wrapped(|ui| {
                let label = selected.as_ref().map_or_else(|| "Neste computador".into(), Machine::label);
                egui::ComboBox::from_id_salt(("machine",i)).width(205.).selected_text(label).show_ui(ui, |ui| {
                    ui.selectable_value(&mut selected, None, "Neste computador");
                    for target in project.machines.iter().filter(|m| m.family == live.profiles[i].family) {
                        ui.selectable_value(&mut selected, Some(target.clone()), target.label()).on_hover_text(&target.directory);
                    }
                });
                ui.label(format!("{}  {}", i+1, step.role));
                if selected.is_some() && selected.as_ref() == live.machines.get(&i) {
                    let mut enabled = live.file_sync.stages.contains(&i);
                    if ui.checkbox(&mut enabled,"Sincronizar Git").on_hover_text("Preparar uma cópia isolada com as mudanças rastreadas deste projeto").changed() {
                        live.machines_approved = false;
                        if enabled { live.file_sync.stages.insert(i); }
                        else { live.file_sync.stages.remove(&i); }
                    }
                }
                if !project.machines.iter().any(|m| m.family == live.profiles[i].family) {
                    ui.weak("Sem destino compatível");
                }
            });
            if selected.as_ref() != live.machines.get(&i) {
                live.machines_approved = false;
                live.file_sync.stages.remove(&i);
                if let Some(m) = selected {
                    live.machines.insert(i, m);
                } else {
                    live.machines.remove(&i);
                }
            }
            if let Some(m) = live.machines.get(&i) {
                ui.monospace(format!("SSH · {} · {}", m.directory, m.program()));
                if step.skill_entry.is_some() { ui.weak(format!("Skill remota · {}", m.skill)); }
            }
        }
        changes::outgoing(ui,live);
        if !live.machines.is_empty() {
            ui.weak("O pedido, as referências e as respostas compartilhadas vão para a CLI do destino. Ela usa sua própria conta, configuração e permissões. Só as etapas marcadas recebem arquivos.");
            let ready = live.file_sync.stages.is_empty() || live.file_sync.snapshot.is_some();
            ui.add_enabled(ready,egui::Checkbox::new(&mut live.machines_approved, if live.file_sync.stages.is_empty() {
                "Confio nas pastas remotas e autorizo o envio por SSH nesta rodada"
            } else {
                "Revisei os arquivos e autorizo o envio por SSH aos destinos marcados"
            }));
        }
    });
}
