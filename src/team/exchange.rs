//! Formato portátil de equipe. Somente os campos declarados aqui atravessam a troca.
use super::{MAX_TEAMS, Step, Template};
use crate::{
    agents::{Agent, Catalog},
    chat::{Adapter, models::Model},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

const FORMAT: &str = "clodagy-team";
const VERSION: u32 = 1;
const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    format: String,
    version: u32,
    team: PortableTeam,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PortableTeam {
    name: String,
    pipeline_goal: String,
    constraints: String,
    criteria: String,
    diagram: Vec<[u16; 2]>,
    steps: Vec<PortableStep>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PortableStep {
    role: String,
    instruction: String,
    after: Vec<usize>,
    requires_approval: bool,
    requires_verdict: bool,
    omit_dependency_results: bool,
    profile: Option<Profile>,
    model: Option<String>,
    effort: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    family: Family,
    name: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Family {
    Codex,
    Claude,
    Agy,
}

impl Family {
    fn parse(family: &str) -> Option<Self> {
        match family {
            "codex" => Some(Self::Codex),
            "claude" => Some(Self::Claude),
            "agy" => Some(Self::Agy),
            _ => None,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Agy => "agy",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex CLI",
            Self::Claude => "Claude Code",
            Self::Agy => "Antigravity CLI",
        }
    }
}

impl Profile {
    fn from_agent(agent: &Agent) -> Option<Self> {
        let family = Family::parse(&agent.family)?;
        let name = if agent.id == family.id() {
            None
        } else {
            Some(
                agent
                    .profile
                    .as_ref()
                    .filter(|name| profile_name(name))?
                    .clone(),
            )
        };
        Some(Self { family, name })
    }
}

fn profile_name(value: &str) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= 96
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
}

fn model_id(value: &str) -> bool {
    value.len() <= 256
        && !value.starts_with('-')
        && !value.starts_with("file:")
        && value.as_bytes().get(1..3).is_none_or(|b| b != b":/")
        && value.split('/').all(|segment| {
            !segment.is_empty()
                && !matches!(segment, "." | "..")
                && segment.bytes().all(|c| {
                    c.is_ascii_alphanumeric()
                        || matches!(c, b'.' | b':' | b'_' | b'-' | b'@' | b'[' | b']' | b'+')
                })
        })
}

fn effort_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 48
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

pub fn local_profiles(catalog: &Catalog) -> impl Iterator<Item = &Agent> {
    catalog
        .agents
        .iter()
        .filter(|a| Family::parse(&a.family).is_some() && Adapter::for_agent(a).is_some())
}

impl Package {
    pub fn new(team: &Template, catalog: &Catalog) -> Result<Self, String> {
        team.validate()?;
        if team.runs_skill() {
            return Err("Este fluxo usa uma instalação local da skill. Importe a skill no computador de destino para gerar o fluxo completo.".into());
        }
        let package = Self {
            format: FORMAT.into(),
            version: VERSION,
            team: PortableTeam {
                name: team.name.clone(),
                pipeline_goal: team.pipeline_goal.clone(),
                constraints: team.constraints.clone(),
                criteria: team.criteria.clone(),
                diagram: team.diagram.clone(),
                steps: team
                    .steps
                    .iter()
                    .map(|step| PortableStep {
                        role: step.role.clone(),
                        instruction: step.instruction.clone(),
                        after: step.after.clone(),
                        requires_approval: step.requires_approval,
                        requires_verdict: step.requires_verdict,
                        omit_dependency_results: step.omit_dependency_results,
                        profile: catalog
                            .agents
                            .iter()
                            .find(|a| a.id == step.agent)
                            .and_then(Profile::from_agent),
                        model: step.model.as_ref().map(|model| model.id.clone()),
                        effort: step.effort.clone(),
                    })
                    .collect(),
            },
        };
        package.validate()?;
        Ok(package)
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let open_error = |error| format!("Não foi possível ler o arquivo. {error}");
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(open_error)?;
        let metadata = file.metadata().map_err(open_error)?;
        if !metadata.is_file() {
            return Err("Escolha um arquivo JSON comum neste computador.".into());
        }
        if metadata.len() > MAX_BYTES as u64 {
            return Err("O arquivo de equipe ultrapassa 2 MiB.".into());
        }
        let mut data = Vec::new();
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut data)
            .map_err(open_error)?;
        Self::decode(&data)
    }

    fn decode(data: &[u8]) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Header {
            format: String,
            version: u32,
        }

        if data.len() > MAX_BYTES {
            return Err("O arquivo de equipe ultrapassa 2 MiB.".into());
        }
        let header: Header = serde_json::from_slice(data)
            .map_err(|_| "Escolha um JSON válido de equipe do Clodagy.".to_owned())?;
        if header.format != FORMAT {
            return Err("Este JSON não está no formato de equipe do Clodagy.".into());
        }
        if header.version != VERSION {
            return Err(format!(
                "Versão de equipe incompatível ({})",
                header.version
            ));
        }
        let package: Self = serde_json::from_slice(data).map_err(|error| {
            format!(
                "Estrutura de equipe inválida na linha {}, coluna {}.",
                error.line(),
                error.column()
            )
        })?;
        package.validate()?;
        Ok(package)
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        if path
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("json"))
        {
            return Err("Informe o nome do arquivo com a extensão .json.".into());
        }
        let mut data = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        data.push(b'\n');
        if data.len() > MAX_BYTES {
            return Err("O arquivo de equipe ultrapassa 2 MiB.".into());
        }
        write_new(path, &data).map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => "Esse arquivo já existe. Escolha outro nome.".into(),
            _ => format!("Não foi possível gravar o arquivo de equipe. {error}"),
        })
    }

    fn validate(&self) -> Result<(), String> {
        self.preview().validate()?;
        if !self.team.diagram.is_empty() && self.team.diagram.len() != self.team.steps.len() {
            return Err("O diagrama precisa ter uma posição para cada etapa.".into());
        }
        for (index, step) in self.team.steps.iter().enumerate() {
            if step
                .profile
                .as_ref()
                .and_then(|p| p.name.as_deref())
                .is_some_and(|name| !profile_name(name))
                || step.model.as_deref().is_some_and(|id| !model_id(id))
                || step.effort.as_deref().is_some_and(|id| !effort_id(id))
            {
                return Err(format!(
                    "Perfil, modelo ou esforço inválido na etapa {}.",
                    index + 1
                ));
            }
        }
        Ok(())
    }

    pub fn preview(&self) -> Template {
        Template {
            name: self.team.name.clone(),
            pipeline_goal: self.team.pipeline_goal.clone(),
            constraints: self.team.constraints.clone(),
            criteria: self.team.criteria.clone(),
            diagram: self.team.diagram.clone(),
            steps: self
                .team
                .steps
                .iter()
                .map(|step| Step {
                    role: step.role.clone(),
                    instruction: step.instruction.clone(),
                    agent: "perfil-local".into(),
                    model: step.model.as_ref().map(|id| Model {
                        id: id.clone(),
                        name: id.clone(),
                        efforts: Vec::new(),
                        default_effort: None,
                        current: false,
                        family_name: None,
                        variant: None,
                    }),
                    effort: step.effort.clone(),
                    after: step.after.clone(),
                    requires_approval: step.requires_approval,
                    requires_verdict: step.requires_verdict,
                    omit_dependency_results: step.omit_dependency_results,
                    skill_entry: None,
                })
                .collect(),
            skill_path: None,
        }
    }

    pub fn source_label(&self, index: usize) -> String {
        let Some(profile) = &self.team.steps[index].profile else {
            return "Sem perfil portátil".into();
        };
        format!(
            "{} · {}",
            profile.family.label(),
            profile.name.as_deref().unwrap_or("Principal")
        )
    }

    pub fn default_mapping(&self, catalog: &Catalog) -> Vec<String> {
        self.team
            .steps
            .iter()
            .map(|step| {
                step.profile
                    .as_ref()
                    .filter(|p| p.name.is_none())
                    .and_then(|p| local_profiles(catalog).find(|a| a.id == p.family.id()))
                    .map_or_else(String::new, |a| a.id.clone())
            })
            .collect()
    }

    pub fn has_local_match(&self, index: usize, catalog: &Catalog) -> bool {
        self.team.steps[index]
            .profile
            .as_ref()
            .is_some_and(|profile| {
                local_profiles(catalog).any(|a| {
                    Profile::from_agent(a).is_some_and(|local| {
                        local.family == profile.family && local.name == profile.name
                    })
                })
            })
    }

    pub fn uses_other_family(&self, index: usize, agent: &Agent) -> bool {
        self.team.steps[index]
            .profile
            .as_ref()
            .is_none_or(|p| p.family.id() != agent.family)
    }

    pub fn apply(
        &self,
        mapping: &[String],
        catalog: &Catalog,
        teams: &mut Vec<Template>,
    ) -> Result<usize, String> {
        if teams.len() >= MAX_TEAMS {
            return Err(format!("Você já tem {MAX_TEAMS} equipes salvas."));
        }
        let mut team = self.preview();
        if mapping.len() != team.steps.len() {
            return Err("Selecione um perfil local para cada etapa.".into());
        }
        for (index, (step, id)) in team.steps.iter_mut().zip(mapping).enumerate() {
            let agent = local_profiles(catalog)
                .find(|agent| agent.id == *id)
                .ok_or_else(|| format!("Selecione um perfil local para a etapa {}.", index + 1))?;
            step.agent = agent.id.clone();
            if self.uses_other_family(index, agent) {
                step.model = None;
                step.effort = None;
            }
        }
        team.name = copy_name(&team.name, teams);
        team.validate()?;
        let index = teams.len();
        teams.push(team);
        Ok(index)
    }
}

