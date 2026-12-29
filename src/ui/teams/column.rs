//! A desktop gesture authorizes exactly one card. No dispatch is inferred from
//! a stored status, a restored session, a remote update or an agent message.
use super::{
    Agent, App, Folder, Launch, Run, State, Template, continuity, egui, excerpt, isolation,
};
use crate::comparison::evidence::Stamp;
use crate::team::{
    board::{Card, ColumnMode, Status},
    candidate,
    history::Kind,
    room::Speaker,
};
use std::sync::mpsc::Receiver;
mod plan;

#[derive(Clone, PartialEq)]
pub(super) struct Request {
    pub card: Card,
    pub folder: Folder,
    pub trust: bool,
    pub roles: String,
    team: Template,
    profiles: Vec<Agent>,
    mode: ColumnMode,
}

pub(super) struct Preparing {
    pub request: Request,
    job: Receiver<Result<isolation::Plan, String>>,
}

pub(super) struct Execution {
    pub writer: Option<usize>,
    pub report: bool,
    evidence: String,
    head: Option<String>,
    pub retry_stamp: Option<Stamp>,
}

impl Launch {
    pub(super) fn column_before_commit(&self, i: usize) -> bool {
        self.column
            .as_ref()
            .is_some_and(|c| c.report || c.writer.is_none_or(|w| i < w))
    }
}

impl App {
    fn column_plan(
        &self,
        index: usize,
        id: u64,
        card_id: u64,
    ) -> Result<(Request, Launch, usize), String> {
        let room = self.room_data(index, id).ok_or("Sala indisponível.")?;
        let sibling = self.teams.live.get(&id).is_some_and(|live| {
            live.column.is_some() && live.team.runs_skill() && room.board.column_running
        });
        let accepting =
            room.team.runs_skill() && (sibling || self.teams.preparing.contains_key(&id));
        if let Some(reason) = self.team_message_blocked(index, id)
            && (!accepting
                || room.pending
                || self.state.projects[index].sessions[&id].team_finished()
                || self.teams.pending.contains_key(&id)
                || self.chats.get(&id).is_some_and(|c| c.busy))
        {
            return Err(reason.into());
        }
        if self
            .autonomy_status(id)
            .is_some_and(|batch| batch.result.is_none())
        {
            return Err("Aguarde o lote atual.".into());
        }

        let card = room
            .board
            .get(card_id)
            .ok_or("Cartão indisponível.")?
            .clone();
        if !matches!(card.status, Status::Todo | Status::Blocked)
            || room.board.mode == ColumnMode::Manual
        {
            return Err("Mova o cartão para A fazer antes de iniciar outra execução.".into());
        }
        let team = card.models.apply(&room.board.models.apply(&room.team));
        let plan = plan::plan(&team, &card)?;
        let mut launch = self.build_launch(index, id, &plan.team, &card.goal(), true, sibling)?;
        self.check_profiles(&launch)?;
        let trust = launch.profiles.iter().any(|p| p.family == "claude")
            && self.teams.column_trust.get(&id) != Some(&launch.folder);
        let request = Request {
            card: card.clone(),
            folder: launch.folder.clone(),
            trust,
            roles: plan
                .team
                .steps
                .iter()
                .zip(&launch.profiles)
                .map(|(s, agent)| format!("{} · {}", s.role, super::page::executor(s, agent)))
                .collect::<Vec<_>>()
                .join(" → "),
            team,
            profiles: launch.profiles.clone(),
            mode: room.board.mode,
        };
        launch.column = Some(Execution {
            writer: plan.writer,
            report: false,
            evidence: String::new(),
            head: None,
            retry_stamp: None,
        });
        launch.continuity = continuity::Settings::isolated_card(card, plan.member);
        launch.continuity.members = plan.members;
        Ok((request, launch, plan.member))
    }

