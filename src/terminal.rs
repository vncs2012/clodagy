//! Egui presents only visible grid cells. Alacritty owns VT state, lines and selection.
use crate::{
    palette,
    session::{PasteInput, Session, Size},
};
use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{TermMode, cell::Flags},
    vte::ansi::{Color, CursorShape},
};
use eframe::egui::{self, Color32, Event, Key, Modifiers, Pos2, Rect, Vec2};
use std::{
    io,
    path::PathBuf,
    sync::mpsc::{self, TryRecvError},
    thread,
};

fn color(c: Color, colors: &alacritty_terminal::term::color::Colors) -> Color32 {
    let idx = match c {
        Color::Spec(s) => return Color32::from_rgb(s.r, s.g, s.b),
        Color::Indexed(i) => i as usize,
        Color::Named(n) => n as usize,
    };
    if let Some(s) = colors[idx] {
        return Color32::from_rgb(s.r, s.g, s.b);
    }
    let [r, g, b] = palette::rgb(idx);
    Color32::from_rgb(r, g, b)
}

fn key(k: Key, m: Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    let modifier = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
    let cursor = match k {
        Key::ArrowUp => Some('A'),
        Key::ArrowDown => Some('B'),
        Key::ArrowRight => Some('C'),
        Key::ArrowLeft => Some('D'),
        Key::Home => Some('H'),
        Key::End => Some('F'),
        _ => None,
    };
    if let Some(c) = cursor {
        return Some(
            if modifier != 1 {
                format!("\x1b[1;{modifier}{c}")
            } else if mode.contains(TermMode::APP_CURSOR) {
                format!("\x1bO{c}")
            } else {
                format!("\x1b[{c}")
            }
            .into_bytes(),
        );
    }
    let number = match k {
        Key::Insert => 2,
        Key::Delete => 3,
        Key::PageUp => 5,
        Key::PageDown => 6,
        Key::F5 => 15,
        Key::F6 => 17,
        Key::F7 => 18,
        Key::F8 => 19,
        Key::F9 => 20,
        Key::F10 => 21,
        Key::F11 => 23,
        Key::F12 => 24,
        _ => 0,
    };
    if number != 0 {
        return Some(
            if modifier == 1 {
                format!("\x1b[{number}~")
            } else {
                format!("\x1b[{number};{modifier}~")
            }
            .into_bytes(),
        );
    }
    let s = match k {
        // Ctrl+J inserts a newline in Claude Code and travels through a plain PTY.
        Key::Enter if m.shift && !m.ctrl && !m.alt => b"\n".as_slice(),
        Key::Enter => b"\r".as_slice(),
        Key::Escape => b"\x1b",
        Key::Backspace => b"\x7f",
        Key::Tab if m.shift => b"\x1b[Z",
        Key::Tab => b"\t",
        Key::F1 => b"\x1bOP",
        Key::F2 => b"\x1bOQ",
        Key::F3 => b"\x1bOR",
        Key::F4 => b"\x1bOS",
        Key::Space if m.ctrl => b"\0",
        _ if m.ctrl && k.name().len() == 1 => {
            return Some(vec![k.name().as_bytes()[0].to_ascii_uppercase() & 31]);
        }
        _ => return None,
    };
    let mut b = Vec::new();
    if m.alt {
        b.push(27)
    }
    b.extend_from_slice(s);
    Some(b)
}
fn paste(text: &str, mode: TermMode) -> Vec<u8> {
    if mode.contains(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
    } else {
        text.replace("\r\n", "\n").replace('\n', "\r").into_bytes()
    }
}

fn file_paths_text(paths: &[PathBuf]) -> Result<String, &'static str> {
    let mut text = String::new();
    for path in paths {
        let path = path
            .to_str()
            .filter(|path| !path.chars().any(char::is_control))
            .ok_or("O caminho contém caracteres incompatíveis com o terminal.")?;
        let quoted = shlex::try_quote(path).map_err(|_| "O caminho do arquivo é inválido.")?;
        text.push_str(&quoted);
        text.push(' ');
    }
    Ok(text)
}

pub fn insert_paths(session: &Session, paths: &[PathBuf]) -> Result<(), &'static str> {
    let text = file_paths_text(paths)?;
    if text.is_empty() {
        return Err("A área de transferência não contém arquivos locais.");
    }
    if !session.status().running() {
        return Err("O terminal foi encerrado.");
    }
    let mode = *session.term().mode();
    session.input(&paste(&text, mode))
}

