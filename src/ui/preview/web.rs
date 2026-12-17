use super::parse_url;
use crate::{
    browser::{Browser, Command, Event, Selection},
    ui::{pane::Action, style},
};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Vec2};
use serde_json::json;

const INITIAL_SIZE: [u32; 2] = [960, 600];

pub(in crate::ui) struct WebPreview {
    pub task: u64,
    page: String,
    size: [u32; 2],
    browser: Browser,
    drawn: bool,
    streaming: bool,
    image: Option<egui::TextureHandle>,
    selection: Pick,
    observation: String,
    focus_observation: bool,
    pressed: bool,
    highlight: bool,
    error: Option<String>,
}

#[derive(Default)]
enum Pick {
    #[default]
    Browsing,
    Aiming,
    Waiting,
    Selected(Selection),
}

impl WebPreview {
    pub fn new(ctx: &egui::Context, task: u64, url: String) -> Self {
        Self {
            task,
            page: url.clone(),
            size: INITIAL_SIZE,
            browser: Browser::start(ctx, url, INITIAL_SIZE),
            drawn: true,
            streaming: true,
            image: None,
            selection: Pick::Browsing,
            observation: String::new(),
            focus_observation: false,
            pressed: false,
            highlight: false,
            error: None,
        }
    }

    pub fn finish_frame(&mut self, minimized: bool) {
        let visible = std::mem::take(&mut self.drawn) && !minimized;
        if self.streaming != visible {
            self.streaming = visible;
            self.browser.send(Command::Visible(visible));
            if !visible {
                self.image = None;
                self.pressed = false;
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        can_annotate: bool,
        interactive: bool,
    ) -> Option<Action> {
        self.drawn = true;
        self.receive(ui.ctx());
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Voltar à tarefa").clicked() {
                action = Some(Action::ClosePreview(self.task));
            }
            if ui
                .add_enabled(self.error.is_none(), egui::Button::new("‹ Voltar"))
                .clicked()
            {
                self.browser.send(Command::Navigate(-1));
                self.highlight = false;
            }
            if ui
                .add_enabled(self.error.is_none(), egui::Button::new("Avançar ›"))
                .clicked()
            {
                self.browser.send(Command::Navigate(1));
                self.highlight = false;
            }
            if self.error.is_some() {
                if ui.button("Reabrir preview").clicked() {
                    action = Some(Action::OpenPreview(self.task));
                }
            } else if style::icon_button(ui, style::Icon::Refresh, "Recarregar página", false)
                .clicked()
            {
                self.browser.send(Command::Reload);
                self.highlight = false;
            }
            if ui.button("Abrir no navegador").clicked()
                && let Some(url) = parse_url(&self.page)
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url.to_string()));
            }
            let choosing = !matches!(self.selection, Pick::Browsing);
            let choose = ui.add_enabled(
                can_annotate && self.image.is_some() && self.error.is_none(),
                egui::Button::new("Selecionar trecho").selected(choosing),
            );
            if choose.clicked() {
                self.selection = if choosing {
                    Pick::Browsing
                } else {
                    Pick::Aiming
                };
                self.highlight = false;
            }
            if !can_annotate {
                choose.on_disabled_hover_text(
                    "Abra a conversa da tarefa para escrever uma observação.",
                );
            }
        });
        ui.add(egui::Label::new(RichText::new(&self.page).small().weak()).truncate())
            .on_hover_text(&self.page);
        ui.separator();

        if let Some(error) = &self.error {
            ui.vertical_centered(|ui| {
                ui.add_space(26.);
                ui.strong("Preview indisponível");
                ui.add(egui::Label::new(error).wrap());
            });
            return action;
        }
        if !matches!(self.selection, Pick::Browsing) {
            self.annotation(ui, &mut action);
        }
        self.viewport(ui, interactive);
        action
    }

    fn receive(&mut self, ctx: &egui::Context) {
        for event in self.browser.events.try_iter() {
            match event {
                Event::Page(url) => {
                    self.page = url;
                    self.highlight = false;
                }
                Event::Picked(selection) if matches!(self.selection, Pick::Waiting) => {
                    self.highlight = selection.is_some();
                    self.focus_observation = self.highlight;
                    self.selection = selection.map_or(Pick::Aiming, Pick::Selected);
                }
                Event::Picked(_) => {}
                Event::Failed(error) => self.error = Some(error),
            }
        }
        if let Some(frame) = self.browser.take_frame() {
            if let Some(texture) = &mut self.image {
                texture.set(frame, egui::TextureOptions::LINEAR);
            } else {
                self.image = Some(ctx.load_texture(
                    "página do preview",
                    frame,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
    }

    fn annotation(&mut self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        let height = (ui.available_height() * 0.42).clamp(123., 145.);
        let light = !ui.visuals().dark_mode;
        egui::TopBottomPanel::bottom(egui::Id::new(("preview-note", self.task)))
            .exact_height(height)
            .show_inside(ui, |ui| {
                ui.add_space(4.);
                if let Pick::Selected(selection) = &self.selection {
                    ui.add(
                        egui::Label::new(RichText::new(&selection.selector).monospace().small())
                            .truncate(),
                    )
                    .on_hover_text(&selection.selector);
                    if !selection.text.is_empty() {
                        ui.add(
                            egui::Label::new(RichText::new(&selection.text).small().weak())
                                .truncate(),
                        )
                        .on_hover_text(&selection.text);
                    }
                    let observation = ui.add_sized(
                        [ui.available_width(), 38.],
                        egui::TextEdit::multiline(&mut self.observation)
                            .desired_rows(2)
                            .font(egui::TextStyle::Body)
                            .char_limit(4000)
                            .hint_text("O que o agente deve ajustar neste trecho?"),
                    );
                    if self.focus_observation && !ui.is_sizing_pass() && ui.is_enabled() {
                        observation.request_focus();
                        self.focus_observation = false;
                    }
                    let mut choose_again = false;
                    ui.horizontal_wrapped(|ui| {
                        if style::primary(
                            ui,
                            "Levar ao rascunho",
                            !self.observation.trim().is_empty(),
                        )
                        .clicked()
                        {
                            *action = Some(Action::PreviewNote(
                                self.task,
                                note(selection, &self.observation),
                            ));
                        }
                        choose_again = ui.button("Escolher outro trecho").clicked();
                    });
                    if choose_again {
                        self.selection = Pick::Aiming;
                        self.highlight = false;
                    }
                } else {
                    ui.strong("Selecionar trecho");
                    let help = if matches!(self.selection, Pick::Waiting) {
                        "Identificando o elemento selecionado…"
                    } else {
                        "Clique no trecho da página que você quer comentar."
                    };
                    ui.colored_label(style::muted(light), help);
                }
            });
    }

    fn viewport(&mut self, ui: &mut egui::Ui, interactive: bool) {
        let available = ui.available_size().max(Vec2::splat(1.));
        let (area, response) = ui.allocate_exact_size(available, egui::Sense::click_and_drag());
        let size = [
            (available.x.round() as u32).clamp(1, 1600),
            (available.y.round() as u32).clamp(1, 1200),
        ];
        if self.size != size {
            self.size = size;
            self.browser.send(Command::Resize(size));
            self.highlight = false;
        }
        let Some(texture) = &self.image else {
            ui.painter().text(
                area.center(),
                egui::Align2::CENTER_CENTER,
                "Carregando preview…",
                egui::FontId::proportional(15.),
                ui.visuals().text_color(),
            );
            return;
        };

        let painter = ui.painter_at(area);
        painter.image(
            texture.id(),
            area,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
            Color32::WHITE,
        );
        let scale = area.size() / texture.size_vec2();
        if self.highlight
            && let Pick::Selected(selected) = &self.selection
        {
            let [x, y, w, h] = selected.bounds;
            let bounds =
                Rect::from_min_size(area.min + Vec2::new(x, y) * scale, Vec2::new(w, h) * scale);
            painter.rect_stroke(
                bounds,
                0.,
                (2., Color32::from_rgb(67, 158, 254)),
                egui::StrokeKind::Inside,
            );
        }
        if matches!(self.selection, Pick::Aiming) && response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if interactive {
            if response.gained_focus()
                || ui.input(|input| input.events.contains(&egui::Event::WindowFocused(true)))
            {
                self.browser.send(Command::Focus);
            }
            let events = ui.input(|input| input.events.clone());
            for event in events {
                self.input(ui, &response, area, scale, event);
            }
        }
    }

    fn input(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        area: Rect,
        scale: Vec2,
        event: egui::Event,
    ) {
        let page_point = |pos: Pos2| {
            let local = (pos.clamp(area.min, area.max) - area.min) / scale;
            [local.x, local.y]
        };
        match event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            } => {
                if !area.contains(pos) && !self.pressed {
                    return;
                }
                let [x, y] = page_point(pos);
                match self.selection {
                    Pick::Aiming if pressed => {
                        self.selection = Pick::Waiting;
                        self.browser.send(Command::Pick([x, y]));
                    }
                    Pick::Aiming | Pick::Waiting => {}
                    _ if pressed || self.pressed => {
                        if pressed {
                            response.request_focus();
                            self.highlight = false;
                        }
                        self.pressed = pressed;
                        self.browser.send(Command::Input("Input.dispatchMouseEvent", json!({
                            "type": if pressed { "mousePressed" } else { "mouseReleased" },
                            "x": x, "y": y, "button": "left", "buttons": u8::from(pressed),
                            "modifiers": keyboard_modifiers(modifiers),
                            "clickCount": if !pressed && response.double_clicked() { 2 } else { 1 },
                        })));
                    }
                    _ => {}
                }
            }
            egui::Event::PointerMoved(pos)
                if (area.contains(pos) || self.pressed)
                    && !matches!(self.selection, Pick::Aiming | Pick::Waiting) =>
            {
                let [x, y] = page_point(pos);
                self.browser.send(Command::Input(
                    "Input.dispatchMouseEvent",
                    json!({
                        "type":"mouseMoved", "x":x, "y":y, "buttons": u8::from(self.pressed)
                    }),
                ));
            }
            egui::Event::MouseWheel {
                unit,
                delta,
                modifiers,
            } if response.hovered() && !matches!(self.selection, Pick::Waiting) => {
                if let Some(pos) = ui.input(|input| input.pointer.hover_pos()) {
                    let [x, y] = page_point(pos);
                    let step = match unit {
                        egui::MouseWheelUnit::Point => 1.,
                        egui::MouseWheelUnit::Line => 42.,
                        egui::MouseWheelUnit::Page => area.height(),
                    };
                    self.highlight = false;
                    self.browser.send(Command::Input("Input.dispatchMouseEvent", json!({
                        "type":"mouseWheel", "x":x, "y":y, "deltaX":-delta.x * step, "deltaY":-delta.y * step,
                        "modifiers": keyboard_modifiers(modifiers)
                    })));
                }
            }
            egui::Event::Text(text)
            | egui::Event::Paste(text)
            | egui::Event::Ime(egui::ImeEvent::Commit(text))
                if response.has_focus()
                    && !matches!(self.selection, Pick::Aiming | Pick::Waiting) =>
            {
                self.browser
                    .send(Command::Input("Input.insertText", json!({ "text": text })));
            }
            egui::Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } if response.has_focus()
                && !matches!(self.selection, Pick::Aiming | Pick::Waiting) =>
            {
                if let Some((key, code, vk)) = browser_key(key) {
                    self.browser.send(Command::Input("Input.dispatchKeyEvent", json!({
                        "type":if pressed {"rawKeyDown"} else {"keyUp"},
                        "key":key, "code":code, "windowsVirtualKeyCode":vk, "nativeVirtualKeyCode":vk,
                        "modifiers":keyboard_modifiers(modifiers),
                    })));
                }
            }
            _ => {}
        }
    }
}

