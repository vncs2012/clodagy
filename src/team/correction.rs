//! Plans a supervised retry from the exact graph that produced a failed verdict.

use super::{MAX_STEPS, Receipt, Run, State, Step, Template};
use serde::{Deserialize, Serialize};

pub const MAX_RETRIES: usize = 2;
pub const MAX_REASON: usize = 1500;

#[derive(Clone, Serialize, Deserialize)]
pub struct Attempt {
    pub steps: Vec<Receipt>,
    pub failed: usize,
    pub developer: usize,
    pub reason: String,
}

pub struct Plan {
    pub team: Template,
    /// New step index to the corresponding index in the previous round.
    pub indices: Vec<usize>,
}

pub fn eligible(run: &Run, failed: usize) -> bool {
    !run.active() && run.steps.get(failed).is_some_and(failed_verdict)
}

fn failed_verdict(step: &Receipt) -> bool {
    step.requires_verdict
        && match step.state {
            State::Rejected => true,
            // The version and local validation checks record their own error.
            // Blocked steps reached by dependency propagation have no error.
            State::Blocked => step
                .error
                .as_deref()
                .is_some_and(|error| !error.trim().is_empty()),
            _ => false,
        }
}

pub fn developers(run: &Run, failed: usize) -> Vec<usize> {
    if !eligible(run, failed) || !valid_graph(run) {
        return Vec::new();
    }

    let ancestors = ancestors(&run.plan, failed);
    let mut developers = (0..failed)
        .rev()
        .filter(|&i| {
            let step = &run.plan[i];
            ancestors[i]
                && run.steps[i].state == State::Done
                && !is_preparation(step)
                && !must_follow_developer(step)
        })
        .collect::<Vec<_>>();
    developers.sort_by_key(|&i| !is_developer(&run.plan[i]));
    developers
}

pub fn reason(run: &Run, failed: usize) -> String {
    let Some(step) = run.steps.get(failed).filter(|step| failed_verdict(step)) else {
        return "A etapa selecionada não tem uma reprovação ou um bloqueio próprio de validação."
            .into();
    };

    let detail = match step.state {
        State::Rejected => rejected_evidence(step)
            .and_then(|evidence| evidence.lines().map(str::trim).find(|line| !line.is_empty()))
            .map_or_else(|| "Parecer desfavorável.".to_owned(), |line| format!("Parecer desfavorável. {line}")),
        State::Blocked if step.error.as_deref().is_some_and(|error| error.starts_with("A versão do código mudou.")) =>
            "O código mudou durante ou depois da verificação. Os pareceres precisam ser refeitos para a versão atual.".into(),
        State::Blocked if step.validation.is_some() || step.validation_recipe.is_some() => {
            let code = step.validation.as_ref().and_then(|validation| validation.code);
            match code {
                Some(code) if code != 0 => format!("A validação local falhou com código de saída {code}."),
                _ => "A validação local não confirmou a versão esperada.".into(),
            }
        }
        State::Blocked => "A versão ou as condições necessárias à validação não puderam ser confirmadas.".into(),
        _ => unreachable!("failed_verdict checks the state"),
    };

    format!("{} · {detail}", step.role)
        .chars()
        .take(MAX_REASON)
        .collect()
}

#[cfg(test)]
fn plan(run: &Run, failed: usize, developer: usize) -> Result<Plan, String> {
    plan_with_limit(run, failed, developer, MAX_RETRIES)
}