pub fn receive_paste(
    session: &mut Session,
    ctx: &egui::Context,
    read: impl FnOnce() -> io::Result<Option<PasteInput>> + Send + 'static,
) -> Result<(), &'static str> {
    if session.pending_paste.is_some() {
        return Err("Aguarde a colagem em andamento no terminal.");
    }
    let (sender, receiver) = mpsc::sync_channel(1);
    session.pending_paste = Some(receiver);
    let ctx = ctx.clone();
    thread::spawn(move || {
        let _ = sender.send(read());
        ctx.request_repaint();
    });
    Ok(())
}

pub fn poll_paste(session: &mut Session) -> Option<String> {
    let result = match session.pending_paste.as_ref()?.try_recv() {
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => {
            Err(io::Error::other("A transferência foi interrompida."))
        }
        Ok(result) => result,
    };
    session.pending_paste = None;
    match result {
        Ok(Some(input)) => insert_paste(session, input).err().map(str::to_owned),
        Ok(None) => None,
        Err(error) => Some(format!("Falha ao colar no terminal ({error}).")),
    }
}

fn insert_paste(session: &mut Session, input: PasteInput) -> Result<(), &'static str> {
    if !session.status().running() {
        return Err("O terminal foi encerrado.");
    }
    let mode = *session.term().mode();
    match input {
        PasteInput::Paths(paths) => insert_paths(session, &paths),
        PasteInput::Text(text) => session.input(&paste(&text, mode)),
        PasteInput::Image(file) => {
            if !mode.contains(TermMode::BRACKETED_PASTE) {
                return Err("Aguarde o campo de mensagem do Claude Code para colar a imagem.");
            }
            let path = file_paths_text(std::slice::from_ref(&file.attachment().path))?;
            // Claude Code recognizes a standalone image path inside a bracketed paste.
            session.input(&paste(path.trim_end(), mode))?;
            session.clipboard_images.push(file);
            Ok(())
        }
    }
}

/// Capture a bounded excerpt from rendered terminal cells only, honoring a rectangular selection.
pub fn excerpt(session: &Session) -> String {
    let term = session.term();
    let selected = term.selection.as_ref().and_then(|s| s.to_range(&*term));
    let end = selected
        .as_ref()
        .map_or(term.bottommost_line(), |s| s.end.line)
        .0;
    let start = selected
        .as_ref()
        .map_or(term.topmost_line(), |s| s.start.line)
        .0
        .max(end - 59);
    let mut text = String::new();
    for line in start..=end {
        let row = &term.grid()[Line(line)];
        let from = selected
            .as_ref()
            .filter(|s| s.is_block || s.start.line.0 == line)
            .map_or(0, |s| s.start.column.0);
        let to = selected
            .as_ref()
            .filter(|s| s.is_block || s.end.line.0 == line)
            .map_or(term.last_column().0, |s| s.end.column.0);
        let mut rendered = String::new();
        for col in from..=to {
            let cell = &row[Column(col)];
            if cell.flags.contains(Flags::HIDDEN) {
                rendered.push(' ');
            } else if !cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                rendered.push(cell.c);
                if let Some(combining) = cell.zerowidth() {
                    rendered.extend(combining.iter().take(16));
                }
            }
        }
        text.push_str(rendered.trim_end());
        if !row[Column(to)].flags.contains(Flags::WRAPLINE) {
            text.push('\n');
        }
    }
    text.trim().to_owned()
}

// A handoff is a draft. Even a destination without bracketed paste must never receive Enter.
fn note_bytes(text: &str, mode: TermMode) -> Vec<u8> {
    let printable: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control())
        .collect();
    if printable.trim().is_empty() {
        return Vec::new();
    }
    paste(printable.trim(), mode)
}
pub fn insert_note(session: &Session, text: &str) -> Result<(), &'static str> {
    let mode = *session.term().mode();
    let bytes = note_bytes(text, mode);
    if bytes.is_empty() {
        return Err("O resumo precisa conter texto legível.");
    }
    session.input(&bytes)
}

