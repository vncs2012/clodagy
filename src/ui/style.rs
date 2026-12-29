use eframe::egui::{self, Color32, FontId, RichText, Stroke, TextStyle};
const INK: Color32 = Color32::from_gray(235);
const LIGHT_CANVAS: Color32 = Color32::from_rgb(255, 255, 255);
const LIGHT_RAIL: Color32 = Color32::from_rgb(244, 248, 250);
const LIGHT_SURFACE: Color32 = Color32::from_rgb(245, 249, 251);
const LIGHT_INPUT: Color32 = Color32::from_rgb(234, 242, 245);
const LIGHT_SELECTION: Color32 = Color32::from_rgb(217, 242, 236);
const LIGHT_INK: Color32 = Color32::from_rgb(20, 34, 46);
const LIGHT_MUTED: Color32 = Color32::from_rgb(83, 107, 121);
const DARK_CANVAS: Color32 = Color32::from_rgb(16, 23, 30);
const DARK_RAIL: Color32 = Color32::from_rgb(11, 17, 23);
const DARK_SURFACE: Color32 = Color32::from_rgb(21, 31, 40);
const DARK_INPUT: Color32 = Color32::from_rgb(10, 17, 23);
const DARK_SELECTION: Color32 = Color32::from_rgb(21, 56, 52);
const DARK_INK: Color32 = Color32::from_rgb(238, 244, 248);
const DARK_MUTED: Color32 = Color32::from_rgb(145, 167, 184);

pub fn accent(light: bool) -> Color32 {
    if light {
        Color32::from_rgb(0, 108, 98)
    } else {
        Color32::from_rgb(118, 225, 205)
    }
}
pub fn surface(light: bool) -> Color32 {
    if light { LIGHT_SURFACE } else { DARK_SURFACE }
}
pub fn rail(light: bool) -> Color32 {
    if light { LIGHT_RAIL } else { DARK_RAIL }
}
pub fn line(light: bool) -> Color32 {
    if light {
        Color32::from_rgb(198, 213, 219)
    } else {
        Color32::from_rgb(52, 69, 84)
    }
}
pub fn focus_line(light: bool) -> Color32 {
    if light {
        Color32::from_rgb(91, 100, 116)
    } else {
        Color32::from_rgb(132, 146, 167)
    }
}
pub fn muted(light: bool) -> Color32 {
    if light { LIGHT_MUTED } else { DARK_MUTED }
}
pub(super) fn settings_column(ui: &mut egui::Ui, show: impl FnOnce(&mut egui::Ui)) {
    page_column(ui, 960., show);
}
pub(super) fn page_column(ui: &mut egui::Ui, max_width: f32, show: impl FnOnce(&mut egui::Ui)) {
    let pad = if ui.available_width() < 575. { 9. } else { 28. };
    let width = (ui.available_width() - pad * 2.).clamp(120., max_width);
    let left = ((ui.available_width() - width) / 2.).max(0.);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(left);
        ui.allocate_ui_with_layout(
            egui::vec2(width, ui.available_height()),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.x = 8.;
                ui.add_space(if width < 540. { 12. } else { 22. });
                ui.visuals_mut().selection.stroke.color = accent(!ui.visuals().dark_mode);
                show(ui);
            },
        );
    });
}

/// Egui treats ComboBox width as a minimum and normally extends popup labels.
/// Bound the closed field and wrap the open list separately.
pub(super) fn project_filter(
    ui: &mut egui::Ui,
    id: &str,
    width: f32,
    projects: &[crate::workspace::Project],
    selection: &mut Option<usize>,
) -> egui::Response {
    let current = selection.and_then(|i| projects.get(i));
    ui.scope(|ui| {
        ui.set_max_width(width);
        egui::ComboBox::from_id_salt(id)
            .selected_text(current.map_or_else(|| "Todos os projetos".into(), |p| p.name()))
            .width(width)
            .truncate()
            .show_ui(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.set_max_width((ui.ctx().screen_rect().width() - 80.).clamp(170., 360.));
                ui.selectable_value(selection, None, "Todos os projetos");
                for (i, project) in projects.iter().enumerate() {
                    ui.selectable_value(selection, Some(i), project.name())
                        .on_hover_text(project.dir.display().to_string());
                }
            })
            .response
    })
    .inner
}

