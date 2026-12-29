mod links;

use super::file_drop;
use crate::chat::attachment::{MAX_BYTES, MAX_IMAGE_PIXELS};
use eframe::egui;
use links::Format;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Cursor, Read},
    os::{
        fd::{AsFd, AsRawFd, FromRawFd},
        unix::net::UnixStream,
    },
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, TryLockError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
    backend::{Backend, ObjectId},
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::{DndAction, WlDataDeviceManager},
        wl_data_offer::{self, WlDataOffer},
        wl_registry::WlRegistry,
        wl_seat::WlSeat,
        wl_surface::WlSurface,
    },
};

#[derive(Clone, Default)]
pub(super) struct ClipboardShortcut {
    v_pressed: bool,
    pasted_text: bool,
}

impl ClipboardShortcut {
    pub(super) fn fallback_requested(&mut self, events: &[egui::Event]) -> bool {
        let mut requested = false;
        for event in events {
            match event {
                egui::Event::Paste(_) => self.pasted_text = true,
                egui::Event::Key {
                    key: egui::Key::V,
                    pressed: true,
                    ..
                } => self.v_pressed = true,
                egui::Event::Key {
                    key: egui::Key::V,
                    pressed: false,
                    modifiers,
                    ..
                } => {
                    let ordinary_v = std::mem::take(&mut self.v_pressed);
                    let text = std::mem::take(&mut self.pasted_text);
                    // The native integration consumes the press on Ctrl+V. Its release can arrive
                    // after Ctrl has been released. Rich links and images may emit no text event.
                    requested |= !ordinary_v && !text && !modifiers.alt;
                }
                _ => {}
            }
        }
        requested
    }
}

pub(super) enum Clipboard {
    X11,
    Wayland(Box<Wayland>),
}

pub(super) enum PasteRead {
    X11 { allow_image: bool },
    Text(Format, File),
    Png(File),
}

pub(super) enum Pasted {
    Text(String),
    Png(Vec<u8>),
}

const FILE_TYPES: [(&str, ()); 2] = [
    (file_drop::URI_LIST, ()),
    ("x-special/gnome-copied-files", ()),
];

pub(super) enum FilePaste {
    X11,
    Wayland(File),
}

impl FilePaste {
    pub(super) fn read(self) -> io::Result<Vec<PathBuf>> {
        let decode = |bytes: &[u8]| {
            let paths = file_drop::local_paths(std::str::from_utf8(bytes).ok()?.trim_matches('\0'));
            (!paths.is_empty()).then_some(paths)
        };
        let paths = match self {
            Self::X11 => links::read_x11_selection(&FILE_TYPES, |(), bytes| decode(bytes))?,
            Self::Wayland(reader) => decode(&read_clipboard_pipe(
                reader,
                links::MAX_TEXT_BYTES,
                Duration::from_secs(1),
            )?),
        };
        Ok(paths.unwrap_or_default())
    }
}

impl Clipboard {
    pub fn new(window: &(impl HasDisplayHandle + HasWindowHandle), ctx: &egui::Context) -> Self {
        if let (Ok(display), Ok(handle)) = (window.display_handle(), window.window_handle())
            && let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(window)) =
                (display.as_raw(), handle.as_raw())
            && let Some(wayland) = Wayland::new(display, window, ctx)
        {
            return Self::Wayland(Box::new(wayland));
        }
        Self::X11
    }

    pub fn request_paste(&mut self, allow_image: bool) -> io::Result<Option<PasteRead>> {
        match self {
            Self::X11 => Ok(Some(PasteRead::X11 { allow_image })),
            Self::Wayland(wayland) => wayland.paste(allow_image),
        }
    }

    pub fn request_files(&mut self) -> io::Result<Option<FilePaste>> {
        match self {
            Self::X11 => Ok(Some(FilePaste::X11)),
            Self::Wayland(wayland) => wayland.paste_files(),
        }
    }

    pub fn file_drop(&mut self, ctx: &egui::Context) -> Option<file_drop::Frame> {
        let Self::Wayland(wayland) = self else {
            return None;
        };
        Some(wayland.file_drop(ctx))
    }
}