fn mouse(
    mode: TermMode,
    mut button: u8,
    col: usize,
    row: usize,
    release: bool,
    m: Modifiers,
) -> Vec<u8> {
    button += 4 * m.shift as u8 + 8 * m.alt as u8 + 16 * m.ctrl as u8;
    if mode.contains(TermMode::SGR_MOUSE) {
        format!(
            "\x1b[<{button};{col};{row}{}",
            if release { 'm' } else { 'M' }
        )
        .into_bytes()
    } else {
        if col > 223 || row > 223 {
            return Vec::new();
        }
        vec![
            27,
            91,
            77,
            32 + if release { 3 } else { button },
            32 + col as u8,
            32 + row as u8,
        ]
    }
}

pub enum FileAction {
    Choose,
    Paste,
    PasteClipboard,
}

pub struct View {
    pub response: egui::Response,
    pub file_action: Option<FileAction>,
    pub error: Option<String>,
    pub paste_images: bool,
}

fn cell_size(ctx: &egui::Context, font: &egui::FontId) -> Vec2 {
    // Egui rounds every glyph advance to a physical pixel. Use that same width
    // for the grid so separate styled runs start in the right column.
    let scale = ctx.pixels_per_point();
    ctx.fonts(|f| {
        egui::vec2(
            (f.glyph_width(font, 'M') * scale).round().max(1.) / scale,
            f.row_height(font),
        )
    })
}

