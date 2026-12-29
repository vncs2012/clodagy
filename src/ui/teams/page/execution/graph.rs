use super::*;

const NODE_HEIGHT: f32 = 62.;
const RUN_NODE_HEIGHT: f32 = 86.;
const RUN_NODE_MIN_WIDTH: f32 = 128.;
const RUN_MIN_GAP: f32 = 16.;
const RUN_MAP_HEIGHT_FRACTION: f32 = 0.57;
const RUN_MAP_MIN_HEIGHT: f32 = 235.;
const RUN_MAP_MAX_HEIGHT: f32 = 470.;
const ROW_GAP: f32 = 18.;
const MIN_GAP: f32 = 48.;

#[derive(Clone, Copy)]
pub(super) enum View<'a> {
    Run,
    Template,
    Documented,
    Reported(&'a [Path]),
}

impl View<'_> {
    fn sequence(self) -> bool {
        matches!(self, Self::Documented | Self::Reported(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PathKind {
    Parallel,
    Return,
}

impl PathKind {
    pub(super) fn color(self, ui: &Ui) -> Color32 {
        match self {
            Self::Parallel => style::accent(!ui.visuals().dark_mode),
            Self::Return => ui.visuals().warn_fg_color,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Parallel => "Em paralelo",
            Self::Return => "Pode voltar",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Path {
    pub from: usize,
    pub to: usize,
    pub kind: PathKind,
    pub when: &'static str,
}

pub(super) fn path_key(ui: &mut Ui, kind: PathKind) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        let (rect, _) = ui.allocate_exact_size(vec2(19., 12.), Sense::hover());
        let a = rect.left_center();
        let tip = rect.right_center();
        let stroke = Stroke::new(1.4, kind.color(ui));
        ui.painter()
            .extend(egui::Shape::dashed_line(&[a, tip], stroke, 4., 3.));
        arrow(ui.painter(), a, tip, stroke);
        ui.label(RichText::new(kind.label()).small().color(stroke.color));
    });
}

fn run_map_height(screen_height: f32) -> f32 {
    (screen_height * RUN_MAP_HEIGHT_FRACTION).clamp(RUN_MAP_MIN_HEIGHT, RUN_MAP_MAX_HEIGHT)
}

fn state_key(ui: &mut Ui, stages: &[Stage<'_>]) {
    let light = !ui.visuals().dark_mode;
    let states = [
        (State::Done, "Concluída"),
        (State::Running, "Em execução"),
        (State::Waiting, "Aguardando"),
        (State::AwaitingApproval, "Liberação"),
        (State::AwaitingVerdict, "Parecer"),
        (State::Blocked, "Bloqueada"),
        (State::Interrupted, "Interrompida"),
        (State::Failed, "Falhou"),
        (State::Rejected, "Reprovada"),
        (State::Cancelled, "Cancelada"),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 7.;
        for (state, label) in states {
            let visible = stages.iter().any(|stage| stage.state() == state);
            if visible {
                let color = state_color(ui, state);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    key_dot(ui, color);
                    ui.label(RichText::new(label).small().color(style::muted(light)));
                });
            }
        }
        if stages.iter().any(|stage| stage.decision) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                key_dot(ui, ui.visuals().warn_fg_color);
                ui.label(
                    RichText::new("Sua decisão")
                        .small()
                        .color(style::muted(light)),
                );
            });
        }
    });
}

fn key_dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(8., 8.), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.2, color);
}

fn compact_state_label(stage: &Stage<'_>) -> String {
    match stage.label() {
        "Aguardando liberação" => "Liberação".into(),
        "Aguardando parecer" => "Parecer".into(),
        "Bloqueada por dependência" => "Bloqueada".into(),
        "Verificando versão" => "Verificando".into(),
        label => label.to_owned(),
    }
}

