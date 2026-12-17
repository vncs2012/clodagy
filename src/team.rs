//! A team is a reusable, ordered DAG. Only the latest run keeps its approved plan.
//! The permission to dispatch more work never survives the desktop process.
pub mod assisted;
pub(crate) mod autonomy;
pub(crate) mod board;
pub mod candidate;
pub(crate) mod collaboration;
pub(crate) mod combine;
pub(crate) mod consult;
pub mod correction;
pub(crate) mod diagram;
pub(crate) mod exchange;
pub mod history;
pub mod knowledge;
pub mod limits;
pub mod plan;
pub mod resume;
pub mod room;
pub mod routing;
pub mod skill;
pub(crate) mod telegram;
pub mod verdict;

use crate::{
    chat::{excerpt, models::Model},
    comparison::{Validation, evidence::Stamp},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_STEPS: usize = 8;
pub const MAX_TEXT: usize = 4000;
pub const MAX_INSTRUCTION: usize = 32_000;
pub const MAX_TEAMS: usize = 32;
const MAX_DEPENDENCY_EXCERPT: usize = 3072;

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Template {
    pub name: String,
    pub steps: Vec<Step>,
    /// Canvas coordinates in step order. Empty uses the automatic layout.
    /// Execution depends exclusively on Step::after.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagram: Vec<[u16; 2]>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pipeline_goal: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub constraints: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub criteria: String,
    /// Used only for an explicit reimport. Running a saved template never reads this path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_path: Option<std::path::PathBuf>,
}

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Step {
    pub role: String,
    pub instruction: String,
    pub agent: String,
    pub model: Option<Model>,
    pub effort: Option<String>,
    pub after: Vec<usize>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub requires_approval: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub requires_verdict: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub omit_dependency_results: bool,
    /// Local skill whose entry point this stage runs through its CLI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_entry: Option<std::path::PathBuf>,
}

impl Template {
    pub fn runs_skill(&self) -> bool {
        self.steps.iter().any(|step| step.skill_entry.is_some())
    }

    pub fn pipeline_parameters(&self) -> Result<Vec<&str>, String> {
        let mut names = Vec::new();
        self.visit_goal(|name, _| {
            if !names.contains(&name) {
                names.push(name);
            }
            Ok(())
        })?;
        Ok(names)
    }

    pub fn resolve_goal(
        &self,
        manual: &str,
        values: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        if self.pipeline_goal.trim().is_empty() {
            return Ok(manual.trim().to_owned());
        }
        let goal = self.pipeline_goal.trim();
        let prefix = goal.split_once("{{").map_or(goal, |(prefix, _)| prefix);
        let mut length = prefix.chars().count();
        let mut resolved = prefix.to_owned();
        self.visit_goal(|name, tail| {
            let value = values
                .get(name)
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("Preencha o parâmetro «{name}»."))?;
            length += value.chars().count() + tail.chars().count();
            if length > MAX_TEXT {
                return Err(format!("Escreva um objetivo de até {MAX_TEXT} caracteres."));
            }
            resolved.push_str(value);
            resolved.push_str(tail);
            Ok(())
        })?;
        Ok(resolved)
    }

    fn visit_goal<'a>(
        &'a self,
        mut visit: impl FnMut(&'a str, &'a str) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.pipeline_goal.chars().count() > MAX_TEXT {
            return Err(format!(
                "Escreva um objetivo reutilizável de até {MAX_TEXT} caracteres."
            ));
        }
        let error = || {
            "Use parâmetros como {{nome}}, com até 32 letras sem acento, dígitos ou sublinhados. Comece com uma letra ou sublinhado.".to_owned()
        };
        let mut pieces = self.pipeline_goal.trim().split("{{");
        if pieces.next().unwrap().contains("}}") {
            return Err(error());
        }
        for piece in pieces {
            let (name, tail) = piece.split_once("}}").ok_or_else(error)?;
            if name.is_empty()
                || name.len() > 32
                || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                || tail.contains("}}")
            {
                return Err(error());
            }
            visit(name, tail)?;
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.name.chars().count() > 64 {
            return Err("Dê um nome à equipe com até 64 caracteres.".into());
        }
        if !(1..=MAX_STEPS).contains(&self.steps.len()) {
            return Err(format!("Adicione de 1 a {MAX_STEPS} etapas."));
        }
        if self.runs_skill() && self.steps.len() != 1 {
            return Err("O fluxo completo usa uma etapa de orquestração. Para editar o diagrama de papéis, reimporte em outro modo.".into());
        }
        self.pipeline_parameters()?;
        if self.constraints.chars().count() > MAX_TEXT {
            return Err(format!("Escreva regras de até {MAX_TEXT} caracteres."));
        }
        if self.criteria.chars().count() > MAX_TEXT {
            return Err(format!("Escreva critérios de até {MAX_TEXT} caracteres."));
        }
        for (i, step) in self.steps.iter().enumerate() {
            let n = i + 1;
            if step.role.trim().is_empty() || step.role.chars().count() > 48 {
                return Err(format!("Defina a função na etapa {n}."));
            }
            if step.agent.is_empty() {
                return Err(format!("Revise o perfil e o modelo da etapa {n}."));
            }
            if step.instruction.trim().is_empty()
                || step.instruction.chars().count() > MAX_INSTRUCTION
            {
                return Err(format!(
                    "Escreva uma instrução de até {MAX_INSTRUCTION} caracteres na etapa {n}."
                ));
            }
            if step
                .after
                .iter()
                .enumerate()
                .any(|(j, &dep)| dep >= i || step.after[..j].contains(&dep))
            {
                return Err(format!("Revise as dependências da etapa {n}."));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Run {
    pub parent: u64,
    pub name: String,
    pub goal: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub constraints: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub criteria: String,
    pub share: bool,
    pub steps: Vec<Receipt>,
    /// Freeze the approved worker definitions, including assignments made by the coordinator.
    /// A saved template may be renamed or changed while the original round is still running.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan: Vec<Step>,
    #[serde(default)]
    pub info: history::Info,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous: Vec<correction::Attempt>,
}

/// Local reason for an interruption. Never persist account percentages or authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pause {
    Tokens,
    Quota,
    LowQuota,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Receipt {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) room_member: Option<usize>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_checkpoint: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<crate::checkpoint::Record>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub combine_source: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub combined: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause: Option<Pause>,
    pub role: String,
    #[serde(default)]
    pub executor: String,
    pub after: Vec<usize>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub requires_approval: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub requires_verdict: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub omit_dependency_results: bool,
    #[serde(skip)]
    pub(crate) approved: bool,
    pub task: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) consultations: Vec<consult::Participation>,
    pub state: State,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<verdict::Verdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<Stamp>,
    /// Reviewed checkout, including inherited read/test stages. No dispatch authorization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout: Option<crate::worktree::Worktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout_identity: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checkout_writer: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation: Option<Validation>,
    /// For inspection only. Dispatch always requires a live, confirmed selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation_recipe: Option<crate::recipe::Recipe>,
    /// Snapshot at the end of the worker turn. Later follow-ups are unrelated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<crate::chat::meter::Total>,
}

impl From<&Step> for Receipt {
    fn from(step: &Step) -> Self {
        Self {
            room_member: None,
            auto_checkpoint: false,
            checkpoint: None,
            combine_source: false,
            combined: false,
            role: step.role.clone(),
            executor: step.agent.clone(),
            after: step.after.clone(),
            requires_approval: step.requires_approval,
            requires_verdict: step.requires_verdict,
            omit_dependency_results: step.omit_dependency_results,
            approved: false,
            task: None,
            consultations: Vec::new(),
            state: State::Waiting,
            pause: None,
            error: None,
            verdict: None,
            candidate: None,
            checkout: None,
            checkout_identity: None,
            checkout_writer: false,
            validation: None,
            validation_recipe: None,
            usage: None,
        }
    }
}

impl Receipt {
    pub(crate) fn active_helper(&self) -> Option<&consult::Participation> {
        let task = self.task?;
        self.consultations.iter().find(|link| link.task == task)
    }

    pub(crate) fn owner_task(&self) -> Option<u64> {
        self.consultations
            .first()
            .map(|link| link.caller)
            .or(self.task)
    }

    /// A local dispatch error can leave a task with an unsent draft. Only
    /// dispatch_step sets both Failed and an error; failures returned by a
    /// running CLI still count, even if it didn't report usage.
    pub fn started_task(&self) -> Option<u64> {
        if self.state == State::Failed && self.error.is_some() && self.usage.is_none() {
            None
        } else {
            self.task
        }
    }

    pub fn can_cancel(&self) -> bool {
        self.state.pending() && self.validation.is_none()
    }

    pub fn complete(&mut self, answer: Option<&str>) {
        if self.state != State::Running {
            return;
        }
        if !self.requires_verdict {
            self.state = State::Done;
        } else if let Some(verdict) = answer.and_then(verdict::parse) {
            self.record_verdict(verdict);
        } else {
            self.state = State::AwaitingVerdict;
        }
    }

    fn record_verdict(&mut self, verdict: verdict::Verdict) {
        self.state = if verdict.approved {
            State::Done
        } else {
            State::Rejected
        };
        self.verdict = Some(verdict);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Waiting,
    AwaitingApproval,
    Running,
    AwaitingVerdict,
    Done,
    Rejected,
    Failed,
    Interrupted,
    Blocked,
    Cancelled,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => "Aguardando",
            Self::AwaitingApproval => "Aguardando liberação",
            Self::Running => "Em execução",
            Self::AwaitingVerdict => "Aguardando parecer",
            Self::Done => "Concluída",
            Self::Rejected => "Reprovada",
            Self::Failed => "Falhou",
            Self::Interrupted => "Interrompida",
            Self::Blocked => "Bloqueada por dependência",
            Self::Cancelled => "Cancelada",
        }
    }

    pub fn prevents_start(self) -> bool {
        !self.pending() && !matches!(self, Self::Running | Self::Done)
    }

    pub fn pending(self) -> bool {
        matches!(
            self,
            Self::Waiting | Self::AwaitingApproval | Self::AwaitingVerdict
        )
    }
}

impl Run {
    pub fn new(parent: u64, team: &Template, goal: &str, share: bool) -> Result<Self, String> {
        team.validate()?;
        if goal.trim().is_empty() || goal.chars().count() > MAX_TEXT {
            return Err(format!("Escreva um objetivo de até {MAX_TEXT} caracteres."));
        }
        Ok(Self {
            parent,
            name: team.name.clone(),
            goal: goal.trim().to_owned(),
            constraints: team.constraints.clone(),
            criteria: team.criteria.clone(),
            share,
            steps: team.steps.iter().map(Receipt::from).collect(),
            plan: team.steps.clone(),
            info: Default::default(),
            previous: Vec::new(),
        })
    }

    pub fn active(&self) -> bool {
        self.steps
            .iter()
            .any(|s| s.state == State::Running || s.state.pending())
    }

    pub fn interrupt_on_restore(&mut self) {
        for step in &mut self.steps {
            if step.state == State::Running || step.state.pending() {
                step.state = State::Interrupted;
            }
        }
    }

    pub fn cancel_waiting(&mut self) {
        for step in &mut self.steps {
            if step.can_cancel() {
                step.state = State::Cancelled;
            }
        }
    }

    pub fn approve(&mut self, index: usize) -> bool {
        let Some(step) = self.steps.get_mut(index) else {
            return false;
        };
        if step.state != State::AwaitingApproval {
            return false;
        }
        step.approved = true;
        step.state = State::Waiting;
        true
    }

    pub fn decide(&mut self, index: usize, approved: bool, evidence: &str) -> Result<(), String> {
        let step = self
            .steps
            .get_mut(index)
            .filter(|step| step.state == State::AwaitingVerdict)
            .ok_or("A etapa precisa estar aguardando parecer.")?;
        step.record_verdict(verdict::manual(approved, evidence)?);
        Ok(())
    }

    /// Edges refer only to earlier steps, so failures propagate in a single pass.
    pub fn ready(&mut self) -> Vec<usize> {
        let mut ready = Vec::new();
        for i in 0..self.steps.len() {
            let step = &self.steps[i];
            if step.state != State::Waiting {
                continue;
            }
            if step
                .after
                .iter()
                .any(|&n| self.steps[n].state.prevents_start())
            {
                self.steps[i].state = State::Blocked;
            } else if step
                .after
                .iter()
                .all(|&n| self.steps[n].state == State::Done)
            {
                if step.requires_approval && !step.approved {
                    self.steps[i].state = State::AwaitingApproval;
                } else {
                    ready.push(i);
                }
            }
        }
        ready
    }

    #[cfg(test)]
    pub fn prompt(&self, index: usize, instruction: &str, answers: &[String]) -> String {
        self.step_prompt(index, instruction, answers, "")
    }

    pub fn step_prompt(
        &self,
        index: usize,
        instruction: &str,
        answers: &[String],
        context: &str,
    ) -> String {
        let step = &self.steps[index];
        let mut text = format!(
            "{}\n\nFunção na equipe\n{}\n\nObjetivo comum\n{}",
            instruction.trim(),
            step.role,
            self.goal
        );
        for (label, value) in [
            ("Regras e restrições", self.constraints.trim()),
            ("Critérios de aceite", self.criteria.trim()),
        ] {
            if !value.is_empty() {
                text.push_str(&format!("\n\n{label}\n{value}"));
            }
        }
        if self.share && !step.omit_dependency_results {
            for &n in &step.after {
                let answer = &answers[n];
                if !answer.is_empty() {
                    text.push_str(&format!(
                        "\n\nResposta da etapa {} · {} (referência)\n{}",
                        n + 1,
                        self.steps[n].role,
                        excerpt(answer, MAX_DEPENDENCY_EXCERPT)
                    ));
                }
            }
        }
        text.push_str(context);
        if step.requires_verdict {
            text.push_str(verdict::INSTRUCTION);
        }
        text
    }

    /// Reserve space for all direct answers before the first member is launched.
    pub fn check_prompts(
        &self,
        team: &Template,
        context: impl Fn(usize) -> String,
    ) -> Result<(), String> {
        let answers = vec!["x".repeat(MAX_DEPENDENCY_EXCERPT + 1); self.steps.len()];
        for (i, step) in team.steps.iter().enumerate() {
            if self
                .step_prompt(i, &step.instruction, &answers, &context(i))
                .len()
                > crate::chat::MAX_PROMPT_BYTES
            {
                return Err(format!(
                    "O pedido da etapa {} ultrapassa 64 kB. Reduza a instrução, o objetivo, a referência, as regras ou os critérios, ou desative o compartilhamento.",
                    i + 1
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn team() -> Template {
        Template {
            name: "Entrega".into(),
            steps: [vec![], vec![], vec![0, 1], vec![2]]
                .into_iter()
                .enumerate()
                .map(|(i, after)| Step {
                    role: format!("Etapa {i}"),
                    agent: "codex".into(),
                    instruction: "Revisar".into(),
                    after,
                    ..Step::default()
                })
                .collect(),
            ..Template::default()
        }
    }

    #[test]
    fn long_instructions_roundtrip_and_prompts_are_bounded_in_bytes() {
        let mut t = team();
        t.steps[2].instruction = "á".repeat(16_010);
        let restored: Template = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert!(restored == t);
        Run::new(1, &t, "Teste", true)
            .unwrap()
            .check_prompts(&t, |_| String::new())
            .unwrap();
        t.steps[2].instruction = "á".repeat(30_000);
        Run::new(1, &t, "Teste", false)
            .unwrap()
            .check_prompts(&t, |_| String::new())
            .unwrap();
        assert!(
            Run::new(1, &t, "Teste", true)
                .unwrap()
                .check_prompts(&t, |_| String::new())
                .is_err()
        );
        t.steps[2].instruction = "a".repeat(MAX_INSTRUCTION + 1);
        assert!(t.validate().is_err());
    }

    #[test]
    fn independent_review_waits_without_receiving_dependencies() {
        let mut t = team();
        t.steps[2].omit_dependency_results = true;
        let mut run = Run::new(1, &t, "Objetivo", true).unwrap();
        assert_eq!(run.ready(), [0, 1]);
        let answers = vec!["não compartilhar".to_owned(); 4];
        assert!(
            !run.prompt(2, "Revisão", &answers)
                .contains("não compartilhar")
        );
        assert!(
            run.prompt(3, "Finalizar", &answers)
                .contains("não compartilhar")
        );
    }

    #[test]
    fn run_persists_rules_and_criteria_and_keeps_reviews_isolated() {
        let mut t = team();
        t.constraints = "Use a pasta autorizada.".into();
        t.criteria = "Comprove a execução da suíte.".into();
        t.steps[2].requires_verdict = true;
        t.steps[2].omit_dependency_results = true;
        let template_json = serde_json::to_string(&t).unwrap();
        let t: Template = serde_json::from_str(&template_json).unwrap();
        let run = Run::new(1, &t, "Revisar", true).unwrap();
        let saved: Run = serde_json::from_str(&serde_json::to_string(&run).unwrap()).unwrap();
        let answers = vec!["relato do implementador".into(); 4];
        let prompt = saved.prompt(2, "Revisão", &answers);
        assert!(prompt.contains("Regras e restrições\nUse a pasta autorizada."));
        assert!(prompt.contains("Critérios de aceite\nComprove a execução da suíte."));
        assert!(prompt.contains(r#"{"approved":true,"evidence":"evidência observada"}"#));
        assert!(!prompt.contains("relato do implementador"));
        assert!(
            !saved
                .prompt(0, "Implementação", &answers)
                .contains("Parecer obrigatório")
        );
    }

    #[test]
    fn validates_rule_and_criteria_sizes_and_checks_the_combined_prompt() {
        let mut t = team();
        t.constraints = "é".repeat(MAX_TEXT + 1);
        assert!(t.validate().unwrap_err().contains("regras"));
        t.constraints.pop();
        t.criteria = "é".repeat(MAX_TEXT + 1);
        assert!(t.validate().unwrap_err().contains("critérios"));
        t.criteria.pop();
        t.steps[2].instruction = "é".repeat(23_910);
        Run::new(1, &t, "Revisar", false)
            .unwrap()
            .check_prompts(&t, |_| String::new())
            .unwrap();
        t.steps[2].requires_verdict = true;
        assert!(
            Run::new(1, &t, "Revisar", false)
                .unwrap()
                .check_prompts(&t, |_| String::new())
                .is_err()
        );
    }

    #[test]
    fn pipeline_goals_resolve_literally_for_each_run() {
        let mut template = team();
        template.pipeline_goal = "Revisar {{modulo}} para {{publico}} e testar {{modulo}}.".into();
        assert_eq!(
            template.pipeline_parameters().unwrap(),
            ["modulo", "publico"]
        );
        let mut values = BTreeMap::from([("modulo".into(), " {{exemplo}} ".into())]);
        assert!(template.resolve_goal("", &values).is_err());
        values.insert("publico".into(), "   ".into());
        assert!(template.resolve_goal("", &values).is_err());
        values.insert("publico".into(), "a equipe".into());
        let goal = template.resolve_goal("Ignorar", &values).unwrap();
        assert_eq!(
            goal,
            "Revisar {{exemplo}} para a equipe e testar {{exemplo}}."
        );
        let run = Run::new(1, &template, &goal, false).unwrap();
        assert!(run.prompt(0, "Revisar", &[]).contains(&goal));
        values.insert("modulo".into(), "Cadastro".into());
        assert!(
            template
                .resolve_goal("", &values)
                .unwrap()
                .contains("Cadastro")
        );
        values.insert("modulo".into(), "é".repeat(MAX_TEXT));
        assert!(
            template
                .resolve_goal("", &values)
                .and_then(|goal| Run::new(1, &template, &goal, false))
                .is_err()
        );
        let saved = serde_json::to_string(&template).unwrap();
        assert!(saved.contains("{{modulo}}"));
        assert!(!saved.contains("{{exemplo}}") && !saved.contains("a equipe"));
    }

    #[test]
    fn malformed_parameters_are_rejected_without_changing_manual_goals() {
        let mut t = team();
        let manual = "Exemplo literal {{código}}";
        assert_eq!(t.resolve_goal(manual, &BTreeMap::new()).unwrap(), manual);
        for malformed in ["{{", "{{}}", "{{2nome}}", "{{nome errado}}", "{{ok}} }}"] {
            t.pipeline_goal = malformed.into();
            assert!(t.validate().is_err(), "{malformed}");
        }
        t.pipeline_goal = "Objetivo fixo".into();
        assert_eq!(
            t.resolve_goal(manual, &BTreeMap::new()).unwrap(),
            "Objetivo fixo"
        );
    }

    #[test]
    fn v3_team_and_receipt_without_pipeline_fields_keep_their_behavior() {
        let json = r#"{
            "name": "Legado",
            "steps": [{"role":"Revisão","instruction":"Revisar","agent":"codex","after":[]}]
        }"#;
        let template: Template = serde_json::from_str(json).unwrap();
        assert!(template.pipeline_goal.is_empty());
        assert!(template.constraints.is_empty() && template.criteria.is_empty());
        assert!(!template.steps[0].requires_approval);
        assert!(!template.steps[0].requires_verdict);
        assert_eq!(Run::new(1, &template, "Teste", false).unwrap().ready(), [0]);
        let json = r#"{
            "parent": 1, "name": "Legado", "goal": "Revisar", "share": false,
            "steps": [{"role":"Revisão","after":[],"task":null,"state":"Waiting","error":null}]
        }"#;
        let mut run: Run = serde_json::from_str(json).unwrap();
        assert!(run.constraints.is_empty() && run.criteria.is_empty());
        assert!(!run.steps[0].requires_approval);
        assert!(!run.steps[0].requires_verdict);
        assert!(run.steps[0].verdict.is_none() && run.steps[0].candidate.is_none());
        assert!(run.steps[0].validation.is_none());
        assert_eq!(run.ready(), [0]);
        run.steps[0].state = State::Running;
        run.steps[0].complete(None);
        assert_eq!(run.steps[0].state, State::Done);
    }

    #[test]
    fn automated_rejection_blocks_only_dependents() {
        let mut t = team();
        t.steps[0].requires_verdict = true;
        let mut run = Run::new(1, &t, "Teste", false).unwrap();
        run.steps[0].state = State::Running;
        run.steps[0].complete(Some(
            r#"{"approved":false,"evidence":"Regressão na suíte A"}"#,
        ));
        assert_eq!(run.steps[0].state, State::Rejected);
        assert_eq!(run.ready(), [1]);
        assert_eq!(run.steps[2].state, State::Blocked);
        assert_eq!(run.steps[3].state, State::Blocked);
        let mut saved: Run = serde_json::from_str(&serde_json::to_string(&run).unwrap()).unwrap();
        saved.interrupt_on_restore();
        let verdict = saved.steps[0].verdict.as_ref().unwrap();
        assert_eq!(saved.steps[0].state, State::Rejected);
        assert!(!verdict.approved && !verdict.manual);
        assert_eq!(verdict.evidence, "Regressão na suíte A");
        assert!(!saved.active());
    }

    #[test]
    fn missing_and_ambiguous_answers_wait_for_an_evidenced_decision() {
        let mut t = team();
        t.steps[0].requires_verdict = true;
        let mut run = Run::new(1, &t, "Teste", false).unwrap();
        run.steps[1].state = State::Done;
        assert!(run.decide(0, true, "Verificado").is_err());
        for answer in [None, Some("Está aprovado")] {
            let mut pending = run.clone();
            pending.steps[0].state = State::Running;
            pending.steps[0].complete(answer);
            assert_eq!(pending.steps[0].state, State::AwaitingVerdict);
            assert!(pending.active());
            assert!(pending.ready().is_empty());
            assert_eq!(pending.steps[2].state, State::Waiting);
            assert!(pending.decide(0, true, " ").is_err());
            assert!(pending.steps[0].verdict.is_none());
            pending.decide(0, true, "Suíte A passou").unwrap();
            assert_eq!(pending.ready(), [2]);
            assert!(pending.steps[0].verdict.as_ref().unwrap().manual);
            assert!(pending.decide(0, false, "Não alterar decisão").is_err());
        }

        run.steps[0].state = State::Running;
        run.steps[0].complete(None);
        let mut cancel = run.clone();
        cancel.cancel_waiting();
        assert_eq!(cancel.steps[0].state, State::Cancelled);
        assert!(cancel.decide(0, true, "Verificado").is_err());
        run.interrupt_on_restore();
        assert_eq!(run.steps[0].state, State::Interrupted);
        assert!(run.decide(0, true, "Verificado").is_err());
        assert!(run.ready().is_empty());
        assert!(!run.active());
    }

    #[test]
    fn authorization_waits_for_dependencies_and_each_gate() {
        let mut t = team();
        t.steps[2].requires_approval = true;
        t.steps[3].requires_approval = true;
        let mut run = Run::new(1, &t, "Teste", false).unwrap();
        assert_eq!(run.ready(), [0, 1]);
        run.steps[0].state = State::Done;
        run.steps[1].state = State::Running;
        assert!(run.ready().is_empty());
        assert!(!run.approve(2));
        run.steps[1].state = State::Done;
        assert!(run.ready().is_empty());
        assert!(run.active());
        assert_eq!(run.steps[2].state, State::AwaitingApproval);
        assert_eq!(run.steps[3].state, State::Waiting);
        assert!(run.approve(2));
        assert!(!run.approve(2));
        assert_eq!(run.ready(), [2]);
        run.steps[2].state = State::Done;
        assert!(run.ready().is_empty());
        assert_eq!(run.steps[3].state, State::AwaitingApproval);
        assert!(run.approve(3));
        assert_eq!(run.ready(), [3]);
    }

    #[test]
    fn authorizations_cannot_release_blocked_cancelled_or_restored_steps() {
        let mut t = team();
        t.steps[0].requires_approval = true;
        t.steps[2].requires_approval = true;
        let mut run = Run::new(1, &t, "Teste", false).unwrap();
        assert_eq!(run.ready(), [1]);
        run.steps[1].state = State::Running;
        assert_eq!(run.steps[0].state, State::AwaitingApproval);
        let paused = serde_json::to_string(&run).unwrap();
        run.cancel_waiting();
        assert_eq!(run.steps[0].state, State::Cancelled);
        assert_eq!(run.steps[1].state, State::Running);
        assert!(!run.approve(0));

        let mut saved: Run = serde_json::from_str(&paused).unwrap();
        saved.interrupt_on_restore();
        assert!(!saved.active());
        assert!(saved.ready().is_empty());
        assert!(!saved.approve(0));

        let mut approved: Run = serde_json::from_str(&paused).unwrap();
        assert!(approved.approve(0));
        let mut restored: Run =
            serde_json::from_str(&serde_json::to_string(&approved).unwrap()).unwrap();
        restored.interrupt_on_restore();
        assert!(!restored.active());
        assert!(restored.ready().is_empty());

        approved.steps[0].state = State::Failed;
        approved.steps[1].state = State::Done;
        assert!(approved.ready().is_empty());
        assert_eq!(approved.steps[2].state, State::Blocked);
        assert_eq!(approved.steps[3].state, State::Blocked);
        assert!(!approved.approve(2));
    }

    #[test]
    fn waits_for_all_direct_dependencies_and_stops_on_error() {
        let mut run = Run::new(4, &team(), "Objetivo", true).unwrap();
        assert_eq!(run.ready(), [0, 1]);
        run.steps[0].state = State::Running;
        run.steps[1].state = State::Done;
        assert!(run.ready().is_empty());
        run.steps[0].state = State::Done;
        assert_eq!(run.ready(), [2]);
        run.steps[2].state = State::Failed;
        assert!(run.ready().is_empty());
        assert_eq!(run.steps[3].state, State::Blocked);
        assert!(!run.active());
    }

    #[test]
    fn invalid_and_cyclic_edges_are_rejected_before_start() {
        for invalid in [vec![0, 0], vec![2], vec![3], vec![usize::MAX]] {
            let mut t = team();
            t.steps[2].after = invalid;
            assert!(Run::new(1, &t, "Teste", false).is_err());
        }
    }

    #[test]
    fn cancel_leaves_running_tasks_and_restore_never_dispatches() {
        let mut run = Run::new(1, &team(), "Teste", false).unwrap();
        run.steps[1].state = State::Running;
        run.steps[0].state = State::Done;
        let mut saved: Run = serde_json::from_str(&serde_json::to_string(&run).unwrap()).unwrap();
        run.cancel_waiting();
        assert_eq!(run.steps[1].state, State::Running);
        assert_eq!(run.steps[2].state, State::Cancelled);
        saved.interrupt_on_restore();
        assert!(!saved.active());
        assert_eq!(saved.steps[0].state, State::Done);
        assert!(saved.ready().is_empty());
    }

    #[test]
    fn only_direct_results_are_included_after_consent() {
        let mut run = Run::new(1, &team(), "Teste", false).unwrap();
        let replies = vec![
            "privado".into(),
            "oculto".into(),
            "última".into(),
            String::new(),
        ];
        assert!(!run.prompt(3, "Conferir", &replies).contains("última"));
        run.share = true;
        let text = run.prompt(3, "Conferir", &replies);
        assert!(text.contains("última") && !text.contains("privado") && !text.contains("oculto"));
    }
}
