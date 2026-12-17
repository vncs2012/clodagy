use super::*;
use crate::ui::style;
use egui::{RichText, TextEdit, Ui};

impl Session {
    pub(super) fn show(&mut self, ui: &mut Ui, history: &mut History) -> bool {
        let dirty = style::settings_card(ui)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let changed = ui
                    .add_enabled_ui(self.job.is_none(), |ui| {
                        self.header(ui, history);
                        ui.add_space(5.);
                        if matches!(self.confirm, Some(Confirm::Unlink)) {
                            return self.unlink(ui, history);
                        }
                        if self.bot.is_none() {
                            self.credentials(ui, history);
                        } else if let Some(link) = &history.link {
                            ui.horizontal_wrapped(|ui| {
                                if ui.button("Buscar mensagens").clicked() {
                                    let chat = link.chat;
                                    let offset = link.offset(crate::chat::now_timestamp());
                                    self.submit(ui.ctx(), history, move |token| {
                                        telegram::receive(token, chat, offset).map(Reply::Received)
                                    });
                                }
                                ui.weak("Consulta manual · apenas texto · sem acionar agentes");
                            });
                        } else {
                            self.pairing(ui, history);
                        }
                        false
                    })
                    .inner;
                if self.job.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Aguardando o Telegram…");
                    });
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                } else if let Some(result) = &self.notice {
                    match result {
                        Ok(message) => ui.weak(message),
                        Err(message) => ui.colored_label(ui.visuals().error_fg_color, message),
                    };
                }
                changed
            })
            .inner;
        ui.add_space(8.);
        if !history.messages.is_empty() || self.bot.is_some() && history.link.is_some() {
            transcript(ui, history);
        }
        if let Some(link) = &history.link
            && self.bot.is_some()
            && !matches!(self.confirm, Some(Confirm::Unlink))
        {
            ui.add_enabled_ui(self.job.is_none(), |ui| self.compose(ui, history, link));
        }
        dirty
    }

    fn header(&mut self, ui: &mut Ui, history: &History) {
        ui.horizontal_wrapped(|ui| {
            if let Some(link) = &history.link {
                ui.strong(format!(
                    "@{} · Conversa privada {}",
                    link.username, link.chat
                ));
                ui.weak(if self.bot.is_some() {
                    "Conectado"
                } else {
                    "Desconectado"
                });
            } else if let Some(bot) = &self.bot {
                ui.strong(format!("@{} · Vincular conversa privada", bot.username));
            } else {
                ui.strong("Conectar um bot do Telegram");
            }
            if self.confirm.is_some() {
                return;
            }
            if self.bot.is_some() && ui.small_button("Desconectar").clicked() {
                self.bot = None;
                self.token = String::new();
                self.challenge = None;
                self.notice = Some(Ok("Token removido desta sessão.".into()));
            }
            if history.link.is_some() && ui.small_button("Desvincular").clicked() {
                self.confirm = Some(Confirm::Unlink);
                self.notice = None;
            }
        });
    }

    fn unlink(&mut self, ui: &mut Ui, history: &mut History) -> bool {
        ui.label("Remover o vínculo e o token desta sala? O histórico local será mantido. O rascunho do Telegram será descartado.");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Confirmar desvínculo").clicked() {
                history.link = None;
                *self = Session::new(self.room);
                return true;
            }
            if ui.button("Cancelar").clicked() {
                self.confirm = None;
            }
            false
        })
        .inner
    }

    fn credentials(&mut self, ui: &mut Ui, history: &History) {
        if history.link.is_none() {
            ui.label("Crie um bot exclusivo para esta sala com @BotFather. Evite bots usados em outros serviços. A consulta avança a fila de atualizações do bot.");
        }
        ui.weak("O token fica na memória até desconectar ou fechar o Clodagy. O vínculo e as mensagens ficam no histórico local.");
        ui.add_space(6.);
        ui.label("Token do bot");
        let mut edit = TextEdit::singleline(&mut self.token)
            .id_salt("telegram-token")
            .password(true)
            .hint_text("Cole o token do BotFather")
            .char_limit(160)
            .desired_width(ui.available_width().min(520.))
            .show(ui);
        // A disconnected account cannot be recovered with Ctrl+Z in another session.
        edit.state.clear_undoer();
        edit.state.store(ui.ctx(), edit.response.id);
        if edit.response.changed() {
            self.notice = None;
        }
        ui.add_space(5.);
        ui.horizontal_wrapped(|ui| {
            let enabled = !self.token.trim().is_empty();
            let label = if history.link.is_some() {
                "Reconectar bot"
            } else {
                "Verificar bot"
            };
            if style::primary(ui, label, enabled).clicked() {
                self.token = self.token.trim().to_owned();
                if telegram::valid_token(&self.token) {
                    self.submit(ui.ctx(), history, |token| {
                        telegram::connect(token).map(Reply::Connected)
                    });
                } else {
                    self.notice = Some(Err(
                        "Token inválido. Confira o valor completo fornecido pelo BotFather.".into(),
                    ));
                }
            }
            if enabled && ui.button("Limpar").clicked() {
                self.token.clear();
                self.notice = None;
            }
        });
    }

    fn pairing(&mut self, ui: &mut Ui, history: &History) {
        let Some(bot) = self.bot.as_ref() else {
            return;
        };
        let Some(challenge) = self.challenge.as_ref().filter(|c| c.until > Instant::now()) else {
            ui.label("O link expirou. Crie outro para concluir o vínculo.");
            if ui.button("Gerar novo link").clicked() {
                match Challenge::new() {
                    Ok(value) => {
                        self.challenge = Some(value);
                        self.notice = None;
                    }
                    Err(err) => self.notice = Some(Err(err)),
                }
            }
            return;
        };
        ui.ctx()
            .request_repaint_after(challenge.until.saturating_duration_since(Instant::now()));
        ui.label("Abra o link no seu Telegram, toque em Iniciar e volte para verificar. O link expira em 5 minutos. Guarde-o em sigilo.");
        let code = challenge.code.clone();
        let offset = challenge.offset;
        let url = format!("https://t.me/{}?start={code}", bot.username);
        ui.add_space(5.);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Copiar link de vínculo").clicked() {
                ui.ctx().copy_text(url);
                self.notice = Some(Ok(
                    "Link copiado. Abra-o no Telegram da conta desejada.".into()
                ));
            }
            if style::primary(ui, "Verificar vínculo", true).clicked() {
                self.submit(ui.ctx(), history, move |token| {
                    telegram::pair(token, &code, offset).map(Reply::Paired)
                });
            }
        });
    }

    fn compose(&mut self, ui: &mut Ui, history: &History, link: &Link) {
        ui.add_space(6.);
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(Confirm::Send(dest, text)) = &self.confirm {
                if dest != link {
                    self.confirm = None;
                    self.notice = Some(Err("O vínculo mudou. Revise a mensagem novamente.".into()));
                    return;
                }
                let chat = dest.chat;
                let text = text.clone();
                ui.strong(format!(
                    "Enviar via @{} para a conversa privada {chat}?",
                    dest.username
                ));
                ui.weak("Somente o texto abaixo será enviado ao Telegram.");
                egui::ScrollArea::vertical()
                    .id_salt("preview")
                    .max_height(155.)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(&text).selectable(true).wrap());
                    });
                ui.horizontal_wrapped(|ui| {
                    if style::primary(ui, "Confirmar envio", true).clicked() {
                        self.submit(ui.ctx(), history, move |token| {
                            telegram::send(token, chat, &text)
                                .map(|id| Reply::Sent(id, text))
                                .map_err(|e| format!("{e} Confira a conversa antes de repetir."))
                        });
                    } else if ui.button("Voltar").clicked() {
                        self.confirm = None;
                    }
                });
                return;
            }
            let edit = ui.add(
                TextEdit::multiline(&mut self.draft)
                    .id_salt(("telegram-message", link.bot, link.chat))
                    .hint_text("Escreva para o Telegram…")
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            if edit.changed() {
                self.notice = None;
            }
            let text = self.draft.trim();
            let size = text.chars().count();
            let valid = (1..=4000).contains(&size)
                && !text
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'));
            ui.horizontal_wrapped(|ui| {
                if style::primary(ui, "Revisar envio", valid).clicked() {
                    self.confirm = Some(Confirm::Send(link.clone(), text.into()));
                    self.notice = None;
                }
                if !valid && size > 0 {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        "Use até 4.000 caracteres de texto.",
                    );
                } else {
                    ui.weak(format!("{size} / 4.000"));
                }
            });
        });
    }
}

fn transcript(ui: &mut Ui, history: &History) {
    ui.strong("Histórico do Telegram");
    if history.messages.is_empty() {
        ui.weak("Use Buscar mensagens para receber os textos enviados depois do vínculo.");
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("transcript")
        .max_height((ui.available_height() - 195.).clamp(110., 480.))
        .auto_shrink([false, true])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            for message in &history.messages {
                ui.horizontal_wrapped(|ui| {
                    let from = if message.outgoing {
                        "Você"
                    } else {
                        "Telegram"
                    };
                    ui.label(
                        RichText::new(from)
                            .strong()
                            .color(style::accent(!ui.visuals().dark_mode)),
                    );
                    if let Some(stamp) = message.time.and_then(crate::chat::usage::local_time) {
                        ui.weak(stamp);
                    }
                    if history
                        .link
                        .as_ref()
                        .is_none_or(|l| l.chat != message.chat || l.username != message.username)
                    {
                        ui.weak(format!("@{} · {}", message.username, message.chat));
                    }
                });
                ui.add(egui::Label::new(&message.text).selectable(true).wrap());
                ui.add_space(5.);
            }
        });
}
