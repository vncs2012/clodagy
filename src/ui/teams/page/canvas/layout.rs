use crate::team::{Step, Template};
use eframe::egui::{Pos2, Rect, pos2, vec2};

const WIDTH: f32 = 184.;
const HEIGHT: f32 = 68.;
const COLUMN_GAP: f32 = 63.;
const ROW_GAP: f32 = 30.;
const WRAP_GAP: f32 = 58.;
const ORIGIN: f32 = 512.;
const ROWS_PER_COLUMN: usize = 3;
const MAX_COLUMNS: usize = 3;

pub(super) fn node(at: Pos2) -> Rect {
    Rect::from_min_size(at, vec2(WIDTH, HEIGHT))
}

pub(super) fn stored(at: Pos2) -> [u16; 2] {
    [at.x.round() as u16, at.y.round() as u16]
}

fn restored([x, y]: [u16; 2]) -> Rect {
    node(pos2(f32::from(x), f32::from(y)))
}

pub(super) fn nodes(team: &Template) -> Vec<Rect> {
    if !team.diagram.is_empty() && team.diagram.len() == team.steps.len() {
        team.diagram.iter().copied().map(restored).collect()
    } else {
        automatic(&team.steps)
    }
}

fn automatic(steps: &[Step]) -> Vec<Rect> {
    let mut ranks = Vec::with_capacity(steps.len());
    let mut counts = vec![0usize; steps.len()];
    for step in steps {
        let rank = step
            .after
            .iter()
            .filter_map(|&parent| ranks.get(parent).copied())
            .max()
            .map_or(0, |rank| rank + 1);
        ranks.push(rank);
        counts[rank] += 1;
    }
    let mut columns = 0;
    let mut starts = Vec::with_capacity(counts.len());
    for &count in &counts {
        starts.push(columns);
        columns += count.div_ceil(ROWS_PER_COLUMN);
    }
    let x = |col| ORIGIN + col as f32 * (WIDTH + COLUMN_GAP);
    if columns > MAX_COLUMNS {
        // A long chain wraps before fitting it would make every label tiny.
        let mut indices = (0..steps.len()).collect::<Vec<_>>();
        indices.sort_by_key(|&i| (ranks[i], i));
        let mut result = vec![Rect::NOTHING; steps.len()];
        for (position, index) in indices.into_iter().enumerate() {
            let row = position / MAX_COLUMNS;
            result[index] = node(pos2(
                x(position % MAX_COLUMNS),
                ORIGIN + row as f32 * (HEIGHT + WRAP_GAP),
            ));
        }
        return result;
    }

    let mut seen = vec![0; counts.len()];
    ranks
        .into_iter()
        .map(|rank| {
            let index = seen[rank];
            seen[rank] += 1;
            let col = index / ROWS_PER_COLUMN;
            let row = index % ROWS_PER_COLUMN;
            let rows = (counts[rank] - col * ROWS_PER_COLUMN).min(ROWS_PER_COLUMN);
            let centered_row = row as f32 - (rows as f32 - 1.) * 0.5;
            node(pos2(
                x(starts[rank] + col),
                ORIGIN + centered_row * (HEIGHT + ROW_GAP),
            ))
        })
        .collect()
}

pub(super) fn append_position(team: &mut Template) {
    let Some((&last, _)) = team.diagram.split_last() else {
        return;
    };
    if team.diagram.len() + 1 != team.steps.len() {
        team.diagram.clear();
        return;
    }
    let nodes = team
        .diagram
        .iter()
        .copied()
        .map(restored)
        .collect::<Vec<_>>();
    let last = restored(last);
    let near = [
        pos2(last.right() + COLUMN_GAP, last.top()),
        pos2(last.left(), last.bottom() + ROW_GAP),
        pos2(last.left(), last.top() - HEIGHT - ROW_GAP),
        pos2(last.left() - WIDTH - COLUMN_GAP, last.top()),
    ];
    let free = |at: Pos2| {
        let at = node(at);
        !nodes.iter().any(|rect| rect.expand(18.).intersects(at))
    };
    let representable = |at: Pos2| {
        let limit = f32::from(u16::MAX);
        (0. ..=limit).contains(&at.x) && (0. ..=limit).contains(&at.y)
    };
    let candidates = near.into_iter().chain(
        (0..team.steps.len()).map(|row| pos2(ORIGIN, ORIGIN + row as f32 * (2. * HEIGHT + 40.))),
    );
    if let Some(at) = candidates
        .filter(|&at| representable(at))
        .find(|&at| free(at))
    {
        team.diagram.push(stored(at));
    } else {
        team.diagram.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(after: &[&[usize]]) -> Template {
        Template {
            steps: after
                .iter()
                .map(|parents| Step {
                    after: parents.to_vec(),
                    ..Step::default()
                })
                .collect(),
            ..Template::default()
        }
    }

    #[test]
    fn fork_and_join_use_three_columns_and_center_parallel_steps() {
        let nodes = nodes(&template(&[&[], &[0], &[0], &[1, 2]]));
        assert!(nodes[0].right() < nodes[1].left());
        assert_eq!(nodes[1].left(), nodes[2].left());
        assert!(nodes[1].bottom() < nodes[2].top());
        assert_eq!(nodes[0].center().y, nodes[3].center().y);
        assert!(nodes[2].right() < nodes[3].left());
    }

    #[test]
    fn long_chain_wraps_without_overlapping_cards() {
        let nodes = nodes(&template(&[&[], &[0], &[1], &[2], &[3], &[4], &[5], &[6]]));
        assert_eq!(nodes[0].left(), nodes[3].left());
        assert!(nodes[0].bottom() < nodes[3].top());
        for (i, node) in nodes.iter().enumerate() {
            assert!(!nodes[..i].iter().any(|other| node.intersects(*other)));
        }
    }

    #[test]
    fn adding_to_custom_layout_preserves_existing_nodes() {
        let mut team = template(&[&[], &[], &[], &[]]);
        team.diagram = vec![[25, 26], [272, 26], [272, 124]];
        let before = team.diagram.clone();
        append_position(&mut team);
        assert_eq!(&team.diagram[..3], before);
        let nodes = nodes(&team);
        assert!(
            !nodes[..3]
                .iter()
                .any(|other| nodes[3].expand(16.).intersects(*other))
        );
    }

    #[test]
    fn adding_to_automatic_layout_leaves_it_automatic() {
        let mut team = template(&[&[], &[0]]);
        append_position(&mut team);
        assert!(team.diagram.is_empty());
        assert_eq!(nodes(&team).len(), 2);
    }
}
