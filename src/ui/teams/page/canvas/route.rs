use eframe::egui::{Pos2, Rect, pos2, vec2};

const ARROW_GAP: f32 = 6.;
const CLEARANCE: f32 = 13.;
const CHANNEL: f32 = 20.;

pub(super) fn points(nodes: &[Rect], from: usize, to: usize) -> Vec<Pos2> {
    let start = nodes[from].right_center();
    let end = nodes[to].left_center() - vec2(ARROW_GAP, 0.);
    let obstacles = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, rect)| (i != from && i != to).then_some(rect.expand(CLEARANCE)))
        .collect::<Vec<_>>();
    if end.x > start.x {
        let direct = curve(start, end);
        if clear(&direct, &obstacles) {
            return direct;
        }
    }

    let mut obstacles = obstacles;
    obstacles.push(nodes[from].expand(CLEARANCE));
    obstacles.push(nodes[to].expand(CLEARANCE));
    let a = start + vec2(CHANNEL, 0.);
    let b = end - vec2(CHANNEL - ARROW_GAP, 0.);
    let lanes = std::iter::once((a.y + b.y) * 0.5).chain(
        obstacles
            .iter()
            .flat_map(|node| [node.top() - 4., node.bottom() + 4.]),
    );
    let detour = lanes
        .map(|y| [a, pos2(a.x, y), pos2(b.x, y), b])
        .filter(|route| clear(route, &obstacles))
        .min_by(|left, right| length(left).total_cmp(&length(right)));
    if let Some([a, c, d, b]) = detour {
        rounded([start, a, c, d, b, end])
    } else {
        curve(start, end)
    }
}

pub(super) fn curve(start: Pos2, end: Pos2) -> Vec<Pos2> {
    let bend = vec2(((end.x - start.x).abs() * 0.54).max(22.), 0.);
    let a = start + bend;
    let b = end - bend;
    (0..=20)
        .map(|step| {
            let t = step as f32 / 20.;
            let left = start.lerp(a, t).lerp(a.lerp(b, t), t);
            let right = a.lerp(b, t).lerp(b.lerp(end, t), t);
            left.lerp(right, t)
        })
        .collect()
}

fn length(points: &[Pos2]) -> f32 {
    points.windows(2).map(|p| p[0].distance(p[1])).sum()
}

fn clear(points: &[Pos2], obstacles: &[Rect]) -> bool {
    points.windows(2).all(|p| {
        let bounds = Rect::from_two_pos(p[0], p[1]);
        !obstacles.iter().any(|rect| rect.intersects(bounds))
    })
}

fn rounded(points: [Pos2; 6]) -> Vec<Pos2> {
    let mut result = vec![points[0]];
    for p in points.windows(3) {
        let r = 10f32
            .min(p[0].distance(p[1]) * 0.5)
            .min(p[1].distance(p[2]) * 0.5);
        let a = p[1] + (p[0] - p[1]).normalized() * r;
        let b = p[1] + (p[2] - p[1]).normalized() * r;
        result.extend((0..=5).map(|step| {
            let t = step as f32 / 5.;
            a.lerp(p[1], t).lerp(p[1].lerp(b, t), t)
        }));
    }
    result.push(points[5]);
    result
}

pub(super) fn nearest(points: &[Pos2], at: Pos2) -> Option<(f32, Pos2)> {
    points
        .windows(2)
        .filter_map(|p| {
            let delta = p[1] - p[0];
            let length_sq = delta.length_sq();
            (length_sq > 0.).then(|| {
                let t = ((at - p[0]).dot(delta) / length_sq).clamp(0., 1.);
                let closest = p[0] + t * delta;
                (at.distance_sq(closest), closest)
            })
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

#[cfg(test)]
mod tests {
    use super::super::layout::node;
    use super::*;

    #[test]
    fn edge_passes_beside_an_intervening_node_and_faces_target() {
        let nodes = [
            node(pos2(0., 0.)),
            node(pos2(247., 0.)),
            node(pos2(494., 0.)),
        ];
        let path = points(&nodes, 0, 2);
        assert!(clear(&path, &[nodes[1]]));
        assert_eq!(path[0], nodes[0].right_center());
        let end = path.last().unwrap();
        assert_eq!(*end, nodes[2].left_center() - vec2(ARROW_GAP, 0.));
        assert!(end.x > path[path.len() - 2].x);
    }

    #[test]
    fn backwards_edge_goes_around_cards() {
        let nodes = [
            node(pos2(494., 0.)),
            node(pos2(0., 126.)),
            node(pos2(247., 0.)),
        ];
        let path = points(&nodes, 0, 1);
        assert!(clear(&path[1..path.len() - 1], &nodes));
    }
}
