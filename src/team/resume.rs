//! Builds a new round from the frozen plan and terminal receipts of an earlier round.

use super::{Run, State, Step, Template};

pub struct Plan {
    pub team: Template,
    /// New step index to the corresponding index in the previous round.
    pub indices: Vec<usize>,
}

pub fn plan(run: &Run) -> Result<Plan, String> {
    if run.info.distributed {
        return Err("Revise os destinos SSH em uma nova execução.".into());
    }
    if run.active() {
        return Err("Aguarde o fim da rodada antes de retomar as etapas.".into());
    }
    if run.plan.is_empty() {
        return Err("Esta rodada não guardou o plano original. Prepare uma nova rodada.".into());
    }
    let mut team = Template {
        name: run.name.clone(),
        steps: run.plan.clone(),
        constraints: run.constraints.clone(),
        criteria: run.criteria.clone(),
        ..Template::default()
    };
    if team.validate().is_err()
        || team.steps.len() != run.steps.len()
        || !team.steps.iter().zip(&run.steps).all(|(step, item)| {
            step.role == item.role
                && step.after == item.after
                && step.requires_approval == item.requires_approval
                && step.requires_verdict == item.requires_verdict
                && step.omit_dependency_results == item.omit_dependency_results
        })
    {
        return Err("O plano original da rodada é inválido. Prepare uma nova rodada.".into());
    }
    if run.steps.iter().any(|item| {
        item.state == State::Rejected
            || (item.state == State::Blocked
                && item.error.as_deref().is_some_and(|e| !e.trim().is_empty()))
    }) {
        return Err("A rodada tem um parecer reprovado ou uma falha própria de validação. Use Pedir correção no parecer relacionado.".into());
    }

    let mut included = vec![false; run.steps.len()];
    for (i, item) in run.steps.iter().enumerate() {
        included[i] = matches!(item.state, State::Interrupted | State::Failed)
            || (item.state == State::Blocked && item.after.iter().any(|&parent| included[parent]));
    }
    if !included.contains(&true) {
        return Err("A rodada não tem etapas elegíveis para retomar.".into());
    }

    // A completed worker can be skipped, while a verdict on a path to pending
    // work must run again to check the current candidate before it proceeds.
    let mut prerequisites = included.clone();
    let mut blocked_prerequisite = false;
    for (i, item) in run.steps.iter().enumerate().rev() {
        if !prerequisites[i] {
            continue;
        }
        if item.state == State::Cancelled {
            return Err(format!(
                "A etapa «{}» é um pré-requisito cancelado. Prepare uma nova rodada.",
                item.role
            ));
        }
        blocked_prerequisite |= item.state == State::Blocked && !included[i];
        included[i] |= item.state == State::Done && item.requires_verdict;
        for &parent in &item.after {
            prerequisites[parent] = true;
        }
    }
    if blocked_prerequisite {
        return Err("Uma etapa depende de um bloqueio que esta retomada não resolve. Prepare uma nova rodada.".into());
    }

    let indices: Vec<_> = (0..run.steps.len()).filter(|&i| included[i]).collect();
    let mut positions = vec![None; run.steps.len()];
    for (position, &i) in indices.iter().enumerate() {
        positions[i] = Some(position);
    }
    team.steps = indices
        .iter()
        .map(|&i| {
            let mut step = run.plan[i].clone();
            step.after.clear();
            for &parent in &run.plan[i].after {
                retain_parents(parent, &run.plan, &positions, &mut step.after);
            }
            step
        })
        .collect();
    team.validate()?;
    Ok(Plan { team, indices })
}

