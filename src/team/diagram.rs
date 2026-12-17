//! Structural edits for the team editor. A draft may still have empty fields.
use super::Template;

pub(crate) fn check_connection(team: &Template, from: usize, to: usize) -> Result<(), String> {
    connection_order(team, from, to).map(|_| ())
}

// Validate a pending gesture without copying instructions or changing the draft.
fn connection_order(team: &Template, from: usize, to: usize) -> Result<Option<Vec<usize>>, String> {
    check_endpoints(team, from, to)?;
    if team.steps[to].after.contains(&from) {
        return Err("Essa ligação já existe.".into());
    }

    let mut already_ordered = from < to;
    for (index, step) in team.steps.iter().enumerate() {
        for (position, dependency) in step.after.iter().enumerate() {
            if *dependency >= team.steps.len() || step.after[..position].contains(dependency) {
                return Err(format!("Revise as dependências da etapa {}.", index + 1));
            }
            already_ordered &= *dependency < index;
        }
    }
    if already_ordered {
        Ok(None)
    } else {
        sorted_order(team, from, to).map(Some)
    }
}

pub(crate) fn connect(team: &mut Template, from: usize, to: usize) -> Result<usize, String> {
    let order = connection_order(team, from, to)?;
    normalize_positions(team);
    team.steps[to].after.push(from);
    let Some(order) = order else {
        return Ok(to);
    };
    let mut new_index = vec![0; order.len()];
    for (index, &old_index) in order.iter().enumerate() {
        new_index[old_index] = index;
    }
    let mut steps = std::mem::take(&mut team.steps);
    team.steps = order
        .iter()
        .map(|&old_index| {
            let mut step = std::mem::take(&mut steps[old_index]);
            for dependency in &mut step.after {
                *dependency = new_index[*dependency];
            }
            step
        })
        .collect();
    if !team.diagram.is_empty() {
        team.diagram = order.iter().map(|&index| team.diagram[index]).collect();
    }
    Ok(new_index[to])
}

pub(crate) fn disconnect(team: &mut Template, from: usize, to: usize) -> Result<(), String> {
    check_endpoints(team, from, to)?;
    let after = &mut team.steps[to].after;
    let Some(position) = after.iter().position(|&dependency| dependency == from) else {
        return Err("Essa ligação não existe.".into());
    };
    after.remove(position);
    normalize_positions(team);
    Ok(())
}

pub(crate) fn remove(team: &mut Template, index: usize) -> Result<usize, String> {
    if index >= team.steps.len() {
        return Err("Selecione uma etapa válida.".into());
    }
    if team.steps.len() == 1 {
        return Err("A equipe precisa de ao menos uma etapa.".into());
    }
    if team.steps.iter().any(|step| step.after.contains(&index)) {
        return Err("Desconecte as etapas que dependem desta antes de removê-la.".into());
    }

    normalize_positions(team);
    team.steps.remove(index);
    if !team.diagram.is_empty() {
        team.diagram.remove(index);
    }
    for step in &mut team.steps {
        for dependency in &mut step.after {
            if *dependency > index {
                *dependency -= 1;
            }
        }
    }
    Ok(index.min(team.steps.len() - 1))
}

fn check_endpoints(team: &Template, from: usize, to: usize) -> Result<(), String> {
    if from >= team.steps.len() || to >= team.steps.len() {
        return Err("Selecione duas etapas válidas.".into());
    }
    if from == to {
        return Err("Uma etapa não pode depender de si mesma.".into());
    }
    Ok(())
}

fn normalize_positions(team: &mut Template) {
    team.diagram.truncate(team.steps.len());
    if team.diagram.len() < team.steps.len() {
        team.diagram.clear();
    }
}