pub(super) fn settings_card(ui: &egui::Ui) -> egui::Frame {
    let light = !ui.visuals().dark_mode;
    egui::Frame::new()
        .fill(surface(light))
        .stroke((1., line(light)))
        .inner_margin(egui::Margin::symmetric(14, 10))
        .corner_radius(13)
}

/// Keep both ends of a long profile or path in a single line.
/// This is only for display. Selection and tooltips use the original value.
pub(super) fn middle_ellipsis(ui: &egui::Ui, text: &str, font: FontId, width: f32) -> String {
    let full = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), Color32::PLACEHOLDER);
    if full.size().x <= width {
        return text.to_owned();
    }
    let dots = ui.fonts(|f| f.glyph_width(&font, '…'));
    let available = (width - dots - 2.).max(0.);
    let Some(row) = full.rows.first() else {
        return String::new();
    };
    let glyphs = &row.glyphs;
    let head = glyphs.partition_point(|g| g.max_x() <= available * 0.5);
    let used = glyphs[..head].last().map_or(0., |g| g.max_x());
    let tail = glyphs.partition_point(|g| g.pos.x < full.size().x - (available - used));
    glyphs[..head]
        .iter()
        .map(|g| g.chr)
        .chain(['…'])
        .chain(glyphs[tail..].iter().map(|g| g.chr))
        .collect()
}

pub fn title_font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("heading".into()))
}
pub fn load_fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    let body = egui::FontFamily::Proportional;
    let heading = egui::FontFamily::Name("heading".into());
    defs.families
        .insert(heading.clone(), defs.families[&body].clone());
    let medium = egui::FontFamily::Name("medium".into());
    defs.families
        .insert(medium.clone(), defs.families[&body].clone());
    // Keep the egui fallback chain for symbols and scripts outside the Latin subsets.
    for (family, name, bytes) in [
        (
            body,
            "Adwaita Sans",
            include_bytes!("../../assets/fonts/Adwaita440.ttf").as_slice(),
        ),
        (
            medium,
            "Adwaita Medium",
            include_bytes!("../../assets/fonts/Adwaita565.ttf").as_slice(),
        ),
        (
            heading,
            "Adwaita Semibold",
            include_bytes!("../../assets/fonts/Adwaita660.ttf").as_slice(),
        ),
        (
            egui::FontFamily::Monospace,
            "Fira Code",
            include_bytes!("../../assets/fonts/FiraCode400.ttf").as_slice(),
        ),
    ] {
        defs.font_data
            .insert(name.into(), egui::FontData::from_static(bytes).into());
        defs.families
            .get_mut(&family)
            .unwrap()
            .insert(0, name.into());
    }
    ctx.set_fonts(defs);
}
pub fn install(ctx: &egui::Context) {
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        install_theme(ctx, theme);
    }
}

fn install_theme(ctx: &egui::Context, theme: egui::Theme) {
    let light = theme == egui::Theme::Light;
    let mut style = (*ctx.style_of(theme)).clone();
    style.visuals = if light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    if light {
        apply_light(&mut style.visuals);
    } else {
        apply_dark(&mut style.visuals);
    }
    style.visuals.selection.bg_fill = if light {
        LIGHT_SELECTION
    } else {
        DARK_SELECTION
    };
    style.visuals.selection.stroke.color = accent(light);
    let outline = focus_line(light);
    style.visuals.widgets.hovered.bg_stroke.color = outline;
    style.visuals.widgets.active.bg_stroke.color = outline;
    style.visuals.window_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 22,
        spread: 0,
        color: Color32::from_black_alpha(100),
    };
    style.visuals.popup_shadow = egui::Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(85),
    };
    style.visuals.window_stroke.color = line(light);
    style.spacing.item_spacing = egui::vec2(8., 7.);
    style.spacing.button_padding = egui::vec2(11., 6.);
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(15.));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(14., egui::FontFamily::Name("medium".into())),
    );
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(12.));
    style.visuals.window_corner_radius = egui::CornerRadius::same(12);
    style.visuals.menu_corner_radius = egui::CornerRadius::same(10);
    style
        .text_styles
        .insert(TextStyle::Heading, title_font(25.));
    ctx.set_style_of(theme, style);
}

