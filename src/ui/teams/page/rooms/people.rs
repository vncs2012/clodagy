use super::*;
use crate::{
    chat::display_time,
    remote::{Server, sharing::Scope},
    team::collaboration::{Discussion, MAX_CHARS},
    ui::teams::sharing::discussion,
};

#[derive(Default)]
pub(super) struct Panel {
    scope: Option<Scope>,
    name: String,
    duration: usize,
    allow: bool,
    draft: String,
    notice: Option<Result<&'static str, &'static str>>,
    error: Option<&'static str>,
}

impl App {
    pub(super) fn people_page(&mut self, ui: &mut Ui, e: &mut Editor, id: u64) {
        if let Some(server) = &self.remote {
            server.retain_guests(|scope| scope.project(&self.state.projects).is_some());
        }
        let room = e.room.is_some();
        let Some(messages) = discussion(&mut self.state.projects[self.state.current], id, room)
        else {
            return;
        };
        let scope = Scope {
            task: id,
            room,
            discussion: messages.id,
        };
        let panel = &mut e.workspace.people;
        if panel.scope != Some(scope) {
            *panel = Panel {
                scope: Some(scope),
                duration: 1,
                ..Default::default()
            };
        }
        ui.add_space(6.);
        let mut activate = false;
        ui.push_id(("people", messages.id), |ui| {
            let wide = ui.available_width() >= 735.;
            let mut render = |ui: &mut Ui| {
                let gap = 14.;
                let width = ui.available_width();
                let side = if wide {
                    (width * 0.41).min(405.)
                } else {
                    width
                };
                ui.vertical(|ui| {
                    ui.set_width(side);
                    activate = panel.invites(ui, scope, self.remote.as_ref());
                    if let Some(error) = &self.remote_error {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                });
                ui.vertical(|ui| {
                    ui.set_width(if wide { width - side - gap } else { width });
                    if panel.discussion(ui, messages) {
                        self.dirty = true;
                    }
                });
            };
            if wide {
                ui.spacing_mut().item_spacing.x = 14.;
                ui.horizontal_top(render);
            } else {
                render(ui);
            }
        });
        if activate {
            self.activate_remote(ui.ctx());
        }
    }
}

impl Panel {
    fn invites(&mut self, ui: &mut Ui, scope: Scope, server: Option<&Server>) -> bool {
        let mut activate = false;
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            style::section_title(ui, style::Icon::Team, "Convidar pessoas");
            ui.add_space(6.);
            style::eyebrow(ui, "ALCANCE DO CONVITE");
            ui.label(if scope.room {
                "O convite vale para esta sala, inclusive nas próximas rodadas."
            } else {
                "O convite vale apenas para esta execução."
            });
            ui.add_space(5.);
            style::eyebrow(ui, "O QUE FICA VISÍVEL");
            ui.label("Título, etapas, andamento e comentários.");
            ui.weak("As conversas com os agentes ficam privadas.");
            ui.add_space(6.);
            let Some(server) = server else {
                self.notice = None;
                ui.separator();
                ui.strong("Acesso remoto desativado");
                ui.weak("Ative o painel para criar um link individual. Para acessar de outro dispositivo, use o Tailscale.");
                ui.add_space(5.);
                activate = style::primary(ui, "Ativar acesso remoto", true).clicked();
                return;
            };
            ui.label("Nome do convidado");
            ui.add(TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY)
                .char_limit(40).hint_text("Ex. Ana Silva"));
            ui.horizontal_wrapped(|ui| {
                ui.label("Validade");
                for (i, label) in ["15 min", "1 h", "8 h"].iter().enumerate() {
                    ui.selectable_value(&mut self.duration, i, *label);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.allow, false, "Somente leitura");
                ui.selectable_value(&mut self.allow, true, "Pode comentar");
            });
            ui.add_space(4.);
            if style::primary(ui, "Criar e copiar convite", !self.name.trim().is_empty()).clicked() {
                match server.invite(scope, &self.name, self.allow, [15, 60, 480][self.duration]) {
                    Ok(id) => {
                        self.copy(ui, server, id);
                        self.name.clear();
                        self.allow = false;
                    }
                    Err(err) => self.notice = Some(Err(err)),
                }
            }
            if let Some(notice) = self.notice {
                match notice {
                    Ok(text) => ui.colored_label(style::accent(!ui.visuals().dark_mode), text),
                    Err(text) => ui.colored_label(ui.visuals().error_fg_color, text),
                };
            }
            ui.add_space(3.);
            if server.has_private_link() {
                ui.small("Link privado pelo Tailscale. Compartilhe só com a pessoa indicada.");
            } else {
                ui.small("Link local · só neste computador. Para convidar em outro dispositivo, conecte o Tailscale.");
            }
            ui.small("Quem tiver o link entra com esse nome. Fechar o Clodagy encerra os convites.");
        });
        if let Some(server) = server {
            ui.add_space(6.);
            let guests = server.participants(scope);
            ui.strong(format!("Convites ativos · {}", guests.len()));
            if !guests.is_empty() {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(2));
            }
            for mut guest in guests {
                ui.push_id(guest.id, |ui| {
                    style::settings_card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(&guest.name);
                            if guest.online() {
                                ui.colored_label(state_color(ui, State::Done), "● Online");
                            }
                            ui.weak(format!(
                                "Expira em {} min",
                                guest.seconds_left().div_ceil(60)
                            ));
                        });
                        if ui
                            .checkbox(&mut guest.can_comment, "Permitir comentários")
                            .changed()
                        {
                            server.set_comment(guest.id, guest.can_comment);
                            self.notice = Some(Ok("Permissão atualizada."));
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Copiar convite").clicked() {
                                self.copy(ui, server, guest.id);
                            }
                            if ui.button("Revogar").clicked() {
                                server.revoke_guest(guest.id);
                                self.notice = Some(Ok("Convite revogado."));
                            }
                        });
                    });
                });
            }
        }
        activate
    }

    fn copy(&mut self, ui: &Ui, server: &Server, id: u64) {
        self.notice = Some(if let Some(link) = server.guest_link(id) {
            ui.ctx().copy_text(link);
            Ok("Convite copiado.")
        } else {
            Err("Este convite expirou.")
        });
    }

    fn discussion(&mut self, ui: &mut Ui, messages: &mut Discussion) -> bool {
        let mut changed = false;
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            style::section_title(ui, style::Icon::Chat, "Comentários");
            ui.weak("Só as pessoas com acesso podem ler. Os agentes não recebem os comentários.");
            ui.add_space(5.);
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("discussion")
                .max_height((ui.available_height() - 165.).clamp(160., 560.))
                .auto_shrink([false, true])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    if messages.is_empty() {
                        ui.add_space(18.);
                        ui.strong("Deixe o primeiro comentário");
                        ui.weak("Quem entrar depois também poderá ler o que você escrever.");
                        ui.add_space(18.);
                    } else {
                        comments(ui, messages);
                    }
                });
            ui.separator();
            ui.add_space(4.);
            let id = ui.make_persistent_id("comment-draft");
            let shortcut = ui.memory(|m| m.has_focus(id))
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
            let response = ui.add(
                TextEdit::multiline(&mut self.draft)
                    .id(id)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3)
                    .char_limit(MAX_CHARS)
                    .margin(egui::Margin::same(8))
                    .hint_text("Compartilhe uma atualização ou peça uma opinião…"),
            );
            ui.horizontal_wrapped(|ui| {
                let enabled = !self.draft.trim().is_empty();
                if style::primary(ui, "Comentar", enabled).clicked() || (enabled && shortcut) {
                    match messages.add(None, &self.draft) {
                        Ok(()) => {
                            self.draft.clear();
                            self.error = None;
                            changed = true;
                            response.request_focus();
                        }
                        Err(err) => self.error = Some(err),
                    }
                }
                ui.weak("Ctrl + Enter");
                ui.small(format!("{} / 2.000", self.draft.chars().count()));
            });
            if let Some(error) = self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        });
        changed
    }
}

pub(in crate::ui::teams::page) fn comments(ui: &mut Ui, messages: &Discussion) {
    for comment in &messages.comments {
        ui.add_space(5.);
        ui.horizontal_wrapped(|ui| {
            let color = style::accent(!ui.visuals().dark_mode);
            if comment.owner {
                ui.label(RichText::new("Você").strong().color(color));
            } else {
                ui.strong(&comment.author);
                ui.weak("Convidado");
            }
            if let Some((time, date)) = display_time(comment.time) {
                ui.weak(time).on_hover_text(date);
            }
        });
        ui.add(egui::Label::new(&comment.text).wrap().selectable(true));
        ui.add_space(5.);
    }
}
