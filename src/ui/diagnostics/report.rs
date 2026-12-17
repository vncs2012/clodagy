//! Keep copied diagnostics restricted to application labels and counters.
use super::{Availability, sessions};
use crate::{agents::Catalog, chat::Adapter};
use std::fmt::Write;

pub(super) fn build(
    catalog: &Catalog,
    rows: &[sessions::Record<'_>],
    scanning: bool,
    tmux_available: bool,
) -> String {
    let mut report = format!(
        "Diagnóstico do Clodagy\nVersão do aplicativo: {}\n",
        env!("CARGO_PKG_VERSION")
    );
    let cli_scan = match (catalog.agents.is_empty(), scanning) {
        (true, _) => "Aguardando a primeira verificação",
        (false, true) => "Verificação em andamento. Exibindo o resultado anterior",
        (false, false) => "Verificação concluída",
    };
    let _ = writeln!(report, "\nCLIs e perfis\nVerificação: {cli_scan}");
    for category in Availability::ALL {
        let count = catalog
            .agents
            .iter()
            .filter(|agent| Availability::of(agent) == category)
            .count();
        let _ = writeln!(report, "{}: {count}", category.label());
    }
    let chat = catalog
        .agents
        .iter()
        .filter(|agent| Adapter::for_agent(agent).is_some())
        .count();
    let _ = writeln!(report, "Com suporte ao chat: {chat}");

    let tmux = if catalog.agents.is_empty() || scanning {
        "Verificação em andamento"
    } else if tmux_available {
        "Disponível"
    } else {
        "Indisponível"
    };
    let _ = writeln!(report, "\nSessões\ntmux: {tmux}");
    for state in sessions::State::ALL {
        let count = rows.iter().filter(|row| row.state == state).count();
        let _ = writeln!(report, "{}: {count}", state.label());
    }
    let persistent = rows
        .iter()
        .filter(|row| matches!(row.kind, sessions::Kind::Persistent))
        .count();
    let _ = writeln!(report, "Terminais persistentes registrados: {persistent}");
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Agent;

    #[test]
    fn report_only_exports_static_labels_and_counts() {
        let catalog = Catalog {
            path: "/home/pessoa@teste.invalid/bin".into(),
            agents: vec![Agent {
                id: "cadastro-secreto".into(),
                family: "nome-secreto".into(),
                name: "nome-secreto".into(),
                profile: Some("perfil-secreto".into()),
                config_home: None,
                exe: Some("/home/pessoa@teste.invalid/bin/cli-secreta".into()),
                args: vec!["token-secreto".into()],
                version: Some("9.0.0 versao-secreta".into()),
                diagnostic: "erro-secreto".into(),
                ready: true,
                structured: false,
                target: None,
                resume: None,
                claude_subagent_text: false,
                claude_streaming_text: false,
            }],
        };
        let row = sessions::Record {
            project: 0,
            task: 123456,
            run: 987654,
            name: "tarefa-secreta",
            profile: "perfil-secreto",
            kind: sessions::Kind::Persistent,
            state: sessions::State::Interrupted,
            detail: "detalhe-secreto",
            native_saved: true,
            exit_code: Some(41),
        };
        let report = build(&catalog, &[row], false, true);
        assert!(report.contains("Disponíveis: 1"));
        assert!(report.contains("Interrompidas: 1"));
        assert!(report.contains("Terminais persistentes registrados: 1"));
        for private in ["secret", "pessoa", "9.0.0", "123456", "987654", "/home/"] {
            assert!(!report.contains(private));
        }
    }
}
