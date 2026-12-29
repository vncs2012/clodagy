#[cfg(test)]
mod interaction_tests;
mod layout;
mod route;

use crate::{
    agents::{Agent, Catalog},
    team::{Template, diagram::check_connection},
    ui::style,
};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Key, Modifiers, Painter, PointerButton, Pos2, Rect,
    Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

const ZOOM_MIN: f32 = 0.38;
const ZOOM_MAX: f32 = 2.;
const FRAME_RADIUS: u8 = 12;
const PORT_HIT_RADIUS: f32 = 9.;

pub(super) enum Action {
    Select(usize),
    Connect(usize, usize),
    Disconnect(usize, usize),
}

#[derive(Default)]
pub(super) struct Canvas {
    view: View,
    gesture: Option<Gesture>,
    press: Option<Gesture>,
    source: Option<usize>,
}

struct View {
    center: Pos2,
    scale: f32,
    fit: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            center: Pos2::ZERO,
            scale: 1.,
            fit: true,
        }
    }
}

impl View {
    fn fit(&mut self, viewport: Rect, nodes: &[Rect]) {
        let all = nodes.iter().copied().fold(Rect::NOTHING, Rect::union);
        if all.is_positive() {
            self.center = all.center();
            let space = (viewport.size() - Vec2::splat(68.)).max(Vec2::splat(12.));
            self.scale = (space.x / all.width())
                .min(space.y / all.height())
                .clamp(ZOOM_MIN, 1.);
        }
    }

    fn screen(&self, viewport: Rect, at: Pos2) -> Pos2 {
        viewport.center() + (at - self.center) * self.scale
    }

    fn screen_nodes(&self, viewport: Rect, nodes: &[Rect]) -> Vec<Rect> {
        nodes
            .iter()
            .map(|r| Rect::from_min_size(self.screen(viewport, r.min), r.size() * self.scale))
            .collect()
    }
}

#[derive(Clone, Copy)]
enum Gesture {
    Pan {
        pointer: Pos2,
        center: Pos2,
    },
    Move {
        index: usize,
        pointer: Pos2,
        from: Pos2,
    },
    Link {
        from: usize,
        pointer: Pos2,
    },
}

impl Gesture {
    fn origin(self) -> Pos2 {
        match self {
            Self::Pan { pointer, .. } | Self::Move { pointer, .. } | Self::Link { pointer, .. } => {
                pointer
            }
        }
    }
}

struct Card {
    index: usize,
    body: Response,
    entry: Response,
    exit: Response,
}

struct Wire {
    from: usize,
    to: usize,
    points: Vec<Pos2>,
}

pub(super) fn append_position(team: &mut Template) {
    layout::append_position(team);
}

impl Canvas {
    pub(super) fn reset_view(&mut self) {
        self.cancel();
        self.view.fit = true;
    }

    pub(super) fn cancel(&mut self) {
        self.gesture = None;
        self.press = None;
        self.source = None;
    }