fn copy_name(name: &str, teams: &[Template]) -> String {
    let available = |name: &str| {
        let normalized = name.to_lowercase();
        teams
            .iter()
            .all(|team| team.name.trim().to_lowercase() != normalized)
    };
    let base = name.trim();
    if available(base) {
        return base.into();
    }
    for number in 2..=teams.len() + 1 {
        let suffix = format!(" ({number})");
        let prefix: String = base.chars().take(64 - suffix.len()).collect();
        let candidate = format!("{}{suffix}", prefix.trim_end());
        if available(&candidate) {
            return candidate;
        }
    }
    unreachable!("Há mais candidatos que nomes ocupados");
}

fn write_new(path: &Path, data: &[u8]) -> io::Result<()> {
    let temporary = path.with_file_name(format!(
        ".clodagy-equipe-{}.tmp",
        crate::chat::memory::new_key()?
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)?;
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        fs::hard_link(&temporary, path)
    })();
    let _ = fs::remove_file(temporary);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::ConfigHome;
    use serde_json::{Value, json};

    fn agent(family: &str, id: &str, name: Option<&str>) -> Agent {
        Agent {
            family: family.into(),
            id: id.into(),
            profile: name.map(str::to_owned),
            name: family.into(),
            config_home: Some(ConfigHome::Codex("/home/user/.secret-config".into())),
            exe: Some("/home/user/bin/cli".into()),
            target: Some("/usr/local/bin/cli".into()),
            args: vec!["local-profile-token".into()],
            resume: Some("local-session-id".into()),
            version: None,
            diagnostic: "local-diagnostic".into(),
            ready: true,
            structured: true,
            claude_subagent_text: false,
            claude_streaming_text: false,
        }
    }

    fn team_and_profiles() -> (Template, Catalog) {
        let named = "profile:home:codex:projeto";
        let team = Template {
            name: "Oficina".into(),
            pipeline_goal: "Confira {{cadastro}} antes de entregar.".into(),
            constraints: "Verifique o objetivo.".into(),
            criteria: "Registre o resultado.".into(),
            skill_path: Some("/projeto/SKILL.md".into()),
            diagram: vec![[8, 16], [32, 64]],
            steps: vec![
                Step {
                    role: "Preparar".into(),
                    instruction: "Leia as regras.".into(),
                    agent: "codex".into(),
                    ..Default::default()
                },
                Step {
                    role: "Atestar".into(),
                    instruction: "Confira o trabalho.".into(),
                    agent: named.into(),
                    model: Some(Model {
                        id: "gpt-6.2-sol".into(),
                        name: "private-model-caption".into(),
                        efforts: vec!["medium".into()],
                        default_effort: None,
                        current: false,
                        family_name: None,
                        variant: None,
                    }),
                    effort: Some("medium".into()),
                    requires_approval: true,
                    requires_verdict: true,
                    omit_dependency_results: true,
                    after: vec![0],
                    ..Step::default()
                },
            ],
        };
        let catalog = Catalog {
            path: "/home/user/bin".into(),
            agents: vec![
                agent("codex", "codex", None),
                agent("codex", named, Some("projeto")),
                agent("claude", "claude", None),
            ],
        };
        (team, catalog)
    }

    #[test]
    fn imports_only_the_portable_fields_and_creates_a_distinct_team() {
        let (original, catalog) = team_and_profiles();
        let package = Package::new(&original, &catalog).unwrap();
        let data = serde_json::to_string(&package).unwrap();
        for local in [
            "skill_path",
            "SKILL.md",
            "local-profile-token",
            ".secret-config",
            "/home/user",
            "/usr/local",
            "local-session-id",
            "local-diagnostic",
            "private-model-caption",
            "profile:home:codex",
            "approved",
        ] {
            assert!(!data.contains(local), "{local}: {data}");
        }
        let package = Package::decode(data.as_bytes()).unwrap();
        let mut teams = vec![original.clone()];
        let mut mapping = package.default_mapping(&catalog);
        assert_eq!(mapping, ["codex", ""]);
        assert!(package.has_local_match(1, &catalog));
        assert!(package.apply(&mapping, &catalog, &mut teams).is_err());
        assert!(teams == [original.clone()]);
        mapping[1] = "codex".into();
        assert_eq!(package.apply(&mapping, &catalog, &mut teams), Ok(1));
        assert!(teams[0] == original);
        let copy = &teams[1];
        assert_eq!(copy.name, "Oficina (2)");
        assert_eq!(copy.pipeline_parameters().unwrap(), ["cadastro"]);
        assert_eq!(copy.constraints, original.constraints);
        assert_eq!(copy.criteria, original.criteria);
        assert_eq!(copy.diagram, original.diagram);
        assert_eq!(copy.steps[1].after, [0]);
        assert_eq!(copy.steps[1].agent, "codex");
        assert_eq!(copy.steps[1].model.as_ref().unwrap().id, "gpt-6.2-sol");
        assert_eq!(copy.steps[1].effort.as_deref(), Some("medium"));
        assert!(copy.steps[1].requires_approval);
        assert!(copy.steps[1].requires_verdict);
        assert!(copy.steps[1].omit_dependency_results);
        assert!(copy.skill_path.is_none());
    }

    #[test]
    fn maps_to_a_different_local_family_even_when_the_source_is_missing() {
        let (original, mut catalog) = team_and_profiles();
        let package = Package::new(&original, &catalog).unwrap();
        catalog.agents.retain(|a| a.profile.is_none());
        assert!(!package.has_local_match(1, &catalog));
        let mut mapping = package.default_mapping(&catalog);
        assert_eq!(mapping, ["codex", ""]);
        mapping[1] = "claude".into();
        let mut teams = Vec::new();
        assert_eq!(package.apply(&mapping, &catalog, &mut teams), Ok(0));
        let step = &teams[0].steps[1];
        assert_eq!(step.agent, "claude");
        assert!(step.model.is_none());
        assert!(step.effort.is_none());

        catalog.agents[1].ready = false;
        assert!(package.apply(&mapping, &catalog, &mut teams).is_err());
        assert_eq!(teams.len(), 1);
    }

    #[test]
    fn rejects_malformed_oversized_and_unportable_payloads() {
        let (original, catalog) = team_and_profiles();
        let value = serde_json::to_value(Package::new(&original, &catalog).unwrap()).unwrap();
        let check = |mutate: fn(&mut Value), error: &str| {
            let mut invalid = value.clone();
            mutate(&mut invalid);
            match Package::decode(&serde_json::to_vec(&invalid).unwrap()) {
                Err(message) => assert!(message.contains(error), "{message}"),
                Ok(_) => panic!("Aceitou {invalid}"),
            }
        };
        check(|v| v["version"] = json!(2), "Versão");
        check(|v| v["format"] = json!("outra-coisa"), "formato");
        check(
            |v| v["team"]["skill_path"] = json!("/tmp/SKILL.md"),
            "Estrutura",
        );
        check(
            |v| v["team"]["steps"][0]["approved"] = json!(true),
            "Estrutura",
        );
        check(
            |v| v["team"]["steps"][0]["profile"]["name"] = json!("/tmp"),
            "inválido",
        );
        check(
            |v| v["team"]["steps"][0]["model"] = json!("C:/Users/user"),
            "inválido",
        );
        check(
            |v| v["team"]["steps"][0]["after"] = json!([1]),
            "dependências",
        );
        check(|v| v["team"]["diagram"] = json!([[1, 2]]), "diagrama");
        check(
            |v| v["team"]["pipeline_goal"] = json!("{{a inválido}}"),
            "parâmetros",
        );
        assert!(Package::decode(b"{").is_err());
        assert!(Package::decode(&vec![b' '; MAX_BYTES + 1]).is_err());
    }

    #[test]
    fn publishes_once_and_ignores_symlinks_on_import() {
        let (original, catalog) = team_and_profiles();
        let package = Package::new(&original, &catalog).unwrap();
        let root = std::env::temp_dir().join(format!(
            "clodagy-equipe-troca-{}",
            crate::chat::memory::new_key().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let path = root.join("equipe.json");
        package.write(&path).unwrap();
        let original = fs::read(&path).unwrap();
        assert!(package.write(&path).unwrap_err().contains("já existe"));
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(Package::read(&path).is_ok());
        let link = root.join("atalho.json");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(Package::read(&link).is_err());
        assert!(package.write(&link).is_err());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
        fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn portable_bugnaldo_has_no_local_bindings_and_gates_changes() {
    let package = Package::decode(include_bytes!("../../examples/teams/bugnaldo.json")).unwrap();
    let team = package.preview();
    assert_eq!(team.steps.len(), 5);
    assert!(
        package
            .team
            .steps
            .iter()
            .all(|s| s.profile.is_none() && s.model.is_none())
    );
    assert!(team.steps[1].requires_approval);
    assert!(team.steps[2..].iter().all(|s| s.requires_verdict));
    assert_eq!(team.steps[4].after, [1, 2, 3]);
}
