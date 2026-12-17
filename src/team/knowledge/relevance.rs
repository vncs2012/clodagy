//! Lightweight relevance over text already available to the reviewer.
use std::collections::BTreeMap;

const MAX_CHARS: usize = 4_096;
const MAX_TERM: usize = 64;
const MAX_REASONS: usize = 3;

#[derive(Default)]
pub(crate) struct Terms(BTreeMap<String, String>);

impl Terms {
    pub(crate) fn add(&mut self, text: &str) {
        let mut term = String::new();
        let mut original = String::new();
        let mut flush = |term: &mut String, original: &mut String| {
            if term.len() >= 3
                && term.len() <= MAX_TERM
                && term.chars().any(char::is_alphabetic)
                && !noise(term)
            {
                self.0
                    .entry(std::mem::take(term))
                    .or_insert_with(|| std::mem::take(original));
            }
            term.clear();
            original.clear();
        };
        for ch in text.chars().take(MAX_CHARS) {
            if matches!(ch, '\u{0300}'..='\u{036f}') {
                if !term.is_empty() {
                    original.push(ch);
                }
                continue;
            }
            if ch.is_alphanumeric() {
                term.extend(ch.to_lowercase().map(fold_accent));
                original.push(ch);
            } else {
                flush(&mut term, &mut original);
            }
        }
        flush(&mut term, &mut original);
    }
}

pub(crate) struct Search(BTreeMap<String, (u32, String)>);

pub(crate) struct Match {
    pub(crate) score: u32,
    pub(crate) terms: Vec<String>,
}

impl Search {
    pub(crate) fn new(goal: &str, instruction: &str, role: &str) -> Self {
        let mut query = BTreeMap::new();
        for (text, weight) in [(goal, 5), (instruction, 3), (role, 1)] {
            let mut terms = Terms::default();
            terms.add(text);
            for (key, term) in terms.0 {
                query.entry(key).or_insert((weight, term));
            }
        }
        Self(query)
    }

    pub(crate) fn has_context(&self) -> bool {
        self.0.values().any(|(weight, _)| *weight > 1)
    }

    pub(crate) fn compare(&self, candidate: &Terms) -> Option<Match> {
        let mut matched: Vec<_> = self
            .0
            .iter()
            .filter(|(key, _)| candidate.0.contains_key(*key))
            .map(|(_, value)| value)
            .collect();
        if !matched.iter().any(|(weight, _)| *weight > 1) {
            return None;
        }
        matched.sort_by_key(|(weight, _)| std::cmp::Reverse(*weight));
        Some(Match {
            score: matched.iter().map(|(weight, _)| weight).sum(),
            terms: matched
                .into_iter()
                .filter(|(weight, _)| *weight > 1)
                .take(MAX_REASONS)
                .map(|(_, word)| word.clone())
                .collect(),
        })
    }
}

fn fold_accent(ch: char) -> char {
    match ch {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        _ => ch,
    }
}

fn noise(term: &str) -> bool {
    matches!(
        term,
        "ainda"
            | "algum"
            | "and"
            | "apos"
            | "aqui"
            | "arquivo"
            | "assim"
            | "com"
            | "como"
            | "conferir"
            | "corrigir"
            | "criar"
            | "das"
            | "dela"
            | "dele"
            | "desse"
            | "deste"
            | "dos"
            | "durante"
            | "ela"
            | "ele"
            | "essa"
            | "esse"
            | "esta"
            | "este"
            | "etapa"
            | "fazer"
            | "feito"
            | "for"
            | "from"
            | "ideia"
            | "implementar"
            | "isso"
            | "isto"
            | "mais"
            | "markdown"
            | "mesma"
            | "mesmo"
            | "nao"
            | "nas"
            | "nos"
            | "nova"
            | "novo"
            | "onde"
            | "our"
            | "outra"
            | "outro"
            | "para"
            | "pela"
            | "pelo"
            | "por"
            | "porque"
            | "projeto"
            | "qual"
            | "quando"
            | "que"
            | "refazer"
            | "review"
            | "revisar"
            | "sem"
            | "ser"
            | "seu"
            | "sobre"
            | "sua"
            | "tar"
            | "tarefa"
            | "ter"
            | "that"
            | "the"
            | "them"
            | "this"
            | "todo"
            | "todos"
            | "uma"
            | "usar"
            | "validar"
            | "verificar"
            | "voce"
            | "with"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(text: &str) -> Terms {
        let mut terms = Terms::default();
        terms.add(text);
        terms
    }

    #[test]
    fn folds_case_and_accents_in_compound_names_and_keeps_original_reason() {
        let query = Search::new("Ação de inscrição!", "", "QA");
        let m = query
            .compare(&terms("rotinas · ACA\u{0303}O-importar-inscricao.md"))
            .unwrap();
        assert_eq!(m.terms, ["Ação", "inscrição"]);
        assert!(query.compare(&terms("reação de subinscrição")).is_none());
    }

    #[test]
    fn ignores_noise_repetition_and_role_only_matches() {
        let query = Search::new(
            "Revisar e testar boleto #123",
            "Conferir o cálculo",
            "Fiscal",
        );
        let goal = query.compare(&terms("boleto BOLETO boleto")).unwrap();
        let instruction = query.compare(&terms("calculo")).unwrap();
        let boosted = query.compare(&terms("boleto fiscal")).unwrap();
        assert!(boosted.score > goal.score && goal.score > instruction.score);
        assert_eq!(goal.terms, ["boleto"]);
        assert!(query.compare(&terms("Fiscal para revisar #123")).is_none());
        assert!(!Search::new("Conferir a tarefa 123", "Validar", "Fiscal").has_context());
    }
}
