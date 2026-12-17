//! Keep excerpts of explicit choices from visible conversation messages.
use super::{Message, contains_possible_credential};
use pulldown_cmark::{Event, Parser, Tag};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub(super) const KEEP: usize = 16;
const EXCERPT_BYTES: usize = 480;
const LABELS: &[&str] = &[
    "decisão",
    "decisao",
    "decisões",
    "decisoes",
    "decisão tomada",
    "decisões tomadas",
    "decision",
    "decisions",
    "decisions made",
];
const CHOICES: &[&str] = &[
    "decidimos ",
    "decidi ",
    "ficou decidido ",
    "ficou definido ",
    "combinamos ",
    "optamos por ",
    "vamos de ",
    "vamos manter ",
    "vamos usar ",
    "we decided ",
    "i decided ",
    "we agreed ",
    "we'll keep ",
    "we'll use ",
];
const USER_CHOICES: &[&str] = &[
    "use ",
    "mantenha ",
    "prefiro ",
    "não altere ",
    "keep ",
    "stick with ",
    "don't change ",
];
const TENTATIVE: &[&str] = &[
    "proposta",
    "sugestão",
    "talvez",
    "pendente",
    "a definir",
    "considerar",
    "proposal",
    "suggestion",
    "maybe",
    "pending",
    "to be decided",
    "consider ",
];

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Decision {
    pub message: usize,
    pub author: String,
    pub text: String,
}

pub(super) fn extract(index: usize, message: &Message) -> VecDeque<Decision> {
    let mut found = VecDeque::new();
    if message.handoff {
        return found;
    }
    let mut ignored = Parser::new(&message.text)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(event, Event::Start(Tag::CodeBlock(_) | Tag::BlockQuote(_))).then_some(range)
        })
        .peekable();
    let mut offset = 0;
    let mut section = false;
    for raw in message.text.split_inclusive('\n') {
        let start = offset;
        offset += raw.len();
        while ignored.peek().is_some_and(|range| range.end <= start) {
            ignored.next();
        }
        if ignored.peek().is_some_and(|range| range.start < offset) {
            continue;
        }
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let item = list_item(line);
        let heading = line.starts_with('#');
        let text = item.unwrap_or(line.trim_start_matches('#').trim_start());
        let lower = plain(text).to_lowercase();
        if LABELS.contains(&lower.as_str()) || LABELS.contains(&lower.trim_end_matches(':')) {
            section = true;
            continue;
        }
        let labeled = lower
            .split_once(':')
            .and_then(|(label, body)| LABELS.contains(&plain(label)).then_some(plain(body)));
        let in_section = section && !heading;
        section = in_section && item.is_some();
        let statement = labeled.unwrap_or(&lower);
        let explicit_choice = CHOICES.iter().any(|cue| lower.starts_with(cue))
            || (message.author == "Você" && USER_CHOICES.iter().any(|cue| lower.starts_with(cue)));
        if !(labeled.is_some() || in_section || explicit_choice)
            || statement.is_empty()
            || statement.trim_end_matches(['*', '_', '`']).ends_with('?')
            || TENTATIVE.iter().any(|cue| statement.starts_with(cue))
            || contains_possible_credential(text)
        {
            continue;
        }
        if found.len() == KEEP {
            found.pop_front();
        }
        found.push_back(Decision {
            message: index,
            author: clip(&message.author, 120),
            text: clip(text, EXCERPT_BYTES),
        });
    }
    found
}

fn list_item(line: &str) -> Option<&str> {
    let (mark, item) = line.split_once(' ')?;
    (matches!(mark, "-" | "*" | "+")
        || mark.strip_suffix(['.', ')']).is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        }))
    .then(|| item.trim_start())
}

fn plain(text: &str) -> &str {
    text.trim().trim_matches(['*', '_', '`']).trim()
}

fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let end = text.floor_char_boundary(max - '…'.len_utf8());
    format!("{}…", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_explicit_choices_and_ignores_code_quotes_questions_and_credentials() {
        let mut history = super::super::History::default();
        history.append(
            "Você".into(),
            concat!(
                "**Decisão:** manter SQLite no desktop.\n\n",
                "## Decisões tomadas\n\n",
                "- Usar WAL na base da tarefa.\n",
                "- Proposta: migrar para PostgreSQL.\n",
                "- Usar um banco por projeto?\n",
                "- Token: teste-super-secreto.\n\n",
                "## Exemplo\n\n",
                "```text\nDecisão: exemplo de código.\n```\n\n",
                "> Decisão: trecho de outra pessoa.\n\n",
                "Mantenha o esquema atual durante a migração.\n",
            )
            .into(),
        );
        let excerpts: Vec<_> = history
            .decision_excerpts()
            .map(|choice| choice.text)
            .collect();
        assert_eq!(
            excerpts,
            [
                "**Decisão:** manter SQLite no desktop.",
                "Usar WAL na base da tarefa.",
                "Mantenha o esquema atual durante a migração.",
            ]
        );
    }

    #[test]
    fn archive_keeps_bounded_utf8_excerpts_and_ignores_transfer_notes() {
        let mut history = super::super::History::default();
        for i in 0..20 {
            history.append(
                "Codex".into(),
                format!("Decisão: item {i} {}", "é".repeat(500)),
            );
        }
        history.record_transfer(
            "Aprovado".into(),
            "Decisão: nota de transferência.".into(),
            None,
        );
        for _ in 0..160 {
            history.append("Codex".into(), "Andamento".into());
        }
        assert_eq!(history.discarded, 21);
        let excerpts: Vec<_> = history.decision_excerpts().collect();
        assert_eq!(excerpts.len(), KEEP);
        assert_eq!(excerpts.first().unwrap().message, 4);
        assert_eq!(excerpts.last().unwrap().message, 19);
        assert!(excerpts.iter().all(|decision| {
            decision.text.len() <= EXCERPT_BYTES && decision.text.ends_with('…')
        }));
    }
}
