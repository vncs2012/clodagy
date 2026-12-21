use eframe::egui::{self, Color32, Painter, Rect, TextureHandle, pos2};

const APP_ICON: &str = "clodagy-app-icon";

pub(super) fn load(ctx: &egui::Context, app_icon: &egui::IconData) {
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [app_icon.width as usize, app_icon.height as usize],
        &app_icon.rgba,
    );
    let texture = ctx.load_texture(APP_ICON, image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(APP_ICON), texture));
}

pub(super) fn paint(painter: &Painter, rect: Rect) -> bool {
    let texture = painter
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(egui::Id::new(APP_ICON)));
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
