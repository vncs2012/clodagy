//! Team messages share editing controls, but each destination owns its cursor
//! and pending paste. The room text lives in the saved workspace.
use super::*;
use crate::chat::MAX_PROMPT_BYTES;
mod form;
pub(in crate::ui) use form::FormFields;

#[derive(Default)]
pub(in crate::ui) struct Draft {
    pub text: String,
    pub(super) input: Input,
}

#[derive(Default)]
pub(in crate::ui) struct Input {
    pub(super) attachments: files::Draft,
    shortcut: composer::ClipboardShortcut,
}

fn field(task: u64) -> egui::Id {
    egui::Id::new(("project-reply", task))
}

const ROOM_LIMIT: usize = crate::team::MAX_TEXT + 64;

fn room_field(task: u64) -> egui::Id {
    egui::Id::new(("team-chat", task))
}

enum Destination {
    Room,
    Reply { local: bool },
}

impl Draft {
    pub(super) fn poll(&mut self, ctx: &egui::Context, task: u64) {
        if let Some(text) = self.input.attachments.poll() {
            composer::insert_paste(ctx, field(task), &mut self.text, &text, MAX_PROMPT_BYTES);
        }
    }

    pub fn extra_height(&self) -> f32 {
        let thumbnails = if self.input.attachments.files.is_empty() {
            0.
        } else {
            118.
        };
        let status = if self.input.attachments.importing() || self.input.attachments.error.is_some()
        {
            30.
        } else {
            0.
        };
        thumbnails + status
    }

    pub fn ready(&self) -> bool {
        !self.input.attachments.importing()
            && (!self.text.trim().is_empty() || !self.input.attachments.files.is_empty())
    }

    pub fn paste_button(&self, ui: &mut egui::Ui, local: bool) -> bool {
        self.input.paste_button(ui, Destination::Reply { local })
    }

    pub fn edit(
        &mut self,
        ui: &mut egui::Ui,
        task: u64,
        local: bool,
        paste: &mut bool,
    ) -> egui::Response {
        composer::attachment_chips(ui, &mut self.input.attachments);
        self.input.edit(
            ui,
            task,
            &mut self.text,
            Destination::Reply { local },
            "Continue a conversa…",
            paste,
        )
    }
}

impl Input {
    pub(super) fn poll_room(&mut self, ctx: &egui::Context, task: u64, text: &mut String) -> bool {
        let Some(pasted) = self.attachments.poll() else {
            return false;
        };
        composer::insert_paste(ctx, room_field(task), text, &pasted, ROOM_LIMIT);
        true
    }

    pub fn importing(&self) -> bool {
        self.attachments.importing()
    }

    pub fn room_button(&self, ui: &mut egui::Ui) -> bool {
        self.paste_button(ui, Destination::Room)
    }

    pub fn room_edit(
        &mut self,
        ui: &mut egui::Ui,
        task: u64,
        text: &mut String,
        hint: &str,
        paste: &mut bool,
    ) -> egui::Response {
        let response = self.edit(ui, task, text, Destination::Room, hint, paste);
        if response.changed() {
            self.attachments.error = None;
        }
        if let Some(error) = &self.attachments.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        response
    }

    pub fn paste_room_text(
        &mut self,
        task: u64,
        clipboard: &mut crate::ui::clipboard::Clipboard,
        storage: &std::path::Path,
        ctx: &egui::Context,
    ) {
        self.attachments
            .paste(storage.to_owned(), task, clipboard, false, ctx);
    }

    fn paste_button(&self, ui: &mut egui::Ui, destination: Destination) -> bool {
        let hint = match destination {
            Destination::Room => "Colar texto ou link · Ctrl+V",
            Destination::Reply { local: false } => {
                "Colar texto · Ctrl+V · SSH aceita somente texto"
            }
            Destination::Reply { .. } if !self.attachments.can_add() => {
                "Colar texto · Limite de imagens atingido"
            }
            Destination::Reply { .. } => "Colar texto, link ou imagem · Ctrl+V",
        };
        ui.add_enabled(!self.importing(), egui::Button::new("Colar"))
            .on_hover_text(hint)
            .clicked()
    }

    fn edit(
        &mut self,
        ui: &mut egui::Ui,
        task: u64,
        text: &mut String,
        destination: Destination,
        hint: &str,
        paste: &mut bool,
    ) -> egui::Response {
        let (id, limit) = match destination {
            Destination::Room => (room_field(task), ROOM_LIMIT),
            Destination::Reply { .. } => (field(task), MAX_PROMPT_BYTES),
        };
        self.edit_with(ui, id, text, destination, paste, |ui, text| {
            egui::ScrollArea::vertical()
                .id_salt(("message-scroll", id))
                .max_height(46.)
                .min_scrolled_height(0.)
                .show(ui, |ui| {
                    egui::TextEdit::multiline(text)
                        .id(id)
                        .desired_width(f32::INFINITY)
                        .desired_rows(2)
                        .char_limit(limit)
                        .hint_text(hint)
                        .show(ui)
                })
                .inner
        })
    }

