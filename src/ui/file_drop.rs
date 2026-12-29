use super::style;
use eframe::egui::{self, Align2, FontId, Pos2, Rect, StrokeKind};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    io::{self, Read},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::mpsc,
    time::Duration,
};
use x11rb::{protocol::xproto::ConnectionExt, rust_connection::RustConnection};

pub(super) const URI_LIST: &str = "text/uri-list";

pub enum Files {
    Paths(Vec<PathBuf>),
    UriList(UnixStream, mpsc::Sender<()>),
}

impl Files {
    pub(super) fn paths(self) -> io::Result<Vec<PathBuf>> {
        let (stream, received) = match self {
            Self::Paths(paths) => return Ok(paths),
            Self::UriList(stream, received) => (stream, received),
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
        // Acknowledge only a complete URI list. An abandoned or failed read
        // disconnects the channel instead of reporting a successful drop.
        let _ = received.send(());
        Ok(paths)
    }
}

pub(super) fn local_paths(list: &str) -> Vec<PathBuf> {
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
    pub(super) poll_fallback: bool,
}

impl Frame {
    fn fallback_poll_interval(&self) -> Option<Duration> {
        self.poll_fallback.then_some(Duration::from_millis(80))
    }

    pub(super) fn target(&mut self, ui: &egui::Ui, area: Rect, prompt: &str) -> Option<Files> {
        let area = area.intersect(ui.clip_rect());
        if let Some(interval) = self.fallback_poll_interval() {
            ui.ctx().request_repaint_after(interval);
        }
        if self.hovered.is_some_and(|pos| area.contains(pos)) {
            let light = !ui.visuals().dark_mode;
            let accent = style::accent(light);
            let painter = ui.painter().with_clip_rect(area);
            let outline = area.shrink(2.);
            painter.rect_stroke(outline, 12., (2., accent), StrokeKind::Inside);
            let label = painter.layout_no_wrap(
                prompt.into(),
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
            poll_fallback: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_transfer_acknowledged_only_after_successful_read() {
        use std::io::Write;
        for (data, valid) in [
            ("file:///tmp/test%20file.txt\r\n", true),
            ("https://example.com/no-local-file\n", false),
            ("", false),
        ] {
            let (reader, mut writer) = UnixStream::pair().unwrap();
            let (tx, rx) = mpsc::channel();
            let files = Files::UriList(reader, tx);
            writer.write_all(data.as_bytes()).unwrap();
            drop(writer);
            assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));
            assert_eq!(files.paths().is_ok(), valid);
            assert_eq!(rx.try_recv().is_ok(), valid);
        }
    }

    #[test]
    fn uri_transfer_discarded_outside_a_target_is_not_acknowledged() {
        let (reader, _writer) = UnixStream::pair().unwrap();
        let (tx, rx) = mpsc::channel();
        drop(Files::UriList(reader, tx));
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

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

    #[test]
    fn fallback_polling_is_reserved_for_wayland_without_a_queue_pump() {
        assert_eq!(
            Frame {
                poll_fallback: true,
                ..Default::default()
            }
            .fallback_poll_interval(),
            Some(Duration::from_millis(80))
        );
        assert_eq!(
            Frame {
                poll_fallback: false,
                ..Default::default()
            }
            .fallback_poll_interval(),
            None
        );
    }
}
