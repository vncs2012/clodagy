use eframe::egui::{self, *};

pub fn rgb(n: u32) -> Color32 {
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}
pub const WHITE: u32 = 0xf0f1f5;
pub const MUTED: u32 = 0xa2a7b4;
pub const PAPER: u32 = 0xe9e8e3;
pub const INK: u32 = 0x262926;
pub const MONO: &str = "mono";
pub const BOLD: &str = "bold";
pub const BODY: &str = "body";

pub fn fonts(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    let bold = FontFamily::Name(BOLD.into());
    defs.families.insert(
        bold.clone(),
        defs.families[&FontFamily::Proportional].clone(),
    );
    for (family, name, path) in [
        (
            FontFamily::Proportional,
            "body",
            "/usr/share/fonts/truetype/lato/Lato-Regular.ttf",
        ),
        (bold, "bold", "/usr/share/fonts/truetype/lato/Lato-Bold.ttf"),
        (
            FontFamily::Monospace,
            "mono",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        ),
    ] {
        if let Ok(font) = std::fs::read(path) {
            defs.font_data
                .insert(name.into(), FontData::from_owned(font).into());
            defs.families
                .get_mut(&family)
                .unwrap()
                .insert(0, name.into());
        }
    }
    ctx.set_fonts(defs);
}

pub fn font(kind: &str, size: f32) -> FontId {
    let family = match kind {
        MONO => FontFamily::Monospace,
        BOLD => FontFamily::Name(BOLD.into()),
        _ => FontFamily::Proportional,
    };
    FontId::new(size, family)
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w.max(0.), h.max(0.)))
}
pub fn fill(p: &Painter, r: Rect, radius: u8, color: u32) {
    p.rect_filled(r, radius, rgb(color));
}
pub fn border(p: &Painter, r: Rect, radius: u8, color: u32) {
    p.rect_stroke(r, radius, (1., rgb(color)), StrokeKind::Inside);
}
pub fn line(p: &Painter, x: f32, y: f32, xx: f32, yy: f32, color: u32) {
    p.line_segment([pos2(x, y), pos2(xx, yy)], (1., rgb(color)));
}
pub fn label(p: &Painter, x: f32, y: f32, t: &str, kind: &str, size: f32, color: u32) {
    p.text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        t,
        font(kind, size),
        rgb(color),
    );
}
pub fn end(p: &Painter, x: f32, y: f32, t: &str, kind: &str, size: f32, color: u32) {
    p.text(
        pos2(x, y),
        Align2::RIGHT_CENTER,
        t,
        font(kind, size),
        rgb(color),
    );
}
pub fn icon(p: &Painter, center: Pos2, name: &str, scale: f32, color: u32) {
    let at = |x, y| center + vec2(x, y) * scale;
    let path = |points: &[(f32, f32)]| {
        p.add(Shape::line(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            Stroke::new(1.55 * scale, rgb(color)),
        ));
    };
    match name {
        "mark" => {
            path(&[
                (-7., -7.),
                (-1., -7.),
                (4., 0.),
                (-1., 7.),
                (-7., 7.),
                (-2., 0.),
                (-7., -7.),
            ]);
            path(&[(1., -7.), (6., -7.), (11., 0.), (6., 7.), (1., 7.)]);
        }
        "folder" => path(&[
            (-8., -5.),
            (-2., -5.),
            (0., -3.),
            (8., -3.),
            (8., 6.),
            (-8., 6.),
            (-8., -5.),
        ]),
        "plus" => {
            path(&[(-5., 0.), (5., 0.)]);
            path(&[(0., -5.), (0., 5.)]);
        }
        "split" => {
            path(&[(-7., -6.), (7., -6.), (7., 6.), (-7., 6.), (-7., -6.)]);
            path(&[(0., -6.), (0., 6.)]);
        }
        "terminal" => {
            path(&[(-6., -4.), (-2., 0.), (-6., 4.)]);
            path(&[(0., 4.), (6., 4.)]);
        }
        "claude" => {
            for n in 0..10 {
                let theta = n as f32 * std::f32::consts::TAU / 10.;
                let (s, c) = theta.sin_cos();
                path(&[(2. * c, 2. * s), (7. * c, 7. * s)]);
            }
        }
        "codex" => {
            path(&[(-3., -5.), (-7., 0.), (-3., 5.)]);
            path(&[(3., -5.), (7., 0.), (3., 5.)]);
        }
        "agy" => {
            path(&[(-7., 5.), (0., -6.), (7., 5.)]);
            path(&[(-3., 1.), (3., 1.)]);
        }
        "sidebar" => {
            path(&[(-7., -6.), (7., -6.), (7., 6.), (-7., 6.), (-7., -6.)]);
            path(&[(-2., -6.), (-2., 6.)]);
        }
        "search" => {
            p.circle_stroke(at(-1.5, -1.5), 4.6 * scale, (1.5 * scale, rgb(color)));
            path(&[(2., 2.), (6., 6.)]);
        }
        "check" => path(&[(-5., 0.), (-2., 3.), (5., -4.)]),
        "down" => path(&[(-4., -2.), (0., 2.), (4., -2.)]),
        "return" => {
            path(&[(6., -4.), (6., 2.), (-5., 2.)]);
            path(&[(-2., -1.), (-5., 2.), (-2., 5.)]);
        }
        _ => {}
    }
}

pub fn hit(ui: &mut Ui, r: Rect, id: impl std::hash::Hash, name: &str, selected: bool) -> bool {
    let response = ui
        .interact(r, ui.id().with(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, name));
    if response.hovered() {
        ui.painter()
            .rect_filled(r, 5, Color32::from_white_alpha(12));
    }
    if response.has_focus() {
        ui.painter()
            .rect_stroke(r.shrink(1.), 5, (1.5, rgb(0x73a9ee)), StrokeKind::Inside);
    }
    response.clicked()
}
pub fn new_button(ui: &mut Ui, r: Rect, bg: u32, fg: u32) -> bool {
    let p = ui.painter();
    fill(p, r, 6, bg);
    icon(p, pos2(r.left() + 16., r.center().y), "plus", 1., fg);
    label(
        p,
        r.left() + 31.,
        r.center().y,
        "Nova sessão",
        BOLD,
        14.,
        fg,
    );
    hit(ui, r, "new", "Nova sessão", false)
}