    fn edit_with(
        &mut self,
        ui: &mut egui::Ui,
        id: egui::Id,
        text: &mut String,
        destination: Destination,
        paste: &mut bool,
        show: impl FnOnce(&mut egui::Ui, &mut String) -> egui::text_edit::TextEditOutput,
    ) -> egui::Response {
        let focused = ui.memory(|memory| memory.has_focus(id));
        // egui moves the caret on any mouse press, including a context click
        // inside the selection. Keep that range for both Copy and Paste.
        let selection = ui
            .input(|i| i.pointer.secondary_pressed())
            .then(|| egui::TextEdit::load_state(ui.ctx(), id))
            .flatten()
            .and_then(|state| state.cursor.char_range())
            .filter(|range| range.primary.index != range.secondary.index);
        let mut output = show(ui, text);
        let edit = output.response;
        if edit.hovered()
            && let Some(range) = selection
            && let Some(cursor) = output.state.cursor.char_range()
        {
            let [start, end] = range.sorted();
            if (start.index..=end.index).contains(&cursor.primary.index) {
                output.state.cursor.set_char_range(Some(range));
                output.state.clone().store(ui.ctx(), id);
            }
        }
        if focused && edit.has_focus() && ui.is_enabled() {
            *paste |= ui.input(|input| self.shortcut.fallback_requested(&input.events))
                && !self.attachments.importing();
        } else {
            self.shortcut = composer::ClipboardShortcut::default();
        }
        edit.context_menu(|ui| {
            let selection = selected_text(&output.state, text);
            let label = if selection.is_some() {
                "Copiar seleção"
            } else {
                "Copiar texto"
            };
            if ui
                .add_enabled(!text.is_empty(), egui::Button::new(label))
                .clicked()
            {
                ui.ctx().copy_text(selection.unwrap_or(text).to_owned());
                ui.close_menu();
            }
            if self.paste_button(ui, destination) {
                *paste = true;
                ui.close_menu();
            }
        });
        edit
    }
}

fn selected_text<'a>(
    state: &egui::text_edit::TextEditState,
    text: &'a dyn egui::TextBuffer,
) -> Option<&'a str> {
    let [start, end] = state.cursor.char_range()?.sorted();
    (start.index < end.index && end.index <= text.as_str().chars().count())
        .then(|| text.char_range(start.index..end.index))
}

impl Conversation {
    pub(in crate::ui) fn reply_controls(
        &mut self,
        ui: &mut egui::Ui,
        task: u64,
        history: &History,
        focus: &mut bool,
        action: &mut Option<Action>,
    ) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let width = ui.available_width();
            ui.add_enabled_ui(!self.busy, |ui| {
                composer::pickers(ui, task, history, self, width, action);
            })
            .response
            .on_disabled_hover_text(
                "Aguarde o fim da resposta para alterar o modelo ou o esforço.",
            );
        });
        if self.models.open {
            models::show(ui.ctx(), task, history, &mut self.models, focus, action);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::text::{CCursor, CCursorRange};

    #[test]
    fn clipboard_replaces_only_the_team_selection_in_unicode_text() {
        let ctx = egui::Context::default();
        let mut chat = Conversation::with_draft("Texto da tarefa");
        chat.team_reply.text = "Olá, Ana!".into();
        let id = field(7);
        let mut state = egui::text_edit::TextEditState::default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::two(CCursor::new(8), CCursor::new(5))));
        state.store(&ctx, id);
        composer::insert_paste(
            &ctx,
            id,
            &mut chat.team_reply.text,
            "João",
            MAX_PROMPT_BYTES,
        );
        assert_eq!(chat.team_reply.text, "Olá, João!");
        assert_eq!(chat.draft, "Texto da tarefa");
        assert!(egui::TextEdit::load_state(&ctx, field(8)).is_none());
        assert!(egui::TextEdit::load_state(&ctx, egui::Id::new(("composer", 7_u64))).is_none());
    }

    #[test]
    fn team_image_can_be_sent_alone_and_is_invisible_to_other_sources() {
        use image::ImageEncoder;

        let mut chat = Conversation::default();
        let temp = std::env::temp_dir().join(crate::chat::memory::new_key().unwrap());
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[0, 0, 0, 255], 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        let file = DraftFile::png(&temp, 7, 1, &png).unwrap();
        let path = file.attachment().path.clone();
        chat.message_attachments(&InputSource::TeamReply)
            .unwrap()
            .files
            .push(file);
        assert!(chat.team_reply.ready());
        assert!(
            chat.message_attachments(&InputSource::Composer)
                .unwrap()
                .files
                .is_empty()
        );
        for source in [
            InputSource::TeamContinuation,
            InputSource::Internal,
            InputSource::Remote,
            InputSource::Queued,
        ] {
            assert!(chat.message_attachments(&source).is_none());
        }
        chat.team_reply.input.attachments.files.clear();
        assert!(!chat.team_reply.ready());
        assert!(!path.exists());
        std::fs::remove_dir_all(temp).unwrap();
    }
}
