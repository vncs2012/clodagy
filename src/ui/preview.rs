use super::{App, pane::Action, style};
use eframe::egui;
use url::Url;

pub(super) mod web;

fn parse_url(input: &str) -> Option<Url> {
    let input = input.trim();
    let (scheme, _) = input.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || input.chars().any(char::is_control)
    {
        return None;
    }
    let url = Url::parse(input).ok()?;
    url.has_host().then_some(url)
}

pub(super) fn edit_label(saved: Option<&str>) -> &'static str {
    if saved.is_some() {
        "Editar URL do preview"
    } else {
        "Configurar preview"
    }
}

pub(super) fn button(
    ui: &mut egui::Ui,
    id: u64,
    saved: Option<&str>,
    compact: bool,
) -> Option<Action> {
    let (label, hint) = if saved.is_some() {
        ("Abrir preview", "Abrir preview da tarefa")
    } else {
        ("Preview", "Configurar preview")
    };
    let response = if compact {
        style::icon_button(ui, style::Icon::Preview, hint, false)
    } else {
        ui.add(
            egui::Button::new(label)
                .corner_radius(7)
                .min_size(egui::vec2(0., 30.)),
        )
        .on_hover_text(hint)
    };
    if !response.clicked() {
        return None;
    }
    if saved.and_then(parse_url).is_some() {
        Some(Action::OpenPreview(id))
    } else {
        Some(Action::EditPreview(id))
    }
}

impl App {
    pub(super) fn open_preview(&mut self, ctx: &egui::Context, id: u64) {
        if let Some(url) = self.state.projects[self.state.current]
            .sessions
            .get(&id)
            .and_then(|task| task.preview_url.as_deref())
            .and_then(parse_url)
        {
            self.preview = Some(web::WebPreview::new(ctx, id, url.to_string()));
        }
    }

    pub(super) fn close_preview(&mut self, id: u64) {
        if self
            .preview
            .as_ref()
            .is_some_and(|preview| preview.task == id)
        {
            self.preview = None;
        }
    }

    pub(super) fn draft_preview_note(&mut self, id: u64, note: &str) {
        if self
            .preview
            .as_ref()
            .is_some_and(|preview| preview.task == id)
            && self.state.projects[self.state.current]
                .sessions
                .get(&id)
                .is_some_and(|task| task.chat.is_some())
        {
            match self.chats.entry(id).or_default().append_preview_note(note) {
                Ok(()) => self.visit_chat(id),
                Err(error) => self.notice = Some(error.into()),
            }
        }
    }

    pub(super) fn preview_form(
        &mut self,
        ui: &mut egui::Ui,
        id: u64,
        draft: &mut String,
        focus: &mut bool,
    ) -> bool {
        let Some(task) = self.state.projects[self.state.current]
            .sessions
            .get_mut(&id)
        else {
            return true;
        };
        let label = ui.strong("URL do preview");
        let hint = egui::RichText::new("http://localhost:3000")
            .color(style::muted(!ui.visuals().dark_mode));
        let field = ui
            .add(
                egui::TextEdit::singleline(draft)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(9, 7))
                    .hint_text(hint),
            )
            .labelled_by(label.id);
        if *focus && !ui.is_sizing_pass() && ui.is_enabled() {
            field.request_focus();
            *focus = false;
        }
        let url = parse_url(draft).map(|url| url.to_string());
        let valid = draft.trim().is_empty() || url.is_some();
        if !valid {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Informe um endereço completo com http:// ou https://.",
            );
        } else if task.preview_url.is_some() {
            ui.weak("Limpe o campo para remover a URL do preview.");
        }
        let save_enabled = valid && url != task.preview_url;
        let mut save =
            save_enabled && field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = false;
        style::dialog_actions(ui, |ui| {
            save |= style::primary(ui, "Salvar URL", save_enabled).clicked();
            cancel = ui.add(style::secondary("Cancelar")).clicked();
        });
        if save {
            task.preview_url = url;
            self.dirty = true;
        }
        save || cancel
    }
}

#[cfg(test)]
mod tests {
    use super::parse_url;

    #[test]
    fn accepts_local_and_remote_web_addresses_only() {
        for address in [
            "http://localhost:3000/review?layout=compact#checkout",
            "http://[::1]:4173/",
            "https://preview.example.com/inicio",
        ] {
            assert_eq!(
                parse_url(&format!(" {address} ")).unwrap().as_str(),
                address
            );
        }
        for invalid in [
            "localhost:3000",
            "https://",
            "https://exam\nple.com",
            "file:///tmp/index.html",
            "javascript://example.com",
        ] {
            assert!(parse_url(invalid).is_none(), "{invalid}");
        }
    }
}