    /// A queue entry is an explicit, checked desktop gesture. Never reconstruct
    /// these authorizations from saved card states on startup.
    pub(super) fn start_column(
        &mut self,
        ctx: &egui::Context,
        id: u64,
        card: u64,
        confirmed: Option<&Request>,
    ) -> Result<Option<Request>, String> {
        let index = self.state.current;
        if self
            .teams
            .queue
            .get(&id)
            .is_some_and(|q| q.iter().any(|r| r.card.id == card))
            || self
                .teams
                .preparing
                .get(&id)
                .is_some_and(|p| p.request.card.id == card)
        {
            return Err("Este cartão já está na fila.".into());
        }
        let (mut request, _, _) = self.column_plan(index, id, card)?;
        if let Some(previous) = confirmed {
            if &request != previous {
                return Err("O plano mudou. Arraste novamente para conferir.".into());
            }
        } else if request.trust || request.mode == ColumnMode::Confirm {
            return Ok(Some(request));
        }
        if request.trust {
            self.teams.column_trust.insert(id, request.folder.clone());
            request.trust = false;
        }
        self.teams.queue.entry(id).or_default().push(request);
        ctx.request_repaint();
        Ok(None)
    }

    pub(super) fn remove_queued(&mut self, id: u64, card: u64) {
        if let Some(q) = self.teams.queue.get_mut(&id) {
            q.retain(|r| r.card.id != card);
            if q.is_empty() {
                self.teams.queue.remove(&id);
            }
        }
    }

    pub(super) fn waiting_column(&self, index: usize, id: u64, card: &Card) -> Option<String> {
        let room = self.room_data(index, id)?;
        let active = room
            .board
            .active
            .into_iter()
            .chain(room.parallel.keys().copied())
            .collect::<Vec<_>>();
        if !active.is_empty()
            && (!room.team.runs_skill()
                || self
                    .teams
                    .live
                    .get(&id)
                    .is_none_or(|l| l.step_tree(0).is_none()))
        {
            return Some("Execução sequencial".into());
        }
        room.board.waiting_reason(card, &active)
    }

    fn prepare_next(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        id: u64,
    ) -> Result<(), (Request, String)> {
        if self.teams.preparing.contains_key(&id) {
            return Ok(());
        }
        let Some(queue) = self.teams.queue.get(&id) else {
            return Ok(());
        };
        let Some(request) = queue
            .iter()
            .find(|r| self.waiting_column(index, id, &r.card).is_none())
            .cloned()
        else {
            return Ok(());
        };
        self.remove_queued(id, request.card.id);
        let prepare = || -> Result<_, String> {
            let (current, launch, _) = self.column_plan(index, id, request.card.id)?;
            if current != request {
                return Err("Cartão, pasta ou perfil alterado. Confira antes de repetir.".into());
            }
            let folder = request.folder.clone();
            let team = launch.team;
            let storage = self.store.root.clone();
            let source = request.card.source.clone();
            isolation::background(ctx, move || {
                if let Some(source) = source {
                    source.verify_repository(folder.path())?;
                }
                if !candidate::has_repository(folder.path())? {
                    return Ok(isolation::Plan::for_sequence());
                }
                isolation::FullFlowBase::inspect(&folder)?.create(&folder, &storage, &team)
            })
        };
        match prepare() {
            Ok(job) => {
                self.teams.preparing.insert(id, Preparing { request, job });
                Ok(())
            }
            Err(e) => Err((request, e)),
        }
    }

    fn dispatch_column(
        &mut self,
        index: usize,
        id: u64,
        request: &Request,
        work: isolation::Plan,
    ) -> Result<(), String> {
        let card = request.card.id;
        let (current, mut launch, member) = self.column_plan(index, id, card)?;
        if &current != request || self.waiting_column(index, id, &request.card).is_some() {
            return Err(
                "A sala ou o cartão mudou durante o preparo. Confira antes de repetir.".into(),
            );
        }
        launch.parallel = work;
        let sibling = self.teams.live.contains_key(&id);
        if sibling && launch.step_tree(0).is_none() {
            return Err("O trabalho simultâneo exige uma worktree Git separada.".into());
        }
        if launch.profiles.iter().any(|p| p.family == "claude") {
            if self.teams.column_trust.get(&id) != Some(&launch.folder) {
                return Err(crate::ui::claude_trust::REQUIRED.into());
            }
            self.claude_trusted.extend(launch.claude_folders().cloned());
        }
        let run = launch.receipt(id, true)?;
        let room = self.room_data_mut(index, id).ok_or("Sala indisponível.")?;
        let mut board = room.board.clone();
        let focus = board.active.take();
        board.begin_column(card, member)?;
        if sibling {
            board.active = focus;
            room.board = board;
            room.parallel.insert(card, run);
            room.add(
                Speaker::Notice,
                &format!(
                    "Cartão #{card} em paralelo · {} · {}",
                    request.card.title, request.roles
                ),
            );
            self.teams.siblings.insert((id, card), launch);
        } else {
            self.install_room_run(index, id, &launch, run)?;
            self.room_data_mut(index, id).unwrap().board = board;
            self.teams.live.insert(id, launch);
        }
        Ok(())
    }