fn apply_light(visuals: &mut egui::Visuals) {
    const BUTTON: Color32 = Color32::from_rgb(233, 240, 243);
    const HOVER: Color32 = Color32::from_rgb(220, 233, 239);
    const LINK: Color32 = Color32::from_rgb(0, 108, 98);

    visuals.panel_fill = LIGHT_CANVAS;
    visuals.window_fill = LIGHT_SURFACE;
    visuals.extreme_bg_color = LIGHT_INPUT;
    visuals.faint_bg_color = Color32::from_rgb(239, 245, 247);
    visuals.code_bg_color = Color32::from_rgb(234, 242, 245);
    visuals.hyperlink_color = LINK;
    visuals.text_cursor.stroke.color = LINK;
    visuals.warn_fg_color = Color32::from_rgb(137, 75, 6);
    visuals.error_fg_color = Color32::from_rgb(132, 44, 47);

    paint_widgets(
        visuals,
        true,
        Color32::from_rgb(109, 117, 129),
        [BUTTON, HOVER, LIGHT_SELECTION, HOVER],
    );
}

fn apply_dark(visuals: &mut egui::Visuals) {
    const BUTTON: Color32 = Color32::from_rgb(28, 41, 52);
    const HOVER: Color32 = Color32::from_rgb(37, 54, 71);
    const LINK: Color32 = Color32::from_rgb(118, 225, 205);

    visuals.panel_fill = DARK_CANVAS;
    visuals.window_fill = DARK_SURFACE;
    visuals.extreme_bg_color = DARK_INPUT;
    visuals.faint_bg_color = Color32::from_rgb(21, 31, 40);
    visuals.code_bg_color = Color32::from_rgb(28, 41, 52);
    visuals.hyperlink_color = LINK;
    visuals.text_cursor.stroke.color = LINK;
    visuals.warn_fg_color = Color32::from_rgb(255, 204, 128);
    visuals.error_fg_color = Color32::from_rgb(233, 158, 158);

    paint_widgets(
        visuals,
        false,
        Color32::from_rgb(120, 132, 148),
        [BUTTON, HOVER, DARK_SELECTION, HOVER],
    );
}

fn paint_widgets(visuals: &mut egui::Visuals, light: bool, tint: Color32, fills: [Color32; 4]) {
    let ink = if light { LIGHT_INK } else { DARK_INK };
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = visuals.panel_fill;
    widgets.noninteractive.bg_stroke.color = line(light);
    widgets.noninteractive.fg_stroke.color = ink;
    // Egui blends ordinary text toward this color for weak labels.
    widgets.noninteractive.weak_bg_fill = tint;
    for (widget, fill) in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ]
    .into_iter()
    .zip(fills)
    {
        widget.weak_bg_fill = fill;
        widget.bg_fill = fill;
        widget.fg_stroke.color = ink;
        widget.corner_radius = 7.into();
    }
    widgets.open.bg_stroke.color = focus_line(light);
}

pub(super) fn code_ink(color: Color32, light: bool) -> Color32 {
    let rgb = egui::Rgba::from(color);
    let level = luminance(rgb);
    if light {
        let target = (luminance(egui::Rgba::from(LIGHT_SELECTION)) + 0.05) / 4.6 - 0.05;
        let scale = (target / level).min(1.);
        return egui::Rgba::from_rgb(rgb.r() * scale, rgb.g() * scale, rgb.b() * scale).into();
    }
    let target = (luminance(egui::Rgba::from(DARK_SELECTION)) + 0.05) * 4.6 - 0.05;
    if level >= target {
        return color;
    }
    let ink = egui::Rgba::from(DARK_INK);
    let mix = (target - level) / (luminance(ink) - level);
    (rgb * (1. - mix) + ink * mix).into()
}

