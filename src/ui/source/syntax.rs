use eframe::egui::{Color32, FontId, TextFormat, text::LayoutJob};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::OnceLock,
    time::{Duration, Instant},
};
use syntect::{easy::HighlightLines, highlighting::ThemeSet, parsing::SyntaxSet};

pub(super) type Colors = BTreeMap<usize, Vec<Span>>;

pub(super) struct Span {
    bytes: usize,
    color: Color32,
}

pub(super) fn highlight(path: &Path, lines: &[String], light: bool) -> Colors {
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    static THEMES: OnceLock<ThemeSet> = OnceLock::new();
    let syntaxes = SYNTAXES.get_or_init(SyntaxSet::load_defaults_nonewlines);
    let syntax = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| syntaxes.find_syntax_by_extension(name))
        .or_else(|| {
            let ext = path.extension()?.to_str()?.to_ascii_lowercase();
            syntaxes.find_syntax_by_extension(&ext)
        })
        .or_else(|| syntaxes.find_syntax_by_first_line(lines.first()?));
    let Some(syntax) = syntax else {
        return Colors::new();
    };
    let theme_name = if light {
        "InspiredGitHub"
    } else {
        "base16-ocean.dark"
    };
    let themes = THEMES.get_or_init(ThemeSet::load_defaults);
    let Some(theme) = themes.themes.get(theme_name) else {
        return Colors::new();
    };
    let mut highlight = HighlightLines::new(syntax, theme);
    let mut colors = Colors::new();
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut spans_left = 150_000_usize;
    for (index, line) in lines.iter().enumerate() {
        if Instant::now() >= deadline {
            break;
        }
        let Ok(parts) = highlight.highlight_line(line, syntaxes) else {
            break;
        };
        let Some(remaining) = spans_left.checked_sub(parts.len()) else {
            break;
        };
        spans_left = remaining;
        if !parts.is_empty() {
            colors.insert(
                index,
                parts
                    .into_iter()
                    .map(|(style, text)| {
                        let color = style.foreground;
                        let color = Color32::from_rgb(color.r, color.g, color.b);
                        Span {
                            bytes: text.len(),
                            color: crate::ui::style::code_ink(color, light),
                        }
                    })
                    .collect(),
            );
        }
    }
    colors
}

pub(super) fn layout(line: &str, font: &FontId, spans: &[Span]) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut offset = 0;
    for span in spans {
        let end = offset + span.bytes;
        job.append(
            &line[offset..end],
            0.,
            TextFormat::simple(font.clone(), span.color),
        );
        offset = end;
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn highlights_php_tokens_in_each_theme() {
        let lines = [
            "<?php".into(),
            "$texto = 'valor'; // comentário".into(),
            "return $texto;".into(),
        ];
        let mut palettes = Vec::new();
        for light in [false, true] {
            let colored = highlight(Path::new("Action.php"), &lines, light);
            let styled = &colored[&1];
            let palette: HashSet<_> = styled.iter().map(|span| span.color).collect();
            assert!(palette.len() >= 3);
            assert_eq!(
                layout(&lines[1], &FontId::monospace(12.), styled).text,
                lines[1]
            );
            palettes.push(palette);
        }
        assert_ne!(palettes[0], palettes[1]);
    }
}