fn levels(stages: &[Stage<'_>]) -> Vec<usize> {
    let mut result = Vec::with_capacity(stages.len());
    for s in stages {
        let depth = s
            .item
            .after
            .iter()
            .filter_map(|&i| result.get(i).copied())
            .max()
            .map_or(0, |v: usize| v + 1);
        result.push(depth);
    }
    result
}

struct Layout {
    dimensions: Vec2,
    nodes: Vec<Rect>,
    levels: Vec<usize>,
}

fn layout(stages: &[Stage<'_>], width: f32) -> Layout {
    layout_with_size(stages, width, NODE_HEIGHT, 176., MIN_GAP, 24.)
}

fn layout_with_size(
    stages: &[Stage<'_>],
    width: f32,
    node_height: f32,
    min_node_width: f32,
    min_gap: f32,
    padding: f32,
) -> Layout {
    let levels = levels(stages);
    let columns = levels.iter().max().copied().unwrap_or(0) + 1;
    let mut counts = vec![0; columns];
    for &level in &levels {
        counts[level] += 1;
    }
    let n = columns as f32;
    let w = ((width - 2. * padding - (n - 1.) * min_gap) / n).clamp(min_node_width, 226.);
    let space = if columns > 1 {
        ((width - 2. * padding - n * w) / (n - 1.)).clamp(min_gap, 148.)
    } else {
        0.
    };
    let content = w * n + space * (n - 1.);
    let width = width.max(content + 2. * padding);
    let rows = *counts.iter().max().unwrap() as f32;
    let height = (rows * (node_height + ROW_GAP) - ROW_GAP + 54.).max(148.);
    let mut seen = vec![0; columns];
    let nodes = levels
        .iter()
        .map(|&col| {
            let x = (width - content) * 0.5 + col as f32 * (w + space);
            let y = (height - node_height) * 0.5
                + (seen[col] as f32 - (counts[col] as f32 - 1.) * 0.5) * (node_height + ROW_GAP);
            seen[col] += 1;
            Rect::from_min_size(pos2(x, y), vec2(w, node_height))
        })
        .collect();
    Layout {
        dimensions: vec2(width, height),
        nodes,
        levels,
    }
}

fn documented_layout(count: usize, width: f32) -> Layout {
    let padding = 24.;
    let gap = 36.;
    let row_gap = 39.;
    let available = width - padding * 2.;
    let cols = (((available + gap) / (176. + gap)) as usize).clamp(1, count);
    let tile_width = ((available - (cols - 1) as f32 * gap) / cols as f32).min(226.);
    let content = cols as f32 * (tile_width + gap) - gap;
    let rows = count.div_ceil(cols);
    let nodes = (0..count)
        .map(|i| {
            let row = i / cols;
            let col = if row.is_multiple_of(2) {
                i % cols
            } else {
                cols - 1 - i % cols
            };
            Rect::from_min_size(
                pos2(
                    (width - content) * 0.5 + col as f32 * (tile_width + gap),
                    padding + row as f32 * (NODE_HEIGHT + row_gap),
                ),
                vec2(tile_width, NODE_HEIGHT),
            )
        })
        .collect();
    Layout {
        dimensions: vec2(
            width,
            rows as f32 * (NODE_HEIGHT + row_gap) - row_gap + padding * 2.,
        ),
        nodes,
        levels: Vec::new(),
    }
}

fn documented_edge(p: &egui::Painter, from: Rect, to: Rect, stroke: Stroke) {
    let (start, end) = if from.top() < to.top() {
        (
            pos2(from.center().x, from.bottom()),
            pos2(to.center().x, to.top()),
        )
    } else if from.left() < to.left() {
        (from.right_center(), to.left_center())
    } else {
        (from.left_center(), to.right_center())
    };
    let tip = end - (end - start).normalized() * 4.;
    p.line_segment([start, tip], stroke);
    arrow(p, start, tip, stroke);
}

fn arrow(p: &egui::Painter, start: Pos2, tip: Pos2, stroke: Stroke) {
    let direction = (tip - start).normalized();
    let side = vec2(-direction.y, direction.x);
    let base = tip - direction * 6.;
    p.line_segment([base + side * 4., tip], stroke);
    p.line_segment([base - side * 4., tip], stroke);
}

fn alternate_edge(p: &egui::Painter, from: Rect, to: Rect, bounds: Rect, stroke: Stroke) {
    let points = if from.top() == to.top() {
        let y = from.bottom() + 10.;
        [
            pos2(from.center().x + 12., from.bottom()),
            pos2(from.center().x + 12., y),
            pos2(to.center().x - 12., y),
            pos2(to.center().x - 12., to.bottom() + 4.),
        ]
        .to_vec()
    } else if (from.center().y - to.center().y).abs() <= NODE_HEIGHT + 40. {
        let down = from.top() < to.top();
        let (start, end) = if down {
            (from.bottom(), to.top() - 4.)
        } else {
            (from.top(), to.bottom() + 4.)
        };
        let y = (start + end) * 0.5;
        vec![
            pos2(from.center().x + 12., start),
            pos2(from.center().x + 12., y),
            pos2(to.center().x - 12., y),
            pos2(to.center().x - 12., end),
        ]
    } else {
        let x = bounds.right() - 11.;
        let start = from.bottom() + 11.;
        let end = to.bottom() + 11.;
        vec![
            pos2(from.center().x, from.bottom()),
            pos2(from.center().x, start),
            pos2(x, start),
            pos2(x, end),
            pos2(to.center().x, end),
            pos2(to.center().x, to.bottom() + 4.),
        ]
    };
    p.extend(egui::Shape::dashed_line(&points, stroke, 5., 4.));
    arrow(
        p,
        points[points.len() - 2],
        points[points.len() - 1],
        stroke,
    );
}

fn edge(p: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke, over: Option<f32>) {
    let tip = b - vec2(4., 0.);
    if let Some(y) = over {
        let left = a.x + 16.;
        let right = tip.x - 16.;
        p.add(egui::Shape::line(
            vec![
                a,
                pos2(left, a.y),
                pos2(left, y),
                pos2(right, y),
                pos2(right, tip.y),
                tip,
            ],
            stroke,
        ));
    } else {
        let bend = vec2((tip.x - a.x) * 0.54, 0.);
        p.add(egui::epaint::CubicBezierShape::from_points_stroke(
            [a, a + bend, tip - bend, tip],
            false,
            Color32::TRANSPARENT,
            stroke,
        ));
    }
    p.line_segment([tip - vec2(5., 4.), tip], stroke);
    p.line_segment([tip - vec2(5., -4.), tip], stroke);
    p.circle_filled(a, 2.7, stroke.color);
}

pub(super) fn show(
    ui: &mut Ui,
    stages: &[Stage<'_>],
    selected: usize,
    actions: &mut Actions,
    view: View<'_>,
) {
    let light = !ui.visuals().dark_mode;
    let accent = style::accent(light);
    let muted = style::muted(light);
    panel(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let layout = match view {
            View::Run => layout_with_size(
                stages,
                ui.available_width(),
                RUN_NODE_HEIGHT,
                RUN_NODE_MIN_WIDTH,
                RUN_MIN_GAP,
                16.,
            ),
            View::Documented | View::Reported(_) => {
                documented_layout(stages.len(), ui.available_width())
            }
            _ => layout(stages, ui.available_width()),
        };
        if matches!(view, View::Run) {
            let completed = stages
                .iter()
                .filter(|stage| stage.item.state == State::Done)
                .count();
            ui.horizontal(|ui| {
                style::eyebrow(ui, "MAPA DA RODADA");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{completed} de {} concluídas", stages.len()))
                            .size(13.)
                            .color(muted),
                    );
                });
            });
            ui.add_space(7.);
            state_key(ui, stages);
            ui.add_space(5.);
        }
        let max_height: f32 = if matches!(view, View::Run) {
            run_map_height(ui.ctx().screen_rect().height())
        } else {
            314.
        };
        egui::ScrollArea::both()
            .id_salt("team-graph")
            .min_scrolled_height(layout.dimensions.y.min(max_height))
            .max_height(max_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let (bounds, _) = ui.allocate_exact_size(layout.dimensions, Sense::hover());
                let p = ui
                    .painter()
                    .with_clip_rect(bounds.intersect(ui.clip_rect()).shrink(3.));
                let origin = bounds.left_top().to_vec2();
                let dots = if light {
                    Color32::from_black_alpha(16)
                } else {
                    Color32::from_white_alpha(11)
                };
                for y in (11..bounds.height() as usize).step_by(19) {
                    for x in (11..bounds.width() as usize).step_by(19) {
                        p.circle_filled(pos2(x as f32, y as f32) + origin, 0.8, dots);
                    }
                }
                for (i, s) in stages.iter().enumerate() {
                    for &from in &s.item.after {
                        if from >= i {
                            continue;
                        }
                        let connected = i == selected || from == selected;
                        let color = if connected {
                            accent.gamma_multiply(0.9)
                        } else {
                            muted.gamma_multiply(0.63)
                        };
                        let stroke = Stroke::new(if connected { 1.9 } else { 1.45 }, color);
                        if view.sequence() {
                            documented_edge(
                                &p,
                                layout.nodes[from].translate(origin),
                                layout.nodes[i].translate(origin),
                                stroke,
                            );
                            continue;
                        }
                        let to = layout.nodes[i].left_center() + origin;
                        let start = layout.nodes[from].right_center() + origin;
                        let over = (layout.levels[i] > layout.levels[from] + 1).then_some(
                            if start.y > bounds.center().y {
                                bounds.bottom() - 12.
                            } else {
                                bounds.top() + 12.
                            },
                        );
                        edge(&p, start, to, stroke, over);
                    }
                }
                if let View::Reported(paths) = view {
                    for path in paths.iter().filter(|path| path.from == selected) {
                        alternate_edge(
                            &p,
                            layout.nodes[path.from].translate(origin),
                            layout.nodes[path.to].translate(origin),
                            bounds,
                            Stroke::new(1.8, path.kind.color(ui)),
                        );
                    }
                }
                for (i, s) in stages.iter().enumerate() {
                    let rect = layout.nodes[i].translate(origin);
                    let response = ui
                        .interact(rect, ui.id().with(("node", i)), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(if view.sequence() {
                            format!("{}\n{}", s.item.role, s.item.executor)
                        } else {
                            format!(
                                "{}\n{}\n{}\n{}",
                                s.item.role,
                                s.item.executor,
                                s.label(),
                                dependencies(&s.item.after)
                            )
                        });
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::SelectableLabel,
                            true,
                            i == selected,
                            &s.item.role,
                        )
                    });
                    if response.clicked() {
                        actions.select = Some(i);
                    }
                    if response.double_clicked() {
                        actions.open = s.id();
                    }
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let chosen = selected == i;
                    let hover = response.hovered() || response.has_focus();
                    let bg = if chosen {
                        ui.visuals().selection.bg_fill
                    } else if light {
                        Color32::from_rgb(244, 246, 249)
                    } else {
                        Color32::from_rgb(32, 35, 42)
                    };
                    let line = if chosen || hover {
                        accent
                    } else {
                        style::line(light)
                    };
                    p.rect(
                        rect,
                        10,
                        bg,
                        Stroke::new(if chosen { 1.6 } else { 1. }, line),
                        egui::StrokeKind::Inside,
                    );
                    let at = rect.left_center();
                    let compact_run = matches!(view, View::Run) && rect.width() < 170.;
                    if matches!(view, View::Documented | View::Template) {
                        style::draw_icon(
                            &p,
                            at + vec2(22., 0.),
                            match view {
                                View::Documented => Icon::Preview,
                                _ if s.item.requires_approval => Icon::Clock,
                                _ => Icon::Agents,
                            },
                            if chosen { accent } else { muted },
                        );
                    } else {
                        dot(ui, at + vec2(22., if compact_run { 18. } else { 0. }), s);
                    }
                    let label = rect.left() + 43.;
                    let title = format!("{}  {}", i + 1, s.item.role);
                    if view.sequence() {
                        let color = ui.visuals().strong_text_color();
                        let mut job = egui::text::LayoutJob::simple(
                            title,
                            style::title_font(15.),
                            color,
                            rect.width() - 54.,
                        );
                        job.wrap.max_rows = 2;
                        let title = p.layout_job(job);
                        let reported = matches!(view, View::Reported(_));
                        let shift = if reported { 8. } else { 0. };
                        p.galley(
                            pos2(label, at.y - title.size().y * 0.5 - shift),
                            title,
                            color,
                        );
                        if reported {
                            text(
                                ui,
                                pos2(label, at.y + 17.),
                                rect.width() - 56.,
                                &s.item.executor,
                                FontId::proportional(12.),
                                s.color(ui),
                            );
                        }
                        continue;
                    }
                    let title_color = ui.visuals().strong_text_color();
                    if compact_run {
                        let mut job = egui::text::LayoutJob::simple(
                            title,
                            style::title_font(15.),
                            title_color,
                            rect.width() - 18.,
                        );
                        job.wrap.max_rows = 2;
                        let galley = p.layout_job(job);
                        p.galley(
                            pos2(rect.left() + 9., at.y - galley.size().y * 0.5 - 16.),
                            galley,
                            title_color,
                        );
                    } else {
                        text(
                            ui,
                            pos2(label, at.y - 10.),
                            rect.width() - 56.,
                            &title,
                            style::title_font(15.),
                            title_color,
                        );
                    }
                    if compact_run {
                        if let Some(task) = s.item.task {
                            text(
                                ui,
                                pos2(label, at.y + 10.),
                                rect.width() - 56.,
                                &format!("#{task}"),
                                FontId::proportional(12.),
                                muted,
                            );
                            text(
                                ui,
                                pos2(label, at.y + 27.),
                                rect.width() - 56.,
                                &compact_state_label(s),
                                FontId::proportional(13.),
                                s.color(ui),
                            );
                        } else {
                            text(
                                ui,
                                pos2(label, at.y + 19.),
                                rect.width() - 56.,
                                &compact_state_label(s),
                                FontId::proportional(13.),
                                s.color(ui),
                            );
                        }
                    } else {
                        let subtitle = if matches!(view, View::Run) {
                            s.item.task.map_or_else(
                                || s.label().to_owned(),
                                |task| format!("#{task} · {}", s.label()),
                            )
                        } else {
                            s.item.executor.clone()
                        };
                        text(
                            ui,
                            pos2(
                                label,
                                at.y + if matches!(view, View::Run) { 17. } else { 11. },
                            ),
                            rect.width() - 56.,
                            &subtitle,
                            FontId::proportional(13.),
                            s.color(ui),
                        );
                    }
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_stages_share_a_column_and_selection_follows_attention() {
        let items = [vec![], vec![0], vec![0], vec![1, 2], vec![0, 3]]
            .into_iter()
            .map(|after| Receipt {
                room_member: None,
                consultations: Vec::new(),
                auto_checkpoint: false,
                checkpoint: None,
                combine_source: false,
                combined: false,
                role: String::new(),
                executor: String::new(),
                after,
                requires_approval: false,
                requires_verdict: false,
                validation: None,
                validation_recipe: None,
                usage: None,
                candidate: None,
                checkout: None,
                checkout_identity: None,
                checkout_writer: false,
                pause: None,
                verdict: None,
                omit_dependency_results: false,
                approved: false,
                state: State::Done,
                task: None,
                error: None,
            })
            .collect::<Vec<_>>();
        let mut stages = items
            .iter()
            .map(|item| Stage {
                item,
                task: None,
                decision: false,
            })
            .collect::<Vec<_>>();
        assert_eq!(levels(&stages), [0, 1, 1, 2, 3]);
        assert_eq!(focus(&stages, None), 4);
        stages[1].decision = true;
        assert_eq!(focus(&stages, None), 1);
        assert_eq!(focus(&stages, Some(0)), 0);
        for width in [290., 660., 1150.] {
            let plan = layout(&stages, width);
            for (i, r) in plan.nodes.iter().enumerate() {
                assert!(Rect::from_min_size(Pos2::ZERO, plan.dimensions).contains_rect(*r));
                assert!(plan.nodes[..i].iter().all(|prior| !prior.intersects(*r)));
            }
        }
    }

    #[test]
    fn run_map_height_respects_short_and_tall_viewports() {
        assert!((run_map_height(430.) - 245.1).abs() < 0.1);
        assert!((run_map_height(740.) - 421.8).abs() < 0.1);
        assert_eq!(run_map_height(940.), RUN_MAP_MAX_HEIGHT);
    }

    #[test]
    fn run_layout_keeps_nodes_inside_its_scrolling_content() {
        let items = [vec![], vec![0], vec![0], vec![1, 2], vec![3]]
            .into_iter()
            .map(|after| Receipt {
                room_member: None,
                consultations: Vec::new(),
                auto_checkpoint: false,
                checkpoint: None,
                combine_source: false,
                combined: false,
                role: String::new(),
                executor: String::new(),
                after,
                requires_approval: false,
                requires_verdict: false,
                validation: None,
                validation_recipe: None,
                usage: None,
                candidate: None,
                checkout: None,
                checkout_identity: None,
                checkout_writer: false,
                pause: None,
                verdict: None,
                omit_dependency_results: false,
                approved: false,
                state: State::Waiting,
                task: None,
                error: None,
            })
            .collect::<Vec<_>>();
        let stages = items
            .iter()
            .map(|item| Stage {
                item,
                task: None,
                decision: false,
            })
            .collect::<Vec<_>>();
        for width in [470., 560., 720., 920.] {
            let plan = layout_with_size(
                &stages[..4],
                width,
                RUN_NODE_HEIGHT,
                RUN_NODE_MIN_WIDTH,
                RUN_MIN_GAP,
                16.,
            );
            let bounds = Rect::from_min_size(Pos2::ZERO, plan.dimensions);
            assert!(plan.dimensions.x <= width);
            assert!(plan.nodes.iter().all(|node| bounds.contains_rect(*node)));
            assert!(
                plan.nodes
                    .iter()
                    .all(|node| node.height() == RUN_NODE_HEIGHT)
            );
        }
        let linear = layout_with_size(
            &stages,
            470.,
            RUN_NODE_HEIGHT,
            RUN_NODE_MIN_WIDTH,
            RUN_MIN_GAP,
            16.,
        );
        assert!(linear.dimensions.x > 470.);
        let bounds = Rect::from_min_size(Pos2::ZERO, linear.dimensions);
        assert!(linear.nodes.iter().all(|node| bounds.contains_rect(*node)));
    }
}