pub fn show(
    ui: &mut egui::Ui,
    session: &mut Session,
    font_size: f32,
    focus: bool,
    interactive: bool,
    live: bool,
    paste_images: bool,
) -> View {
    let paste_images = interactive && live && paste_images;
    let font = egui::FontId::monospace(font_size);
    let cell = cell_size(ui.ctx(), &font);
    let (area, response) = ui.allocate_exact_size(
        ui.available_size().max(Vec2::splat(1.)),
        egui::Sense::click_and_drag(),
    );
    let rect = area.shrink(6.);
    let cols = (rect.width() / cell.x).floor().clamp(2., 600.) as u16;
    let rows = (rect.height() / cell.y).floor().clamp(1., 300.) as u16;
    session.resize(Size(cols, rows));
    if interactive && (focus || response.is_pointer_button_down_on() || response.clicked()) {
        response.request_focus()
    }
    let focused = interactive && response.has_focus();
    if focused {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
    }
    session.visible(true);
    let mut term = session.term();
    let mode = *term.mode();
    let modifiers = ui.input(|i| i.modifiers);
    let reporting = |m: Modifiers| live && mode.intersects(TermMode::MOUSE_MODE) && !m.shift;
    let events = if focused || (interactive && (response.hovered() || response.dragged())) {
        ui.input(|i| i.events.clone())
    } else {
        Vec::new()
    };
    let mut bytes = Vec::new();
    let hovered = interactive && response.hovered();
    let position = |p: Pos2| {
        let c = ((p.x - rect.left()) / cell.x).clamp(0., cols as f32 - 0.01);
        let r = ((p.y - rect.top()) / cell.y).clamp(0., rows as f32 - 0.01);
        (
            c as usize,
            r as usize,
            if c.fract() < 0.5 {
                Side::Left
            } else {
                Side::Right
            },
        )
    };
    for event in events {
        match event {
            Event::Text(s) if focused && live => {
                if modifiers.alt {
                    bytes.push(27)
                }
                bytes.extend_from_slice(s.as_bytes())
            }
            Event::Ime(egui::ImeEvent::Commit(s)) if focused && live => {
                bytes.extend_from_slice(s.as_bytes())
            }
            Event::Paste(s) if focused && live => bytes.extend(paste(&s, mode)),
            Event::Copy if focused => {
                if let Some(s) = term.selection_to_string() {
                    ui.ctx().copy_text(s);
                } else if live && !modifiers.shift {
                    bytes.push(3)
                }
            }
            Event::Cut if focused && live => bytes.push(24),
            Event::Key {
                key: k,
                modifiers: m,
                pressed: true,
                ..
            } if focused => {
                if m.ctrl && !m.alt && k == Key::Insert {
                    if let Some(text) = term.selection_to_string() {
                        ui.ctx().copy_text(text);
                    }
                } else if live && m.shift && !m.ctrl && !m.alt && k == Key::Insert {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                } else if m.shift && matches!(k, Key::PageUp | Key::PageDown) {
                    term.scroll_display(if k == Key::PageUp {
                        Scroll::PageUp
                    } else {
                        Scroll::PageDown
                    });
                } else if live && let Some(seq) = key(k, m, mode) {
                    bytes.extend(seq)
                }
            }
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: m,
            } if hovered || (interactive && response.dragged()) => {
                let (c, r, side) = position(pos);
                if reporting(m) {
                    let b = match button {
                        egui::PointerButton::Primary => 0,
                        egui::PointerButton::Middle => 1,
                        egui::PointerButton::Secondary => 2,
                        _ => continue,
                    };
                    bytes.extend(mouse(mode, b, c + 1, r + 1, !pressed, m));
                } else if pressed && button == egui::PointerButton::Primary {
                    let point = Point::new(
                        Line(r as i32 - term.grid().display_offset() as i32),
                        Column(c),
                    );
                    term.selection = Some(Selection::new(
                        if response.double_clicked() {
                            SelectionType::Semantic
                        } else {
                            SelectionType::Simple
                        },
                        point,
                        side,
                    ));
                }
            }
            Event::PointerMoved(pos) if interactive && (hovered || response.dragged()) => {
                let (c, r, side) = position(pos);
                let down = ui.input(|i| i.pointer.primary_down());
                if reporting(modifiers)
                    && (mode.contains(TermMode::MOUSE_MOTION)
                        || (down && mode.contains(TermMode::MOUSE_DRAG)))
                {
                    bytes.extend(mouse(
                        mode,
                        if down { 32 } else { 35 },
                        c + 1,
                        r + 1,
                        false,
                        modifiers,
                    ));
                } else if down
                    && !reporting(modifiers)
                    && response.dragged_by(egui::PointerButton::Primary)
                {
                    let offset = term.grid().display_offset() as i32;
                    if let Some(sel) = &mut term.selection {
                        sel.update(Point::new(Line(r as i32 - offset), Column(c)), side);
                    }
                }
            }
            Event::MouseWheel {
                delta,
                unit,
                modifiers,
            } if hovered && delta.y != 0. => {
                let lines = match unit {
                    egui::MouseWheelUnit::Point => (delta.y.abs() / cell.y).ceil(),
                    egui::MouseWheelUnit::Line => delta.y.abs() * 3.,
                    egui::MouseWheelUnit::Page => rows as f32,
                }
                .clamp(1., 100.) as i32;
                if reporting(modifiers) {
                    let (c, r, _) = position(response.hover_pos().unwrap_or(rect.min));
                    for _ in 0..lines {
                        bytes.extend(mouse(
                            mode,
                            if delta.y > 0. { 64 } else { 65 },
                            c + 1,
                            r + 1,
                            false,
                            modifiers,
                        ));
                    }
                } else if live
                    && mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL)
                    && !modifiers.shift
                {
                    for _ in 0..lines {
                        bytes.extend(
                            key(
                                if delta.y > 0. {
                                    Key::ArrowUp
                                } else {
                                    Key::ArrowDown
                                },
                                Modifiers::NONE,
                                mode,
                            )
                            .unwrap(),
                        );
                    }
                } else {
                    term.scroll_display(Scroll::Delta(if delta.y > 0. { lines } else { -lines }));
                }
            }
            _ => (),
        }
    }
    if !bytes.is_empty() && term.grid().display_offset() > 0 {
        term.scroll_display(Scroll::Bottom);
    }
    let mut file_action = None;
    if interactive && (!reporting(modifiers) || response.context_menu_opened()) {
        response.context_menu(|ui| {
            let selection = term.selection_to_string();
            if ui
                .add_enabled(selection.is_some(), egui::Button::new("Copiar"))
                .clicked()
            {
                if let Some(text) = selection {
                    ui.ctx().copy_text(text);
                }
                ui.close_menu();
            }
            if ui.add_enabled(live, egui::Button::new("Colar")).clicked() {
                response.request_focus();
                if paste_images {
                    file_action = Some(FileAction::PasteClipboard);
                } else {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
                ui.close_menu();
            }
            if ui
                .add_enabled(live, egui::Button::new("Colar caminhos de arquivos"))
                .clicked()
            {
                file_action = Some(FileAction::Paste);
                ui.close_menu();
            }
            if ui
                .add_enabled(live, egui::Button::new("Inserir caminho de arquivo…"))
                .clicked()
            {
                file_action = Some(FileAction::Choose);
                ui.close_menu();
            }
        });
    }
    // Coalesce equal attributes within a row. Complex glyphs get a separate run
    // so font fallback cannot shift the following terminal column.
    struct Run {
        x: usize,
        y: i32,
        width: usize,
        fg: Color32,
        bg: Color32,
        flags: Flags,
        text: std::ops::Range<usize>,
        simple: bool,
        wide: bool,
    }
    let content = term.renderable_content();
    let default_bg = color(
        Color::Named(alacritty_terminal::vte::ansi::NamedColor::Background),
        content.colors,
    );
    let mut runs: Vec<Run> = Vec::new();
    let mut run_text = String::new();
    let mut cursor = None;
    for indexed in content.display_iter {
        let d = indexed.cell;
        let x = indexed.point.column.0;
        let y = indexed.point.line.0 + content.display_offset as i32;
        let (mut fg, mut bg) = (color(d.fg, content.colors), color(d.bg, content.colors));
        if d.flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg)
        }
        if d.flags.contains(Flags::DIM) {
            fg = fg.gamma_multiply(0.68);
        }
        if content.selection.is_some_and(|s| s.contains(indexed.point)) {
            bg = Color32::from_rgb(50, 83, 106);
        }
        if content.cursor.point == indexed.point {
            cursor = Some((x, y, content.cursor.shape));
            if focused && content.cursor.shape == CursorShape::Block {
                bg = Color32::from_rgb(137, 213, 182);
                fg = default_bg;
            }
        }
        let flags =
            d.flags & (Flags::BOLD | Flags::ITALIC | Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
        let simple = d.c.is_ascii() && d.extra.is_none();
        let hidden = d
            .flags
            .intersects(Flags::HIDDEN | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
        let ch = if hidden { ' ' } else { d.c };
        if let Some(run) = runs.last_mut()
            && simple
            && run.simple
            && run.y == y
            && run.x + run.width == x
            && run.fg == fg
            && run.bg == bg
            && run.flags == flags
        {
            run.width += 1;
            run_text.push(ch);
            run.text.end = run_text.len();
        } else {
            let start = run_text.len();
            run_text.push(ch);
            if !hidden && let Some(extra) = d.zerowidth() {
                run_text.extend(extra);
            }
            runs.push(Run {
                x,
                y,
                width: 1,
                fg,
                bg,
                flags,
                text: start..run_text.len(),
                simple,
                wide: !hidden && d.flags.contains(Flags::WIDE_CHAR),
            });
        }
    }
    drop(term);
    let input_error = if bytes.is_empty() {
        None
    } else {
        session.input(&bytes).err().map(str::to_owned)
    };
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 3., default_bg);
    let pos = |x: usize, y: i32| rect.min + egui::vec2(x as f32 * cell.x, y as f32 * cell.y);
    // Draw backgrounds before the glyphs, including for wide glyphs whose
    // second cell may carry selection or cursor colors.
    for run in &runs {
        if run.bg != default_bg {
            let bounds = Rect::from_min_size(
                pos(run.x, run.y),
                egui::vec2(cell.x * run.width as f32, cell.y),
            );
            painter.rect_filled(bounds, 0., run.bg);
        }
    }
    for run in runs {
        let bounds = Rect::from_min_size(
            pos(run.x, run.y),
            egui::vec2(cell.x * (run.width + usize::from(run.wide)) as f32, cell.y),
        );
        let text = run_text[run.text].trim_end_matches(' ');
        if !text.is_empty() {
            let format = egui::TextFormat {
                font_id: font.clone(),
                color: run.fg,
                italics: run.flags.contains(Flags::ITALIC),
                ..Default::default()
            };
            let job = egui::text::LayoutJob::single_section(text.into(), format);
            let galley = ui.fonts(|f| f.layout_job(job));
            let painter = painter.with_clip_rect(bounds);
            if run.flags.contains(Flags::BOLD) {
                painter.galley(bounds.min + egui::vec2(0.45, 0.), galley.clone(), run.fg);
            }
            painter.galley(bounds.min, galley, run.fg);
        }
        if run.flags.intersects(Flags::ALL_UNDERLINES) {
            painter.hline(bounds.x_range(), bounds.bottom() - 1., (1., run.fg));
        }
        if run.flags.contains(Flags::STRIKEOUT) {
            painter.hline(bounds.x_range(), bounds.center().y, (1., run.fg));
        }
    }
    if let Some((x, y, shape)) = cursor {
        let r = Rect::from_min_size(pos(x, y), cell);
        let stroke = (1.5, Color32::from_rgb(137, 213, 182));
        match shape {
            CursorShape::Beam => {
                painter.vline(r.left(), r.y_range(), stroke);
            }
            CursorShape::Underline => {
                painter.hline(r.x_range(), r.bottom() - 1., stroke);
            }
            CursorShape::HollowBlock => {
                painter.rect_stroke(r, 0., stroke, egui::StrokeKind::Inside);
            }
            _ => (),
        }
    }
    if focused {
        painter.rect_stroke(
            area,
            3.,
            (1., Color32::from_rgb(67, 117, 105)),
            egui::StrokeKind::Inside,
        );
    }
    View {
        response,
        file_action,
        error: input_error,
        paste_images,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handoff_inserts_a_draft_without_submit_or_terminal_controls() {
        let text = "  objetivo\r\npasso\t1\u{3}\u{1b}[201~\n";
        assert_eq!(
            note_bytes(text, TermMode::empty()),
            b"objetivo  passo 1[201~"
        );
        assert_eq!(
            note_bytes(text, TermMode::BRACKETED_PASTE),
            b"\x1b[200~objetivo  passo 1[201~\x1b[201~"
        );
        assert!(note_bytes("\n\r\u{3}", TermMode::empty()).is_empty());
    }
    #[test]
    fn cursor_keys_follow_application_mode_and_modifiers() {
        assert_eq!(
            key(Key::ArrowLeft, Modifiers::NONE, TermMode::APP_CURSOR).unwrap(),
            b"\x1bOD"
        );
        assert_eq!(
            key(Key::ArrowLeft, Modifiers::CTRL, TermMode::NONE).unwrap(),
            b"\x1b[1;5D"
        );
        assert_eq!(key(Key::C, Modifiers::CTRL, TermMode::NONE).unwrap(), [3]);
    }
    #[test]
    fn shifted_enter_sends_the_line_feed_without_changing_enter_or_alt_enter() {
        let mode = TermMode::BRACKETED_PASTE;
        assert_eq!(key(Key::Enter, Modifiers::SHIFT, mode).unwrap(), b"\n");
        assert_eq!(key(Key::J, Modifiers::CTRL, mode).unwrap(), b"\n");
        assert_eq!(key(Key::Enter, Modifiers::NONE, mode).unwrap(), b"\r");
        assert_eq!(key(Key::Enter, Modifiers::ALT, mode).unwrap(), b"\x1b\r");
    }
    #[test]
    fn bracketed_paste_preserves_newlines_without_early_terminator() {
        assert_eq!(
            paste("ação\nlinha", TermMode::BRACKETED_PASTE),
            "\x1b[200~ação\nlinha\x1b[201~".as_bytes()
        );
        assert_eq!(
            paste("a\x1b[201~b", TermMode::BRACKETED_PASTE),
            b"\x1b[200~a[201~b\x1b[201~"
        );
        assert_eq!(paste("a\r\nb", TermMode::NONE), b"a\rb");
    }

    #[test]
    fn file_paths_preserve_spaces_quotes_and_accents_without_sending_enter() {
        let paths = [
            PathBuf::from("/tmp/Minha ação.txt"),
            PathBuf::from("/tmp/O'Reilly"),
        ];
        let text = file_paths_text(&paths).unwrap();
        assert_eq!(
            shlex::split(&text).unwrap(),
            ["/tmp/Minha ação.txt", "/tmp/O'Reilly"]
        );
        assert!(!paste(&text, TermMode::empty()).contains(&b'\r'));
        assert!(file_paths_text(&[PathBuf::from("/tmp/arquivo\n.txt")]).is_err());
    }

    #[test]
    fn ascii_runs_land_on_grid_columns_at_fractional_display_scales() {
        for scale in [1., 1.25, 1.5, 2.] {
            let ctx = egui::Context::default();
            let mut input = egui::RawInput::default();
            input
                .viewports
                .get_mut(&input.viewport_id)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let _ = ctx.run(input, |ctx| {
                let source = "A verificacao: prazo, codigo e roteiro ".repeat(3);
                for size in [13., 15., 17.] {
                    let font = egui::FontId::monospace(size);
                    let width = cell_size(ctx, &font).x;
                    let galley =
                        ctx.fonts(|f| f.layout_no_wrap(source.clone(), font, Color32::WHITE));
                    for (column, glyph) in galley.rows[0].glyphs.iter().enumerate() {
                        assert!(
                            (glyph.pos.x - column as f32 * width).abs() < 0.02,
                            "scale {scale}, size {size}, column {column}"
                        );
                    }
                }
            });
        }
    }
}
