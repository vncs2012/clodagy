//! Structured decisions recorded after a step finishes.

use super::MAX_TEXT;
use serde::{Deserialize, Serialize};

pub(super) const INSTRUCTION: &str = r#"

Parecer obrigatório
Após relatar o resultado, encerre com um único objeto JSON na última linha, sem crases ou texto adicional.
{"approved":true,"evidence":"evidência observada"}
Use false se as evidências demonstrarem reprovação. A evidência deve ter de 1 a 4000 caracteres e indicar o que foi efetivamente verificado. Se não houver evidência suficiente para decidir, descreva a lacuna e omita o objeto JSON."#;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub approved: bool,
    pub evidence: String,
    pub manual: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentVerdict {
    approved: bool,
    evidence: String,
}

pub fn parse(answer: &str) -> Option<Verdict> {
    let mut lines = answer
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let final_line = lines.next_back()?;
    if !final_line.starts_with('{') {
        return None;
    }
    let verdict: AgentVerdict = serde_json::from_str(final_line).ok()?;
    if lines.any(|line| {
        line.starts_with('{')
            && serde_json::from_str::<serde_json::Value>(line)
                .is_ok_and(|value| value.get("approved").is_some())
    }) {
        return None;
    }
    record(verdict.approved, &verdict.evidence, false).ok()
}

pub fn manual(approved: bool, evidence: &str) -> Result<Verdict, String> {
    record(approved, evidence, true)
}

fn record(approved: bool, evidence: &str, manual: bool) -> Result<Verdict, String> {
    let evidence = evidence.trim();
    if evidence.is_empty() || evidence.chars().count() > MAX_TEXT {
        return Err(format!(
            "Registre uma evidência de 1 a {MAX_TEXT} caracteres."
        ));
    }
    Ok(Verdict {
        approved,
        evidence: evidence.to_owned(),
        manual,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_single_final_object_with_trimmed_evidence() {
        let text =
            "Relatório\r\n  {\"approved\":false,\"evidence\":\" falhou na suíte A \"}\r\n\r\n";
        assert_eq!(
            parse(text),
            Some(Verdict {
                approved: false,
                evidence: "falhou na suíte A".into(),
                manual: false,
            })
        );
        assert!(
            parse(r#"{"evidence":"suíte A passou","approved":true}"#)
                .unwrap()
                .approved
        );
    }

    #[test]
    fn ambiguous_or_malformed_reports_require_a_manual_verdict() {
        for text in [
            "",
            "Aprovado!",
            r#"{"approved":true}"#,
            r#"{"approved":"true","evidence":"passou"}"#,
            r#"{"approved":true,"evidence":" "}"#,
            r#"{"approved":true,"evidence":[]}"#,
            r#"[true,"passou"]"#,
            r#"{"approved":false,"approved":true,"evidence":"passou"}"#,
            r#"{"approved":true,"evidence":"passou","manual":true}"#,
            "```json\n{\"approved\":true,\"evidence\":\"passou\"}\n```",
            "{\"approved\":true,\"evidence\":\"passou\"}\nTexto posterior",
            "{\"approved\":true,\"evidence\":\"passou\"}\n{\"approved\":false,\"evidence\":\"falhou\"}",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
        let oversized = serde_json::json!({"approved":true,"evidence":"á".repeat(MAX_TEXT + 1)});
        assert_eq!(parse(&oversized.to_string()), None);
    }

    #[test]
    fn manual_decisions_require_evidence() {
        assert!(manual(true, " \n ").is_err());
        assert!(manual(false, &"á".repeat(MAX_TEXT + 1)).is_err());
        assert_eq!(
            manual(false, "  Teste do cenário A falhou.\n"),
            Ok(Verdict {
                approved: false,
                evidence: "Teste do cenário A falhou.".into(),
                manual: true,
            })
        );
    }
}
