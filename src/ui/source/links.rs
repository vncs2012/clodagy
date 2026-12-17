use super::{Reference, Request};
use eframe::egui;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::{borrow::Cow, ops::Range, path::PathBuf};

pub(in crate::ui) fn draw(
    ui: &mut egui::Ui,
    cache: &mut egui_commonmark::CommonMarkCache,
    viewer: egui_commonmark::CommonMarkViewer<'_>,
    text: &str,
) {
    let (text, hooks) = linkify(text);
    for (url, _) in &hooks {
        cache.add_link_hook(url.clone());
    }
    render_markdown(ui, cache, viewer, &text);
    for (index, (url, reference)) in hooks.iter().enumerate() {
        if cache.remove_link_hook(url) == Some(true) {
            let mut nearby: Vec<_> = hooks
                .iter()
                .enumerate()
                .filter(|(_, (_, item))| item.path != reference.path && qualified_file(&item.path))
                .collect();
            nearby.sort_by_key(|(other, _)| index.abs_diff(*other));
            let request = Request {
                reference: reference.clone(),
                nearby: nearby
                    .into_iter()
                    .take(32)
                    .map(|(_, (_, item))| item.clone())
                    .collect(),
            };
            ui.data_mut(|data| data.insert_temp(request_id(), Some(request)));
        }
    }
}

pub(in crate::ui) fn take_request(ctx: &egui::Context) -> Option<Request> {
    ctx.data_mut(|data| data.remove_temp::<Option<Request>>(request_id()).flatten())
}

pub(in crate::ui) fn draw_plain(
    ui: &mut egui::Ui,
    cache: &mut egui_commonmark::CommonMarkCache,
    text: &str,
) {
    if let Some(markdown) = plain_link_markdown(text) {
        let width = ui.available_width().max(1.) as usize;
        let viewer = egui_commonmark::CommonMarkViewer::new().default_width(Some(width));
        render_markdown(ui, cache, viewer, &markdown);
    } else {
        ui.add(egui::Label::new(text).wrap().selectable(true));
    }
}

fn render_markdown(
    ui: &mut egui::Ui,
    cache: &mut egui_commonmark::CommonMarkCache,
    viewer: egui_commonmark::CommonMarkViewer<'_>,
    text: &str,
) {
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        // Explicit text colors in the layout job override egui's hyperlink color.
        if let Some(color) = visuals.override_text_color.take() {
            visuals.widgets.noninteractive.fg_stroke.color = color;
        }
        viewer.show(ui, cache, text);
    });
}

fn request_id() -> egui::Id {
    egui::Id::new("source-reference-click")
}

fn linkify(text: &str) -> (Cow<'_, str>, Vec<(String, Reference)>) {
    if !text.contains([':', '#', '[', '`']) {
        return (Cow::Borrowed(text), Vec::new());
    }
    let mut markdown = String::new();
    let mut hooks = Vec::new();
    let mut previous = 0;
    let mut ignored = 0usize;
    let mut plain: Option<Range<usize>> = None;
    for (event, range) in Parser::new_ext(text, Options::ENABLE_TABLES).into_offset_iter() {
        if let Event::Text(raw) = &event
            && ignored == 0
            && raw.as_ref() == &text[range.clone()]
        {
            if let Some(plain) = &mut plain
                && plain.end == range.start
            {
                plain.end = range.end;
                continue;
            }
            if let Some(previous_span) = plain.replace(range) {
                link_text(
                    text,
                    previous_span,
                    &mut markdown,
                    &mut previous,
                    &mut hooks,
                );
            }
            continue;
        }
        if let Some(span) = plain.take() {
            link_text(text, span, &mut markdown, &mut previous, &mut hooks);
        }
        match event {
            Event::Start(Tag::Link { dest_url, .. }) => {
                if ignored == 0
                    && let Some(reference) = parse(&dest_url, false)
                {
                    hooks.push((dest_url.into_string(), reference));
                }
                ignored += 1;
            }
            Event::Start(Tag::Image { .. } | Tag::CodeBlock(_)) => ignored += 1,
            Event::End(TagEnd::Link | TagEnd::Image | TagEnd::CodeBlock) => ignored -= 1,
            Event::Code(code) if ignored == 0 => {
                if let Some(reference) = parse(&code, false)
                    .filter(|file| file.lines.is_some() || qualified_file(&file.path))
                {
                    append(
                        text,
                        range,
                        reference,
                        &mut markdown,
                        &mut previous,
                        &mut hooks,
                    );
                } else if is_web_url(&code) {
                    markdown.push_str(&text[previous..range.start]);
                    markdown.push('[');
                    markdown.push_str(&text[range.clone()]);
                    markdown.push_str("](<");
                    markdown.push_str(&code);
                    markdown.push_str(">)");
                    previous = range.end;
                }
            }
            _ => {}
        }
    }
    if let Some(span) = plain {
        link_text(text, span, &mut markdown, &mut previous, &mut hooks);
    }
    if previous == 0 {
        (Cow::Borrowed(text), hooks)
    } else {
        markdown.push_str(&text[previous..]);
        (Cow::Owned(markdown), hooks)
    }
}

fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split_inclusive(char::is_whitespace)
        .scan(0, |start, word| {
            let offset = *start;
            *start += word.len();
            Some((offset, word.trim_end()))
        })
}

fn is_web_url(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && url.len() <= 4096
        && !url.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '\\' | '`')
        })
        && url::Url::parse(url).is_ok_and(|url| {
            url.has_host() && url.username().is_empty() && url.password().is_none()
        })
}

fn web_token(word: &str) -> Option<(usize, &str)> {
    let (start, _) = word.match_indices("http").find(|(start, _)| {
        let suffix = &word[*start..];
        (suffix.starts_with("https://") || suffix.starts_with("http://"))
            && (*start == 0 || word[..*start].ends_with(['(', '[', '{', '<', '"', '\'', '=']))
    })?;
    let url = &word[start..];
    let end = url
        .find(['<', '>', '"', '\'', '`', '\\'])
        .unwrap_or(url.len());
    let mut url = &url[..end];
    let trailing = ['.', ',', ':', ';', '!', '?'];
    let mut balances = [0i32; 3];
    let brackets = [('(', ')'), ('[', ']'), ('{', '}')];
    for (i, (open, close)) in brackets.iter().enumerate() {
        balances[i] = url.matches(*open).count() as i32 - url.matches(*close).count() as i32;
    }
    loop {
        url = url.trim_end_matches(trailing);
        let Some(i) = brackets.iter().position(|(_, close)| url.ends_with(*close)) else {
            break;
        };
        if balances[i] >= 0 {
            break;
        }
        balances[i] += 1;
        url = &url[..url.len() - 1];
    }
    is_web_url(url).then_some((start, url))
}

fn link_text(
    text: &str,
    span: Range<usize>,
    markdown: &mut String,
    previous: &mut usize,
    hooks: &mut Vec<(String, Reference)>,
) {
    for (offset, word) in words(&text[span.clone()]) {
        let start = span.start + offset;
        if let Some((prefix, url)) = web_token(word) {
            markdown.push_str(&text[*previous..start + prefix]);
            autolink(markdown, url);
            *previous = start + prefix + url.len();
        } else {
            let token = word.trim_start_matches(['(', '\'', '"']);
            let prefix = word.len() - token.len();
            let token = token.trim_end_matches([')', ',', '.', ':', ';', '\'', '"', '!', '?']);
            if let Some(reference) = parse(token, true)
                && (reference.path.extension().is_some() || token.contains('/'))
            {
                let start = start + prefix;
                append(
                    text,
                    start..start + token.len(),
                    reference,
                    markdown,
                    previous,
                    hooks,
                );
            }
        }
    }
}

fn autolink(markdown: &mut String, url: &str) {
    markdown.push('<');
    markdown.push_str(url);
    markdown.push('>');
}

fn plain_link_markdown(text: &str) -> Option<String> {
    if !text.contains("http") {
        return None;
    }
    let mut markdown = String::new();
    let mut offset = 0;
    if text.contains("](") || text.contains("<http") {
        for (span, url) in crate::markdown::inline_links(text) {
            if is_web_url(&url) {
                plain_links(&mut markdown, &text[offset..span.start]);
                autolink(&mut markdown, &url);
                offset = span.end;
            }
        }
    }
    let bare_urls = plain_links(&mut markdown, &text[offset..]);
    (offset != 0 || bare_urls).then_some(markdown)
}

fn plain_links(markdown: &mut String, text: &str) -> bool {
    let mut previous = 0;
    for (offset, word) in words(text) {
        if let Some((prefix, url)) = web_token(word) {
            let start = offset + prefix;
            escape_plain(markdown, &text[previous..start]);
            autolink(markdown, url);
            previous = start + url.len();
        }
    }
    escape_plain(markdown, &text[previous..]);
    previous != 0
}

fn escape_plain(markdown: &mut String, text: &str) {
    for char in text.chars() {
        if char == '\n' {
            markdown.push_str("  \n");
            continue;
        }
        if char.is_ascii_punctuation() {
            markdown.push('\\');
        }
        markdown.push(char);
    }
}

fn append(
    text: &str,
    range: Range<usize>,
    reference: Reference,
    markdown: &mut String,
    previous: &mut usize,
    hooks: &mut Vec<(String, Reference)>,
) {
    let url = format!("clodagy-source:{}", range.start);
    markdown.push_str(&text[*previous..range.start]);
    markdown.push('[');
    markdown.push_str(&text[range.clone()]);
    markdown.push_str(" ↗](");
    markdown.push_str(&url);
    markdown.push(')');
    *previous = range.end;
    hooks.push((url, reference));
}

