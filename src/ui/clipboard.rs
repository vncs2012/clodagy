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
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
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

impl Clipboard {
    pub fn new(window: &(impl HasDisplayHandle + HasWindowHandle)) -> Self {
        if let (Ok(display), Ok(handle)) = (window.display_handle(), window.window_handle())
            && let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(window)) =
                (display.as_raw(), handle.as_raw())
            && let Some(wayland) = Wayland::new(display, window)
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
                let bytes =
                    read_clipboard_pipe(stream, MAX_BYTES as usize, Duration::from_secs(4))?;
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

fn read_clipboard_pipe(mut reader: File, limit: usize, timeout: Duration) -> io::Result<Vec<u8>> {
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
}

impl Wayland {
    fn new(
        display: raw_window_handle::WaylandDisplayHandle,
        window: raw_window_handle::WaylandWindowHandle,
    ) -> Option<Self> {
        // Keep a guest queue on eframe's display for clipboard selections and drops.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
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
        Some(Self {
            connection,
            queue,
            offers: Offers {
                surface,
                selections: Vec::new(),
                drags: HashMap::new(),
                dropped: None,
            },
            devices,
            seats,
        })
    }

    fn paste(&mut self, allow_image: bool) -> io::Result<Option<PasteRead>> {
        self.queue
            .roundtrip(&mut self.offers)
            .map_err(io::Error::other)?;
        let Some((_, offer)) = self.offers.selections.last() else {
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
        // Clipboard managers may stream a cached offer using pipe-specific operations.
        let mut pipe = [0; 2];
        let (reader, writer) = unsafe {
            crate::process::checked(libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC))?;
            (File::from_raw_fd(pipe[0]), File::from_raw_fd(pipe[1]))
        };
        offer.receive(mime.clone(), writer.as_fd());
        self.connection.flush().map_err(io::Error::other)?;
        Ok(Some(match format {
            Some(format) => PasteRead::Text(format, reader),
            None => PasteRead::Png(reader),
        }))
    }

    fn file_drop(&mut self, ctx: &egui::Context) -> file_drop::Frame {
        let _ = self.queue.dispatch_pending(&mut self.offers);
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
            wayland: true,
        }
    }
}

impl Drop for Wayland {
    fn drop(&mut self) {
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
    dropped: Option<(egui::Pos2, file_drop::Files)>,
}

struct Drag {
    offer: WlDataOffer,
    pos: egui::Pos2,
}

impl Drag {
    fn receive(&self) -> io::Result<Option<file_drop::Files>> {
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
        if current {
            self.offer.finish();
        }
        Ok(Some(file_drop::Files::UriList(reader)))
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
                    if let Ok(Some(files)) = drag.receive() {
                        state.dropped = Some((drag.pos, files));
                    }
                    drag.offer.destroy();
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