fn luminance(color: egui::Rgba) -> f32 {
    0.2126 * color.r() + 0.7152 * color.g() + 0.0722 * color.b()
}

pub(super) fn modal(ctx: &egui::Context, id: impl std::hash::Hash) -> egui::Modal {
    let theme = ctx.style();
    let light = !theme.visuals.dark_mode;
    egui::Modal::new(egui::Id::new(id))
        .backdrop_color(Color32::from_black_alpha(112))
        .frame(
            egui::Frame::popup(&theme)
                .fill(surface(light))
                .stroke((1., line(light)))
                .corner_radius(16)
                .inner_margin(if ctx.screen_rect().height() < 550. {
                    12
                } else {
                    20
                }),
        )
}

pub(super) fn dialog_width(ui: &mut egui::Ui, ideal: f32) {
    ui.set_width((ui.ctx().screen_rect().width() - 62.).clamp(155., ideal));
    ui.visuals_mut().selection.stroke.color = focus_line(!ui.visuals().dark_mode);
}

pub(super) fn dialog_title(ui: &mut egui::Ui, title: &str, icon: Icon) {
    let light = !ui.visuals().dark_mode;
    ui.horizontal(|ui| {
        let (area, _) = ui.allocate_exact_size(egui::Vec2::splat(34.), egui::Sense::hover());
        ui.painter().rect_filled(
            area,
            8.,
            if light {
                rail(true)
            } else {
                ui.visuals().selection.bg_fill
            },
        );
        draw_icon(ui.painter(), area.center(), icon, muted(light));
        ui.label(RichText::new(title).font(title_font(23.)));
    });
}

pub(super) fn dialog_actions(ui: &mut egui::Ui, buttons: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(4.);
    ui.separator();
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 34.),
        egui::Layout::right_to_left(egui::Align::Center),
        buttons,
    );
}

pub(super) fn secondary(label: &str) -> egui::Button<'_> {
    egui::Button::new(label)
        .min_size(egui::vec2(0., 34.))
        .corner_radius(7)
}

pub(super) fn destructive(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let ink = if ui.visuals().dark_mode {
        Color32::from_rgb(255, 218, 215)
    } else {
        Color32::from_rgb(116, 34, 30)
    };
    let fill = if ui.visuals().dark_mode {
        Color32::from_rgb(104, 42, 39)
    } else {
        Color32::from_rgb(224, 203, 209)
    };
    ui.add(
        egui::Button::new(RichText::new(label).strong().color(ink))
            .min_size(egui::vec2(0., 34.))
            .corner_radius(7)
            .fill(fill),
    )
}

pub fn primary(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    let (fill, ink) = if ui.visuals().dark_mode {
        (accent(false), DARK_INPUT)
    } else {
        (accent(true), LIGHT_SURFACE)
    };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).font(title_font(14.)).color(ink))
            .min_size(egui::vec2(0., 34.))
            .corner_radius(7)
            .fill(fill),
    )
}
pub fn eyebrow(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(11.)
            .strong()
            .color(muted(!ui.visuals().dark_mode)),
    );
}
/// In-page section heading. The title remains readable without the glyph.
pub(super) fn section_title(ui: &mut egui::Ui, icon: Icon, title: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.;
        let (area, _) = ui.allocate_exact_size(egui::Vec2::splat(19.), egui::Sense::hover());
        draw_icon(
            ui.painter(),
            area.center(),
            icon,
            accent(!ui.visuals().dark_mode),
        );
        ui.add(egui::Label::new(RichText::new(title).font(title_font(18.))).wrap());
    });
}

