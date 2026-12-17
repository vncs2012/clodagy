use super::*;
use crate::{chat::display_time, team::room::mailbox, workspace::Project};
use std::collections::BTreeMap;

#[derive(Default)]
pub(in crate::ui::teams::page) struct Panel {
    rooms: BTreeMap<u64, RoomPanel>,
}

impl Panel {
    pub(super) fn show_inbox(&mut self, id: u64) {
        self.rooms.entry(id).or_default().channel = Channel::Rooms;
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Channel {
    #[default]
    Rooms,
    Telegram,
}

#[derive(Default)]
struct RoomPanel {
    channel: Channel,
    target: Option<u64>,
    drafts: BTreeMap<u64, String>,
    error: Option<&'static str>,
    focus_draft: bool,
}

impl App {
    pub(super) fn messages_page(&mut self, ui: &mut Ui, e: &mut Editor, id: u64) {
        let panel = e.messages.rooms.entry(id).or_default();
        let unread = self
            .room_data(self.state.current, id)
            .map_or(0, |room| room.mailbox.unread());
        ui.push_id(("room-messages", id), |ui| {
            ui.horizontal_wrapped(|ui| {
                let rooms = if panel.channel == Channel::Telegram && unread > 0 {
                    format!("Salas ({unread})")
                } else {
                    "Salas".to_owned()
                };
                ui.selectable_value(&mut panel.channel, Channel::Rooms, rooms);
                ui.selectable_value(&mut panel.channel, Channel::Telegram, "Telegram");
            });
            ui.add_space(7.);
            match panel.channel {
                Channel::Rooms => {
                    let project = &mut self.state.projects[self.state.current];
                    self.dirty |= panel.rooms(ui, project, id);
                }
                Channel::Telegram => self.room_telegram(ui, id),
            }
        });
    }
}

impl RoomPanel {
    fn rooms(&mut self, ui: &mut Ui, project: &mut Project, id: u64) -> bool {
        let Some(source) = project
            .sessions
            .get(&id)
            .filter(|meta| meta.team_chat.is_some())
        else {
            ui.weak("Esta sala está indisponível.");
            return false;
        };
        let finished = source.finished;
        let destinations = contacts(project, id);
        let mut dirty = false;
        let mut send = false;
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let blocked = if project.standalone {
                Some("Vincule esta sala a um projeto para enviar mensagens a outra sala.")
            } else if finished {
                Some("Reabra esta sala para enviar mensagens.")
            } else if destinations.is_empty() {
                Some("Nenhuma outra sala ativa neste projeto. Crie uma conversa em grupo para trocar mensagens.")
            } else {
                None
            };
            if let Some(blocked) = blocked {
                ui.label(blocked);
            } else {
                send = self.compose(ui, &destinations);
            }
            if let Some(error) = self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        });
        if send && let Some(to) = self.target {
            match mailbox::send(project, id, to, &self.drafts[&to]) {
                Ok(()) => {
                    self.drafts.remove(&to);
                    self.error = None;
                    dirty = true;
                }
                Err(error) => self.error = Some(error),
            }
            ui.ctx().request_repaint();
        }

        let mailbox = &mut project
            .sessions
            .get_mut(&id)
            .unwrap()
            .team_chat
            .as_mut()
            .unwrap()
            .mailbox;
        ui.add_space(12.);
        ui.label(RichText::new("Mensagens da sala").font(style::title_font(18.)));
        if mailbox.is_empty() {
            ui.weak("Nenhuma mensagem enviada ou recebida.");
        }
        for entry in mailbox.entries().rev() {
            let received = entry.to == id;
            let other = if received { entry.from } else { entry.to };
            let reply_allowed =
                received && !finished && destinations.iter().any(|(to, _)| *to == other);
            let name = if received {
                &entry.from_name
            } else {
                &entry.to_name
            };
            let direction = if received {
                "Recebida de"
            } else {
                "Enviada para"
            };
            style::settings_card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("{direction} {name}"));
                    if let Some((time, date)) = display_time(entry.time) {
                        ui.weak(format!("{date} às {time}"));
                    }
                });
                ui.add(egui::Label::new(&entry.text).wrap().selectable(true));
                if received
                    && ui
                        .add_enabled(reply_allowed, egui::Button::new("Responder"))
                        .on_disabled_hover_text(
                            "A resposta requer duas salas ativas no mesmo projeto.",
                        )
                        .clicked()
                {
                    self.target = Some(other);
                    self.focus_draft = true;
                    self.error = None;
                    ui.ctx().request_repaint();
                }
            });
        }
        if mailbox.mark_read() {
            ui.ctx().request_repaint();
            dirty = true;
        }
        dirty
    }

    fn compose(&mut self, ui: &mut Ui, destinations: &[(u64, String)]) -> bool {
        let label = ui.label("Sala de destino");
        let previous = self.target;
        let caption = previous.map_or("Selecione uma sala", |id| {
            destinations
                .iter()
                .find(|(to, _)| *to == id)
                .map_or("Sala indisponível", |(_, name)| name)
        });
        egui::ComboBox::from_id_salt("mailbox-destination")
            .width(ui.available_width())
            .truncate()
            .selected_text(caption)
            .show_ui(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.set_max_width((ui.ctx().screen_rect().width() - 80.).clamp(170., 360.));
                for (id, name) in destinations {
                    ui.selectable_value(&mut self.target, Some(*id), name);
                }
            })
            .response
            .labelled_by(label.id);
        if self.target != previous {
            self.error = None;
        }
        let target = self
            .target
            .filter(|id| destinations.iter().any(|(to, _)| to == id));
        if target.is_none() && self.target.is_some() {
            ui.weak("Escolha outra sala ativa deste projeto.");
        }
        let mut placeholder = String::new();
        let draft = target.map_or(&mut placeholder, |id| self.drafts.entry(id).or_default());
        let response = ui.add_enabled(
            target.is_some(),
            TextEdit::multiline(draft)
                .id_salt(("mailbox-draft", target))
                .char_limit(mailbox::MAX_CHARS + 1)
                .desired_width(f32::INFINITY)
                .desired_rows(3)
                .hint_text("Escreva uma mensagem"),
        );
        if std::mem::take(&mut self.focus_draft) && target.is_some() {
            response.request_focus();
            response.scroll_to_me(Some(egui::Align::Center));
        }
        if response.changed() {
            self.error = None;
        }
        let too_long = draft.chars().count() > mailbox::MAX_CHARS;
        if too_long {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Escreva uma mensagem de até 2.000 caracteres.",
            );
        }
        style::primary(
            ui,
            "Enviar mensagem",
            target.is_some() && !too_long && !draft.trim().is_empty(),
        )
        .clicked()
    }
}

fn contacts(project: &Project, from: u64) -> Vec<(u64, String)> {
    let destinations: Vec<_> = mailbox::destinations(project, from).collect();
    let mut by_name = BTreeMap::new();
    for (_, meta) in &destinations {
        *by_name.entry(meta.name.as_str()).or_insert(0) += 1;
    }
    destinations
        .iter()
        .map(|(id, meta)| {
            let name = &meta.name;
            let label = if by_name[name.as_str()] > 1 {
                format!("{name} · #{id}")
            } else {
                name.clone()
            };
            (*id, label)
        })
        .collect()
}