fn retain_parents(
    index: usize,
    plan: &[Step],
    positions: &[Option<usize>],
    parents: &mut Vec<usize>,
) {
    if let Some(position) = positions[index] {
        if !parents.contains(&position) {
            parents.push(position);
        }
    } else {
        for &parent in &plan[index].after {
            retain_parents(parent, plan, positions, parents);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(stages: &[(&[usize], State)]) -> Run {
        let team = Template {
            name: "Equipe".into(),
            constraints: "Use a pasta autorizada.".into(),
            criteria: "Confira todos os critérios.".into(),
            steps: stages
                .iter()
                .enumerate()
                .map(|(i, &(after, _))| Step {
                    role: format!("Papel {i}"),
                    instruction: format!("Instrução aprovada para o papel {i}."),
                    agent: "codex".into(),
                    after: after.to_vec(),
                    ..Step::default()
                })
                .collect(),
            ..Template::default()
        };
        let mut run = Run::new(1, &team, "Executar o plano.", true).unwrap();
        for (step, &(_, state)) in run.steps.iter_mut().zip(stages) {
            step.state = state;
        }
        run
    }

    #[test]
    fn distributed_round_requires_a_new_destination_review() {
        let mut run = round(&[(&[], State::Interrupted)]);
        assert!(plan(&run).is_ok());
        run.info.distributed = true;
        assert!(plan(&run).err().unwrap().contains("SSH"));
    }

    #[test]
    fn reruns_interrupted_failed_and_their_blocked_dependents() {
        let run = round(&[
            (&[], State::Done),
            (&[0], State::Failed),
            (&[0], State::Done), // Already published on a parallel branch.
            (&[1], State::Blocked),
            (&[], State::Interrupted),
            (&[3, 4], State::Blocked),
            (&[], State::Cancelled),
            (&[6], State::Blocked),
        ]);
        let next = plan(&run).unwrap();
        assert_eq!(next.indices, [1, 3, 4, 5]);
        assert!(next.team.steps[0].after.is_empty());
        assert_eq!(next.team.steps[1].after, [0]);
        assert!(next.team.steps[2].after.is_empty());
        assert_eq!(next.team.steps[3].after, [1, 2]);
        assert_eq!(next.team.constraints, run.constraints);
        assert_eq!(next.team.criteria, run.criteria);
    }

    #[test]
    fn reruns_required_verdicts_through_completed_workers_and_asks_for_approval_again() {
        let mut run = round(&[
            (&[], State::Done),
            (&[0], State::Done),
            (&[1], State::Done),
            (&[1], State::Done),
            (&[0], State::Done),
            (&[2, 3], State::Interrupted),
        ]);
        for &i in &[0, 1, 4] {
            run.plan[i].requires_verdict = true;
            run.steps[i].requires_verdict = true;
            run.plan[i].omit_dependency_results = true;
            run.steps[i].omit_dependency_results = true;
            run.steps[i].verdict =
                Some(super::super::verdict::manual(true, "Parecer anterior.").unwrap());
        }
        run.plan[5].requires_approval = true;
        run.steps[5].requires_approval = true;
        run.steps[5].approved = true;

        let next = plan(&run).unwrap();
        assert_eq!(next.indices, [0, 1, 5]);
        assert!(next.team.steps[0].after.is_empty());
        assert_eq!(next.team.steps[1].after, [0]);
        assert!(next.team.steps[1].requires_verdict);
        assert!(next.team.steps[1].omit_dependency_results);
        assert_eq!(next.team.steps[2].after, [1]);
        assert!(next.team.steps[2].requires_approval);
        assert_eq!(next.team.steps[2].instruction, run.plan[5].instruction);

        let mut new_round = Run::new(run.parent, &next.team, &run.goal, run.share).unwrap();
        assert!(new_round.steps[0].verdict.is_none());
        assert!(!new_round.steps[2].approved);
        assert_eq!(new_round.ready(), [0]);
        new_round.steps[0].state = State::Done;
        assert_eq!(new_round.ready(), [1]);
        let answers = [
            "Parecer anterior confidencial.".into(),
            String::new(),
            String::new(),
        ];
        assert!(
            !new_round
                .prompt(1, &next.team.steps[1].instruction, &answers)
                .contains(&answers[0])
        );
        new_round.steps[1].state = State::Done;
        assert!(new_round.ready().is_empty());
        assert_eq!(new_round.steps[2].state, State::AwaitingApproval);
    }

    #[test]
    fn rejects_own_validation_blocks_even_on_a_dependent_without_a_verdict() {
        let mut run = round(&[(&[], State::Failed), (&[0], State::Blocked)]);
        run.steps[1].error = Some("A versão do código mudou.".into());
        assert!(plan(&run).err().unwrap().contains("Pedir correção"));
        run.steps[1].state = State::Rejected;
        assert!(plan(&run).err().unwrap().contains("Pedir correção"));
    }

    #[test]
    fn rejects_cancelled_prerequisites_even_behind_a_blocked_branch() {
        let run = round(&[
            (&[], State::Cancelled),
            (&[0], State::Blocked),
            (&[], State::Failed),
            (&[1, 2], State::Blocked),
        ]);
        assert!(
            plan(&run)
                .err()
                .unwrap()
                .contains("pré-requisito cancelado")
        );
    }

    #[test]
    fn rejects_active_legacy_and_invalid_rounds_and_rounds_without_pending_work() {
        let mut run = round(&[(&[], State::Done), (&[0], State::AwaitingApproval)]);
        assert!(plan(&run).err().unwrap().contains("Aguarde"));
        run.steps[1].state = State::Done;
        assert!(plan(&run).err().unwrap().contains("elegíveis"));
        run.steps[1].state = State::Failed;
        run.steps[1].requires_approval = true;
        assert!(plan(&run).err().unwrap().contains("inválido"));
        run.steps[1].requires_approval = false;
        run.plan[1].after = vec![1];
        run.steps[1].after = vec![1];
        assert!(plan(&run).err().unwrap().contains("inválido"));
        run.plan.clear();
        assert!(plan(&run).err().unwrap().contains("não guardou"));
    }
}