    pub(super) fn zoom(&mut self, factor: f32) {
        self.view.scale = (self.view.scale * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        self.view.fit = false;
    }

    pub(super) fn scale(&self) -> f32 {
        self.view.scale
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        team: &mut Template,
        catalog: &Catalog,
        selected: usize,
        height: f32,
    ) -> Option<Action> {
        let (area, background) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let visible = area.intersect(ui.clip_rect());
        let id = background.id;
        let mut nodes = layout::nodes(team);
        if self.view.fit {
            self.view.fit(area, &nodes);
        }
        let (pointer, origin, primary_pressed, released, middle_pressed, window_focused) = ui
            .input(|input| {
                let pointer = &input.pointer;
                (
                    pointer.latest_pos(),
                    pointer.press_origin(),
                    pointer.button_pressed(PointerButton::Primary),
                    pointer.button_released(PointerButton::Primary)
                        || pointer.button_released(PointerButton::Middle),
                    pointer.button_pressed(PointerButton::Middle),
                    input.focused,
                )
            });

        if (self.source.is_some() || self.gesture.is_some() || self.press.is_some())
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.cancel();
        }
        if !window_focused || (primary_pressed && pointer.is_some_and(|at| !visible.contains(at))) {
            self.cancel();
        }
        self.source = self.source.filter(|&i| i < nodes.len());

        let mut action = None;
        if let Some(press) = self.press
            && let Some(at) = pointer
        {
            let threshold = ui
                .ctx()
                .options(|options| options.input_options.max_click_dist);
            if at.distance(press.origin()) > threshold {
                self.press = None;
                self.source = None;
                self.gesture = Some(press);
                match press {
                    Gesture::Move { index, .. } => {
                        self.view.fit = false;
                        action = Some(Action::Select(index));
                    }
                    Gesture::Pan { .. } => self.view.fit = false,
                    Gesture::Link { .. } => {}
                }
            }
        }
        if released {
            self.press = None;
        }
        if let Some(gesture) = self.gesture {
            let current_pointer = pointer.or(origin);
            match gesture {
                Gesture::Pan {
                    pointer: start,
                    center,
                } => {
                    if let Some(at) = current_pointer {
                        self.view.center = center - (at - start) / self.view.scale;
                    }
                }
                Gesture::Move {
                    index,
                    pointer: start,
                    from,
                } => {
                    if let Some(at) = current_pointer.filter(|_| index < nodes.len()) {
                        let position = from + (at - start) / self.view.scale;
                        // Store only once. Esc can cancel the preview without creating an edit.
                        let stored = layout::stored(position);
                        if released {
                            if stored != layout::stored(from) {
                                nodes[index] =
                                    layout::node(pos2(stored[0].into(), stored[1].into()));
                                team.diagram =
                                    nodes.iter().map(|rect| layout::stored(rect.min)).collect();
                            }
                        } else {
                            let at =
                                position.clamp(Pos2::ZERO, pos2(u16::MAX.into(), u16::MAX.into()));
                            nodes[index] = layout::node(at);
                        }
                    }
                }
                Gesture::Link { from, .. } if released && from < nodes.len() => {
                    let screen = self.view.screen_nodes(area, &nodes);
                    if let Some(to) =
                        target(&screen, pointer, visible, selected).filter(|&to| to != from)
                    {
                        action = Some(Action::Connect(from, to));
                    }
                }
                Gesture::Link { .. } => {}
            }
            if released || current_pointer.is_none() {
                self.gesture = None;
            }
        }

        let screen = self.view.screen_nodes(area, &nodes);
        let cards: Vec<_> = order(screen.len(), selected)
            .map(|index| {
                let r = screen[index];
                let body = ui.interact(r, id.with(("card", index)), Sense::click_and_drag());
                body.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        true,
                        index == selected,
                        &team.steps[index].role,
                    )
                });
                let port_rect = |p| Rect::from_center_size(p, Vec2::splat(PORT_HIT_RADIUS * 2.));
                let entry = ui.interact(
                    port_rect(r.left_center()),
                    id.with(("entry", index)),
                    Sense::click(),
                );
                let exit = ui.interact(
                    port_rect(r.right_center()),
                    id.with(("exit", index)),
                    Sense::click_and_drag(),
                );
                entry.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Entrada de {}", team.steps[index].role),
                    )
                });
                exit.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Saída de {}", team.steps[index].role),
                    )
                });
                Card {
                    index,
                    body,
                    entry,
                    exit,
                }
            })
            .collect();
        let mut active = match self.gesture {
            Some(Gesture::Link { from, .. }) if from < nodes.len() => Some(from),
            _ => self.source,
        };
        let mut clicked_card = false;
        for card in cards.iter().rev() {
            let i = card.index;
            if primary_pressed && let Some(pointer) = origin {
                if card.exit.is_pointer_button_down_on() {
                    self.press = Some(Gesture::Link { from: i, pointer });
                    break;
                }
                if card.body.is_pointer_button_down_on() && !card.entry.is_pointer_button_down_on()
                {
                    self.press = Some(Gesture::Move {
                        index: i,
                        pointer,
                        from: nodes[i].min,
                    });
                    break;
                }
            }
            if card.exit.clicked() {
                self.source = (self.source != Some(i)).then_some(i);
                active = self.source;
                clicked_card = true;
                break;
            }
            if card.body.clicked() || card.entry.clicked() {
                clicked_card = true;
                action = match self.source.take() {
                    Some(from) if from != i => Some(Action::Connect(from, i)),
                    _ => Some(Action::Select(i)),
                };
                active = None;
                break;
            }
        }

        let wires = wires(team, &nodes, &self.view, area);
        let on_wire = pointer
            .filter(|&p| {
                visible.contains(p) && (background.hovered() || background.contains_pointer())
            })
            .filter(|&p| !screen.iter().any(|r| r.expand(PORT_HIT_RADIUS).contains(p)))
            .filter(|_| active.is_none() && self.gesture.is_none())
            .and_then(|p| wire_at(&wires, p));
        if action.is_none() && !clicked_card && background.clicked_by(PointerButton::Primary) {
            if self.source.take().is_some() {
                active = None;
            } else if let Some((index, _)) = on_wire {
                let w = &wires[index];
                action = Some(Action::Disconnect(w.from, w.to));
            }
        }
        if self.press.is_none()
            && (primary_pressed || middle_pressed)
            && background.is_pointer_button_down_on()
            && let Some(pointer) = origin
        {
            self.press = Some(Gesture::Pan {
                pointer,
                center: self.view.center,
            });
        }

        let hover_target = active.and_then(|from| {
            target(&screen, pointer, visible, selected)
                .filter(|&to| to != from)
                .map(|to| (to, check_connection(team, from, to).is_ok()))
        });
        let colors = Colors::new(ui);
        let p = ui.painter().with_clip_rect(visible);
        paint_background(&p, area, &self.view, &colors);
        for (index, wire) in wires.iter().enumerate() {
            let hovered = on_wire.is_some_and(|(edge, _)| index == edge);
            let related = wire.from == selected || wire.to == selected;
            let color = if hovered || related {
                colors.connection
            } else {
                colors.wire
            };
            paint_wire(
                &p,
                &wire.points,
                Stroke::new(
                    if hovered {
                        2.4
                    } else if related {
                        1.9
                    } else {
                        1.5
                    },
                    color,
                ),
                self.scale(),
                true,
            );
        }
        if let Some(from) = active
            && let Some(at) = pointer
        {
            let start = screen[from].right_center();
            let end = hover_target.map_or(at, |(to, _)| {
                screen[to].left_center() - vec2(6. * self.scale(), 0.)
            });
            let color = if hover_target.is_some_and(|(_, valid)| !valid) {
                colors.invalid
            } else {
                colors.accent
            };
            paint_wire(
                &p,
                &route::curve(start, end),
                Stroke::new(2., color),
                self.scale(),
                hover_target.is_some(),
            );
        }

        for card in cards {
            let i = card.index;
            let step = &team.steps[i];
            let agent = catalog.agents.iter().find(|agent| agent.id == step.agent);
            let profile = agent.map(Agent::caption).unwrap_or_else(|| {
                if step.agent.is_empty() {
                    "Sem perfil".into()
                } else {
                    step.agent.clone()
                }
            });
            let role = if step.role.trim().is_empty() {
                "Nova etapa"
            } else {
                &step.role
            };
            let targeted = hover_target
                .filter(|&(to, _)| i == to)
                .map(|(_, valid)| valid);
            let hovered = card.body.hovered() || card.entry.hovered() || card.exit.hovered();
            paint_card(
                &p,
                &colors,
                self.scale(),
                screen[i],
                CardPaint {
                    i,
                    role,
                    profile: &profile,
                    agent,
                    selected: i == selected,
                    focused: card.body.has_focus(),
                    hovered,
                    active: active == Some(i),
                    preview: targeted,
                    approval: step.requires_approval,
                    verdict: step.requires_verdict,
                    entry_hover: card.entry.hovered(),
                    exit_hover: card.exit.hovered(),
                },
            );
            if self.gesture.is_none() {
                card.exit
                    .on_hover_cursor(CursorIcon::Crosshair)
                    .on_hover_text(
                        "Saída da etapa\nArraste até outra etapa ou clique aqui e no destino.",
                    );
                let entry_hint = if let Some(from) = active {
                    link_hint(team, from, i)
                } else {
                    "Entrada da etapa".into()
                };
                card.entry
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(entry_hint);
                if let Some(from) = active {
                    card.body
                        .on_hover_cursor(CursorIcon::Crosshair)
                        .on_hover_text(link_hint(team, from, i));
                } else {
                    let mut hint = format!("{role}\n{profile}");
                    if step.requires_approval {
                        hint.push_str("\nExige liberação");
                    }
                    if step.requires_verdict {
                        hint.push_str("\nExige parecer");
                    }
                    hint.push_str("\nArraste para mover a etapa.");
                    card.body
                        .on_hover_cursor(CursorIcon::Grab)
                        .on_hover_text(hint);
                }
            }
        }
        if let Some((index, handle)) = on_wire {
            paint_remove(&p, handle, &colors);
            let wire = &wires[index];
            background
                .clone()
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text_at_pointer(format!(
                    "Remover conexão da etapa {} para a etapa {}",
                    wire.from + 1,
                    wire.to + 1,
                ));
        }
        match self.gesture {
            Some(Gesture::Pan { .. } | Gesture::Move { .. }) => {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing)
            }
            Some(Gesture::Link { .. }) => ui.ctx().set_cursor_icon(CursorIcon::Crosshair),
            _ if active.is_some() && background.hovered() => {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair)
            }
            _ => {}
        }
        p.rect_stroke(
            area,
            FRAME_RADIUS,
            Stroke::new(1., colors.line),
            StrokeKind::Inside,
        );
        action
    }
}

