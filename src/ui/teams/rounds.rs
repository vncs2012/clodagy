//! A chat round either asks the coordinator or starts with an explicit mention.
//! A proposal is inert until the user reviews the exact workers and folder.
use super::*;
use crate::team::{
    room::{Room, Speaker},
    routing::{self, Decision, Target},
};

pub(super) enum Pending {
    Asking {
        expected: usize,
        request: String,
        summary: bool,
    },
    Review(Box<Review>),
}

pub(super) struct Review {
    pub launch: Launch,
    pub share: bool,
    pub summarize: bool,
    pub selected: usize,
    pub(super) room_team: Template,
    pub(super) room_coordinator: String,
}

impl App {
    pub(super) fn room_data(&self, project: usize, id: u64) -> Option<&Room> {
        self.state
            .projects
            .get(project)?
            .sessions
            .get(&id)?
            .team_chat
            .as_ref()
    }
    pub(super) fn room_data_mut(&mut self, project: usize, id: u64) -> Option<&mut Room> {
        self.state
            .projects
            .get_mut(project)?
            .sessions
            .get_mut(&id)?
            .team_chat
            .as_mut()
    }
    pub(super) fn coordinator(&self, project: usize, id: u64) -> Result<&Agent, String> {
        let meta = self.state.projects[project]
            .sessions
            .get(&id)
            .ok_or("Conversa indisponível.")?;
        let room = meta.team_chat.as_ref().ok_or("Chat indisponível.")?;
        let history = meta.chat.as_ref().ok_or("Conversa indisponível.")?;
        if history.agent != room.coordinator {
            return Err("O perfil da conversa principal foi alterado. Volte ao orquestrador original ou abra um novo chat de equipe.".into());
        }
        self.catalog
            .agents
            .iter()
            .find(|a| a.id == room.coordinator && delegation::can_execute(a, history))
            .ok_or_else(|| "Orquestrador indisponível. Confira o perfil em Agentes locais.".into())
    }

    pub(super) fn coordinator_folder(&self, project: usize, id: u64) -> Result<Folder, String> {
        let p = &self.state.projects[project];
        let meta = p.sessions.get(&id).ok_or("Conversa indisponível.")?;
        Folder::resolve(meta.directory(&p.dir)).map_err(|_| "Pasta da equipe indisponível.".into())
    }

    fn ask_coordinator(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        id: u64,
        request: &str,
        summary: Option<String>,
        remote: bool,
    ) -> Result<(), String> {
        let agent = self.coordinator(index, id)?;
        let target = agent.id.clone();
        if agent.family == "claude"
            && !self
                .claude_trusted
                .contains(&self.coordinator_folder(index, id)?)
        {
            return Err(crate::ui::claude_trust::REQUIRED.into());
        }
        let room = self
            .room_data(index, id)
            .ok_or("Conversa de equipe indisponível.")?;
        let is_summary = summary.is_some();
        let note = if is_summary {
            "Consolide os resultados da rodada.".into()
        } else {
            request.to_owned()
        };
        let prompt = summary.unwrap_or_else(|| routing::planning_prompt(&room.team, request));
        let source = if remote {
            InputSource::RemoteRelay(note)
        } else {
            InputSource::Relay(note)
        };
        self.send_message_in(index, id, &target, Some(&prompt), source, ctx)?;
        let expected = self.state.projects[index].sessions[&id]
            .chat
            .as_ref()
            .unwrap()
            .count()
            + 1;
        self.teams.pending.insert(
            id,
            Pending::Asking {
                expected,
                request: request.to_owned(),
                summary: is_summary,
            },
        );
        Ok(())
    }

    pub(super) fn chat_request(&mut self, ctx: &egui::Context, id: u64) -> Result<(), String> {
        let index = self.state.current;
        let room = self
            .room_data(index, id)
            .ok_or("Conversa de equipe indisponível.")?;
        let text = room.draft.trim().to_owned();
        self.submit_team_message(ctx, index, id, &text, false)?;
        self.room_data_mut(index, id).unwrap().draft.clear();
        Ok(())
    }

