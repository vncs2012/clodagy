use super::style;
use crate::chat::attachment::{Attachment, MAX_BYTES, MAX_IMAGE_PIXELS};
use eframe::egui::{self, Align2, Color32, ColorImage, FontId, TextureHandle, Vec2, vec2};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, Cursor, Read},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

const CACHE_LIMIT: usize = 48;
const THUMB_WORKERS: usize = 2;
type Cache = Arc<Mutex<VecDeque<(PathBuf, ImageState)>>>;

enum ImageState {
    Loading(Receiver<Result<ColorImage, String>>),
    Ready(TextureHandle),
    Unavailable(String),
}

impl ImageState {
    fn start(ctx: &egui::Context, path: PathBuf, max_size: [u32; 2]) -> Self {
        let (send, recv) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = send.send(decode(&path, max_size).map_err(|error| error.to_string()));
            ctx.request_repaint();
        });
        Self::Loading(recv)
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Self::Loading(recv) = self {
            match recv.try_recv() {
                Ok(Ok(image)) => {
                    *self = Self::Ready(ctx.load_texture(
                        "imagem-anexada",
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                Ok(Err(error)) => *self = Self::Unavailable(error),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    *self = Self::Unavailable("A leitura da imagem foi interrompida.".into())
                }
            }
        }
    }
}

pub(super) fn supports(file: &Attachment) -> bool {
    format(&file.path).is_some()
}

fn format(path: &Path) -> Option<ImageFormat> {
    let suffix = path.extension()?;
    if suffix.eq_ignore_ascii_case("png") {
        Some(ImageFormat::Png)
    } else if suffix.eq_ignore_ascii_case("jpg") || suffix.eq_ignore_ascii_case("jpeg") {
        Some(ImageFormat::Jpeg)
    } else {
        None
    }
}

pub(super) fn thumbnail(ui: &mut egui::Ui, file: &Attachment, size: Vec2) {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let tooltip = format!("Ampliar {}", file.name);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &tooltip)
    });
    let light = !ui.visuals().dark_mode;
    ui.painter().rect_filled(rect, 7., style::rail(light));
    if let Some(texture) = cached_thumbnail(ui.ctx(), &file.path) {
        let inner = egui::Rect::from_center_size(
            rect.center(),
            fit(texture.size_vec2(), rect.size() - Vec2::splat(6.)),
        );
        ui.painter().image(
            texture.id(),
            inner,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            Color32::WHITE,
        );
    } else {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Imagem",
            FontId::proportional(12.),
            style::muted(light),
        );
    }
    if response
        .on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::ZoomIn)
        .clicked()
    {
        ui.ctx()
            .data_mut(|data| data.insert_temp(request_id(), Some(file.clone())));
    }
}

fn request_id() -> egui::Id {
    egui::Id::new("abrir-imagem-anexada")
}

pub(super) fn take_request(ctx: &egui::Context) -> Option<Attachment> {
    ctx.data_mut(|data| {
        data.remove_temp::<Option<Attachment>>(request_id())
            .flatten()
    })
}

fn cached_thumbnail(ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
    let cache = ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Cache>(egui::Id::new("miniaturas-de-anexos"))
            .clone()
    });
    let mut entries = cache.lock().unwrap();
    // Drain completed jobs first so offscreen thumbnails cannot hold all loading slots.
    for (_, state) in entries.iter_mut() {
        state.poll(ctx);
    }
    if let Some(index) = entries.iter().position(|(candidate, _)| candidate == path) {
        let entry = entries.remove(index).unwrap();
        let texture = match &entry.1 {
            ImageState::Ready(texture) => Some(texture.clone()),
            _ => None,
        };
        entries.push_back(entry);
        return texture;
    }
    if entries
        .iter()
        .filter(|(_, state)| matches!(state, ImageState::Loading(_)))
        .count()
        >= THUMB_WORKERS
    {
        return None;
    }
    if entries.len() == CACHE_LIMIT
        && let Some(index) = entries
            .iter()
            .position(|(_, state)| !matches!(state, ImageState::Loading(_)))
    {
        entries.remove(index);
    }
    entries.push_back((
        path.to_path_buf(),
        ImageState::start(ctx, path.to_path_buf(), [384, 256]),
    ));
    None
}

fn fit(size: Vec2, bounds: Vec2) -> Vec2 {
    size * (bounds.x / size.x).min(bounds.y / size.y)
}

pub(super) struct Viewer {
    file: Attachment,
    state: ImageState,
    full_size: bool,
}

impl Viewer {
    pub fn new(ctx: &egui::Context, file: Attachment) -> Self {
        let side = ctx.input(|input| input.max_texture_side).clamp(1, 8192) as u32;
        let state = ImageState::start(ctx, file.path.clone(), [side, side]);
        Self {
            file,
            state,
            full_size: false,
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) -> bool {
        self.state.poll(ui.ctx());
        ui.weak(&self.file.name);
        let space = vec2(
            ui.available_width().max(1.),
            (ui.ctx().screen_rect().height() - 192.).max(100.),
        );
        let mut zoom_available = false;
        match &self.state {
            ImageState::Loading(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Carregando imagem…");
                });
            }
            ImageState::Ready(texture) => {
                let original = texture.size_vec2();
                zoom_available = original.x > space.x || original.y > space.y;
                let size = if self.full_size {
                    original
                } else {
                    fit(original, space)
                };
                egui::ScrollArea::both()
                    .id_salt("print-ampliado")
                    .max_width(space.x)
                    .max_height(space.y)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.image((texture.id(), size));
                    });
            }
            ImageState::Unavailable(error) => {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Não foi possível abrir a imagem ({error})."),
                );
            }
        }
        let mut close = false;
        style::dialog_actions(ui, |ui| {
            close = ui.add(style::secondary("Fechar")).clicked();
            if zoom_available {
                let zoom = if self.full_size {
                    "Ajustar à janela"
                } else {
                    "Ampliar mais"
                };
                if ui.add(style::secondary(zoom)).clicked() {
                    self.full_size = !self.full_size;
                }
            }
        });
        close
    }
}

fn decode(path: &Path, max_size: [u32; 2]) -> io::Result<ColorImage> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("Arquivo indisponível"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("Arquivo maior que 25 MiB"));
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(160 * 1024 * 1024);
    let format = format(path).ok_or_else(|| io::Error::other("Formato de imagem indisponível"))?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(io::Error::other)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
        return Err(io::Error::other("A imagem excede o tamanho suportado"));
    }
    let image = DynamicImage::from_decoder(decoder).map_err(io::Error::other)?;
    let [max_width, max_height] = max_size;
    let rgba = if width > max_width || height > max_height {
        image
            .resize(max_width, max_height, image::imageops::FilterType::Triangle)
            .into_rgba8()
    } else {
        image.into_rgba8()
    };
    Ok(ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}