fn order(count: usize, selected: usize) -> impl DoubleEndedIterator<Item = usize> {
    (0..count)
        .filter(move |&i| i != selected)
        .chain((selected < count).then_some(selected))
}

fn target(nodes: &[Rect], pointer: Option<Pos2>, visible: Rect, selected: usize) -> Option<usize> {
    let at = pointer.filter(|&p| visible.contains(p))?;
    order(nodes.len(), selected)
        .rev()
        .find(|&i| nodes[i].contains(at) || nodes[i].left_center().distance(at) <= PORT_HIT_RADIUS)
}

fn link_hint(team: &Template, from: usize, to: usize) -> String {
    if from == to {
        return "Escolha outra etapa. Esc cancela.".into();
    }
    match check_connection(team, from, to) {
        Ok(()) => "Conectar a esta etapa".into(),
        Err(reason) => reason,
    }
}

fn wires(team: &Template, nodes: &[Rect], view: &View, area: Rect) -> Vec<Wire> {
    let mut wires = Vec::new();
    for (to, step) in team.steps.iter().enumerate() {
        for &from in &step.after {
            if from < to {
                let points = route::points(nodes, from, to)
                    .into_iter()
                    .map(|at| view.screen(area, at))
                    .collect();
                wires.push(Wire { from, to, points });
            }
        }
    }
    wires
}