fn parse(value: &str, require_line: bool) -> Option<Reference> {
    let value = value.trim();
    if value.is_empty() || value.len() > 4096 || value.chars().any(char::is_control) {
        return None;
    }
    let (path, lines) = if let Some((path, fragment)) = value.rsplit_once('#')
        && fragment.starts_with('L')
    {
        (path, Some(span(fragment)?))
    } else if let Some((path, suffix)) = value.rsplit_once(':')
        && let Some(lines) = span(suffix)
    {
        if lines.0 == lines.1
            && let Some((path, line)) = path.rsplit_once(':')
            && let Some(line) = number(line)
        {
            (path, Some((line, line)))
        } else {
            (path, Some(lines))
        }
    } else {
        (value, None)
    };
    if require_line && lines.is_none() {
        return None;
    }
    let path = if path.starts_with("file://") {
        url::Url::parse(path).ok()?.to_file_path().ok()?
    } else {
        if path.contains([':', '#', '?']) || path.starts_with("//") {
            return None;
        }
        PathBuf::from(path)
    };
    path.file_name()?;
    Some(Reference { path, lines })
}

fn qualified_file(path: &std::path::Path) -> bool {
    path.components().count() > 1 && path.extension().is_some()
}

fn number(value: &str) -> Option<usize> {
    if value.bytes().all(|byte| byte.is_ascii_digit()) {
        let n = value.parse().ok()?;
        return (n > 0).then_some(n);
    }
    None
}

fn span(value: &str) -> Option<(usize, usize)> {
    let (first, last) = value.split_once('-').unwrap_or((value, value));
    let first = number(first.strip_prefix('L').unwrap_or(first))?;
    let last = number(last.strip_prefix('L').unwrap_or(last))?;
    (last >= first).then_some((first, last))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_code_references_in_prose_and_preserves_other_markdown() {
        let original = concat!(
            "- `module/Projeto/EmergenciaSanitaria.php:50-55`: o `inserir()`\n",
            "- (src/api.rs:42), [definição](/work/src/lib.rs#L5-L8)\n",
            "- [site](https://example.test/manual#L7)\n\n",
            "```sh\ncat src/api.rs:15\n```"
        );
        let (rendered, references) = linkify(original);
        assert!(
            rendered.contains("[`module/Projeto/EmergenciaSanitaria.php:50-55` ↗](clodagy-source:")
        );
        assert!(rendered.contains("([src/api.rs:42 ↗](clodagy-source:"));
        assert!(rendered.contains("[site](https://example.test/manual#L7)"));
        assert!(rendered.ends_with("```sh\ncat src/api.rs:15\n```"));
        assert_eq!(
            references
                .iter()
                .map(|(_, reference)| reference.lines)
                .collect::<Vec<_>>(),
            [Some((50, 55)), Some((42, 42)), Some((5, 8))]
        );
    }

    #[test]
    fn understands_file_urls_and_line_column_references() {
        let column = parse("src/api.rs:42:5", true).unwrap();
        assert_eq!(column.path, PathBuf::from("src/api.rs"));
        assert_eq!(column.lines, Some((42, 42)));
        let file = parse("file:///work/src/my%20file.rs#L3", false).unwrap();
        assert_eq!(file.path, PathBuf::from("/work/src/my file.rs"));
        assert_eq!(file.lines, Some((3, 3)));
        assert!(parse("src/api.rs:0", true).is_none());
        assert!(parse("src/api.rs:42-3", true).is_none());
        assert!(parse("https://example.test:443", false).is_none());
    }

    #[test]
    fn links_a_qualified_code_path_without_reusing_the_other_files_line_range() {
        let text = "De `Action.php:217-262`, o código foi movido para `module/Inspecao/Model/AbateLote/Delete.php` em `origin/master`.";
        let (_, links) = linkify(text);
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].1.lines, Some((217, 262)));
        assert_eq!(
            links[1].1.path,
            PathBuf::from("module/Inspecao/Model/AbateLote/Delete.php")
        );
        assert_eq!(links[1].1.lines, None);
        assert_eq!(linkify("Veja `src/model/Delete.php`").1.len(), 1);
    }

    #[test]
    fn links_web_addresses_without_changing_code_examples_or_existing_links() {
        let text = concat!(
            "Abra (https://git.example.test/a_(b)?x=1&y=2), ou ",
            "[o MR](https://git.example.test/merge_requests/5).\n\n",
            "Servidor local: `http://localhost:3000/teste`.\n\n",
            "```sh\ncurl https://example.test/exemplo\n```"
        );
        let (markdown, _) = linkify(text);
        let destinations = Parser::new(&markdown)
            .filter_map(|event| match event {
                Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url.into_string()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            destinations,
            [
                "https://git.example.test/a_(b)?x=1&y=2",
                "https://git.example.test/merge_requests/5",
                "http://localhost:3000/teste"
            ]
        );
        assert!(markdown.ends_with("```sh\ncurl https://example.test/exemplo\n```"));

        let user =
            plain_link_markdown("[manual](https://example.test/wiki)\n# título literal").unwrap();
        assert!(user.contains("<https://example.test/wiki>"));
        assert!(user.contains("\\# título literal"));
        assert!(plain_link_markdown("Nenhum endereço").is_none());
    }

    #[test]
    fn displays_a_copied_review_link_with_one_clickable_destination() {
        let mr = "https://gitlab.ipeweb.tech/siagro/siagro/-/merge_requests/1636";
        assert_eq!(
            plain_link_markdown(&format!("Veja o MR [{mr}]({mr}) aqui")),
            Some(format!("Veja o MR <{mr}> aqui"))
        );
    }
}
