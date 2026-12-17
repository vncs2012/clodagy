//! A batch is a local permission to start an exact, ordered list of cards.
//! Only the normal round receipts and human-readable notices survive restart.
use super::{Agent, App, Folder, Launch, Run, State, Template, continuity, delegation, page};
use crate::team::{
    autonomy::{self, Item},
    board::Board,
    limits::Limits,
    room::{Room, Speaker},
    routing,
};

#[derive(Clone)]
pub(super) struct Preview {
    pub team: Template,
    pub items: Vec<Item>,
    pub folder: String,
    pub profiles: Vec<String>,
    pub max_cards: usize,
    pub token_limit: u64,
    id: u64,
    location: Folder,
    agents: Vec<Option<Agent>>,
    trusted: bool,
}

impl Preview {
    pub fn needs_trust(&self, items: &[Item]) -> bool {
        !self.trusted
            && items.iter().any(|item| {
                self.agents
                    .get(item.member)
                    .and_then(Option::as_ref)
                    .is_some_and(|a| a.family == "claude")
            })
    }

    fn authorize(&self, id: u64, items: &[Item], tokens: u64) -> Result<(), String> {
        // Only an ordered subsequence of the reviewed board is allowed.
        let mut reviewed = self.items.iter();
        if id != self.id
            || items.is_empty()
            || items.iter().any(|item| {
                !reviewed.any(|suggestion| suggestion.card == item.card)
                    || !matches!(self.agents.get(item.member), Some(Some(_)))
            })
        {
            return Err("A seleção mudou. Confira os cartões e os perfis na prévia.".into());
        }
        if items.len() > self.max_cards {
            return Err(format!("Selecione no máximo {} cartões.", self.max_cards));
        }
        if self.token_limit != 0 && tokens > self.token_limit {
            return Err("O teto do lote ultrapassa o limite da equipe.".into());
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Status {
    pub completed: usize,
    pub total: usize,
    pub tokens: u64,
    pub partial: bool,
    pub limit: u64,
    pub current: Option<String>,
    pub next: Vec<String>,
    pub stopping: bool,
    pub waiting: bool,
    pub result: Option<String>,
}

pub(super) enum Batch {
    Active(Box<Queue>),
    Finished(Status),
}

pub(super) struct Queue {
    plan: Preview,
    completed: usize,
    tokens: u64,
    partial: bool,
    limit: u64,
    stopping: bool,
}

fn card_limit(limits: Limits) -> usize {
    if limits.rounds == 0 {
        autonomy::MAX_CARDS
    } else {
        usize::from(limits.rounds).min(autonomy::MAX_CARDS)
    }
}

/// Zero is the absence of a ceiling. A change to the global configuration can
/// tighten, but never increase, the permission reviewed by the user.
fn stricter(a: u64, b: u64) -> u64 {
    if a == 0 || b == 0 { a.max(b) } else { a.min(b) }
}

impl Queue {
    fn item(&self) -> &Item {
        &self.plan.items[self.completed]
    }

    fn check_limits(&self, limits: Limits) -> Result<(), String> {
        if self.completed >= card_limit(limits) {
            return Err("Limite de rodadas da equipe atingido.".into());
        }
        if let Some(reason) = autonomy::stop_reason(
            self.tokens,
            self.partial,
            stricter(self.limit, limits.tokens),
        ) {
            return Err(reason);
        }
        Ok(())
    }

    fn stage(
        &self,
        room: &Room,
        settings: &continuity::Settings,
        limits: Limits,
    ) -> Result<Board, String> {
        if self.stopping {
            return Err("Lote cancelado antes do envio.".into());
        }
        self.check_limits(limits)?;
        let item = self.item();
        if room.team != self.plan.team
            || room.board.get(item.card.id) != Some(&item.card)
            || settings.card.as_ref().map(|card| card.id) != Some(item.card.id)
            || settings.members != [item.member]
        {
            return Err("A sala mudou. Revise o cartão antes de continuar.".into());
        }
        let mut board = room.board.clone();
        board.begin_as(item.card.id, Some(item.member))?;
        Ok(board)
    }

    fn status(&self, result: Option<String>) -> Status {
        let mut remaining = self.plan.items.iter().skip(self.completed).map(|item| {
            format!(
                "#{} · {} · {}",
                item.card.id, item.card.title, self.plan.team.steps[item.member].role
            )
        });
        let current = if result.is_none() {
            remaining.next()
        } else {
            None
        };
        Status {
            completed: self.completed,
            total: self.plan.items.len(),
            tokens: self.tokens,
            partial: self.partial,
            limit: self.limit,
            current,
            next: if result.is_none() && !self.stopping {
                remaining.collect()
            } else {
                Vec::new()
            },
            stopping: self.stopping && result.is_none(),
            waiting: false,
            result,
        }
    }

    fn record(&mut self, run: &Run, card: Option<u64>) -> Result<(), String> {
        if card != Some(self.item().card.id)
            || run.parent != self.plan.id
            || run.steps.len() != 1
            || run.steps[0].room_member != Some(self.item().member)
        {
            return Err("A rodada não corresponde ao cartão autorizado.".into());
        }
        let step = &run.steps[0];
        // One fresh conversation with exactly one turn per card. Total.partial
        // can also mean an unknown price even with all tokens present.
        let tokens = step.usage.and_then(|usage| usage.tokens);
        self.tokens = self.tokens.saturating_add(tokens.map_or(0, |t| t.total()));
        self.partial |= tokens.is_none() && step.started_task().is_some();
        if step.state == State::Cancelled {
            return Err("Lote cancelado antes de iniciar o cartão.".into());
        }
        if step.state != State::Done {
            return Err(format!(
                "O cartão #{} não foi concluído. Confira o fluxo.",
                self.item().card.id
            ));
        }
        self.completed += 1;
        if self.completed == self.plan.items.len() {
            return Ok(());
        }
        if self.stopping {
            return Err("Parada solicitada. Os cartões restantes foram mantidos.".into());
        }
        Ok(())
    }
}

impl App {
    pub(super) fn autonomy_preview(&self, id: u64) -> Result<Preview, String> {
        let index = self.state.current;
        if let Some(reason) = self.team_message_blocked(index, id) {
            return Err(reason.into());
        }
        let room = self.room_data(index, id).ok_or("Sala indisponível.")?;
        room.team.validate()?;
        let location = self.coordinator_folder(index, id)?;
        let history = self.state.projects[index].sessions[&id]
            .chat
            .as_ref()
            .ok_or("Conversa principal ausente.")?;
        let agents = room
            .team
            .steps
            .iter()
            .enumerate()
            .map(|(i, step)| {
                if !autonomy::eligible(&room.team, i) {
                    return None;
                }
                self.catalog
                    .agents
                    .iter()
                    .find(|a| a.id == step.agent && delegation::can_execute(a, history))
                    .cloned()
            })
            .collect::<Vec<_>>();
        let items = autonomy::suggest_available(&room.team, &room.board, |i| agents[i].is_some());
        if items.is_empty() {
            return Err("Nenhum cartão apto. Use cartões em A fazer e papéis disponíveis sem dependências, liberação, parecer, revisão independente ou skill.".into());
        }
        let profiles = room
            .team
            .steps
            .iter()
            .zip(&agents)
            .map(|(step, agent)| {
                agent
                    .as_ref()
                    .map_or_else(String::new, |agent| page::executor(step, agent))
            })
            .collect();
        Ok(Preview {
            id,
            team: room.team.clone(),
            items,
            folder: location.display(),
            trusted: self.claude_trusted.contains(&location),
            location,
            profiles,
            agents,
            max_cards: card_limit(self.state.team_limits),
            token_limit: self.state.team_limits.tokens,
        })
    }

    fn prepare_autonomous_card(
        &self,
        index: usize,
        plan: &Preview,
        item: &Item,
        grant: bool,
    ) -> Result<(Launch, Run), String> {
        let assignment = routing::for_card(&plan.team, item.member)?;
        if assignment.members != [item.member] {
            return Err("O cartão exige outras etapas. Prepare a rodada manualmente.".into());
        }
        let mut launch =
            self.prepare_team_in(index, plan.id, &assignment.team, &item.card.goal(), true)?;
        if launch.folder != plan.location
            || plan.agents[item.member].as_ref() != launch.profiles.first()
        {
            return Err("A pasta ou o perfil mudou. Confira o lote novamente.".into());
        }
        if !grant && launch.needs_folder_trust(self) {
            return Err(crate::ui::claude_trust::REQUIRED.into());
        }
        self.check_profiles(&launch)?;
        launch.continuity = continuity::Settings::isolated_card(item.card.clone(), item.member);
        let run = launch.receipt(plan.id, false)?;
        Ok((launch, run))
    }

    fn install_autonomous_card(
        &mut self,
        index: usize,
        queue: &Queue,
        launch: Launch,
        run: Run,
    ) -> Result<(), String> {
        let id = queue.plan.id;
        self.install_room_run(index, id, &launch, run)?;
        let notice = format!(
            "Autonomia · cartão {} de {} · #{}",
            queue.completed + 1,
            queue.plan.items.len(),
            queue.item().card.id
        );
        self.room_data_mut(index, id)
            .unwrap()
            .add(Speaker::Notice, &notice);
        self.teams.live.insert(id, launch);
        Ok(())
    }

    pub(super) fn start_autonomy(
        &mut self,
        id: u64,
        preview: &Preview,
        items: Vec<Item>,
        tokens: u64,
    ) -> Result<(), String> {
        let index = self.state.current;
        if let Some(reason) = self.team_message_blocked(index, id) {
            return Err(reason.into());
        }
        let room = self.room_data(index, id).ok_or("Sala indisponível.")?;
        let limits = self.state.team_limits;
        if preview.team != room.team
            || preview.max_cards != card_limit(limits)
            || preview.token_limit != limits.tokens
        {
            return Err("A equipe ou os limites mudaram. Reabra a prévia do lote.".into());
        }
        preview.authorize(id, &items, tokens)?;
        autonomy::validate(&room.team, &room.board, &items)?;
        let grant = preview.needs_trust(&items);
        // Check every selected worker and prompt before mutating even the first card.
        let mut plan = preview.clone();
        plan.items = items;
        let queue = Box::new(Queue {
            plan,
            completed: 0,
            tokens: 0,
            partial: false,
            limit: stricter(tokens, limits.tokens),
            stopping: false,
        });
        let (launch, run) =
            self.prepare_autonomous_card(index, &queue.plan, queue.item(), grant)?;
        for item in &queue.plan.items[1..] {
            self.prepare_autonomous_card(index, &queue.plan, item, grant)?;
        }
        self.install_autonomous_card(index, &queue, launch, run)?;
        if grant {
            self.claude_trusted.insert(queue.plan.location.clone());
        }
        self.teams.autonomy.insert(id, Batch::Active(queue));
        Ok(())
    }

    // Stage the assignment after waiting for capacity, quota or Git. The
    // original board stays untouched unless the CLI turn actually starts.
    pub(super) fn autonomy_dispatch_board(
        &self,
        index: usize,
        id: u64,
        live: &Launch,
    ) -> Result<Option<Board>, String> {
        if !live.continuity.deferred_card {
            return Ok(None);
        }
        let Some(Batch::Active(queue)) = self.teams.autonomy.get(&id) else {
            return Err("O lote perdeu a autorização. Revise o quadro.".into());
        };
        let room = self.room_data(index, id).ok_or("Sala indisponível.")?;
        queue
            .stage(room, &live.continuity, self.state.team_limits)
            .map(Some)
    }

    fn next_autonomous_card(&mut self, index: usize, queue: &mut Queue) -> Result<(), String> {
        let id = queue.plan.id;
        queue.limit = stricter(queue.limit, self.state.team_limits.tokens);
        queue.check_limits(self.state.team_limits)?;
        if let Some(reason) = self.team_message_blocked(index, id) {
            return Err(reason.into());
        }
        let room = self.room_data(index, id).ok_or("Sala indisponível.")?;
        if room.team != queue.plan.team {
            return Err("A equipe mudou. Confira os papéis.".into());
        }
        autonomy::validate(
            &room.team,
            &room.board,
            &queue.plan.items[queue.completed..],
        )?;
        let (launch, run) =
            self.prepare_autonomous_card(index, &queue.plan, queue.item(), false)?;
        self.install_autonomous_card(index, queue, launch, run)
    }

    pub(super) fn advance_autonomy(&mut self, index: usize, id: u64, card: Option<u64>) {
        if !matches!(self.teams.autonomy.get(&id), Some(Batch::Active(_))) {
            return;
        }
        let Some(Batch::Active(mut queue)) = self.teams.autonomy.remove(&id) else {
            return;
        };
        let Some(run) = self.room_data(index, id).and_then(|r| r.run.as_ref()) else {
            return;
        };
        let outcome = queue.record(run, card);
        let result = match outcome {
            Err(reason) => reason,
            Ok(()) if queue.completed == queue.plan.items.len() => "Lote concluído.".to_owned(),
            Ok(()) => match self.next_autonomous_card(index, &mut queue) {
                Ok(()) => {
                    self.teams.autonomy.insert(id, Batch::Active(queue));
                    return;
                }
                Err(reason) => reason,
            },
        };
        let notice = format!(
            "Autonomia · {} de {} concluídos · {} tokens{} · {result}",
            queue.completed,
            queue.plan.items.len(),
            queue.tokens,
            if queue.partial {
                " (medição parcial)"
            } else {
                ""
            }
        );
        self.room_data_mut(index, id)
            .unwrap()
            .add(Speaker::Notice, &notice);
        self.teams
            .autonomy
            .insert(id, Batch::Finished(queue.status(Some(result))));
        self.dirty = true;
    }

    pub(super) fn autonomy_status(&self, id: u64) -> Option<Status> {
        self.autonomy_status_in(self.state.current, id)
    }

    pub(super) fn autonomy_status_in(&self, index: usize, id: u64) -> Option<Status> {
        match self.teams.autonomy.get(&id)? {
            Batch::Finished(status) => Some(status.clone()),
            Batch::Active(queue) => {
                let mut status = queue.status(None);
                status.limit = stricter(status.limit, self.state.team_limits.tokens);
                if let Some(room) = self.room_data(index, id) {
                    status.waiting = room.board.active.is_none();
                    if let Some(tokens) = room
                        .run
                        .as_ref()
                        .and_then(|run| run.steps.first()?.usage?.tokens)
                    {
                        status.tokens = status.tokens.saturating_add(tokens.total());
                    }
                }
                Some(status)
            }
        }
    }

    pub(super) fn stop_autonomy(&mut self, id: u64) {
        self.stop_autonomy_in(self.state.current, id);
    }

    pub(super) fn stop_autonomy_in(&mut self, index: usize, id: u64) {
        if let Some(Batch::Active(queue)) = self.teams.autonomy.get_mut(&id) {
            queue.stopping = true;
            if let Some(room) = self.room_data_mut(index, id)
                && room.board.active.is_none()
                && let Some(run) = &mut room.run
            {
                run.cancel_waiting();
                self.dirty = true;
            }
        }
    }

    pub(super) fn dismiss_autonomy(&mut self, id: u64) {
        if matches!(self.teams.autonomy.get(&id), Some(Batch::Finished(_))) {
            self.teams.autonomy.remove(&id);
        }
    }
}

#[cfg(test)]
mod tests;