pub fn plan_with_limit(
    run: &Run,
    failed: usize,
    developer: usize,
    limit: usize,
) -> Result<Plan, String> {
    if !eligible(run, failed) {
        return Err(
            "Selecione uma reprovação ou um bloqueio próprio de validação de uma rodada encerrada."
                .into(),
        );
    }
    if !valid_graph(run) {
        return Err(
            "O plano original da rodada está ausente ou inválido. Prepare uma nova rodada.".into(),
        );
    }
    if run.previous.len() >= limit {
        return Err(format!(
            "A rodada atingiu o limite de correções ({limit}). Revise Consumo e limites ou prepare uma nova rodada."
        ));
    }
    if run.previous.iter().any(|attempt| {
        attempt
            .steps
            .get(attempt.failed)
            .is_some_and(|previous| same_failure(previous, &run.steps[failed]))
    }) {
        return Err("A mesma falha se repetiu no mesmo papel. Prepare uma nova rodada.".into());
    }
    if !developers(run, failed).contains(&developer) {
        return Err("Selecione um papel concluído que possa corrigir a falha. Se não houver, prepare uma nova rodada.".into());
    }

    // Resume the blocked chain and re-check the changed work. A sibling job
    // such as an already completed publication must not run a second time just
    // because it also used the developer's output.
    let mut included = descendants(&run.plan, failed);
    let affected = descendants(&run.plan, developer);
    included[developer] = true;
    for (i, step) in run.plan.iter().enumerate() {
        included[i] |= affected[i] && is_check(step);
    }

    // A converging branch may have approved an older candidate. Keep its gates
    // and unfinished prerequisites, traversing the completed preparation and
    // implementations already incorporated into the selected developer's work.
    let before_developer = ancestors(&run.plan, developer);
    let mut relevant = included.clone();
    for (i, step) in run.plan.iter().enumerate().rev() {
        if relevant[i] {
            for &parent in &step.after {
                relevant[parent] = true;
            }
            let completed_prerequisite = run.steps[i].state == State::Done
                && !step.requires_verdict
                && (is_preparation(step) || (before_developer[i] && is_developer(step)));
            included[i] |= !completed_prerequisite;
        }
    }

    let mut dependencies = vec![Vec::new(); run.steps.len()];
    for (i, step) in run.plan.iter().enumerate().filter(|(i, _)| included[*i]) {
        for &parent in &step.after {
            retain_parents(parent, &run.plan, &included, &mut dependencies[i]);
        }
        if must_follow_developer(step) {
            // Existing descendants already wait for the developer indirectly.
            // New edges are only needed when the retained branch was independent.
            let has_developer = dependencies[i]
                .iter()
                .any(|&parent| reaches(&dependencies, parent, developer));
            if !has_developer {
                dependencies[i].push(developer);
            }
        }
    }

    let mut team = Template {
        name: run.name.clone(),
        constraints: run.constraints.clone(),
        criteria: run.criteria.clone(),
        ..Template::default()
    };
    let mut indices = Vec::new();
    let mut positions = vec![None; run.steps.len()];
    for _ in 0..included.iter().filter(|&&keep| keep).count() {
        let next = (0..run.steps.len()).find(|&i| {
            included[i]
                && positions[i].is_none()
                && dependencies[i]
                    .iter()
                    .all(|&parent| positions[parent].is_some())
        });
        let Some(i) = next else {
            return Err("Um parecer precisa ser refeito depois da correção, mas é pré-requisito do papel escolhido. Prepare uma nova rodada.".into());
        };

        let mut step = run.plan[i].clone();
        step.after = dependencies[i]
            .iter()
            .filter_map(|&parent| positions[parent])
            .collect();
        positions[i] = Some(team.steps.len());
        indices.push(i);
        team.steps.push(step);
    }
    team.validate()?;

    Ok(Plan { team, indices })
}

fn valid_graph(run: &Run) -> bool {
    (1..=MAX_STEPS).contains(&run.plan.len())
        && run.plan.len() == run.steps.len()
        && run
            .plan
            .iter()
            .zip(&run.steps)
            .enumerate()
            .all(|(i, (step, item))| {
                step.role == item.role
                    && step.after == item.after
                    && step.requires_approval == item.requires_approval
                    && step.requires_verdict == item.requires_verdict
                    && step.omit_dependency_results == item.omit_dependency_results
                    && step
                        .after
                        .iter()
                        .enumerate()
                        .all(|(j, &parent)| parent < i && !step.after[..j].contains(&parent))
            })
}

fn descendants(steps: &[Step], index: usize) -> Vec<bool> {
    let mut branch = vec![false; steps.len()];
    branch[index] = true;
    for (i, step) in steps.iter().enumerate().skip(index + 1) {
        branch[i] = step.after.iter().any(|&n| branch[n]);
    }
    branch
}

pub(super) fn ancestors(steps: &[Step], index: usize) -> Vec<bool> {
    let mut ancestors = vec![false; steps.len()];
    ancestors[index] = true;
    for i in (0..=index).rev() {
        if ancestors[i] {
            for &parent in &steps[i].after {
                ancestors[parent] = true;
            }
        }
    }
    ancestors
}

fn rejected_evidence(step: &Receipt) -> Option<&str> {
    step.verdict
        .as_ref()
        .filter(|verdict| !verdict.approved)
        .map(|verdict| verdict.evidence.as_str())
}

