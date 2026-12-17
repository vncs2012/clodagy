use super::{App, Grant, PREPARING, Reservation, STARTED, consume, due};
use crate::{
    chat::Outcome,
    schedule::{self, Schedule, Target},
    team::{Run, State},
    ui::{
        TaskFocus,
        conversation::InputSource,
        new_task::{Mode, TaskLocation},
    },
};
use eframe::egui;
use std::sync::mpsc::TryRecvError;

fn scheduled_tasks(parent: u64, run: Option<&Run>) -> impl Iterator<Item = u64> + '_ {
    std::iter::once(parent).chain(
        run.filter(|run| run.parent == parent)
            .into_iter()
            .flat_map(|run| run.steps.iter().filter_map(|step| step.task)),
    )
}

impl App {
    // Advance the calendar before submitting a durable snapshot. A crash after
    // this point leaves a visible receipt, never permission to replay a send.
    pub(super) fn reserve_schedule(&mut self, index: usize, grant: Grant, now: i64) {
        let item = &mut self.state.schedules[index];
        let id = item.id;
        consume(item, now, PREPARING);
        if item.next_at.is_none() {
            self.scheduler.armed.remove(&id);
        }
        self.scheduler.notified.remove(&id);
        self.update_pending_turns();
        let saved = self.submit_confirmed_workspace(|| {});
        self.scheduler
            .saving
            .insert(id, Reservation { grant, saved });
    }

    pub(super) fn dispatch_saved(&mut self, ctx: &egui::Context) {
        if self.scheduler.saving.is_empty() {
            return;
        }
        let ready = self
            .scheduler
            .saving
            .iter()
            .filter_map(|(&id, ticket)| match ticket.saved.try_recv() {
                Err(TryRecvError::Empty) => None,
                result => Some((id, matches!(result, Ok(Ok(()))))),
            })
            .collect::<Vec<_>>();
        for (id, committed) in ready {
            let Some(ticket) = self.scheduler.saving.remove(&id) else {
                continue;
            };
            let Ok(i) = self.schedule_index(id) else {
                continue;
            };
            let item = self.state.schedules[i].clone();
            let launch = if committed {
                self.launch_schedule(ctx, &item, &ticket.grant)
            } else {
                Err("Não foi possível salvar o agendamento. Nenhum pedido enviado.".into())
            };
            let receipt = &mut self.state.schedules[i].history[0];
            match launch {
                Ok(task) => {
                    receipt.task = Some(task);
                    receipt.status = STARTED.into();
                    self.scheduler.running.insert(id, (task, ticket.grant));
                    self.notice = Some(format!("Agendamento iniciado · {}", item.name));
                }
                Err(error) => {
                    receipt.status = format!("Não iniciada · {error}");
                    self.scheduler.armed.remove(&id);
                    self.notice = Some(format!("Agendamento · {} · {error}", item.name));
                }
            }
            self.dirty = true;
            ctx.request_repaint();
        }
    }

    fn launch_schedule(
        &mut self,
        ctx: &egui::Context,
        item: &Schedule,
        grant: &Grant,
    ) -> Result<u64, String> {
        if self.schedule_grant(item)? != *grant {
            return Err("A pasta ou o perfil mudou. Revise o agendamento.".into());
        }
        self.trust_schedule(grant, false)?;
        for profile in &grant.profiles {
            self.check_profile_quota(profile, None)?;
        }
        let location = if let Some(folder) = &grant.folder {
            let i = self
                .state
                .projects
                .iter()
                .position(|p| !p.standalone && p.dir == folder.path())
                .ok_or("Projeto não encontrado.")?;
            TaskLocation::Project(i, None)
        } else {
            TaskLocation::Standalone
        };
        let agent = &grant.profiles.first().ok_or("Perfil indisponível.")?.id;
        let task = self.create_task(
            ctx,
            agent,
            &item.name,
            Mode::Chat,
            location,
            TaskFocus::PreserveDesktop,
        )?;
        let project = self
            .state
            .projects
            .iter()
            .position(|p| p.sessions.contains_key(&task))
            .ok_or("Conversa indisponível.")?;
        let result = match &item.target {
            Target::Task { prompt, .. } => {
                self.send_message_in(project, task, agent, Some(prompt), InputSource::Queued, ctx)
            }
            Target::Team { template, goal } => {
                self.launch_scheduled_team(project, task, template, goal, grant.folder.as_ref())
            }
        };
        if let Err(error) = result {
            // Only this invocation's brand new, empty parent can be discarded.
            self.chats.remove(&task);
            self.state.projects[project].sessions.remove(&task);
            return Err(error);
        }
        Ok(task)
    }