fn wire_at(wires: &[Wire], at: Pos2) -> Option<(usize, Pos2)> {
    wires
        .iter()
        .enumerate()
        .filter_map(|(index, wire)| {
            let (distance, point) = route::nearest(&wire.points, at)?;
            (distance <= 7.5f32.powi(2)).then_some((index, distance, point))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _, point)| (index, point))
}

struct Colors {
    light: bool,
    surface: Color32,
    dot: Color32,
    line: Color32,
    card: Color32,
    card_selected: Color32,
    number_bg: Color32,
    number_active: Color32,
    ink: Color32,
    sub: Color32,
    accent: Color32,
    connection: Color32,
    wire: Color32,
    invalid: Color32,
}

impl Colors {
    fn new(ui: &Ui) -> Self {
        let light = !ui.visuals().dark_mode;
        Self {
            light,
            surface: style::rail(light),
            dot: style::line(light).gamma_multiply(0.7),
            line: style::line(light),
            card: style::surface(light),
            card_selected: ui.visuals().selection.bg_fill,
            number_bg: style::line(light).gamma_multiply(0.5),
            number_active: ui.visuals().selection.bg_fill,
            ink: ui.visuals().text_color(),
            sub: style::muted(light),
            accent: style::accent(light),
            connection: style::accent(light),
            wire: style::muted(light).gamma_multiply(0.78),
            invalid: ui.visuals().warn_fg_color,
        }
    }
}

fn paint_background(p: &Painter, area: Rect, view: &View, colors: &Colors) {
    p.rect_filled(area, FRAME_RADIUS, colors.surface);
    let inner = p.clip_rect().shrink(7.);
    let gap = (20. * view.scale).max(10.);
    let anchor = view.screen(area, Pos2::ZERO);
    let mut y = inner.top() + (anchor.y - inner.top()).rem_euclid(gap);
    let start_x = inner.left() + (anchor.x - inner.left()).rem_euclid(gap);
    while y < inner.bottom() {
        let mut x = start_x;
        while x < inner.right() {
            p.circle_filled(pos2(x, y), (0.9 * view.scale).clamp(0.65, 1.15), colors.dot);
            x += gap;
        }
        y += gap;
    }
}

fn paint_wire(p: &Painter, points: &[Pos2], stroke: Stroke, scale: f32, arrow: bool) {
    p.add(egui::Shape::line(points.to_vec(), stroke));
    if arrow && let Some(&tip) = points.last() {
        let size = (6. * scale).clamp(4.5, 9.);
        p.line_segment([tip - vec2(size, 0.68 * size), tip], stroke);
        p.line_segment([tip - vec2(size, -0.68 * size), tip], stroke);
    }
}

fn paint_remove(p: &Painter, at: Pos2, colors: &Colors) {
    let stroke = Stroke::new(1.5, colors.accent);
    p.circle_filled(at, 9., colors.card);
    p.circle_stroke(at, 9., stroke);
    p.line_segment([at - Vec2::splat(3.), at + Vec2::splat(3.)], stroke);
    p.line_segment([at + vec2(-3., 3.), at + vec2(3., -3.)], stroke);
}