fn same_failure(previous: &Receipt, current: &Receipt) -> bool {
    if !failed_verdict(previous)
        || previous.state != current.state
        || previous.role.trim().to_lowercase() != current.role.trim().to_lowercase()
    {
        return false;
    }
    match current.state {
        State::Rejected => same_text(rejected_evidence(previous), rejected_evidence(current)),
        State::Blocked => {
            let code = |step: &Receipt| {
                step.validation
                    .as_ref()
                    .and_then(|validation| validation.code)
            };
            code(previous) == code(current)
                && same_text(previous.error.as_deref(), current.error.as_deref())
        }
        _ => false,
    }
}

fn same_text(left: Option<&str>, right: Option<&str>) -> bool {
    left.unwrap_or("")
        .split_whitespace()
        .eq(right.unwrap_or("").split_whitespace())
}

fn role_has(step: &Step, words: &[&str]) -> bool {
    step.role
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| words.contains(&word))
}

pub(crate) fn is_developer(step: &Step) -> bool {
    role_has(
        step,
        &[
            "dev",
            "developer",
            "desenvolvedor",
            "desenvolvimento",
            "implementador",
            "implementação",
            "implementacao",
            "implementation",
        ],
    )
}

fn is_preparation(step: &Step) -> bool {
    role_has(
        step,
        &[
            "triagem",
            "roteiro",
            "planejamento",
            "brief",
            "preparo",
            "preparação",
            "preparacao",
        ],
    )
}

fn is_check(step: &Step) -> bool {
    step.requires_verdict
        || (!is_preparation(step)
            && role_has(
                step,
                &[
                    "teste",
                    "testes",
                    "tester",
                    "revisão",
                    "revisao",
                    "revisor",
                    "validação",
                    "validacao",
                    "parecer",
                    "qa",
                ],
            ))
}

fn must_follow_developer(step: &Step) -> bool {
    is_check(step)
        || role_has(
            step,
            &["entrega", "deploy", "publicação", "publicacao", "release"],
        )
}

fn retain_parents(index: usize, steps: &[Step], included: &[bool], parents: &mut Vec<usize>) {
    if included[index] {
        if !parents.contains(&index) {
            parents.push(index);
        }
    } else {
        for &parent in &steps[index].after {
            retain_parents(parent, steps, included, parents);
        }
    }
}