    /// The focused receipt and its controller move together. A completed
    /// foreground round is archived before promoting the next active card.
    pub(super) fn focus_column(&mut self, id: u64, card: u64) -> bool {
        if !self.teams.siblings.contains_key(&(id, card)) {
            return false;
        }
        let Some(room) = self
            .state
            .projects
            .iter_mut()
            .find_map(|p| p.sessions.get_mut(&id)?.team_chat.as_mut())
        else {
            return false;
        };
        if self.teams.live.contains_key(&id)
            && (room.board.active.is_none() || room.run.is_none() || !room.board.column_running)
        {
            return false;
        }
        let Some(next) = room.parallel.remove(&card) else {
            return false;
        };
        let launch = self.teams.siblings.remove(&(id, card)).unwrap();
        if let Some(previous) = self.teams.live.insert(id, launch) {
            let old = room.board.active.expect("live column");
            room.parallel.insert(old, room.run.replace(next).unwrap());
            self.teams.siblings.insert((id, old), previous);
        } else {
            crate::team::history::replace(&mut room.run, &mut room.history, next);
        }
        room.board.column_running = true;
        room.board.active = Some(card);
        true
    }

    fn column_error(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        id: u64,
        request: &Request,
        reason: &str,
    ) {
        let card = request.card.id;
        if let Some(room) = self.room_data_mut(index, id) {
            if let Some(c) = room.board.cards.iter_mut().find(|c| **c == request.card) {
                c.status = Status::Blocked;
                c.flow_failure = Some(excerpt(reason, 4096));
            }
            room.add(
                Speaker::Notice,
                &format!("Cartão #{card} não iniciado. {reason}"),
            );
            self.notify_column(ctx, index, id, card, false);
            self.dirty = true;
        }
        ctx.request_repaint();
    }

    pub(super) fn poll_columns(&mut self, ctx: &egui::Context) {
        if self.scan.is_some() {
            return;
        }
        let ids = self
            .teams
            .queue
            .keys()
            .chain(self.teams.preparing.keys())
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        for id in ids {
            let Some(index) = self.state.projects.iter().position(|p| {
                p.sessions
                    .get(&id)
                    .is_some_and(|m| m.team_chat.is_some() && !m.team_finished())
            }) else {
                self.teams.queue.remove(&id);
                self.teams.preparing.remove(&id);
                continue;
            };
            if let Some(result) = self
                .teams
                .preparing
                .get(&id)
                .and_then(|p| isolation::receive(&p.job))
            {
                let request = self.teams.preparing.remove(&id).unwrap().request;
                let outcome = result
                    .map_err(|_| "O preparo do cartão foi interrompido.".to_owned())
                    .and_then(|r| r)
                    .and_then(|work| self.dispatch_column(index, id, &request, work));
                if let Err(reason) = outcome {
                    self.column_error(ctx, index, id, &request, &reason);
                }
                self.dirty = true;
                ctx.request_repaint();
            }
            if let Err((request, reason)) = self.prepare_next(ctx, index, id) {
                self.column_error(ctx, index, id, &request, &reason);
            }
        }
    }

    fn retry_column(
        &mut self,
        index: usize,
        id: u64,
        live: &mut Launch,
        run: &Run,
        reason: String,
    ) -> Result<(), String> {
        if live.correction.is_some() {
            return Err(format!(
                "O cartão continuou reprovado após uma correção. {reason}"
            ));
        }
        let budget = self.repeat_budget(run, Kind::Correction)?;
        let writer = live
            .column
            .as_ref()
            .and_then(|c| c.writer)
            .ok_or_else(|| reason.clone())?;
        let stamp = if let Some(tree) = live.step_tree(writer) {
            let actual =
                candidate::capture(&tree.dir)?.ok_or("A worktree perdeu sua versão Git.")?;
            if run.steps[writer]
                .candidate
                .as_ref()
                .is_some_and(|expected| expected != &actual)
            {
                return Err("O candidato mudou após a validação. Confira a worktree.".into());
            }
            Some(actual)
        } else {
            None
        };
        self.check_profiles(live)?;
        let column = live.column.as_mut().unwrap();
        column.retry_stamp = stamp;
        column.evidence.clear();
        column.head = None;
        column.report = false;
        live.correction = Some((writer, reason));
        live.answers.fill(String::new());
        live.checks = Default::default();
        live.coordination = super::orchestration::Coordination::new(
            &live.folder,
            &live.team,
            live.step_tree(0).is_some(),
        );
        let mut next = live.receipt(id, true)?;
        next.info.kind = Kind::Correction;
        next.info.budget = budget;
        self.install_room_run(index, id, live, next)?;
        self.room_data_mut(index, id).unwrap().add(
            Speaker::Notice,
            "Parecer negativo. Corrigindo o cartão e repetindo a validação uma vez.",
        );
        Ok(())
    }

