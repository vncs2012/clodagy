use pulldown_cmark::{CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::ops::Range;

pub(crate) fn link_destination(text: &str) -> Option<CowStr<'_>> {
    if !text.starts_with(['[', '<']) {
        return None;
    }
    inline_links(text).find_map(|(range, url)| (range == (0..text.len())).then_some(url))
}

pub(crate) fn inline_links(text: &str) -> impl Iterator<Item = (Range<usize>, CowStr<'_>)> {
    Parser::new(text)
        .into_offset_iter()
        .filter_map(|(event, range)| match event {
            Event::Start(Tag::Link {
                link_type: LinkType::Inline | LinkType::Autolink,
                dest_url,
                ..
            }) => Some((range, dest_url)),
            _ => None,
        })
}

pub(crate) fn horizontal_blocks(text: &str) -> impl Iterator<Item = Range<usize>> {
    let mut depth = 0usize;
    Parser::new_ext(text, Options::ENABLE_TABLES)
        .into_offset_iter()
        .filter_map(move |(event, range)| {
            match event {
                Event::Start(_) => depth += 1,
                Event::End(tag) => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && matches!(tag, TagEnd::CodeBlock | TagEnd::Table) {
                        return Some(range);
                    }
                }
                _ => {}
            }
            None
        })
}
