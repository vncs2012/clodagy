use super::{App, Folder};
use crate::{
    chat,
    comparison::{Validation, evidence, evidence::Stamp},
    recipe::{self, Kind, Recipe},
    session::{FRAME_DELAY, Launch, Session, Status},
    workspace::{AgentRun, Meta},
};
use eframe::egui;
use std::time::Duration;

impl App {
    pub(super) fn start_team_validation(
        &mut self,
        ctx: &egui::Context,
        project: usize,
        parent: u64,
        folder: &Folder,
        recipe: &Recipe,
        expected: &Stamp,
    ) -> Result<Validation, String> {
        let project_state = self
            .state
            .projects
            .get(project)
            .ok_or("Projeto indisponível.")?;
        if recipe.kind != Kind::Validation || !project_state.recipes.contains(recipe) {
            return Err("A receita aprovada mudou ou saiu deste projeto.".into());
        }
        project_state
            .sessions
            .get(&parent)
            .filter(|meta| !meta.finished && meta.chat.is_some())
            .ok_or("Conversa principal indisponível.")?;
        if Folder::resolve(folder.path()).as_ref().ok() != Some(folder) {
            return Err("A pasta da etapa mudou antes da validação.".into());
        }
        let cwd = recipe.directory(folder.path())?;
        let id = self.state.id();
        let ticket = chat::memory::new_key().map_err(|error| error.to_string())?;
        let args = evidence::team_args(&recipe.command, id, &ticket, folder.path(), expected)?;
        let repaint = ctx.clone();
        let session = Session::new(
            Launch {
                exe: "/bin/sh".into(),
                args,
                cwd: cwd.clone(),
                path: self.catalog.path.clone(),
                history: self.state.history,
                config_home: None,
                validation_lock: Some(self.store.root.join(crate::validation_queue::LOCK_FILE)),
            },
            move || repaint.request_repaint_after(FRAME_DELAY),
        )
        .map_err(|error| error.to_string())?;
        let name = format!("Validação da equipe · {}", recipe.name);
        let mut meta = Meta::new(
            name.clone(),
            AgentRun {
                agent: recipe::AGENT.into(),
                tool: name,
            },
        );
        meta.local_dir = Some(cwd);
        self.state.projects[project].sessions.insert(id, meta);
        self.sessions.insert(id, session);
        self.dirty = true;
        Ok(Validation {
            task: id,
            ticket: Some(ticket),
            head: expected.head.clone(),
            fingerprint: expected.fingerprint.clone(),
            started_at: 0,
            elapsed_ms: None,
            code: None,
            error: None,
        })
    }

    pub(super) fn poll_team_validation(
        &self,
        ctx: &egui::Context,
        record: &mut Validation,
    ) -> bool {
        if record.code.is_some() || record.error.is_some() {
            return true;
        }
        let status = self.sessions.get(&record.task).map(Session::status);
        if status.as_ref().is_some_and(Status::running) {
            ctx.request_repaint_after(Duration::from_millis(350));
            return false;
        }

        let result = evidence::read_team(&self.store.root, record.task);
        if let Err(error) = apply_evidence(record, result, status) {
            record.error = Some(error);
        }
        true
    }
}

fn apply_evidence(
    check: &mut Validation,
    result: std::io::Result<Option<evidence::Observation>>,
    status: Option<Status>,
) -> Result<(), String> {
    let missing = || match status {
        Some(Status::Failed(error)) => error,
        _ => "A receita terminou antes de gravar a evidência.".into(),
    };
    let reading =
        result.map_err(|error| format!("Evidência da receita indisponível ({error})."))?;
    let record = reading
        .filter(|reading| !reading.running)
        .map(|reading| reading.record)
        .filter(|record| {
            record.task == check.task && check.ticket.as_deref() == Some(&record.ticket)
        })
        .ok_or_else(missing)?;

    check.started_at = record.started_at.unwrap_or_default();
    check.elapsed_ms = record
        .run_ms
        .map(|run| run.saturating_add(record.wait_ms.unwrap_or(0)));
    if let Some(error) = record.error.or(record.capture_error) {
        return Err(error);
    }
    if !record.checkout.is_some_and(|candidate| {
        candidate.head == check.head && candidate.fingerprint == check.fingerprint
    }) {
        return Err("A evidência da receita não corresponde ao candidato aprovado.".into());
    }
    check.code = Some(
        record
            .code
            .ok_or("A receita terminou antes de gravar o resultado.")?,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn validation() -> Validation {
        Validation {
            task: 9,
            ticket: Some("ticket".into()),
            head: "head".into(),
            fingerprint: "fingerprint".into(),
            started_at: 0,
            elapsed_ms: None,
            code: None,
            error: None,
        }
    }

    fn observation() -> evidence::Observation {
        evidence::Observation {
            running: false,
            record: evidence::Record {
                task: 9,
                ticket: "ticket".into(),
                checkout: Some(Stamp {
                    head: "head".into(),
                    fingerprint: "fingerprint".into(),
                }),
                capture_error: None,
                queued_at: 2,
                started_at: Some(3),
                wait_ms: Some(15),
                run_ms: Some(25),
                code: Some(0),
                error: None,
            },
        }
    }

    #[test]
    fn applies_the_terminal_code_and_durations_only_for_matching_evidence() {
        let mut check = validation();
        let mut reading = observation();
        reading.record.code = Some(3);
        apply_evidence(&mut check, Ok(Some(reading)), Some(Status::Ended(3))).unwrap();
        assert_eq!(check.code, Some(3));
        assert_eq!(check.started_at, 3);
        assert_eq!(check.elapsed_ms, Some(40));

        check = validation();
        let mut reading = observation();
        reading.record.checkout.as_mut().unwrap().head = "different".into();
        assert!(apply_evidence(&mut check, Ok(Some(reading)), Some(Status::Ended(0))).is_err());
        assert!(check.code.is_none());
    }

    #[test]
    fn missing_incomplete_and_wrong_ticket_cannot_become_successes() {
        let mut check = validation();
        let ended = Some(Status::Ended(0));
        assert!(apply_evidence(&mut check, Ok(None), ended.clone()).is_err());

        let mut reading = observation();
        reading.record.ticket = "another".into();
        assert!(apply_evidence(&mut check, Ok(Some(reading)), ended.clone()).is_err());

        let mut reading = observation();
        reading.record.code = None;
        assert!(apply_evidence(&mut check, Ok(Some(reading)), ended).is_err());
        assert!(check.code.is_none());
    }
}