    pub(super) fn finish_column(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        id: u64,
        mut live: Launch,
    ) {
        let Some(run) = self
            .room_data(index, id)
            .and_then(|room| room.run.as_ref())
            .cloned()
        else {
            return;
        };
        let card = live.continuity.card.as_ref().unwrap().id;
        let task = run.steps.iter().rev().find_map(|s| s.owner_task());
        let column = live.column.as_ref().unwrap();
        let rejected = run.steps.iter().find(|s| s.state == State::Rejected);
        let failed = run.steps.iter().find(|s| {
            matches!(
                s.state,
                State::Interrupted | State::Cancelled | State::Failed
            ) || (s.state == State::Blocked && s.error.is_some())
        });
        let outcome = if let Some(s) = failed {
            Err(s.error.clone().unwrap_or_else(|| {
                format!("{} · {}. Confira a conversa.", s.role, s.state.label())
            }))
        } else if let Some(step) = rejected {
            let reason = step
                .verdict
                .as_ref()
                .map(|v| v.evidence.clone())
                .or_else(|| step.error.clone())
                .unwrap_or_else(|| "Parecer negativo.".into());
            match self.retry_column(index, id, &mut live, &run, reason) {
                Ok(()) => {
                    self.teams.live.insert(id, live);
                    ctx.request_repaint();
                    return;
                }
                Err(error) => Err(error),
            }
        } else if run.steps.iter().any(|s| s.state != State::Done) {
            Err("Há etapas incompletas. Confira o fluxo.".into())
        } else if column.report || column.writer.is_none() || live.step_tree(0).is_none() {
            if live.step_tree(0).is_some()
                && run
                    .steps
                    .iter()
                    .any(|s| s.candidate.as_ref() != live.parallel.stamp(0))
            {
                Err("Uma etapa modificou a worktree de um relatório. Revise a conversa.".into())
            } else {
                let mut report = column.evidence.clone();
                for step in &run.steps {
                    if let Some(v) = &step.verdict {
                        report.push_str(&format!("\n{} · {}", step.role, v.evidence));
                    }
                }
                if report.trim().is_empty() {
                    Err("Relatório sem evidências.".into())
                } else {
                    self.room_data_mut(index, id)
                        .unwrap()
                        .board
                        .finish_report(task, excerpt(&report, 8192));
                    Ok(None)
                }
            }
        } else {
            super::rounds::full_flow_review(&live, &run, None).and_then(|mut review| {
                if column
                    .head
                    .as_ref()
                    .is_some_and(|head| head != &review.candidate.head)
                {
                    return Err("O SHA informado pelo agente difere do commit entregue.".into());
                }
                review.steps[column.writer.unwrap()].validation = Some(column.evidence.clone());
                Ok(Some(review))
            })
        };
        let room = self.room_data_mut(index, id).unwrap();
        let approved = outcome.is_ok();
        match outcome {
            Ok(review) => {
                if let Some(review) = review {
                    room.board.finish_flow(task, Some(review), None);
                }
                room.add(
                    Speaker::Notice,
                    &format!("Cartão #{card} pronto para sua revisão."),
                );
            }
            Err(error) => {
                room.board.finish_flow(task, None, Some(&error));
                room.add(
                    Speaker::Notice,
                    &format!("Cartão #{card} bloqueado. {error}"),
                );
            }
        }
        self.dirty = true;
        self.notify_column(ctx, index, id, card, approved);
        ctx.request_repaint();
    }
}
