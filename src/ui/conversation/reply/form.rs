//! Text-only fields use the same selection, context menu and clipboard
//! fallback as the room composer. A delayed read belongs to one field.
use super::{Destination, Input, composer, selected_text};
use crate::ui::clipboard::Clipboard;
use eframe::egui::{self, Id, Response, TextEdit, Ui};
use std::{
    collections::HashMap,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Default)]
struct Field {
    input: Input,
    visible: bool,
    paste: bool,
}

pub(in crate::ui) struct FormFields {
    instance: u64,
    fields: HashMap<Id, Field>,
}

impl Default for FormFields {
    fn default() -> Self {
        // A replacement template must not inherit the old selection or undo stack.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            instance: NEXT.fetch_add(1, Ordering::Relaxed),
            fields: HashMap::new(),
        }
    }
}

impl FormFields {
    pub fn pending(&self) -> bool {
        self.fields
            .values()
            .any(|field| field.paste || field.input.importing())
    }

    pub fn finish_frame(
        &mut self,
        ctx: &egui::Context,
        clipboard: &mut Clipboard,
        storage: &Path,
        task: u64,
    ) {
        self.fields.retain(|_, field| {
            if !std::mem::take(&mut field.visible) {
                return false;
            }
            if std::mem::take(&mut field.paste) {
                field.input.paste_room_text(task, clipboard, storage, ctx);
            }
            true
        });
    }

    pub fn edit(
        &mut self,
        ui: &mut Ui,
        label: impl Into<egui::WidgetText>,
        text: &mut String,
        hint: &str,
        rows: usize,
        limit: usize,
    ) -> Response {
        let id = ui.make_persistent_id(("team-form", self.instance, hint));
        let field = self.fields.entry(id).or_default();
        field.visible = true;
        let input = &mut field.input;
        let pasted = input.attachments.poll();
        if let Some(value) = &pasted {
            composer::insert_paste(ui.ctx(), id, text, value, limit);
        }
        let undone = ui.is_enabled()
            && ui.memory(|memory| memory.has_focus(id))
            && ui.input_mut(take_undo)
            && undo_text(ui.ctx(), id, text);
        let label = label.into();
        let inline = label.is_empty() && rows == 1 && ui.available_width() >= 240.;
        let mut copied = false;
        let label_id = (!label.is_empty()).then(|| {
            ui.horizontal_wrapped(|ui| {
                let label = ui.label(label);
                copied = clipboard_actions(ui, id, text, !input.importing(), &mut field.paste);
                label.id
            })
            .inner
        });
        let width = if inline {
            ui.available_width() - 132.
        } else {
            f32::INFINITY
        };
        let mut response = input.edit_with(
            ui,
            id,
            text,
            Destination::Room,
            &mut field.paste,
            |ui, text| {
                if rows == 1 {
                    TextEdit::singleline(text)
                        .id(id)
                        .desired_width(width)
                        .hint_text(hint)
                        .char_limit(limit)
                        .show(ui)
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt(("form-scroll", id))
                        .max_height(157.)
                        // The outer form can already have exhausted the viewport.
                        // Keep the editor reachable by scrolling the parent.
                        .min_scrolled_height(48.)
                        .show(ui, |ui| {
                            TextEdit::multiline(text)
                                .id(id)
                                .desired_width(f32::INFINITY)
                                .hint_text(hint)
                                .desired_rows(rows)
                                .char_limit(limit)
                                .show(ui)
                        })
                        .inner
                }
            },
        );
        if inline {
            copied = clipboard_actions(ui, id, text, !input.importing(), &mut field.paste);
        }
        if let Some(label_id) = label_id {
            response = response.labelled_by(label_id);
        }
        if field.paste || copied {
            response.request_focus();
        }
        if pasted.is_some() || undone {
            response.mark_changed();
        }
        if response.changed() {
            input.attachments.error = None;
        }
        if let Some(error) = &input.attachments.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        response
    }
}

fn clipboard_actions(ui: &mut Ui, id: Id, text: &str, can_paste: bool, paste: &mut bool) -> bool {
    let mut copied = false;
    if ui
        .add_enabled(!text.is_empty(), egui::Button::new("Copiar").small())
        .on_hover_text("Copiar seleção ou todo o texto · Ctrl+C")
        .clicked()
    {
        let state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        ui.ctx()
            .copy_text(selected_text(&state, &text).unwrap_or(text).to_owned());
        copied = true;
    }
    *paste |= ui
        .add_enabled(can_paste, egui::Button::new("Colar").small())
        .on_hover_text("Colar texto ou link · Ctrl+V")
        .clicked();
    copied
}

fn take_undo(input: &mut egui::InputState) -> bool {
    // Leave Ctrl+Shift+Z for the widget's native redo handler.
    let Some(index) = input.events.iter().position(|event| {
        matches!(event, egui::Event::Key {
            key: egui::Key::Z, pressed: true, modifiers, ..
        } if modifiers.matches_exact(egui::Modifiers::COMMAND))
    }) else {
        return false;
    };
    input.events.remove(index);
    true
}

// egui saves the selection along with the text. Moving the cursor after
// pasting should not require an extra Ctrl+Z to undo the paste.
fn undo_text(ctx: &egui::Context, id: Id, text: &mut String) -> bool {
    let Some(mut state) = TextEdit::load_state(ctx, id) else {
        return false;
    };
    let Some(range) = state.cursor.char_range() else {
        return false;
    };
    let mut undo = state.undoer();
    let mut current = (range, text.clone());
    while let Some((cursor, previous)) = undo.undo(&current) {
        if previous != text {
            text.clone_from(previous);
            state.cursor.set_char_range(Some(*cursor));
            state.set_undoer(undo);
            state.store(ctx, id);
            return true;
        }
        current.0 = *cursor;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::text::{CCursor, CCursorRange};

    #[test]
    fn multiline_goal_still_takes_space_below_the_parent_viewport() {
        let ctx = egui::Context::default();
        let mut fields = FormFields::default();
        let mut goal = String::new();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_height(90.);
                ui.add_space(120.);
                let top = ui.cursor().top();
                let edit = fields.edit(ui, "Objetivo", &mut goal, "Objetivo comum", 2, 512);
                // The next action must not be painted over the text editor.
                assert!(ui.cursor().top() > top + 36.);
                assert!(ui.cursor().top() >= edit.rect.bottom());
            });
        });
    }

    #[test]
    fn undo_paste_after_moving_cursor_restores_unicode_selection_and_allows_redo() {
        let ctx = egui::Context::default();
        let id = Id::new("goal");
        let mut text = String::from("Olá, João!");
        let mut state = egui::text_edit::TextEditState::default();
        let range = CCursorRange::two(CCursor::new(9), CCursor::new(5));
        state.cursor.set_char_range(Some(range));
        assert_eq!(selected_text(&state, &text), Some("João"));
        state.store(&ctx, id);
        composer::insert_paste(&ctx, id, &mut text, "José", 100);
        let mut state = TextEdit::load_state(&ctx, id).unwrap();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(0))));
        state.store(&ctx, id);
        assert!(undo_text(&ctx, id, &mut text));
        assert_eq!(text, "Olá, João!");
        let state = TextEdit::load_state(&ctx, id).unwrap();
        assert_eq!(state.cursor.char_range(), Some(range));
        assert_eq!(state.undoer().redo(&(range, text)).unwrap().1, "Olá, José!");
    }
}
