use super::App;
use crate::{
    agents::{self, Agent},
    schedule::Schedule,
    ui::{
        claude_trust::{self, Folder},
        delegation,
    },
};
use std::{os::unix::fs::MetadataExt, path::PathBuf};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Grant {
    pub(super) folder: Option<Folder>,
    pub(super) profiles: Vec<Agent>,
    executables: Vec<Executable>,
}

#[derive(Clone, PartialEq, Eq)]
struct Executable {
    path: PathBuf,
    device: u64,
    inode: u64,
    change: (i64, i64),
}

impl Executable {
    fn identify(agent: &Agent) -> Result<Self, String> {
        let error = || {
            format!(
                "Executável indisponível para {}. Confira Agentes locais.",
                agent.name
            )
        };
        let path =
            agents::validate(agent.exe.as_deref().ok_or_else(error)?).map_err(|_| error())?;
        if agent.target.as_ref().is_some_and(|target| *target != path) {
            return Err("O destino da CLI mudou. Atualize Agentes locais.".into());
        }
        let metadata = path.metadata().map_err(|_| error())?;
        Ok(Self {
            path,
            device: metadata.dev(),
            inode: metadata.ino(),
            change: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

impl App {
    pub(in crate::ui) fn verify_scheduled_member(
        &self,
        parent: u64,
        index: usize,
        profile: &Agent,
    ) -> Result<(), String> {
        if let Some((_, grant)) = self
            .scheduler
            .running
            .values()
            .find(|(task, _)| *task == parent)
            && (grant.profiles.get(index) != Some(profile)
                || grant.executables.get(index) != Some(&Executable::identify(profile)?))
        {
            return Err("A CLI mudou desde a autorização do agendamento. Revise o perfil.".into());
        }
        Ok(())
    }

    pub(super) fn schedule_grant(&self, item: &Schedule) -> Result<Grant, String> {
        if self.scan.is_some() {
            return Err("Aguarde a verificação dos perfis locais.".into());
        }
        item.validate()?;
        item.validate_target(&self.catalog)?;
        let folder = if let Some(dir) = &item.project {
            if !self
                .state
                .projects
                .iter()
                .any(|p| !p.standalone && p.dir == *dir)
            {
                return Err("O projeto não está mais disponível. Edite o agendamento.".into());
            }
            let folder = Folder::resolve(dir).map_err(|_| "Pasta do projeto indisponível.")?;
            if folder.path() != dir {
                return Err("O caminho da pasta mudou. Reabra o projeto.".into());
            }
            Some(folder)
        } else {
            None
        };
        let mut profiles = Vec::new();
        let mut executables = Vec::new();
        for id in item.target.agents() {
            let agent = self
                .catalog
                .agents
                .iter()
                .find(|a| a.id == id && a.ready)
                .ok_or("Perfil local indisponível.")?;
            if !delegation::can_execute(agent, &Default::default()) {
                return Err("Escolha um perfil de conversa sem opções de retomada.".into());
            }
            executables.push(Executable::identify(agent)?);
            profiles.push(agent.clone());
        }
        Ok(Grant {
            folder,
            profiles,
            executables,
        })
    }

    pub(in crate::ui) fn schedule_needs_trust(&self, item: &Schedule) -> bool {
        item.target.agents().any(|id| {
            self.catalog
                .agents
                .iter()
                .any(|a| a.id == id && a.family == "claude")
        }) && item
            .project
            .as_deref()
            .and_then(|p| Folder::resolve(p).ok())
            .is_none_or(|folder| !self.claude_trusted.contains(&folder))
    }

    pub(super) fn trust_schedule(&mut self, grant: &Grant, trust: bool) -> Result<(), String> {
        if grant.profiles.iter().any(|a| a.family == "claude") {
            let folder = grant.folder.as_ref().ok_or(claude_trust::REQUIRED)?;
            if !self.claude_trusted.contains(folder) {
                if !trust {
                    return Err(claude_trust::REQUIRED.into());
                }
                self.claude_trusted.insert(folder.clone());
            }
        }
        Ok(())
    }
}