fn reaches(dependencies: &[Vec<usize>], from: usize, to: usize) -> bool {
    from == to
        || dependencies[from]
            .iter()
            .any(|&parent| reaches(dependencies, parent, to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{
        plan::{Options, generate},
        skill::{Role, Skill},
        verdict,
    };

    fn team(rows: &[(&str, &[usize], bool)]) -> Template {
        Template {
            name: "Equipe".into(),
            constraints: "Use a pasta autorizada.".into(),
            criteria: "Confira os critérios de aceite.".into(),
            steps: rows
                .iter()
                .map(|&(role, after, requires_verdict)| Step {
                    role: role.into(),
                    instruction: format!("Instrução original para {role}."),
                    agent: "codex".into(),
                    after: after.to_vec(),
                    requires_approval: !after.is_empty(),
                    requires_verdict,
                    ..Step::default()
                })
                .collect(),
            ..Template::default()
        }
    }

    fn finished(team: &Template) -> Run {
        let mut run = Run::new(12, team, "Executar o plano.", true).unwrap();
        for step in &mut run.steps {
            step.state = State::Done;
        }
        run
    }

    fn reject(run: &mut Run, index: usize, evidence: &str) {
        run.steps[index].state = State::Rejected;
        run.steps[index].verdict = Some(verdict::manual(false, evidence).unwrap());
    }

    fn bugnaldo() -> Template {
        let skill = Skill {
            name: "seu-bugnaldo".into(),
            path: "/test/SKILL.md".into(),
            body: String::new(),
            roles: ["triagem", "senior", "qa", "tester", "revisor"]
                .into_iter()
                .map(|name| Role {
                    name: format!("bugnaldo-{name}"),
                    family: "codex".into(),
                    model: Some("gpt-6.2-sol".into()),
                    effort: Some("high".into()),
                    instruction: format!("Instruções completas para {name}."),
                })
                .collect(),
        };
        generate(
            &skill,
            "codex",
            "local-codex",
            &Options {
                triage: true,
                high_risk: true,
                ..Options::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn retries_bugnaldo_dev_test_independent_review_qa_and_delivery() {
        let mut original = bugnaldo();
        original.constraints = "Worktree autorizado.".into();
        original.criteria = "Pareceres da versão congelada.".into();
        original.steps.push(Step {
            role: "Entrega".into(),
            instruction: "Confira os pareceres antes da entrega.".into(),
            agent: "local-codex".into(),
            after: vec![5],
            requires_approval: true,
            ..Step::default()
        });

        let mut run = finished(&original);
        reject(&mut run, 5, "O segundo cenário falhou.");
        run.steps[6].state = State::Blocked;
        assert_eq!(developers(&run, 5), [1]);
        assert!(!eligible(&run, 6));

        let correction = plan(&run, 5, 1).unwrap();
        assert_eq!(correction.indices, [1, 3, 4, 5, 6]);
        assert_eq!(correction.team.constraints, original.constraints);
        assert_eq!(correction.team.criteria, original.criteria);
        let dependencies = [vec![], vec![0], vec![0], vec![1, 2], vec![3]];
        for (i, &old) in correction.indices.iter().enumerate() {
            let mut expected = original.steps[old].clone();
            expected.after.clone_from(&dependencies[i]);
            assert!(correction.team.steps[i] == expected);
        }
        let next = Run::new(run.parent, &correction.team, &run.goal, run.share).unwrap();
        assert!(next.steps.iter().all(|step| step.state == State::Waiting
            && step.verdict.is_none()
            && step.candidate.is_none()
            && step.validation.is_none()
            && !step.approved));
    }

    #[test]
    fn reorders_independent_gates_and_repeats_their_unfinished_prerequisites() {
        let original = team(&[
            ("Preparação do ambiente", &[], false),
            ("Revisão independente", &[0], true),
            ("Dev", &[], false),
            ("Testes", &[2], true),
            ("Reconciliação", &[1, 3], false),
            ("Entrega", &[4], false),
            ("Trabalho separado", &[], false),
        ]);
        let mut run = finished(&original);
        reject(&mut run, 3, "Suíte A falhou.");
        run.steps[0].state = State::Failed;
        run.steps[1].state = State::Blocked;
        run.steps[4].state = State::Blocked;
        run.steps[5].state = State::Blocked;
        let next = plan(&run, 3, 2).unwrap();
        assert_eq!(next.indices, [0, 2, 1, 3, 4, 5]);
        assert_eq!(next.team.steps[2].after, [0, 1]);
        assert_eq!(next.team.steps[4].after, [2, 3]);
        assert_eq!(next.team.steps[5].after, [4]);

        run.steps[0].state = State::Done;
        run.steps[1].state = State::Done;
        let next = plan(&run, 3, 2).unwrap();
        assert_eq!(next.indices, [2, 1, 3, 4, 5]);
        assert_eq!(next.team.steps[1].after, [0]);
        assert_eq!(next.team.steps[3].after, [1, 2]);
    }

    #[test]
    fn rechecks_parallel_reviews_without_repeating_a_separate_completed_delivery() {
        let mut run = finished(&team(&[
            ("Implementação", &[], false),
            ("QA", &[0], true),
            ("Publicação interna", &[0], false),
            ("Revisão", &[0], true),
            ("Entrega", &[1], false),
        ]));
        reject(&mut run, 1, "Campo em branco.");
        run.steps[4].state = State::Blocked;
        assert_eq!(plan(&run, 1, 0).unwrap().indices, [0, 1, 3, 4]);
    }

    #[test]
    fn keeps_mandatory_gate_hidden_behind_completed_preparation() {
        let original = team(&[
            ("Revisão", &[], true),
            ("Roteiro", &[0], false),
            ("Implementação", &[], false),
            ("Testes", &[1, 2], true),
            ("Entrega", &[3], false),
        ]);
        let mut run = finished(&original);
        reject(&mut run, 3, "O cadastro não salva.");
        let next = plan(&run, 3, 2).unwrap();
        assert_eq!(next.indices, [2, 0, 3, 4]);
        assert_eq!(next.team.steps[1].after, [0]);
        assert_eq!(next.team.steps[2].after, [1, 0]);
    }

    #[test]
    fn offers_completed_implementation_ancestors_before_other_possible_roles() {
        let original = team(&[
            ("Triagem", &[], false),
            ("Implementação", &[0], false),
            ("Ajustes", &[1], false),
            ("Testes", &[2], true),
            ("Dev de outra tarefa", &[], false),
        ]);
        let mut run = finished(&original);
        reject(&mut run, 3, "Falhou.");
        assert_eq!(developers(&run, 3), [1, 2]);
        assert!(plan(&run, 3, 0).is_err());
        assert!(plan(&run, 3, 4).is_err());
        run.steps[4].state = State::Running;
        assert!(!eligible(&run, 3));
    }

    #[test]
    fn keeps_the_work_from_completed_implementation_ancestors() {
        let original = team(&[
            ("Implementação da base", &[], false),
            ("Dev do ajuste", &[0], false),
            ("QA", &[1], false),
            ("Testes", &[2], true),
        ]);
        let mut run = finished(&original);
        reject(&mut run, 3, "Falhou.");
        assert_eq!(developers(&run, 3), [1, 0]);

        let correction = plan(&run, 3, 1).unwrap();
        assert_eq!(correction.indices, [1, 2, 3]);
        assert!(correction.team.steps[0].after.is_empty());
        assert_eq!(correction.team.steps[1].after, [0]);
        assert_eq!(correction.team.steps[2].after, [1]);

        let mut retry = finished(&correction.team);
        reject(&mut retry, 2, "Falhou.");
        retry.previous.push(Attempt {
            failed: 3,
            developer: 1,
            reason: reason(&run, 3),
            steps: run.steps,
        });
        assert!(plan(&retry, 2, 0).err().unwrap().contains("repetiu"));
    }

    #[test]
    fn blocks_when_the_same_gate_would_need_to_run_before_and_after_the_developer() {
        let original = team(&[
            ("Parecer", &[], true),
            ("Dev", &[0], false),
            ("Validação QA", &[1], true),
        ]);
        let mut run = finished(&original);
        reject(&mut run, 2, "Falhou.");
        assert!(plan(&run, 2, 1).err().unwrap().contains("pré-requisito"));
    }

    #[test]
    fn handles_blocked_validation_without_sharing_raw_diagnostics_or_a_prior_approval() {
        let mut run = finished(&team(&[("Dev", &[], false), ("Testes", &[0], true)]));
        run.steps[1].state = State::Blocked;
        assert!(!eligible(&run, 1));
        run.steps[1].error = Some("Diagnóstico interno com dados da pasta e stdout.".into());
        run.steps[1].verdict = Some(verdict::manual(true, "Parecer da versão anterior.").unwrap());
        run.steps[1].validation_recipe = Some(crate::recipe::Recipe::default());
        assert!(eligible(&run, 1));
        let summary = reason(&run, 1);
        assert!(summary.contains("validação local"));
        assert!(!summary.contains("Diagnóstico interno"));
        assert!(!summary.contains("Parecer da versão anterior"));
        assert!(plan(&run, 1, 0).is_ok());
    }

    #[test]
    fn bounds_rejection_evidence_and_stops_repeated_failures_or_exhausted_retries() {
        let mut run = finished(&team(&[("Dev", &[], false), ("Testes", &[0], true)]));
        reject(&mut run, 1, &"á".repeat(2700));
        assert_eq!(reason(&run, 1).chars().count(), MAX_REASON);
        run.previous.push(Attempt {
            failed: 1,
            developer: 0,
            reason: reason(&run, 1),
            steps: run.steps.clone(),
        });
        assert!(plan(&run, 1, 0).err().unwrap().contains("repetiu"));
        reject(&mut run, 1, "A falha agora é diferente.");
        assert!(plan(&run, 1, 0).is_ok());

        run.previous.push(run.previous[0].clone());
        assert!(plan(&run, 1, 0).err().unwrap().contains("limite"));
    }

    #[test]
    fn handles_legacy_and_invalid_graphs_and_indices() {
        let mut run = finished(&team(&[("Dev", &[], false), ("Testes", &[0], true)]));
        reject(&mut run, 1, "Falhou.");
        assert!(!eligible(&run, usize::MAX));
        assert!(plan(&run, 1, usize::MAX).is_err());
        run.plan[1].after = vec![usize::MAX];
        run.steps[1].after = vec![usize::MAX];
        assert!(developers(&run, 1).is_empty());
        assert!(plan(&run, 1, 0).is_err());
        run.plan.clear();
        assert!(plan(&run, 1, 0).err().unwrap().contains("plano original"));
    }
}