struct CardPaint<'a> {
    i: usize,
    role: &'a str,
    profile: &'a str,
    agent: Option<&'a Agent>,
    selected: bool,
    focused: bool,
    hovered: bool,
    active: bool,
    preview: Option<bool>,
    approval: bool,
    verdict: bool,
    entry_hover: bool,
    exit_hover: bool,
}

fn paint_card(p: &Painter, colors: &Colors, scale: f32, rect: Rect, card: CardPaint<'_>) {
    if !p.clip_rect().intersects(rect.expand(PORT_HIT_RADIUS)) {
        return;
    }
    let accented = card.selected || card.active || card.preview == Some(true);
    let (border, border_width) = match card.preview {
        Some(false) => (colors.invalid, 1.7),
        _ if accented || card.focused => (colors.connection, 1.65),
        _ if card.hovered => (colors.wire, 1.),
        _ => (colors.line, 1.),
    };
    let radius = (10. * scale).round() as u8;
    let fill = if accented {
        colors.card_selected
    } else {
        colors.card
    };
    p.rect_filled(
        rect.translate(vec2(0., 2. * scale)),
        radius,
        Color32::from_black_alpha(if colors.light { 11 } else { 39 }),
    );
    p.rect(
        rect,
        radius,
        fill,
        Stroke::new(border_width, border),
        StrokeKind::Inside,
    );
    if accented {
        p.rect_filled(
            Rect::from_min_size(
                rect.left_top() + vec2(1.5 * scale, 9. * scale),
                vec2(3. * scale, (rect.height() - 18. * scale).max(1.)),
            ),
            2.,
            colors.accent,
        );
    }
    let at = |x, y| rect.min + vec2(x * scale, y * scale);
    let number = Rect::from_min_size(at(13., 13.), Vec2::splat(25. * scale));
    p.rect_filled(
        number,
        (7. * scale).round() as u8,
        if accented {
            colors.number_active
        } else {
            colors.number_bg
        },
    );
    p.text(
        number.center(),
        Align2::CENTER_CENTER,
        (card.i + 1).to_string(),
        FontId::monospace(12. * scale),
        if accented { colors.accent } else { colors.sub },
    );
    label(
        p,
        at(46., 25.),
        rect.width() - 56. * scale,
        card.role,
        style::title_font(15. * scale),
        colors.ink,
    );
    let profile_x = if let Some(agent) = card.agent {
        let icon = Rect::from_center_size(at(52., 49.), Vec2::splat(14. * scale));
        style::family_icon(p, icon, &agent.family, colors.light);
        63.
    } else {
        46.
    };
    let badge_count = u8::from(card.approval) + u8::from(card.verdict);
    label(
        p,
        at(profile_x, 49.),
        rect.width() - (profile_x + 10. + 15. * f32::from(badge_count)) * scale,
        card.profile,
        FontId::proportional(12. * scale),
        colors.sub,
    );
    let stroke = |ink| Stroke::new((1.35 * scale).max(0.9), ink);
    if card.approval {
        let clock = at(168., 49.);
        let amber = if colors.light {
            Color32::from_rgb(139, 91, 25)
        } else {
            Color32::from_rgb(221, 177, 105)
        };
        p.circle_stroke(clock, 4.5 * scale, stroke(amber));
        p.line_segment([clock - vec2(0., 2.4 * scale), clock], stroke(amber));
        p.line_segment([clock, clock + vec2(2. * scale, 0.)], stroke(amber));
    }
    if card.verdict {
        let x = if card.approval { 153. } else { 168. };
        p.line_segment([at(x - 4., 49.), at(x - 1.1, 52.)], stroke(colors.accent));
        p.line_segment([at(x - 1.1, 52.), at(x + 4., 46.)], stroke(colors.accent));
    }
    let r = (4.7 * scale).clamp(3.4, 7.);
    let entry = rect.left_center();
    let exit = rect.right_center();
    let entry_ink = match card.preview {
        Some(false) => colors.invalid,
        _ if card.preview.is_some() || card.entry_hover => colors.accent,
        _ => colors.wire,
    };
    let exit_ink = if card.active || card.exit_hover {
        colors.accent
    } else {
        colors.wire
    };
    p.circle(entry, r, fill, Stroke::new(1.45, entry_ink));
    p.circle(exit, r, fill, Stroke::new(1.45, exit_ink));
    p.circle_filled(exit, r * 0.47, exit_ink);
    if card.preview.is_some() {
        p.circle_filled(entry, r * 0.50, entry_ink);
    }
}

fn label(p: &Painter, at: Pos2, width: f32, text: &str, font: FontId, ink: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
    job.wrap.max_width = width.max(1.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = p.layout_job(job);
    p.galley(at - vec2(0., galley.size().y * 0.5), galley, ink);
}