pub fn mark(ui: &mut egui::Ui, side: f32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    let p = ui.painter();
    if super::brand::paint(p, r) {
        return;
    }
    p.rect_filled(r, side * 0.24, Color32::from_gray(47));
    let at = |x: f32, y: f32| r.min + egui::vec2(side * x, side * y);
    for (a, b) in [
        (at(0.22, 0.29), at(0.43, 0.5)),
        (at(0.43, 0.5), at(0.22, 0.71)),
        (at(0.48, 0.69), at(0.76, 0.69)),
    ] {
        p.line_segment([a, b], (side * 0.075, INK));
    }
}

#[derive(Clone, Copy)]
pub enum Icon {
    Queue,
    Inbox,
    Team,
    Compare,
    Task,
    Dashboard,
    More,
    Subagents,
    Check,
    Edit,
    SplitRight,
    SplitBelow,
    Close,
    Minimize,
    Maximize,
    Restore,
    Sidebar,
    Workspace,
    Agents,
    Settings,
    Sun,
    Keyboard,
    Search,
    Folder,
    Alert,
    Clock,
    Chat,
    Model,
    Effort,
    Refresh,
    Plus,
    Send,
    Stop,
    Copy,
    Diff,
    Preview,
}

pub(super) fn draw_icon(p: &egui::Painter, center: egui::Pos2, icon: Icon, color: Color32) {
    let at = |x, y| center + egui::vec2(x, y);
    let stroke = egui::Stroke::new(1.5, color);
    let line = |x, y, xx, yy| {
        p.line_segment([at(x, y), at(xx, yy)], stroke);
    };
    let rect = |x, y, xx, yy| {
        p.rect_stroke(
            egui::Rect::from_min_max(at(x, y), at(xx, yy)),
            2.,
            stroke,
            egui::StrokeKind::Middle,
        );
    };
    match icon {
        Icon::Task => {
            rect(-6., -6., 6., 6.);
            line(-3.5, 0., -1., 2.5);
            line(-1., 2.5, 4., -3.);
        }
        Icon::Queue => {
            for y in [-5., 0., 5.] {
                p.circle_filled(at(-6., y), 1., color);
                line(-2.5, y, 6., y);
            }
        }
        Icon::Inbox => {
            p.add(egui::Shape::line(
                vec![
                    at(-7., 0.),
                    at(-4., -6.),
                    at(4., -6.),
                    at(7., 0.),
                    at(7., 5.),
                    at(-7., 5.),
                    at(-7., 0.),
                    at(-3., 0.),
                    at(-1.5, 2.),
                    at(1.5, 2.),
                    at(3., 0.),
                    at(7., 0.),
                ],
                stroke,
            ));
        }
        Icon::Team => {
            p.circle_stroke(at(-2., -3.), 3., stroke);
            p.add(egui::Shape::line(
                vec![
                    at(-7., 6.),
                    at(-6., 3.),
                    at(-3., 1.5),
                    at(-1., 1.5),
                    at(2., 3.),
                    at(3., 6.),
                ],
                stroke,
            ));
            p.add(egui::Shape::line(
                vec![
                    at(3., -6.),
                    at(5., -5.),
                    at(5.5, -3.),
                    at(5., -1.),
                    at(3., 0.),
                ],
                stroke,
            ));
            line(5., 2., 7., 5.);
        }
        Icon::Compare => {
            rect(-7., -6., -1.5, 6.);
            rect(1.5, -6., 7., 6.);
        }
        Icon::Dashboard => {
            rect(-7., -7., -1.5, 1.);
            rect(1.5, -7., 7., -2.);
            rect(-7., 4., -1.5, 7.);
            rect(1.5, 1., 7., 7.);
        }
        Icon::More => {
            for x in [-5., 0., 5.] {
                p.circle_filled(at(x, 0.), 1.3, color);
            }
        }
        Icon::Subagents => {
            line(-5., -4., -5., 5.);
            line(-5., 0., 4., 0.);
            line(4., 0., 4., 5.);
            for (x, y) in [(-5., -5.), (-5., 5.), (4., 5.)] {
                p.circle_filled(at(x, y), 2., color);
            }
        }
        Icon::Check => {
            line(-5., 0., -1., 4.);
            line(-1., 4., 6., -4.);
        }
        Icon::Edit => {
            line(-5., 5., 5., -5.);
            line(-5., 6., -1., 6.);
        }
        Icon::SplitRight => {
            rect(-7., -5., 7., 5.);
            line(0., -5., 0., 5.);
        }
        Icon::SplitBelow => {
            rect(-7., -5., 7., 5.);
            line(-7., 0., 7., 0.);
        }
        Icon::Close => {
            line(-4., -4., 4., 4.);
            line(-4., 4., 4., -4.);
        }
        Icon::Minimize => line(-5., 2., 5., 2.),
        Icon::Maximize => rect(-5., -5., 5., 5.),
        Icon::Restore => {
            rect(-6., -2., 3., 6.);
            line(-3., -5., 6., -5.);
            line(6., -5., 6., 3.);
        }
        Icon::Model => {
            line(0., -6., 7., -2.);
            line(7., -2., 0., 2.);
            line(0., 2., -7., -2.);
            line(-7., -2., 0., -6.);
            line(-7., 2., 0., 6.);
            line(0., 6., 7., 2.);
        }
        Icon::Effort => {
            p.add(egui::Shape::closed_line(
                vec![
                    at(1.5, -7.),
                    at(-5., 1.),
                    at(-0.5, 1.),
                    at(-1.5, 7.),
                    at(5., -1.),
                    at(0.8, -1.),
                ],
                stroke,
            ));
        }
        Icon::Refresh => {
            p.add(egui::Shape::line(
                (0..=14)
                    .map(|i| {
                        let angle = -1.05 + i as f32 * 0.37;
                        at(5.8 * angle.cos(), 5.8 * angle.sin())
                    })
                    .collect(),
                stroke,
            ));
            line(5.8, -7., 5.8, -2.6);
            line(5.8, -2.6, 1.6, -2.6);
        }
        Icon::Chat => {
            rect(-7., -6., 7., 4.);
            line(-4., 4., -4., 7.);
            line(-4., 7., 0., 4.);
        }
        Icon::Sidebar => {
            rect(-7., -6., 7., 6.);
            line(-2., -6., -2., 6.);
        }
        Icon::Workspace => {
            line(-7., -1., 0., -7.);
            line(0., -7., 7., -1.);
            line(5.5, -1., 5.5, 6.);
            line(-5.5, -1., -5.5, 6.);
            line(-5.5, 6., 5.5, 6.);
        }
        Icon::Clock => {
            p.circle_stroke(center, 6., stroke);
            line(0., 0., 0., -3.2);
            line(0., 0., 3., 1.);
        }
        Icon::Alert => {
            p.add(egui::Shape::closed_line(
                vec![at(0., -7.), at(7., 6.), at(-7., 6.)],
                stroke,
            ));
            line(0., -2.5, 0., 0.5);
            p.circle_filled(at(0., 3.), 0.9, color);
        }
        Icon::Folder => {
            line(-7., -4., -2., -4.);
            line(-2., -4., 0., -2.);
            line(0., -2., 7., -2.);
            line(7., -2., 7., 6.);
            line(7., 6., -7., 6.);
            line(-7., 6., -7., -4.);
        }
        Icon::Agents => {
            rect(-7., -6., 7., 6.);
            line(-4., -2., -1., 0.);
            line(-1., 0., -4., 2.);
            line(1., 2., 4., 2.);
        }
        Icon::Sun => {
            p.circle_stroke(center, 3.2, stroke);
            for step in 0..8 {
                let angle = step as f32 * std::f32::consts::FRAC_PI_4;
                let direction = egui::vec2(angle.cos(), angle.sin());
                p.line_segment([center + direction * 5.4, center + direction * 7.2], stroke);
            }
        }
        Icon::Keyboard => {
            rect(-7., -5., 7., 5.);
            for x in [-4., 0., 4.] {
                p.circle_filled(at(x, -1.5), 0.85, color);
            }
            line(-3.5, 2., 3.5, 2.);
        }
        Icon::Settings => {
            for (y, x) in [(-4., -2.), (3., 3.)] {
                line(-7., y, 7., y);
                p.circle_filled(at(x, y), 2.4, color);
            }
        }
        Icon::Search => {
            p.circle_stroke(at(-1.5, -1.5), 5., stroke);
            line(2., 2., 7., 7.);
        }
        Icon::Plus => {
            line(-6., 0., 6., 0.);
            line(0., -6., 0., 6.);
        }
        Icon::Send => {
            line(0., 6., 0., -6.);
            line(-5., -1., 0., -6.);
            line(0., -6., 5., -1.);
        }
        Icon::Stop => {
            p.rect_filled(
                egui::Rect::from_min_max(at(-4., -4.), at(4., 4.)),
                1.,
                color,
            );
        }
        Icon::Copy => {
            rect(-3., -3., 6., 6.);
            line(-6., 2., -6., -6.);
            line(-6., -6., 2., -6.);
        }
        Icon::Diff => {
            rect(-7., -6., 7., 6.);
            line(-4., -2.5, 0., -2.5);
            line(-2., -4.5, -2., -0.5);
            line(0., 3., 4., 3.);
        }
        Icon::Preview => {
            rect(-7., -6., 7., 6.);
            line(-7., -2.5, 7., -2.5);
            line(-2., 3., 2., 0.);
            line(2., 0., 2., 3.);
            line(2., 0., -1., 0.);
        }
    }
}

