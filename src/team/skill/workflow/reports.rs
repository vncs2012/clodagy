//! Progress is metadata from a skill coordinator, never authorization to run a step.
use super::{Event, Parser, Phase, Progress, Route, Tag};
use std::{borrow::Cow, fmt::Write};

const PREFIX: &str = "[[fluxo ";
// A marker with the largest supported mode and stage fits in 28 bytes.
// Bound lookahead even for malformed input with thousands of opening brackets.
const MARKER_LIMIT: usize = 80;

fn report(routes: &[Route], text: &str) -> Option<((usize, usize), Phase)> {
    let mut fields = text
        .strip_prefix(PREFIX)?
        .strip_suffix("]]")?
        .split_ascii_whitespace();
    let mode = fields.next()?.parse::<usize>().ok()?.checked_sub(1)?;
    let step = fields.next()?.parse::<usize>().ok()?.checked_sub(1)?;
    let phase = Phase::parse(fields.next()?)?;
    (fields.next().is_none() && step < routes.get(mode)?.stages.len())
        .then_some(((mode, step), phase))
}

fn project(
    routes: &[Route],
    text: &str,
    output: &mut String,
    mut record: impl FnMut((usize, usize), Phase),
) {
    if !text.contains(PREFIX) {
        output.push_str(text);
        return;
    }
    // Don't turn quoted examples, code or Markdown links into workflow events.
    let mut protected = Parser::new(text)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(
                event,
                Event::Code(_)
                    | Event::Html(_)
                    | Event::InlineHtml(_)
                    | Event::Start(
                        Tag::CodeBlock(_)
                            | Tag::BlockQuote(_)
                            | Tag::Link { .. }
                            | Tag::Image { .. }
                    )
            )
            .then_some(range)
        })
        .peekable();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let mut from = 0;
        let mut standalone = false;
        for (start, _) in line.match_indices(PREFIX) {
            if start < from || line[..start].ends_with(['\\', '`']) {
                continue;
            }
            let position = offset + start;
            while protected.peek().is_some_and(|r| r.end <= position) {
                protected.next();
            }
            if protected.peek().is_some_and(|r| r.start <= position) {
                continue;
            }
            let limit = line.floor_char_boundary((start + MARKER_LIMIT).min(line.len()));
            let Some(end) = line[start..limit].find("]]").map(|n| start + n + 2) else {
                continue;
            };
            let Some((key, phase)) = report(routes, &line[start..end]) else {
                continue;
            };
            record(key, phase);
            if line.trim() == &line[start..end] {
                standalone = true;
                break;
            }
            // An inline report gives meaning to the accompanying note. Keep
            // that note, and give consecutive updates their own lines.
            let between = &line[from..start];
            if from > 0 {
                output.push_str(between.trim_end());
                output.push_str("  \n");
            } else {
                output.push_str(between);
            }
            let state = match phase {
                Phase::Running => "iniciada",
                Phase::Done => "concluída",
                Phase::Blocked => "bloqueada",
                Phase::Skipped => "dispensada",
            };
            let _ = write!(output, "**Etapa {} {state}**", key.1 + 1);
            from = end;
        }
        if !standalone {
            output.push_str(&line[from..]);
        }
        offset += line.len();
    }
}

impl Progress {
    pub fn take_reports(&mut self, text: &str, output: &mut String) -> bool {
        let mut changed = false;
        project(&self.routes, text, output, |key, phase| {
            if let Some((_, previous)) = self.reports.iter_mut().find(|(k, _)| *k == key) {
                changed |= *previous != phase;
                *previous = phase;
            } else {
                self.reports.push((key, phase));
                changed = true;
            }
            changed |= self.last != Some(key);
            self.last = Some(key);
        });
        changed
    }

    /// Legacy replies are projected without replaying their notifications or
    /// writing back to the transcript used for session recovery.
    pub(crate) fn visible<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if !text.contains(PREFIX) {
            return Cow::Borrowed(text);
        }
        let mut output = String::with_capacity(text.len());
        project(&self.routes, text, &mut output, |_, _| {});
        Cow::Owned(output)
    }
}

/// Stream deltas can split any part of a marker. Keep the source until the CLI
/// confirms or discards it, including Markdown delimiters from earlier deltas.
#[derive(Default)]
pub(crate) struct Stream {
    raw: String,
    shown: usize,
    revisit: bool,
}

impl Stream {
    pub fn clear(&mut self) {
        self.raw.clear();
        self.shown = 0;
        self.revisit = false;
    }

    pub fn take(&mut self) -> String {
        std::mem::take(self).raw
    }

    /// Ordinary deltas only append. Reproject when a possible marker arrives
    /// or a marker on its own line turns into an annotated one.
    pub fn push<'a>(&'a mut self, delta: &str, output: &mut String) -> Option<&'a str> {
        self.raw.push_str(delta);
        let pending = &self.raw[self.shown..];
        let tail =
            &pending[pending.ceil_char_boundary(pending.len().saturating_sub(MARKER_LIMIT))..];
        let line = tail.rsplit('\n').next().unwrap_or_default();
        let partial = line.rfind("[[").map_or("", |at| &line[at..]);
        let hold = if !partial.is_empty()
            && (PREFIX.starts_with(partial)
                || (partial.starts_with(PREFIX) && !partial.contains("]]")))
        {
            partial.len()
        } else {
            usize::from(line.ends_with('['))
        };
        let ready = &pending[..pending.len() - hold];
        self.shown += ready.len();
        if ready.is_empty() {
            return None;
        }
        if !self.revisit && !ready.contains(PREFIX) {
            output.push_str(ready);
            return None;
        }
        let source = &self.raw[..self.shown];
        let last = source.rsplit('\n').next().unwrap_or_default().trim_end();
        self.revisit = last.ends_with("]]") && last.contains(PREFIX);
        output.clear();
        Some(source)
    }
}