fn sorted_order(team: &Template, from: usize, to: usize) -> Result<Vec<usize>, String> {
    let mut order = Vec::with_capacity(team.steps.len());
    let mut placed = vec![false; team.steps.len()];
    // The editor has at most eight steps. Pick the first eligible step in the old order.
    for _ in &team.steps {
        let next = team.steps.iter().enumerate().position(|(index, step)| {
            !placed[index]
                && (index != to || placed[from])
                && step.after.iter().all(|&dependency| placed[dependency])
        });
        let Some(next) = next else {
            return Err("Essa ligação criaria um ciclo.".into());
        };
        order.push(next);
        placed[next] = true;
    }
    Ok(order)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chat::models::Model,
        team::{Run, State, Step},
        workspace::Workspace,
    };

    fn template() -> Template {
        Template {
            name: "Entrega".into(),
            pipeline_goal: "Entregar {{artefato}}".into(),
            constraints: "Siga o plano.".into(),
            criteria: "Registre a entrega.".into(),
            skill_path: Some("/tmp/entrega/SKILL.md".into()),
            diagram: vec![[100, 500], [200, 400], [300, 300], [400, 200], [500, 100]],
            steps: [vec![], vec![0], vec![], vec![1, 2], vec![]]
                .into_iter()
                .enumerate()
                .map(|(index, after)| Step {
                    role: format!("Etapa {}", index + 1),
                    instruction: format!("Faça a parte {}", index + 1),
                    agent: "codex".into(),
                    after,
                    ..Step::default()
                })
                .collect(),
        }
    }

    #[test]
    fn previews_use_the_same_rules_as_dropping_a_connection() {
        let original = template();
        for from in 0..=original.steps.len() {
            for to in 0..=original.steps.len() {
                let expected = check_connection(&original, from, to);
                let mut draft = original.clone();
                assert_eq!(expected, connect(&mut draft, from, to).map(|_| ()));
                if expected.is_err() {
                    assert!(draft == original);
                }
            }
        }
    }

    #[test]
    fn reorders_stably_and_remaps_steps_positions_and_dependencies() {
        let mut team = template();
        team.steps[0].requires_approval = true;
        team.steps[0].requires_verdict = true;
        team.steps[0].omit_dependency_results = true;
        team.steps[0].effort = Some("high".into());
        team.steps[0].model = Some(Model {
            efforts: vec!["high".into()],
            default_effort: Some("high".into()),
            current: true,
            family_name: Some("Família".into()),
            variant: Some(("modelo".into(), "variante".into())),
            id: "modelo".into(),
            name: "Modelo".into(),
        });
        let mut expected = team.clone();
        expected.steps = [2, 0, 1, 3, 4]
            .map(|index| team.steps[index].clone())
            .into();
        expected.diagram = [2, 0, 1, 3, 4].map(|index| team.diagram[index]).into();
        expected.steps[1].after = vec![0];
        expected.steps[2].after = vec![1];
        expected.steps[3].after = vec![2, 0];

        assert_eq!(connect(&mut team, 2, 0), Ok(1));
        assert!(team == expected);
        assert!(team.validate().is_ok());
    }

    #[test]
    fn accepts_multiple_edges_and_drives_the_saved_run_in_order() {
        let mut team = template();
        assert_eq!(connect(&mut team, 2, 0), Ok(1));
        assert_eq!(connect(&mut team, 1, 3), Ok(3));
        assert_eq!(team.steps[3].after, [2, 0, 1]);
        assert_eq!(connect(&mut team, 3, 4), Ok(4));

        let saved = serde_json::to_vec(&team).unwrap();
        let reopened: Template = serde_json::from_slice(&saved).unwrap();
        assert!(reopened == team);

        let mut run = Run::new(1, &reopened, "Entregar", true).unwrap();
        for index in 0..run.steps.len() {
            assert_eq!(run.ready(), [index]);
            run.steps[index].state = State::Done;
        }
        assert!(run.ready().is_empty());
    }

    #[test]
    fn reopens_the_edited_team_from_a_saved_workspace() {
        let mut team = template();
        assert_eq!(connect(&mut team, 2, 0), Ok(1));
        assert_eq!(disconnect(&mut team, 0, 3), Ok(()));
        assert_eq!(remove(&mut team, 4), Ok(3));
        let workspace = Workspace {
            teams: vec![team.clone()],
            ..Workspace::default()
        };
        let path = std::env::temp_dir().join(format!(
            "clodagy-diagrama-{}.json",
            crate::chat::memory::new_key().unwrap()
        ));
        std::fs::write(&path, serde_json::to_vec(&workspace).unwrap()).unwrap();
        let saved = std::fs::read(&path);
        std::fs::remove_file(&path).unwrap();
        let reopened: Workspace = serde_json::from_slice(&saved.unwrap()).unwrap();
        assert!(reopened.teams == [team]);
    }

    #[test]
    fn rejects_invalid_links_without_mutation() {
        let mut team = template();
        // A rejected operation must preserve even incomplete layout data.
        team.diagram.truncate(2);
        let original = team.clone();
        for (from, to, reason) in [
            (1, 1, "si mesma"),
            (0, 1, "já existe"),
            (3, 0, "ciclo"),
            (usize::MAX, 0, "válidas"),
            (0, usize::MAX, "válidas"),
        ] {
            assert!(connect(&mut team, from, to).unwrap_err().contains(reason));
            assert!(team == original);
        }
        assert!(disconnect(&mut team, 0, 2).is_err());
        assert!(team == original);
    }

    #[test]
    fn disconnects_and_removes_without_reordering_remaining_steps() {
        let mut team = template();
        let original = team.clone();
        assert!(remove(&mut team, 0).unwrap_err().contains("dependem"));
        assert!(remove(&mut team, usize::MAX).is_err());
        assert!(team == original);

        assert_eq!(disconnect(&mut team, 0, 1), Ok(()));
        assert_eq!(team.diagram, original.diagram);
        assert!(team.steps[1].after.is_empty());
        assert_eq!(remove(&mut team, 0), Ok(0));
        assert_eq!(team.diagram, original.diagram[1..]);
        assert_eq!(team.steps[2].after, [0, 1]);
        assert_eq!(team.steps[0].role, original.steps[1].role);
        assert_eq!(remove(&mut team, 3), Ok(2));
        assert_eq!(remove(&mut team, 2), Ok(1));
        assert_eq!(remove(&mut team, 1), Ok(0));
        assert!(remove(&mut team, 0).unwrap_err().contains("ao menos"));
        assert_eq!(team.diagram, [[200, 400]]);
    }

    #[test]
    fn edits_empty_drafts_and_normalizes_truncated_or_excess_positions() {
        let mut team = Template {
            steps: vec![Step::default(); 2],
            diagram: vec![[12, 34]],
            ..Template::default()
        };
        assert_eq!(connect(&mut team, 1, 0), Ok(1));
        assert!(team.diagram.is_empty());
        assert_eq!(team.steps[1].after, [0]);
        team.diagram = vec![[12, 34], [56, 78], [99, 99]];
        assert_eq!(disconnect(&mut team, 0, 1), Ok(()));
        assert_eq!(team.diagram, [[12, 34], [56, 78]]);
        team.diagram.truncate(1);
        assert_eq!(remove(&mut team, 0), Ok(0));
        assert!(team.diagram.is_empty());

        let legacy: Template = serde_json::from_str(r#"{"name":"Equipe","steps":[{}]}"#).unwrap();
        assert!(legacy.diagram.is_empty());
    }
}