pub fn icon_button(ui: &mut egui::Ui, icon: Icon, label: &str, selected: bool) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(egui::vec2(32., 32.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, label)
    });
    let light = !ui.visuals().dark_mode;
    let send = matches!(icon, Icon::Send);
    if send || selected || response.hovered() {
        let fill = if send && ui.is_enabled() {
            accent(light)
        } else {
            ui.visuals().selection.bg_fill
        };
        ui.painter()
            .rect_filled(r, if send { 16. } else { 8. }, fill);
    }
    if response.has_focus() {
        ui.painter()
            .rect_stroke(r, 8., (2., accent(light)), egui::StrokeKind::Inside);
    }
    let color = if send && ui.is_enabled() {
        ui.visuals().panel_fill
    } else if selected || response.hovered() {
        ui.visuals().text_color()
    } else {
        muted(light)
    };
    draw_icon(ui.painter(), r.center(), icon, color);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
}

pub fn list_row(
    ui: &mut egui::Ui,
    label: &str,
    icon: Option<Icon>,
    selected: bool,
) -> egui::Response {
    counted_row(ui, label, icon, selected, 0)
}

pub(super) fn counted_row(
    ui: &mut egui::Ui,
    label: &str,
    icon: Option<Icon>,
    selected: bool,
    count: usize,
) -> egui::Response {
    let (r, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    let light = !ui.visuals().dark_mode;
    if selected || response.hovered() {
        ui.painter().rect_filled(
            r,
            7.,
            if selected {
                ui.visuals().selection.bg_fill
            } else {
                surface(light)
            },
        );
    }
    if response.has_focus() {
        ui.painter()
            .rect_stroke(r, 7., (1., focus_line(light)), egui::StrokeKind::Inside);
    }
    let mut start = r.left() + 9.;
    if let Some(icon) = icon {
        draw_icon(
            ui.painter(),
            egui::pos2(start + 7., r.center().y),
            icon,
            if selected {
                accent(light)
            } else {
                muted(light)
            },
        );
        start += 25.;
    }
    let mut end = r.right() - 6.;
    if count > 0 {
        let (background, foreground) = if light {
            (
                Color32::from_rgb(250, 230, 194),
                Color32::from_rgb(112, 60, 7),
            )
        } else {
            (Color32::from_rgb(66, 48, 31), ui.visuals().warn_fg_color)
        };
        let number = ui
            .painter()
            .layout_no_wrap(count.to_string(), title_font(12.), foreground);
        let size = egui::vec2((number.size().x + 11.).max(20.), 20.);
        let center = egui::pos2(end - size.x / 2., r.center().y);
        ui.painter()
            .rect_filled(egui::Rect::from_center_size(center, size), 6., background);
        ui.painter()
            .galley(center - number.size() / 2., number, foreground);
        end -= size.x + 8.;
    }
    let ink = if selected {
        accent(light)
    } else {
        ui.style().interact(&response).text_color()
    };
    let galley = egui::WidgetText::from(RichText::new(label).color(ink)).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        (end - start).max(1.),
        TextStyle::Button,
    );
    ui.painter().galley(
        egui::pos2(start, r.center().y - galley.size().y / 2.),
        galley,
        ink,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn family_icon(p: &egui::Painter, area: egui::Rect, family: &str, light: bool) {
    let ink = muted(light);
    p.rect_filled(area, area.width() * 0.22, ink.gamma_multiply(0.16));
    let c = area.center();
    let initials = match family {
        "claude" => "CL",
        "codex" => "CX",
        "agy" => "AG",
        "opencode" => "OC",
        "grok" => "GB",
        _ => "",
    };
    if !initials.is_empty() {
        p.text(
            c,
            egui::Align2::CENTER_CENTER,
            initials,
            title_font(area.width() * 0.47),
            ink,
        );
        return;
    }
    let d = area.width() * 0.23;
    let pos = |x, y| c + egui::vec2(x, y) * d;
    let stroke = Stroke::new(1.8, ink);
    p.line_segment([pos(-0.9, -0.6), pos(-0.2, 0.)], stroke);
    p.line_segment([pos(-0.2, 0.), pos(-0.9, 0.6)], stroke);
    p.line_segment([pos(0.03, 0.65), pos(0.9, 0.65)], stroke);
}

pub(super) fn cli_icon(ui: &mut egui::Ui, family: &str, caption: &str) {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(21.), egui::Sense::hover());
    family_icon(ui.painter(), rect, family, !ui.visuals().dark_mode);
    response.on_hover_text(caption);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similar_profiles_keep_their_distinct_suffix_in_narrow_fields() {
        let ctx = egui::Context::default();
        load_fonts(&ctx);
        install(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for (font, width) in [
                    (title_font(15.), 404.),
                    (TextStyle::Button.resolve(ui.style()), 172.),
                    (FontId::monospace(12.), 185.),
                ] {
                    assert_eq!(
                        middle_ellipsis(ui, "Principal", font.clone(), width),
                        "Principal"
                    );
                    for end in ["leitura", "escrita"] {
                        let name =
                            format!("codex-equipe-integrações-ambiente-de-homologação-{end}");
                        let shown = middle_ellipsis(ui, &name, font.clone(), width);
                        assert!(shown.starts_with("codex") && shown.contains('…'));
                        assert!(shown.ends_with(end), "{shown}");
                        let label = ui.painter().layout_no_wrap(shown, font.clone(), INK);
                        assert!(label.size().x <= width);
                    }
                }
            });
        });
    }

    #[test]
    fn text_and_focus_keep_contrast_across_themes() {
        let luminance = |color: Color32| {
            let rgb = egui::Rgba::from(color);
            0.2126 * rgb.r() + 0.7152 * rgb.g() + 0.0722 * rgb.b()
        };
        for (light, canvas, ink, input) in [
            (true, LIGHT_CANVAS, LIGHT_INK, LIGHT_INPUT),
            (false, DARK_CANVAS, DARK_INK, DARK_INPUT),
        ] {
            for bg in [canvas, rail(light), surface(light), input] {
                let a = luminance(bg);
                for (fg, minimum) in [
                    (ink, 4.5),
                    (muted(light), 4.5),
                    (accent(light), 4.5),
                    (focus_line(light), 3.),
                ] {
                    let b = luminance(fg);
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(ratio >= minimum, "{fg:?} on {bg:?}: {ratio}");
                }
            }
        }
    }
}
