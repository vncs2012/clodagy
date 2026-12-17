use eframe::egui::{self, Color32, Painter, Rect, TextureHandle, pos2};

const LOGOS: [(&str, &[u8]); 5] = [
    ("claude", include_bytes!("../../assets/agentes/claude.png")),
    ("codex", include_bytes!("../../assets/agentes/codex.png")),
    ("agy", include_bytes!("../../assets/agentes/agy.png")),
    (
        "opencode-light",
        include_bytes!("../../assets/agentes/opencode-light.png"),
    ),
    (
        "opencode-dark",
        include_bytes!("../../assets/agentes/opencode-dark.png"),
    ),
];

pub(super) fn load(ctx: &egui::Context, app_icon: &egui::IconData) {
    load_texture(
        ctx,
        "clodagy",
        [app_icon.width as usize, app_icon.height as usize],
        &app_icon.rgba,
    );
    for (name, png) in LOGOS {
        if let Ok(decoded) = image::load_from_memory_with_format(png, image::ImageFormat::Png) {
            let rgba = decoded.into_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            load_texture(ctx, name, size, rgba.as_raw());
        }
    }
}

fn load_texture(ctx: &egui::Context, name: &str, size: [usize; 2], rgba: &[u8]) {
    let image = egui::ColorImage::from_rgba_unmultiplied(size, rgba);
    let texture = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(("brand-logo", name)), texture));
}

pub(super) fn paint(painter: &Painter, rect: Rect, family: &str, light: bool) -> bool {
    let name = match family {
        "opencode" if light => "opencode-light",
        "opencode" => "opencode-dark",
        other => other,
    };
    let texture = painter
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(egui::Id::new(("brand-logo", name))));
    let Some(texture) = texture else {
        return false;
    };
    painter.image(
        texture.id(),
        rect,
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        Color32::WHITE,
    );
    true
}