    fn scheduled_result(&self, task: u64) -> Option<&'static str> {
        let Some(meta) = self
            .state
            .projects
            .iter()
            .find_map(|p| p.sessions.get(&task))
        else {
            return Some("Conversa indisponível");
        };
        if let Some(run) = meta.team_chat.as_ref().and_then(|room| room.run.as_ref()) {
            if run.active() {
                return None;
            }
            return Some(if run.steps.iter().all(|step| step.state == State::Done) {
                "Concluída"
            } else if run.steps.iter().any(|step| step.state == State::Cancelled) {
                "Cancelada"
            } else {
                "Encerrada com pendências"
            });
        }
        if self.chats.get(&task).is_some_and(|c| c.busy) {
            return None;
        }
        Some(match meta.chat.as_ref().and_then(|h| h.outcome) {
            Some(Outcome::Completed) => "Concluída",
            Some(Outcome::Failed) => "Falhou",
            Some(Outcome::Interrupted) | None => "Interrompida",
        })
    }

    pub(super) fn finish_schedules(&mut self) {
        if self.scheduler.running.is_empty() && self.scheduler.finishing_chats.is_empty() {
            return;
        }
        let finished = self
            .scheduler
            .running
            .iter()
            .filter_map(|(&id, (task, _))| Some((id, *task, self.scheduled_result(*task)?)))
            .collect::<Vec<_>>();
        for (id, task, status) in finished {
            self.scheduler.running.remove(&id);
            if let Some(project) = self
                .state
                .projects
                .iter()
                .find(|p| p.sessions.contains_key(&task))
            {
                self.scheduler
                    .finishing_chats
                    .extend(scheduled_tasks(task, project.team_view(Some(task))));
            }
            let Ok(i) = self.schedule_index(id) else {
                continue;
            };
            let item = &mut self.state.schedules[i];
            if let Some(receipt) = item.history.iter_mut().find(|r| r.task == Some(task)) {
                receipt.status = status.into();
            }
            if self.notice.as_deref() == Some(&format!("Agendamento iniciado · {}", item.name)) {
                self.notice = Some(format!("Agendamento · {} · {status}", item.name));
            }
            // Overlapping ticks are not a backlog. Keep the next future one.
            let now = schedule::now();
            if self.scheduler.armed.contains_key(&id) && due(item, now) {
                consume(item, now, "Ignorada · execução anterior em andamento");
                if item.next_at.is_none() {
                    self.scheduler.armed.remove(&id);
                }
            }
            self.dirty = true;
        }
        self.release_finished_schedule_chats();
    }

    fn release_finished_schedule_chats(&mut self) {
        self.scheduler.finishing_chats.retain(|task| {
            let Some(chat) = self.chats.get(task).filter(|chat| chat.connected()) else {
                return false;
            };
            let Some(project) = self
                .state
                .projects
                .iter()
                .find(|p| p.sessions.contains_key(task))
            else {
                return false;
            };
            // Closing a tab already releases its connection. A saved queue
            // belongs to the user even while paused.
            if project.dock.find_tab(task).is_some()
                || self.state.dashboard_mosaic.visible().contains(&Some(*task))
                || !project.sessions[task].message_queue.is_empty()
            {
                return false;
            }
            let active_child = project.sessions.iter().any(|(id, meta)| {
                meta.parent_task == Some(*task)
                    && self
                        .chats
                        .get(id)
                        .is_some_and(|chat| chat.directory_in_use())
            });
            if active_child || !chat.idle_for_schedule() {
                return true;
            }
            if let Some(chat) = self.chats.get_mut(task) {
                chat.disconnect();
            }
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{Step, Template};

    #[test]
    fn cleanup_targets_only_the_scheduled_parent_and_its_round_receipts() {
        let team = Template {
            name: "Conferência".into(),
            steps: vec![Step {
                role: "QA".into(),
                agent: "codex".into(),
                instruction: "Validar".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut run = Run::new(5, &team, "Conferir cadastro", false).unwrap();
        assert_eq!(scheduled_tasks(5, Some(&run)).collect::<Vec<_>>(), [5]);
        run.steps[0].task = Some(6);
        assert_eq!(scheduled_tasks(5, Some(&run)).collect::<Vec<_>>(), [5, 6]);
        assert_eq!(scheduled_tasks(3, Some(&run)).collect::<Vec<_>>(), [3]);
    }
}
