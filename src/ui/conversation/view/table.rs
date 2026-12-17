//! Fit ordinary report tables into the transcript. Keep the surrounding
//! horizontal scroller for tables with more columns than the viewport can fit.
use super::*;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

fn rows(text: &str) -> Option<Vec<Vec<&str>>> {
    let mut events = Parser::new_ext(text, Options::ENABLE_TABLES).into_offset_iter();
    let (Event::Start(Tag::Table(columns)), _) = events.next()? else {
        return None;
    };
    let mut rows = Vec::new();
    for (event, range) in events {
        match event {
            Event::Start(Tag::TableHead | Tag::TableRow) => rows.push(Vec::new()),
            Event::Start(Tag::TableCell) => rows.last_mut()?.push(text[range].trim()),
            Event::End(TagEnd::Table) if range.end == text.len() => {
                return (!columns.is_empty() && rows.iter().all(|r| r.len() == columns.len()))
                    .then_some(rows);
            }
            _ => {}
        }
    }
    None
}

// Give short identifiers their natural width before sharing the rest between
// columns with prose. The minimum is for the text only, excluding cell padding.
fn distribute(widths: &mut [f32], mut available: f32) {
    let mut order = (0..widths.len()).collect::<Vec<_>>();
    order.sort_unstable_by(|&a, &b| widths[a].total_cmp(&widths[b]));
    for (position, col) in order.into_iter().enumerate() {
        let remaining = widths.len() - position;
        let share = (available / remaining as f32).max(64.);
        if remaining == 1 {
            widths[col] = share;
        } else {
            widths[col] = widths[col].min(share);
        }
        available -= widths[col];
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    cache: &mut egui_commonmark::CommonMarkCache,
    text: &str,
    width: f32,
) -> bool {
    let Some(rows) = rows(text) else { return false };
    let light = !ui.visuals().dark_mode;
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut widths = vec![36_f32; rows[0].len()];
    ui.fonts(|fonts| {
        for row in &rows {
            for (&cell, natural) in row.iter().zip(&mut widths) {
                if cell.len() > 64 {
                    *natural = f32::INFINITY;
                } else if natural.is_finite() {
                    let measured =
                        fonts.layout_no_wrap(cell.to_owned(), font.clone(), Color32::WHITE);
                    *natural = natural.max(measured.size().x.ceil() + 6.);
                }
            }
        }
    });
    let available = width - 16. * widths.len() as f32 - 2.;
    distribute(&mut widths, available);
    let line = style::line(light);
    let surface = style::surface(light);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        for (index, row) in rows.iter().enumerate() {
            let fill = if index == 0 {
                surface.lerp_to_gamma(style::accent(light), 0.12)
            } else if index % 2 == 1 {
                surface
            } else {
                surface.lerp_to_gamma(line, 0.32)
            };
            egui::Frame::new()
                .fill(fill)
                .inner_margin(egui::Margin::symmetric(0, 7))
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        for (&cell, &width) in row.iter().zip(&widths) {
                            ui.add_space(8.);
                            ui.allocate_ui_with_layout(
                                vec2(width, 0.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(width);
                                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                                    let viewer = egui_commonmark::CommonMarkViewer::new()
                                        .default_width(Some(width as usize))
                                        .max_image_width(Some(width as usize))
                                        .explicit_image_uri_scheme(true);
                                    crate::ui::source::links::draw(ui, cache, viewer, cell);
                                },
                            );
                            ui.add_space(8.);
                        }
                    });
                });
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_cells_keep_inline_markup_and_escaped_separators() {
        let report = "| ID | Estado | Evidência |\n|---|---|---|\n| C12 | **OK** | `200` com A \\| B |\n| C13 | Falhou |";
        let rows = rows(report).unwrap();
        assert_eq!(rows[0], ["ID", "Estado", "Evidência"]);
        assert_eq!(rows[1], ["C12", "**OK**", "`200` com A \\| B"]);
        assert_eq!(rows[2], ["C13", "Falhou", ""]);
    }

    #[test]
    fn other_markdown_uses_the_normal_viewer() {
        for text in [
            "A | B",
            "```\n| A | B |\n|---|---|\n```",
            "| ID |\n|---|\n| 1 |\n\nparágrafo",
        ] {
            assert!(rows(text).is_none());
        }
    }

    #[test]
    fn evidence_gets_the_space_left_by_short_columns() {
        let mut widths = [36., 150., f32::INFINITY];
        distribute(&mut widths, 510.);
        assert_eq!(widths, [36., 150., 324.]);
    }
}