    pub(super) fn team_message_blocked(&self, index: usize, id: u64) -> Option<&'static str> {
        let Some(room) = self.room_data(index, id) else {
            return Some("Conversa de equipe indisponível.");
        };
        if self.state.projects[index].sessions[&id].team_finished() {
            return Some("Reabra a equipe antes de iniciar outra rodada.");
        }
        if self.teams.preparing.contains_key(&id)
            || room.pending
            || room.run.as_ref().is_some_and(Run::active)
            || self.teams.pending.contains_key(&id)
            || self.teams.live.contains_key(&id)
            || self.chats.get(&id).is_some_and(|c| c.busy)
        {
            return Some("Aguarde a rodada atual ou cancele as etapas pendentes.");
        }
        None
    }

    pub(super) fn submit_team_message(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        id: u64,
        text: &str,
        remote: bool,
    ) -> Result<(), String> {
        if let Some(reason) = self.team_message_blocked(index, id) {
            return Err(reason.into());
        }
        let room = self.room_data(index, id).unwrap();
        room.team.validate()?;
        let text = text.trim();
        let (target, request) = routing::address(&room.team, text)?;
        if target == Target::Coordinator && !room.team.runs_skill() {
            self.ask_coordinator(ctx, index, id, &request, None, remote)?;
        } else {
            let team = routing::direct(&room.team, target, &request)?;
            self.propose(index, id, team, &request, None)?;
        }
        let room = self.room_data_mut(index, id).unwrap();
        room.add(Speaker::User, text);
        room.pending = true;
        self.dirty = true;
        ctx.request_repaint();
        Ok(())
    }

    pub(super) fn propose_card(&mut self, id: u64, card_id: u64) -> Result<(), String> {
        let index = self.state.current;
        if let Some(reason) = self.team_message_blocked(index, id) {
            return Err(reason.into());
        }
        let room = self.room_data(index, id).ok_or("Sala indisponível.")?;
        let card = room
            .board
            .get(card_id)
            .ok_or("Cartão indisponível.")?
            .clone();
        let member = card.member.ok_or("Selecione o responsável pelo cartão.")?;
        let configured = card.models.apply(&room.board.models.apply(&room.team));
        let team = routing::for_card(&configured, member)?;
        let goal = card.goal();
        self.propose(index, id, team, &goal, Some(card))?;
        let room = self.room_data_mut(index, id).unwrap();
        room.pending = true;
        self.dirty = true;
        Ok(())
    }

    fn propose(
        &mut self,
        index: usize,
        id: u64,
        assignment: routing::Assignment,
        request: &str,
        card: Option<crate::team::board::Card>,
    ) -> Result<(), String> {
        let routing::Assignment { team, members } = assignment;
        let mut launch = self.prepare_team_in(index, id, &team, request, true)?;
        launch.consultations = self.consultation_options(index, id, &team);
        launch.continuity = self.continuity_options(index, id, &launch, members, card)?;
        let room = self.room_data(index, id).ok_or("Sala indisponível.")?;
        let room_team = room.team.clone();
        let room_coordinator = room.coordinator.clone();
        self.teams.pending.insert(
            id,
            Pending::Review(Box::new(Review {
                launch,
                share: false,
                summarize: false,
                selected: 0,
                room_team,
                room_coordinator,
            })),
        );
        Ok(())
    }

    pub(super) fn collect_coordinators(&mut self) {
        if self.teams.pending.is_empty() {
            return;
        }
        let ready = self
            .teams
            .pending
            .iter()
            .filter_map(|(&id, phase)| {
                (matches!(phase, Pending::Asking { .. })
                    && !self.chats.get(&id).is_some_and(|c| c.busy))
                .then_some(id)
            })
            .collect::<Vec<_>>();
        for id in ready {
            let Some(Pending::Asking {
                expected,
                request,
                summary,
            }) = self.teams.pending.remove(&id)
            else {
                continue;
            };
            let Some(index) = self
                .state
                .projects
                .iter()
                .position(|p| p.sessions.contains_key(&id))
            else {
                continue;
            };
            let Some(room) = self.room_data(index, id) else {
                continue;
            };
            let result = self.state.projects[index].sessions[&id]
                .chat
                .as_ref()
                .filter(|h| h.count() == expected && h.agent == room.coordinator)
                .and_then(delegation::last_answer)
                .ok_or_else(|| {
                    "O orquestrador não concluiu o pedido. Abra a conversa principal para conferir."
                        .to_owned()
                })
                .and_then(|reply| {
                    if summary {
                        Ok(Decision::Answer(reply.to_owned()))
                    } else {
                        routing::decide(&room.team, reply)
                    }
                });
            let result = match result {
                Ok(Decision::Plan(team)) => {
                    self.propose(index, id, team, &request, None).map(|_| None)
                }
                Ok(Decision::Answer(answer)) => Ok(Some(answer)),
                Err(e) => Err(e),
            };
            let room = self.room_data_mut(index, id).unwrap();
            room.pending = false;
            match result {
                Ok(Some(answer)) => room.add(Speaker::Coordinator, &answer),
                Ok(None) => room.pending = true,
                Err(reason) => room.add(Speaker::Notice, &reason),
            }
            self.dirty = true;
        }
    }

    pub(super) fn check_round(
        &self,
        index: usize,
        id: u64,
        review: &Review,
    ) -> Result<(Launch, Run), String> {
        let launch = &review.launch;
        let mut checked = self.prepare_team_in(index, id, &launch.team, &launch.goal, true)?;
        if checked.folder != launch.folder || checked.profiles != launch.profiles {
            return Err(
                "A pasta ou os perfis mudaram. Descarte o plano e faça um novo pedido.".into(),
            );
        }
        launch.check_machines(&self.state.projects[index])?;
        checked.machines.clone_from(&launch.machines);
        checked.file_sync.clone_from(&launch.file_sync);
        checked.machines_approved = launch.machines_approved;
        checked.recipes.clone_from(&launch.recipes);
        checked.references.clone_from(&launch.references);
        checked.consultations = self.confirm_consultations(index, id, launch)?;
        self.confirm_continuity(index, id, launch, &mut checked)?;
        checked.consultations.check_prompts(&checked)?;
        self.check_profiles(launch)?;
        let run = launch.receipt(id, review.share)?;
        if review.summarize {
            checked.summarize = Some(self.coordinator(index, id)?.clone());
        }
        Ok((checked, run))
    }

    pub(super) fn begin_round(
        &mut self,
        index: usize,
        id: u64,
        review: &mut Review,
        grant: bool,
    ) -> Result<(), String> {
        let (mut checked, run) = self.check_round(index, id, review)?;
        let launch = &review.launch;
        let summary_trust = checked
            .summarize
            .as_ref()
            .is_some_and(|a| a.family == "claude")
            && !self.claude_trusted.contains(&checked.folder);
        if !grant && (summary_trust || launch.needs_folder_trust(self)) {
            return Err(crate::ui::claude_trust::REQUIRED.into());
        }
        self.install_room_run(index, id, &checked, run)?;
        if grant {
            self.claude_trusted.extend(launch.claude_folders().cloned());
            if summary_trust {
                self.claude_trusted.insert(launch.folder.clone());
            }
        }
        checked.parallel = std::mem::take(&mut review.launch.parallel);
        checked.coordination = std::mem::take(&mut review.launch.coordination);
        self.teams.live.insert(id, checked);
        Ok(())
    }

    pub(super) fn discard_round(
        &mut self,
        index: usize,
        id: u64,
        review: &Review,
        mobile: bool,
    ) -> Result<(), String> {
        let room = self.room_data_mut(index, id).ok_or("Sala indisponível.")?;
        room.pending = false;
        if review.launch.continuity.card.is_none()
            && room.draft.is_empty()
            && let Some(post) = room.posts.back().filter(|p| p.speaker == Speaker::User)
        {
            room.draft = post.text.clone();
        }
        room.add(
            Speaker::Notice,
            if mobile {
                "Plano descartado pelo celular. Nenhum agente da rodada foi iniciado."
            } else {
                "Plano descartado. Nenhum agente da rodada foi iniciado."
            },
        );
        self.dirty = true;
        Ok(())
    }

    /// Publish the checked round atomically. The caller installs its live
    /// controller in the same frame, without changing the desktop selection.
    pub(super) fn install_room_run(
        &mut self,
        index: usize,
        id: u64,
        checked: &Launch,
        run: Run,
    ) -> Result<(), String> {
        let meta = self.state.projects[index]
            .sessions
            .get_mut(&id)
            .ok_or("Conversa principal ausente.")?;
        let room = meta.team_chat.as_mut().ok_or("Conversa indisponível.")?;
        checked.continuity.begin(room)?;
        if let Some(card) = &checked.continuity.card {
            room.add(
                Speaker::User,
                &format!("Cartão #{} · {}", card.id, card.title),
            );
        }
        meta.finished = false;
        let roles = run
            .steps
            .iter()
            .map(|s| s.role.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        let continued = if checked.team.runs_skill() {
            checked.continuity.task(0)
        } else {
            None
        };
        room.start_round(&roles, continued);
        room.pending = false;
        crate::team::history::replace(&mut room.run, &mut room.history, run);
        self.dirty = true;
        Ok(())
    }

    pub(super) fn finish_round(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        id: u64,
        live: Launch,
    ) {
        let validation = match self.teams.autonomy.get(&id) {
            Some(super::autonomy::Batch::Active(queue)) if queue.is_full_flow() => {
                queue.flow_validation().cloned()
            }
            _ => None,
        };
        let full_flow = matches!(
            self.teams.autonomy.get(&id),
            Some(super::autonomy::Batch::Active(queue)) if queue.is_full_flow()
        );
        let review = full_flow.then(|| {
            let run = self
                .room_data(index, id)
                .and_then(|room| room.run.as_ref())
                .ok_or("Rodada do cartão indisponível.")?;
            let validation = validation
                .as_ref()
                .ok_or("Receita revisada indisponível.")?;
            full_flow_review(&live, run, Some(validation))
        });
        let review_missing = review.as_ref().is_some_and(Result::is_err);
        let held = live
            .summarize
            .as_ref()
            .and_then(|agent| self.summary_hold(self.room_data(index, id)?.run.as_ref()?, agent));
        let Some(room) = self.room_data_mut(index, id) else {
            return;
        };
        let Some(run) = room.run.as_ref() else { return };
        let done = run.steps.iter().filter(|s| s.state == State::Done).count();
        let total = run.steps.len();
        let results = run
            .steps
            .iter()
            .zip(live.answers)
            .map(|(s, answer)| (s.role.clone(), answer))
            .collect::<Vec<_>>();
        let errors = run
            .steps
            .iter()
            .filter_map(|step| {
                step.error
                    .as_ref()
                    .map(|e| format!("{} · {}", step.role, e))
            })
            .collect::<Vec<_>>();
        if live.continuity.card.is_some() {
            let task = run.steps.last().and_then(|s| s.owner_task());
            let step_failure = errors.first().map(String::as_str).or_else(|| {
                run.steps.iter().find_map(|step| {
                    step.verdict
                        .as_ref()
                        .filter(|verdict| !verdict.approved)
                        .map(|verdict| verdict.evidence.as_str())
                })
            });
            match review {
                Some(Ok(review)) => room.board.finish_flow(
                    task,
                    Some(review),
                    (done != total)
                        .then(|| step_failure.unwrap_or("Uma etapa do lote não concluiu.")),
                ),
                Some(Err(reason)) => {
                    room.board
                        .finish_flow(task, None, Some(step_failure.unwrap_or(&reason)));
                    room.add(Speaker::Notice, &format!("Cartão bloqueado. {reason}"));
                }
                None => room.board.finish(done == total, task),
            }
        }
        for error in errors {
            room.add(Speaker::Notice, &error);
        }
        if review_missing {
            room.add(Speaker::Notice, "A entrega não foi liberada para revisão.");
        } else if total != done {
            room.add(Speaker::Notice,&format!("Rodada encerrada com {done} de {total} etapas concluídas. Confira o fluxo antes de repetir o pedido."));
        } else if let Some(reason) = held {
            room.add(Speaker::Notice, &reason);
        } else if let Some(agent) = live.summarize {
            let result = if self.coordinator(index, id).ok() == Some(&agent)
                && self.coordinator_folder(index, id).ok().as_ref() == Some(&live.folder)
            {
                self.ask_coordinator(
                    ctx,
                    index,
                    id,
                    &live.goal,
                    Some(routing::summary_prompt(&live.goal, &results)),
                    false,
                )
            } else {
                Err("O perfil ou a pasta mudou. A síntese foi cancelada.".into())
            };
            let room = self.room_data_mut(index, id).unwrap();
            match result {
                Ok(()) => room.pending = true,
                Err(error) => room.add(Speaker::Notice, &error),
            }
        } else {
            room.add(
                Speaker::Notice,
                if total == 1 {
                    "Etapa concluída."
                } else {
                    "Rodada concluída. Você já pode fazer outro pedido."
                },
            );
        }
        self.dirty = true;
        ctx.request_repaint();
    }
}

