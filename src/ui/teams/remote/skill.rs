//! Only the documented labels leave the desktop. The file revision stays in the approval scope.
use crate::{
    team::{Template, skill::workflow},
    ui::teams::Launch,
};
use serde_json::{Value, json};
use std::path::Path;

const NAME: &str = "seu-bugnaldo";
const LABEL_BYTES: usize = 160;

fn entry(team: &Template) -> Result<Option<&Path>, ()> {
    let Some(entry) = team
        .steps
        .iter()
        .find_map(|step| step.skill_entry.as_deref())
    else {
        // Manual imports can store the original document as the instruction.
        // Keep both plan review and individual releases on the desktop.
        return if team.skill_path.is_some() {
            Err(())
        } else {
            Ok(None)
        };
    };
    if team.steps.len() != 1 || team.skill_path.as_deref().is_some_and(|path| path != entry) {
        return Err(());
    }
    Ok(Some(entry))
}

pub(super) fn inspect(launch: &Launch) -> Result<Option<(Value, [u64; 2])>, ()> {
    let Some(entry) = entry(&launch.team)? else {
        return Ok(None);
    };
    if !launch.machines.is_empty() || !launch.file_sync.stages.is_empty() {
        return Err(());
    }
    review(entry).map(Some)
}

fn review(entry: &Path) -> Result<(Value, [u64; 2]), ()> {
    let (routes, fingerprint) = workflow::review(entry, NAME)?;
    if routes.is_empty() {
        return Err(());
    }
    let routes: Vec<_> = routes
        .iter()
        .enumerate()
        .map(|(i, route)| {
            let stages: Vec<_> = route
                .stages
                .iter()
                .enumerate()
                .map(|(j, stage)| label(&stage.title, "Etapa", j))
                .collect();
            json!({"title": label(&route.title, "Modo", i), "stages": stages})
        })
        .collect();
    Ok((json!({"name": NAME, "routes": routes}), fingerprint))
}

fn label(title: &str, fallback: &str, index: usize) -> String {
    // A Markdown label can itself contain a path, command or account identifier.
    // Restrict the projection to short labels with ordinary words and punctuation.
    let syntax =
        |c: char| c.is_alphanumeric() || matches!(c, ' ' | ',' | '(' | ')' | '·' | '–' | '—' | '?');
    if title.is_empty() || title.len() > LABEL_BYTES || !title.chars().all(syntax) {
        return format!("{fallback} {}", index + 1);
    }
    title.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::Step;
    use std::{
        fs,
        os::unix::fs::symlink,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    const SKILL: &str = concat!(
        "---\nname: seu-bugnaldo\n---\n\n",
        "| Pedido | Consultar antes de executar | Encerrar quando |\n",
        "| --- | --- | --- |\n",
        "| Implementar | [Guia](references/privado.md#fluxo) | Evidência interna |\n",
    );
    const GUIDE: &str = concat!(
        "## Fluxo\n\n",
        "1. [Preparar](outro.md) com o perfil reservado.\n",
        "2. [Validar](qa.md) com `scripts/executar.sh`.\n",
        "3. ~/private/conta\n",
        "4. `comandoPrivado`\n",
    );

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "clodagy-mobile-skill-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            let fixture = Self(root);
            fixture.write("SKILL.md", SKILL);
            fixture.write("references/privado.md", GUIDE);
            fixture
        }

        fn write(&self, path: &str, text: &str) -> PathBuf {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn manual_imports_and_mixed_skills_require_desktop_review() {
        assert_eq!(entry(&Template::default()), Ok(None));
        let mut team = Template {
            skill_path: Some("/private/SKILL.md".into()),
            steps: vec![Step::default()],
            ..Default::default()
        };
        assert_eq!(entry(&team), Err(()));
        team.steps[0].skill_entry = Some("/private/other/SKILL.md".into());
        assert_eq!(entry(&team), Err(()));
        team.steps[0].skill_entry.clone_from(&team.skill_path);
        assert_eq!(entry(&team), Ok(team.skill_path.as_deref()));
        team.steps.push(Step::default());
        assert_eq!(entry(&team), Err(()));
    }

    #[test]
    fn projection_contains_only_the_skill_name_and_safe_workflow_labels() {
        let fixture = Fixture::new();
        // A native preview does not have to read even malformed local profiles.
        fixture.write("assets/codex-agents/reservado.toml", "private = [");
        let (preview, _) = review(&fixture.0.join("SKILL.md")).unwrap();
        assert_eq!(
            preview,
            json!({"name": "seu-bugnaldo", "routes": [{
                "title": "Implementar", "stages": ["Preparar", "Validar", "Etapa 3", "Etapa 4"],
            }]})
        );
    }

    #[test]
    fn version_changes_with_entry_or_reference_content_outside_the_preview() {
        let fixture = Fixture::new();
        let path = fixture.0.join("SKILL.md");
        let first = review(&path).unwrap();
        assert_eq!(first, review(&path).unwrap());
        fixture.write("SKILL.md", &format!("{SKILL}\nTexto do orquestrador."));
        let second = review(&path).unwrap();
        assert_eq!(first.0, second.0);
        assert_ne!(first.1, second.1);
        fixture.write(
            "references/privado.md",
            &GUIDE.replace("reservado", "específico"),
        );
        let third = review(&path).unwrap();
        assert_eq!(second.0, third.0);
        assert_ne!(second.1, third.1);
    }

    #[test]
    fn missing_oversized_or_linked_documents_require_desktop_review() {
        let fixture = Fixture::new();
        let path = fixture.0.join("SKILL.md");
        let guide = fixture.0.join("references/privado.md");
        fs::remove_file(&guide).unwrap();
        assert!(review(&path).is_err());
        let other = fixture.write("outro.md", GUIDE);
        symlink(other, guide).unwrap();
        assert!(review(&path).is_err());
        fs::remove_file(&path).unwrap();
        assert!(review(&path).is_err());
        fixture.write("SKILL.md", &"x".repeat(512 * 1024 + 1));
        assert!(review(&path).is_err());
    }
}