impl PasteRead {
    pub(super) fn read(self) -> io::Result<Option<Pasted>> {
        let bytes = match self {
            Self::X11 { allow_image } => {
                if let Some(text) = links::read_x11()? {
                    return Ok(Some(Pasted::Text(text)));
                }
                if !allow_image {
                    return Ok(None);
                }
                use image::ImageEncoder;
                let mut clipboard = arboard::Clipboard::new().map_err(io::Error::other)?;
                let screenshot = match clipboard.get_image() {
                    Ok(image) => image,
                    Err(arboard::Error::ContentNotAvailable) => return Ok(None),
                    Err(error) => return Err(io::Error::other(error)),
                };
                let width = u32::try_from(screenshot.width).map_err(io::Error::other)?;
                let height = u32::try_from(screenshot.height).map_err(io::Error::other)?;
                check_dimensions(width, height)?;
                let mut bytes = Vec::new();
                image::codecs::png::PngEncoder::new(&mut bytes)
                    .write_image(
                        &screenshot.bytes,
                        width,
                        height,
                        image::ExtendedColorType::Rgba8,
                    )
                    .map_err(io::Error::other)?;
                bytes
            }
            Self::Text(format, stream) => {
                let bytes =
                    read_clipboard_pipe(stream, links::MAX_TEXT_BYTES, Duration::from_secs(1))?;
                if bytes.is_empty() {
                    return Err(io::Error::other(
                        "A área de transferência não entregou o conteúdo. Copie o endereço como texto e tente novamente.",
                    ));
                }
                return Ok(format.read(&bytes).map(Pasted::Text));
            }
            Self::Png(stream) => {
                let mut bytes =
                    read_clipboard_pipe(stream, MAX_BYTES as usize, Duration::from_secs(4))?;
                if bytes.is_empty() {
                    // Some compositors invalidate the guest data offer when the
                    // window's toolkit also has a data device on the same seat.
                    bytes = read_wayland_png_with_helper()?;
                }
                let (width, height) =
                    image::ImageReader::with_format(Cursor::new(&bytes), image::ImageFormat::Png)
                        .into_dimensions()
                        .map_err(io::Error::other)?;
                check_dimensions(width, height)?;
                bytes
            }
        };
        Ok(Some(Pasted::Png(bytes)))
    }
}

fn read_wayland_png_with_helper() -> io::Result<Vec<u8>> {
    let mut child = Command::new("wl-paste")
        .args(["--no-newline", "--type", "image/png"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                io::Error::other(
                    "O compositor requer wl-paste (pacote wl-clipboard) para colar o print.",
                )
            } else {
                error
            }
        })?;
    let reader = child.stdout.take().expect("stdout configurado como pipe");
    let result = read_clipboard_pipe(reader, MAX_BYTES as usize, Duration::from_secs(4));
    // Also reap the helper if the compositor stalls or exceeds the size limit.
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
        child.wait()?;
    }
    let bytes = result?;
    if bytes.is_empty() {
        return Err(io::Error::other(
            "A área de transferência do Wayland não entregou o print.",
        ));
    }
    Ok(bytes)
}

fn read_clipboard_pipe(
    mut reader: impl Read + AsRawFd,
    limit: usize,
    timeout: Duration,
) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let mut poll = [crate::process::poll_fd(reader.as_raw_fd(), libc::POLLIN)];
        crate::process::poll(&mut poll, remaining.as_millis() as i32)?;
        if remaining.is_zero() || poll[0].revents == 0 {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "A área de transferência demorou a responder.",
            ));
        }
        let n = reader.read(&mut chunk)?;
        if n == 0 {
            return Ok(bytes);
        }
        if bytes.len() + n > limit {
            return Err(io::Error::other("O conteúdo copiado é grande demais."));
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
}

fn check_dimensions(width: u32, height: u32) -> io::Result<()> {
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
        return Err(io::Error::other(
            "O print excede o tamanho de imagem suportado.",
        ));
    }
    Ok(())
}

pub(super) struct Wayland {
    connection: Connection,
    queue: EventQueue<Offers>,
    offers: Offers,
    devices: Vec<WlDataDevice>,
    seats: Vec<WlSeat>,
    dispatch_gate: Arc<Mutex<()>>,
    inner_queue_pump: Option<InnerQueuePump>,
}

impl Wayland {
    fn new(
        display: raw_window_handle::WaylandDisplayHandle,
        window: raw_window_handle::WaylandWindowHandle,
        ctx: &egui::Context,
    ) -> Option<Self> {
        // Keep a guest queue on eframe's display for clipboard selections and drops.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend.clone());
        let surface =
            unsafe { ObjectId::from_ptr(WlSurface::interface(), window.surface.as_ptr().cast()) }
                .ok()?;
        let (globals, queue) = registry_queue_init::<Offers>(&connection).ok()?;
        let handle = queue.handle();
        let manager: WlDataDeviceManager = globals.bind(&handle, 1..=3, ()).ok()?;
        let seats: Vec<WlSeat> = globals.contents().with_list(|list| {
            list.iter()
                .filter(|global| global.interface == "wl_seat")
                .map(|global| {
                    globals
                        .registry()
                        .bind(global.name, global.version.min(5), &handle, ())
                })
                .collect()
        });
        let devices = seats
            .iter()
            .map(|seat| manager.get_data_device(seat, &handle, ()))
            .collect();
        globals.destroy();
        connection.flush().ok()?;
        let dispatch_gate = Arc::new(Mutex::new(()));
        let inner_queue_pump =
            InnerQueuePump::start(backend, Arc::clone(&dispatch_gate), ctx.clone()).ok();
        Some(Self {
            connection,
            queue,
            offers: Offers {
                surface,
                selections: Vec::new(),
                drags: HashMap::new(),
                transfers: Vec::new(),
                dropped: None,
            },
            devices,
            seats,
            dispatch_gate,
            inner_queue_pump,
        })
    }