fn keyboard_modifiers(m: egui::Modifiers) -> u8 {
    u8::from(m.alt)
        | (u8::from(m.ctrl) << 1)
        | (u8::from(m.mac_cmd) << 2)
        | (u8::from(m.shift) << 3)
}

fn browser_key(key: egui::Key) -> Option<(String, String, u8)> {
    use egui::Key::*;
    let code = match key {
        Backspace => 8,
        Tab => 9,
        Enter => 13,
        Escape => 27,
        Space => 32,
        PageUp => 33,
        PageDown => 34,
        End => 35,
        Home => 36,
        ArrowLeft => 37,
        ArrowUp => 38,
        ArrowRight => 39,
        ArrowDown => 40,
        Insert => 45,
        Delete => 46,
        _ => {
            let bytes = key.name().as_bytes();
            let &[name] = bytes else { return None };
            if name.is_ascii_alphabetic() {
                return Some((
                    (name as char).to_ascii_lowercase().to_string(),
                    format!("Key{}", (name as char).to_ascii_uppercase()),
                    name.to_ascii_uppercase(),
                ));
            }
            return name.is_ascii_digit().then(|| {
                (
                    (name as char).to_string(),
                    format!("Digit{}", name as char),
                    name,
                )
            });
        }
    };
    let name = key.name();
    let value = if key == Space { " " } else { name };
    Some((value.to_owned(), name.to_owned(), code))
}

fn note(selection: &Selection, observation: &str) -> String {
    let url = parse_url(&selection.url).map_or_else(
        || selection.url.clone(),
        |mut url| {
            let _ = url.set_password(None);
            let _ = url.set_username("");
            url.to_string()
        },
    );
    let selector = selection.selector.replace('`', "\\60 ");
    let mut note = format!("Observação no preview\n\nPágina {url}\nElemento `{selector}`");
    if !selection.text.is_empty() {
        note.push_str(&format!("\nTexto selecionado “{}”", selection.text));
    }
    note.push_str("\n\n");
    note.push_str(observation.trim());
    note
}
