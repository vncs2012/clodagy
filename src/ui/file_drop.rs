use super::style;
use eframe::egui::{self, Align2, FontId, Pos2, Rect, StrokeKind};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    io::{self, Read},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};
use x11rb::{protocol::xproto::ConnectionExt, rust_connection::RustConnection};

pub(super) const URI_LIST: &str = "text/uri-list";

pub enum Files {
    Paths(Vec<PathBuf>),
    UriList(UnixStream),
}

impl Files {
    pub(super) fn paths(self) -> io::Result<Vec<PathBuf>> {
        let stream = match self {
            Self::Paths(paths) => return Ok(paths),
            Self::UriList(stream) => stream,
        };
        const MAX_URI_BYTES: u64 = 256 * 1024;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        let mut list = String::new();
        stream.take(MAX_URI_BYTES + 1).read_to_string(&mut list)?;
        if list.len() as u64 > MAX_URI_BYTES {
            return Err(io::Error::other("A lista de arquivos é grande demais."));
        }
        let paths = local_paths(&list);
        if paths.is_empty() {
            return Err(io::Error::other("Arraste arquivos do seu computador."));
        }
        Ok(paths)
    }
}

fn local_paths(list: &str) -> Vec<PathBuf> {
    list.lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| url::Url::parse(line).ok())
        .filter_map(|uri| uri.to_file_path().ok())
        .collect()
}

#[derive(Default)]
pub struct Frame {
    pub(super) hovered: Option<Pos2>,
    pub(super) dropped: Option<(Pos2, Files)>,
    pub(super) wayland: bool,
}

impl Frame {
    pub(super) fn target(&mut self, ui: &egui::Ui, area: Rect) -> Option<Files> {
        let area = area.intersect(ui.clip_rect());
        if self.wayland {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }
        if self.hovered.is_some_and(|pos| area.contains(pos)) {
            let light = !ui.visuals().dark_mode;
            let accent = style::accent(light);
            let painter = ui.painter().with_clip_rect(area);
            let outline = area.shrink(2.);
            painter.rect_stroke(outline, 12., (2., accent), StrokeKind::Inside);
            let label = painter.layout_no_wrap(
                "Solte para anexar à conversa".into(),
                FontId::proportional(14.),
                ui.visuals().text_color(),
            );
            let position = area.center_top() + egui::vec2(0., 16.);
            let text = Align2::CENTER_TOP.anchor_size(position, label.size());
            painter.rect(
                text.expand2(egui::vec2(13., 7.)),
                10.,
                style::surface(light),
                (1., accent),
                StrokeKind::Inside,
            );
            painter.galley(text.min, label, ui.visuals().text_color());
        }
        if self
            .dropped
            .as_ref()
            .is_some_and(|(pos, _)| area.contains(*pos))
        {
            self.dropped.take().map(|(_, files)| files)
        } else {
            None
        }
    }
}

pub(super) struct X11 {
    connection: RustConnection,
    window: u32,
}

impl X11 {
    pub fn new(window: &impl HasWindowHandle) -> Option<Self> {
        let window = match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok()?,
            RawWindowHandle::Xcb(handle) => handle.window.get(),
            _ => return None,
        };
        let (connection, _) = x11rb::connect(None).ok()?;
        Some(Self { connection, window })
    }

    pub fn frame(&self, ctx: &egui::Context) -> Frame {
        let (hovered, files) = ctx.input_mut(|input| {
            (
                !input.raw.hovered_files.is_empty(),
                std::mem::take(&mut input.raw.dropped_files),
            )
        });
        if !hovered && files.is_empty() {
            return Frame::default();
        }
        // Winit reports paths for XDND, but it does not expose the drag coordinates.
        let pos = self
            .connection
            .query_pointer(self.window)
            .ok()
            .and_then(|reply| reply.reply().ok())
            .filter(|pointer| pointer.same_screen)
            .map(|pointer| {
                let scale = ctx.pixels_per_point();
                egui::pos2(
                    f32::from(pointer.win_x) / scale,
                    f32::from(pointer.win_y) / scale,
                )
            });
        if hovered {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        let paths: Vec<_> = files.into_iter().filter_map(|file| file.path).collect();
        Frame {
            hovered: pos.filter(|_| hovered),
            dropped: pos
                .filter(|_| !paths.is_empty())
                .map(|pos| (pos, Files::Paths(paths))),
            wayland: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_drops_use_local_paths_with_escaped_file_names() {
        assert_eq!(
            local_paths(concat!(
                "# Arquivos\r\n",
                "file:///tmp/Minha%20imagem.jpg\r\n",
                "https://example.com/remote.jpg\r\n",
                "file://remote/share/a.txt\r\n",
                "file:///tmp/a%23b.txt\r\n",
            )),
            [
                PathBuf::from("/tmp/Minha imagem.jpg"),
                PathBuf::from("/tmp/a#b.txt")
            ]
        );
    }
}
