//! In GitLab a project can track work for several code repositories. Resolve
//! only routes explicitly configured by the local user, never from issue text.
use super::{Project, Provider};
use serde::Deserialize;
use std::{collections::BTreeMap, env, path::PathBuf};

#[derive(Deserialize)]
struct Config {
    projetos: BTreeMap<String, Profile>,
}

#[derive(Deserialize)]
struct Profile {
    gitlab_host: Option<String>,
    board: Option<String>,
    repositorio: Option<String>,
    etiqueta_projeto: Option<String>,
}

fn config_path() -> Option<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from);
    let expand = |p: PathBuf| {
        if let Ok(suffix) = p.strip_prefix("~") {
            return Some(home.as_ref()?.join(suffix));
        }
        p.is_absolute().then_some(p)
    };
    if let Some(path) = env::var_os("GRT_CONFIG").filter(|v| !v.is_empty()) {
        return expand(path.into());
    }
    let base = env::var_os("XDG_CONFIG_HOME")
        .and_then(|v| expand(v.into()))
        .or_else(|| Some(home.as_ref()?.join(".config")))?;
    let current = base.join("seu-bugnaldo/local.json");
    let legacy = base.join("gitlab-resolver-tasks/local.json");
    Some(if !current.exists() && legacy.exists() {
        legacy
    } else {
        current
    })
}

pub(super) fn target(board: &Project, labels: &[String]) -> Result<Option<Project>, String> {
    if board.provider != Provider::GitLab {
        return Ok(None);
    }
    let Some(path) = config_path().and_then(|p| p.canonicalize().ok()) else {
        return Ok(None);
    };
    let config = crate::team::knowledge::read(&path, 512 * 1024)
        .ok()
        .and_then(|raw| serde_json::from_str::<Config>(&raw).ok());
    match config {
        Some(config) => resolve(board, labels, &config),
        None => Ok(None),
    }
}

fn resolve(board: &Project, labels: &[String], config: &Config) -> Result<Option<Project>, String> {
    let routes = config
        .projetos
        .values()
        .filter(|p| {
            p.gitlab_host
                .as_deref()
                .is_some_and(|host| host.eq_ignore_ascii_case(board.host()))
                && p.board.as_deref() == Some(board.path())
        })
        .collect::<Vec<_>>();
    if !routes
        .iter()
        .any(|p| p.repositorio.as_deref().is_some_and(|r| r != board.path()))
    {
        return Ok(None);
    }
    let mut selected: Option<&Profile> = None;
    for label in labels.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        let mut matches = routes.iter().filter(|p| {
            p.etiqueta_projeto
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(label))
        });
        let Some(route) = matches.next() else {
            if label.to_ascii_lowercase().starts_with("projeto::") {
                return Err("Etiqueta de projeto desconhecida no quadro compartilhado. Confira o perfil do Seu-Bugnaldo.".into());
            }
            continue;
        };
        if matches.next().is_some()
            || selected.is_some_and(|prior| prior.etiqueta_projeto != route.etiqueta_projeto)
        {
            return Err("A issue aponta para mais de um projeto. Confira as etiquetas e os perfis do Seu-Bugnaldo.".into());
        }
        selected = Some(*route);
    }
    let profile=selected.ok_or("Quadro compartilhado sem etiqueta de projeto identificada. Confira a issue e a etiqueta_projeto do Seu-Bugnaldo.")?;
    let repo = profile.repositorio.as_deref().unwrap_or_default();
    let target = Project::from_path(board.url.clone(), &format!("/{repo}"), Provider::GitLab)
        .ok_or("Repositório de código inválido no perfil do Seu-Bugnaldo.")?;
    Ok(Some(target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::issues::{Link, Source, remote_matches_project};
    use serde_json::json;

    fn config() -> Config {
        serde_json::from_value(json!({"projetos":{
            "a":{"gitlab_host":"gitlab.example","board":"shared/board","repositorio":"group/alpha","etiqueta_projeto":"PROJETO::ALPHA-1"},
            "b":{"gitlab_host":"gitlab.example","board":"shared/board","repositorio":"group/beta","etiqueta_projeto":"PROJETO::BETA-2"}
        }})).unwrap()
    }

    #[test]
    fn shared_board_uses_explicit_label_and_same_host_code_origin() {
        for route in ["issues", "work_items"] {
            let board = Link::parse(
                &format!("https://gitlab.example/shared/board/-/{route}/123"),
                None,
            )
            .unwrap()
            .project;
            let labels = vec!["ALPHA::BETA".into(), "Projeto::Alpha-1".into()];
            let target = resolve(&board, &labels, &config()).unwrap().unwrap();
            assert!(remote_matches_project(
                "ssh://git@gitlab.example:322/group/alpha.git",
                &target
            ));
            assert!(!remote_matches_project(
                "git@gitlab.example:group/beta.git",
                &target
            ));
            assert!(!remote_matches_project(
                "git@other.example:group/alpha.git",
                &target
            ));
            assert!(!remote_matches_project(
                "git@gitlab.example:shared/board.git",
                &target
            ));
        }
    }

    #[test]
    fn unknown_ambiguous_or_absent_project_label_does_not_authorize_a_checkout() {
        let board = Link::parse("https://gitlab.example/shared/board/-/issues/123", None)
            .unwrap()
            .project;
        for labels in [
            vec![],
            vec!["ALPHA::BETA".into()],
            vec!["PROJETO::ALPHA-10".into()],
            vec!["PROJETO::ALPHA-1".into(), "PROJETO::BETA-2".into()],
            vec!["PROJETO::ALPHA-1".into(), "PROJETO::UNKNOWN".into()],
        ] {
            assert!(resolve(&board, &labels, &config()).is_err());
        }
        let mut duplicate = config();
        duplicate.projetos.get_mut("b").unwrap().etiqueta_projeto = Some("PROJETO::ALPHA-1".into());
        assert!(resolve(&board, &["PROJETO::ALPHA-1".into()], &duplicate).is_err());
        for url in [
            "https://other.example/shared/board/-/issues/1",
            "https://gitlab.example/another/board/-/issues/1",
        ] {
            let foreign = Link::parse(url, None).unwrap().project;
            assert!(
                resolve(&foreign, &["PROJETO::ALPHA-1".into()], &config())
                    .unwrap()
                    .is_none()
            );
        }
    }

    // Optional read-only diagnostic. No API, checkout creation, or agent launch.
    #[test]
    #[ignore = "requires a local checkout and exported issue sources"]
    fn verify_local_board_sources() {
        let dir = PathBuf::from(env::var_os("CLODAGY_TEST_CHECKOUT").unwrap());
        let sources: Vec<Source> = serde_json::from_slice(
            &std::fs::read(env::var_os("CLODAGY_TEST_SOURCES").unwrap()).unwrap(),
        )
        .unwrap();
        assert!(!sources.is_empty());
        for s in &sources {
            s.verify_repository(&dir).unwrap();
        }
        println!("{} origens conferidas", sources.len());
    }
}