pub(super) fn full_flow_review(
    live: &Launch,
    run: &Run,
    validation: Option<&super::autonomy::FlowValidation>,
) -> Result<crate::team::board::Review, String> {
    use crate::team::{
        board::{Review, ReviewStep},
        candidate,
    };
    let tree = live.parallel.tree(0).ok_or("Worktree indisponível.")?;
    let folder = live.step_folder(0)?;
    if Folder::resolve(folder.path()).as_ref().ok() != Some(folder) {
        return Err("A pasta da worktree mudou.".into());
    }
    let base = tree.base_commit.as_ref().ok_or("Base indisponível.")?;
    let mut branch = crate::git::local_command(&tree.dir);
    branch.args(["symbolic-ref", "--quiet", "--short", "HEAD"]);
    let (status, actual) = crate::git::capture(branch, 4096)?;
    if !status.success() || String::from_utf8_lossy(&actual).trim() != tree.branch {
        return Err("A branch do cartão mudou.".into());
    }
    let stamp = candidate::capture_flow_commit(&tree.dir, base)?;
    if let Some(validation) = validation {
        let selected = run
            .steps
            .get(validation.step)
            .ok_or("Etapa de validação indisponível.")?;
        if selected.state == State::Done
            && (selected.validation_recipe.as_ref() != Some(&validation.recipe)
                || selected.validation.is_none())
        {
            return Err("A receita selecionada não foi validada.".into());
        }
    }
    for (i, step) in run.steps.iter().enumerate() {
        if live.column_before_commit(i) {
            continue;
        }
        if step.state == State::Done && step.candidate.as_ref() != Some(&stamp) {
            return Err("A versão validada mudou.".into());
        }
        if let Some(validation) = &step.validation
            && (validation.head != stamp.head
                || validation.fingerprint != stamp.fingerprint
                || validation.code != Some(0)
                || validation.error.is_some())
        {
            return Err("A validação não corresponde ao candidato.".into());
        }
    }
    let steps = run
        .steps
        .iter()
        .map(|step| ReviewStep {
            role: step.role.clone(),
            state: step.state.label().into(),
            task: step.task,
            verdict: step.verdict.as_ref().map(|v| v.evidence.clone()),
            validation: step
                .validation
                .as_ref()
                .map(|v| format!("Código {:?} · tarefa #{}", v.code, v.task)),
        })
        .collect();
    Ok(Review {
        worktree: tree.dir.display().to_string(),
        branch: tree.branch.clone(),
        base: tree.base_commit.clone().ok_or("Base indisponível.")?,
        candidate: stamp,
        steps,
    })
}