    fn selection(&mut self) -> io::Result<Option<WlDataOffer>> {
        let _dispatch = self
            .dispatch_gate
            .lock()
            .map_err(|_| io::Error::other("A fila Wayland foi interrompida."))?;
        self.queue
            .roundtrip(&mut self.offers)
            .map_err(io::Error::other)?;
        Ok(self
            .offers
            .selections
            .last()
            .map(|(_, offer)| offer.clone()))
    }

    fn paste_files(&mut self) -> io::Result<Option<FilePaste>> {
        let Some(offer) = self.selection()? else {
            return Ok(None);
        };
        let Some(data) = offer.data::<OfferData>() else {
            return Ok(None);
        };
        let types = data.mime_types.lock().unwrap();
        let mime = FILE_TYPES.iter().find_map(|(mime, ())| {
            types
                .iter()
                .find(|offered| offered.eq_ignore_ascii_case(mime))
        });
        mime.map(|mime| self.receive(&offer, mime).map(FilePaste::Wayland))
            .transpose()
    }

    fn paste(&mut self, allow_image: bool) -> io::Result<Option<PasteRead>> {
        let Some(offer) = self.selection()? else {
            return Ok(None);
        };
        let Some(data) = offer.data::<OfferData>() else {
            return Ok(None);
        };
        let types = data.mime_types.lock().unwrap();
        let text = links::TEXT_TYPES.into_iter().find_map(|(mime, format)| {
            types
                .iter()
                .find(|offered| offered.eq_ignore_ascii_case(mime))
                .map(|offered| (offered, format))
        });
        let (mime, format) = if let Some((mime, format)) = text {
            (mime, Some(format))
        } else if let Some(mime) = types
            .iter()
            .find(|mime| allow_image && mime == &"image/png")
        {
            (mime, None)
        } else {
            return Ok(None);
        };
        let reader = self.receive(&offer, mime)?;
        Ok(Some(match format {
            Some(format) => PasteRead::Text(format, reader),
            None => PasteRead::Png(reader),
        }))
    }

    fn receive(&self, offer: &WlDataOffer, mime: &str) -> io::Result<File> {
        // Clipboard managers may stream a cached offer using pipe-specific operations.
        let mut pipe = [0; 2];
        let (reader, writer) = unsafe {
            crate::process::checked(libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC))?;
            (File::from_raw_fd(pipe[0]), File::from_raw_fd(pipe[1]))
        };
        offer.receive(mime.to_owned(), writer.as_fd());
        self.connection.flush().map_err(io::Error::other)?;
        Ok(reader)
    }

    fn file_drop(&mut self, ctx: &egui::Context) -> file_drop::Frame {
        if let Ok(_dispatch) = self.dispatch_gate.try_lock() {
            let _ = self.queue.dispatch_pending(&mut self.offers);
        }
        // GTK may discard the data source on dnd_finished. Keep the offer on
        // the UI thread until the reader has consumed the list or cancelled.
        self.offers.transfers.retain(|(offer, received)| {
            match received.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return true,
                Ok(()) if offer.version() >= 3 => offer.finish(),
                _ => {}
            }
            offer.destroy();
            false
        });
        if !self.offers.transfers.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        let _ = self.connection.flush();
        let zoom = ctx.zoom_factor();
        let to_egui = |pos: egui::Pos2| egui::pos2(pos.x / zoom, pos.y / zoom);
        file_drop::Frame {
            hovered: self
                .offers
                .drags
                .values()
                .next()
                .map(|drag| to_egui(drag.pos)),
            dropped: self
                .offers
                .dropped
                .take()
                .map(|(pos, files)| (to_egui(pos), files)),
            poll_fallback: self.inner_queue_pump.is_none(),
        }
    }
}

// Winit owns the display and reads its socket. Only drain events already
// queued for this guest connection, never read from the display here.
const INNER_QUEUE_POLL: Duration = Duration::from_millis(50);

struct InnerQueuePump {
    stop: mpsc::Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl InnerQueuePump {
    fn start(
        backend: Backend,
        dispatch_gate: Arc<Mutex<()>>,
        ctx: egui::Context,
    ) -> io::Result<Self> {
        let (stop, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("clodagy-wayland-queue".into())
            .spawn(move || {
                while let Err(RecvTimeoutError::Timeout) = rx.recv_timeout(INNER_QUEUE_POLL) {
                    // A clipboard roundtrip must consume its own sync callback.
                    let dispatch = match dispatch_gate.try_lock() {
                        Ok(dispatch) => dispatch,
                        Err(TryLockError::WouldBlock) => continue,
                        Err(TryLockError::Poisoned(_)) => break,
                    };
                    let received = backend.dispatch_inner_queue().unwrap_or_default();
                    drop(dispatch);
                    if received > 0 {
                        ctx.request_repaint();
                    }
                }
            })?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for InnerQueuePump {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for Wayland {
    fn drop(&mut self) {
        drop(self.inner_queue_pump.take());
        for (offer, _) in self.offers.transfers.drain(..) {
            offer.destroy();
        }
        for (_, drag) in self.offers.drags.drain() {
            drag.offer.destroy();
        }
        for (_, offer) in self.offers.selections.drain(..) {
            offer.destroy();
        }
        for device in self.devices.drain(..) {
            if device.version() >= 2 {
                device.release();
            }
        }
        for seat in self.seats.drain(..) {
            if seat.version() >= 5 {
                seat.release();
            }
        }
        let _ = self.connection.flush();
    }
}

struct Offers {
    surface: ObjectId,
    selections: Vec<(ObjectId, WlDataOffer)>,
    drags: HashMap<ObjectId, Drag>,
    transfers: Vec<(WlDataOffer, mpsc::Receiver<()>)>,
    dropped: Option<(egui::Pos2, file_drop::Files)>,
}

struct Drag {
    offer: WlDataOffer,
    pos: egui::Pos2,
}

impl Drag {
    fn receive(&self) -> io::Result<Option<UnixStream>> {
        let current = self.offer.version() >= 3;
        if current
            && !self
                .offer
                .data::<OfferData>()
                .is_some_and(|data| data.copy.load(Ordering::Relaxed))
        {
            return Ok(None);
        }
        let (reader, writer) = UnixStream::pair()?;
        self.offer
            .receive(file_drop::URI_LIST.into(), writer.as_fd());
        Ok(Some(reader))
    }
}

#[derive(Default)]
struct OfferData {
    mime_types: Mutex<Vec<String>>,
    copy: AtomicBool,
}

impl Dispatch<WlRegistry, GlobalListContents> for Offers {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
wayland_client::delegate_noop!(Offers: ignore WlDataDeviceManager);
wayland_client::delegate_noop!(Offers: ignore WlSeat);

impl Dispatch<WlDataDevice, ()> for Offers {
    fn event(
        state: &mut Self,
        device: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Selection { id } => {
                if let Some(index) = state
                    .selections
                    .iter()
                    .position(|(seat, _)| *seat == device.id())
                {
                    state.selections.remove(index).1.destroy();
                }
                if let Some(offer) = id {
                    state.selections.push((device.id(), offer));
                }
            }
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id: Some(offer),
            } => {
                if let Some(drag) = state.drags.remove(&device.id()) {
                    drag.offer.destroy();
                }
                if surface.id() == state.surface
                    && offer.data::<OfferData>().is_some_and(|data| {
                        data.mime_types
                            .lock()
                            .unwrap()
                            .iter()
                            .any(|mime| mime == file_drop::URI_LIST)
                    })
                {
                    offer.accept(serial, Some(file_drop::URI_LIST.into()));
                    if offer.version() >= 3 {
                        offer.set_actions(DndAction::Copy, DndAction::Copy);
                    }
                    state.drags.insert(
                        device.id(),
                        Drag {
                            offer,
                            pos: egui::pos2(x as f32, y as f32),
                        },
                    );
                } else {
                    offer.destroy();
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if let Some(drag) = state.drags.get_mut(&device.id()) {
                    drag.pos = egui::pos2(x as f32, y as f32);
                }
            }
            wl_data_device::Event::Leave => {
                if let Some(drag) = state.drags.remove(&device.id()) {
                    drag.offer.destroy();
                }
            }
            wl_data_device::Event::Drop => {
                if let Some(drag) = state.drags.remove(&device.id()) {
                    if let Ok(Some(reader)) = drag.receive() {
                        let (tx, rx) = mpsc::channel();
                        state.transfers.push((drag.offer, rx));
                        state.dropped = Some((drag.pos, file_drop::Files::UriList(reader, tx)));
                    } else {
                        drag.offer.destroy();
                    }
                }
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(Offers, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, OfferData::default())
    ]);
}

impl Dispatch<WlDataOffer, OfferData> for Offers {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        data: &OfferData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_offer::Event::Offer { mime_type } => {
                data.mime_types.lock().unwrap().push(mime_type);
            }
            wl_data_offer::Event::Action { dnd_action } => {
                data.copy.store(
                    dnd_action == wayland_client::WEnum::Value(DndAction::Copy),
                    Ordering::Relaxed,
                );
            }
            _ => {}
        }
    }
}
