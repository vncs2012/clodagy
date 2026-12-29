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
    pub flow: bool,
    pub base_commit: Option<String>,
    pub base_dirty: bool,
    pub validation_recipes: Vec<crate::recipe::Recipe>,
    base: Option<super::isolation::FullFlowBase>,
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

#[derive(Clone)]
pub(super) struct FlowValidation {
    pub step: usize,
    pub recipe: crate::recipe::Recipe,
}

impl Preview {
    pub fn card_profile(&self, item: &Item, member: usize) -> String {
        if item.card.models.0.contains_key(&member)
            && let Some(agent) = self.agents[member].as_ref()
        {
            return page::executor(&item.card.models.apply(&self.team).steps[member], agent);
        }
        self.profiles[member].clone()
    }

    pub fn needs_trust(&self, items: &[Item]) -> bool {
        // Worktrees have fresh directory identities even when the room is trusted.
        (self.flow && self.agents.iter().flatten().any(|a| a.family == "claude"))
            || (!self.trusted
                && items.iter().any(|item| {
                    self.agents
                        .get(item.member)
                        .and_then(Option::as_ref)
                        .is_some_and(|a| a.family == "claude")
                }))
    }

    fn authorize(&self, id: u64, items: &[Item], tokens: u64) -> Result<(), String> {
        // Only an ordered subsequence of the reviewed board is allowed.
        let mut reviewed = self.items.iter();
        if id != self.id
            || items.is_empty()
            || items.iter().any(|item| {
                !reviewed.any(|suggestion| {
                    suggestion.card == item.card && (!self.flow || suggestion.member == item.member)
                }) || !matches!(self.agents.get(item.member), Some(Some(_)))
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
    validation: Option<FlowValidation>,
    preparing: Option<std::sync::mpsc::Receiver<Result<super::isolation::Plan, String>>>,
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
    pub(super) fn is_full_flow(&self) -> bool {
        self.plan.flow
    }
    pub(super) fn flow_validation(&self) -> Option<&FlowValidation> {
        self.validation.as_ref()
    }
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
        if room.board.models.apply(&room.team) != self.plan.team
            || room.board.get(item.card.id) != Some(&item.card)
            || settings.card.as_ref().map(|card| card.id) != Some(item.card.id)
            || if self.plan.flow {
                settings.members != (0..self.plan.team.steps.len()).collect::<Vec<_>>()
            } else {
                settings.members != [item.member]
            }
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
            || if self.plan.flow {
                run.steps.len() != self.plan.team.steps.len()
                    || run
                        .steps
                        .iter()
                        .enumerate()
                        .any(|(i, step)| step.room_member != Some(i))
            } else {
                run.steps.len() != 1 || run.steps[0].room_member != Some(self.item().member)
            }
        {
            return Err("A rodada não corresponde ao cartão autorizado.".into());
        }
        // A missing price is not the same as a missing token count.
        for step in &run.steps {
            let tokens = step.usage.and_then(|usage| usage.tokens);
            self.tokens = self.tokens.saturating_add(tokens.map_or(0, |t| t.total()));
            self.partial |= tokens.is_none() && step.started_task().is_some();
        }
        if run.steps.iter().any(|step| step.state == State::Cancelled) {
            return Err("Lote cancelado antes de iniciar o cartão.".into());
        }
        if run.steps.iter().any(|step| step.state != State::Done) {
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
        let team = room.board.models.apply(&room.team);
        let profiles = team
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
            flow: false,
            base_commit: None,
            base_dirty: false,
            validation_recipes: Vec::new(),
            base: None,
            id,
            team,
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

    pub(super) fn autonomy_flow_preview(&self, id: u64) -> Result<Preview, String> {
        let index = self.state.current;
        if let Some(reason) = self.team_message_blocked(index, id) {
            return Err(reason.into());
        }
        let room = self.room_data(index, id).ok_or("Sala indisponível.")?;
        room.team.validate()?;
        if room.team.runs_skill() || room.team.steps.iter().any(|step| step.requires_approval) {
            return Err("O lote completo exige equipe de papéis sem liberação manual. Remova a liberação ou execute o cartão manualmente.".into());
        }
        if room.team.steps[0].requires_verdict {
            return Err("A primeira etapa deve ser a implementação sem parecer. Configure o parecer em uma etapa posterior.".into());
        }
        if room
            .team
            .steps
            .iter()
            .skip(1)
            .any(|step| step.after.is_empty())
        {
            return Err(
                "Todas as etapas após a implementação devem depender de uma etapa anterior.".into(),
            );
        }
        let location = self.coordinator_folder(index, id)?;
        let history = self.state.projects[index].sessions[&id]
            .chat
            .as_ref()
            .ok_or("Conversa principal ausente.")?;
        let agents: Vec<_> = room
            .team
            .steps
            .iter()
            .map(|step| {
                self.catalog
                    .agents
                    .iter()
                    .find(|agent| agent.id == step.agent && delegation::can_execute(agent, history))
                    .cloned()
            })
            .collect();
        if agents.iter().any(Option::is_none) {
            return Err("Um perfil da equipe está indisponível. Revise a equipe.".into());
        }
        let items = autonomy::suggest_full_flow(&room.team, &room.board);
        if items.is_empty() {
            return Err("Nenhum cartão apto em A fazer.".into());
        }
        let team = room.board.models.apply(&room.team);
        let profiles = team
            .steps
            .iter()
            .zip(&agents)
            .map(|(step, agent)| page::executor(step, agent.as_ref().unwrap()))
            .collect();
        let base = super::isolation::FullFlowBase::inspect(&location)?;
        Ok(Preview {
            flow: true,
            base_commit: Some(base.commit().to_owned()),
            base_dirty: base.dirty(),
            validation_recipes: self.state.projects[index]
                .recipes
                .iter()
                .filter(|recipe| recipe.kind == crate::recipe::Kind::Validation)
                .cloned()
                .collect(),
            base: Some(base),
            id,
            team,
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
        parallel: Option<super::isolation::Plan>,
        validation: Option<&FlowValidation>,
    ) -> Result<(Launch, Run), String> {
        let configured = item.card.models.apply(&plan.team);
        let assignment = if plan.flow {
            None
        } else {
            Some(routing::for_card(&configured, item.member)?)
        };
        if assignment
            .as_ref()
            .is_some_and(|assignment| assignment.members != [item.member])
        {
            return Err("O cartão exige outras etapas. Prepare a rodada manualmente.".into());
        }
        let team = assignment
            .as_ref()
            .map_or(&configured, |assignment| &assignment.team);
        let mut launch = self.prepare_team_in(index, plan.id, team, &item.card.goal(), true)?;
        if plan.flow {
            launch.team.steps[0].instruction.push_str("\n\nAo terminar, crie um commit local com todas as alterações do cartão. Deixe a worktree limpa para testes e revisão. Não faça push nem integre a branch.");
            let validation = validation.ok_or("Selecione uma receita de validação.")?;
            if validation.step == 0
                || !launch
                    .team
                    .steps
                    .get(validation.step)
                    .is_some_and(|step| step.requires_verdict)
                || !self.state.projects[index]
                    .recipes
                    .contains(&validation.recipe)
                || !plan.validation_recipes.contains(&validation.recipe)
            {
                return Err("A receita ou etapa de validação mudou. Revise o lote.".into());
            }
            launch.recipes[validation.step] = Some(validation.recipe.clone());
        }
        if launch.folder != plan.location
            || (!plan.flow && plan.agents[item.member].as_ref() != launch.profiles.first())
            || (plan.flow
                && plan
                    .agents
                    .iter()
                    .map(Option::as_ref)
                    .ne(launch.profiles.iter().map(Some)))
        {
            return Err("A pasta ou o perfil mudou. Confira o lote novamente.".into());
        }
        launch.continuity = if plan.flow {
            launch.parallel = parallel.ok_or("A worktree ainda não foi preparada.")?;
            continuity::Settings::isolated_full_card(
                item.card.clone(),
                item.member,
                plan.team.steps.len(),
            )
        } else {
            continuity::Settings::isolated_card(item.card.clone(), item.member)
        };
        if !grant && launch.needs_folder_trust(self) {
            return Err(crate::ui::claude_trust::REQUIRED.into());
        }
        self.check_profiles(&launch)?;
        let run = launch.receipt(plan.id, false)?;
        Ok((launch, run))
    }

    fn prepare_flow_async(
        &self,
        ctx: &eframe::egui::Context,
        queue: &mut Queue,
    ) -> Result<(), String> {
        let base = queue
            .plan
            .base
            .clone()
            .ok_or("A base do lote não foi revisada.")?;
        let folder = queue.plan.location.clone();
        let storage = self.store.root.clone();
        let team = queue.plan.team.clone();
        let source = queue.item().card.source.clone();
        queue.preparing = Some(super::isolation::background(ctx, move || {
            if let Some(source) = source {
                source.verify_repository(folder.path())?;
            }
            base.create(&folder, &storage, &team)
        })?);
        Ok(())
    }

    pub(super) fn poll_autonomy_preparation(&mut self, ctx: &eframe::egui::Context) {
        let ids: Vec<_> = self
            .teams
            .autonomy
            .iter()
            .filter_map(|(&id, batch)| match batch {
                Batch::Active(queue) if queue.preparing.is_some() => Some(id),
                _ => None,
            })
            .collect();
        for id in ids {
            let Some(Batch::Active(mut queue)) = self.teams.autonomy.remove(&id) else {
                continue;
            };
            let Some(result) = queue.preparing.as_ref().and_then(super::isolation::receive) else {
                self.teams.autonomy.insert(id, Batch::Active(queue));
                continue;
            };
            queue.preparing = None;
            let outcome = (|| {
                let parallel =
                    result.map_err(|_| "O preparo da worktree foi interrompido.".to_owned())??;
                if queue.stopping {
                    return Err("Parada solicitada. A worktree preparada foi preservada.".into());
                }
                let index = self
                    .state
                    .projects
                    .iter()
                    .position(|p| p.sessions.contains_key(&id))
                    .ok_or("Projeto indisponível.")?;
                let room = self.room_data(index, id).ok_or("Sala indisponível.")?;
                queue.check_limits(self.state.team_limits)?;
                autonomy::validate_full_flow(
                    &room.team,
                    &room.board,
                    &queue.plan.items[queue.completed..],
                )?;
                if room.board.models.apply(&room.team) != queue.plan.team {
                    return Err("A equipe mudou. Revise o lote novamente.".into());
                }
                let trusted = queue.plan.needs_trust(&queue.plan.items);
                let (launch, run) = self.prepare_autonomous_card(
                    index,
                    &queue.plan,
                    queue.item(),
                    trusted,
                    Some(parallel),
                    queue.validation.as_ref(),
                )?;
                let approved_folders = trusted
                    .then(|| launch.claude_folders().cloned().collect::<Vec<_>>())
                    .unwrap_or_default();
                self.install_autonomous_card(index, &queue, launch, run)?;
                self.claude_trusted.extend(approved_folders);
                Ok(())
            })();
            match outcome {
                Ok(()) => {
                    self.teams.autonomy.insert(id, Batch::Active(queue));
                }
                Err(error) => {
                    self.teams
                        .autonomy
                        .insert(id, Batch::Finished(queue.status(Some(error))));
                }
            }
            ctx.request_repaint();
        }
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
        ctx: &eframe::egui::Context,
        id: u64,
        preview: &Preview,
        items: Vec<Item>,
        tokens: u64,
        validation: Option<FlowValidation>,
    ) -> Result<(), String> {
        let index = self.state.current;
        if let Some(reason) = self.team_message_blocked(index, id) {
            return Err(reason.into());
        }
        let room = self.room_data(index, id).ok_or("Sala indisponível.")?;
        let limits = self.state.team_limits;
        if preview.team != room.board.models.apply(&room.team)
            || preview.max_cards != card_limit(limits)
            || preview.token_limit != limits.tokens
        {
            return Err("A equipe ou os limites mudaram. Reabra a prévia do lote.".into());
        }
        preview.authorize(id, &items, tokens)?;
        if preview.flow {
            let choice = validation
                .as_ref()
                .ok_or("Escolha uma receita e uma etapa com parecer.")?;
            if choice.step == 0
                || !preview
                    .team
                    .steps
                    .get(choice.step)
                    .is_some_and(|step| step.requires_verdict)
                || !preview.validation_recipes.contains(&choice.recipe)
                || !self.state.projects[index].recipes.contains(&choice.recipe)
            {
                return Err("A receita ou etapa de validação mudou. Revise o lote.".into());
            }
            autonomy::validate_full_flow(&room.team, &room.board, &items)?;
            for item in &items {
                if let Some(source) = &item.card.source {
                    source.verify_repository(preview.location.path())?;
                }
            }
        } else {
            if validation.is_some() {
                return Err("A receita é exclusiva do lote de fluxo completo.".into());
            }
            autonomy::validate(&room.team, &room.board, &items)?;
        }
        let grant = preview.needs_trust(&items);
        // Check every selected worker and prompt before mutating even the first card.
        let mut plan = preview.clone();
        plan.items = items;
        let mut queue = Box::new(Queue {
            plan,
            completed: 0,
            tokens: 0,
            partial: false,
            limit: stricter(tokens, limits.tokens),
            stopping: false,
            validation,
            preparing: None,
        });
        if queue.plan.flow {
            self.prepare_flow_async(ctx, &mut queue)?;
            self.teams.autonomy.insert(id, Batch::Active(queue));
            return Ok(());
        }
        let (launch, run) =
            self.prepare_autonomous_card(index, &queue.plan, queue.item(), grant, None, None)?;
        for item in &queue.plan.items[1..] {
            self.prepare_autonomous_card(index, &queue.plan, item, grant, None, None)?;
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
        run: &Run,
    ) -> Result<Option<Board>, String> {
        if !live.continuity.deferred_card {
            return Ok(None);
        }
        let Some(Batch::Active(queue)) = self.teams.autonomy.get(&id) else {
            return Err("O lote perdeu a autorização. Revise o quadro.".into());
        };
        let room = self.room_data(index, id).ok_or("Sala indisponível.")?;
        if queue.plan.flow && room.board.active == Some(queue.item().card.id) {
            let mut tokens = queue.tokens;
            let mut partial = queue.partial;
            for step in &run.steps {
                let measured = step.usage.and_then(|usage| usage.tokens);
                tokens = tokens.saturating_add(measured.map_or(0, |usage| usage.total()));
                partial |= measured.is_none() && step.started_task().is_some();
            }
            if let Some(reason) = autonomy::stop_reason(
                tokens,
                partial,
                stricter(queue.limit, self.state.team_limits.tokens),
            ) {
                return Err(reason);
            }
            return Ok(None);
        }
        queue
            .stage(room, &live.continuity, self.state.team_limits)
            .map(Some)
    }

    fn next_autonomous_card(
        &mut self,
        ctx: &eframe::egui::Context,
        index: usize,
        queue: &mut Queue,
    ) -> Result<(), String> {
        let id = queue.plan.id;
        queue.limit = stricter(queue.limit, self.state.team_limits.tokens);
        queue.check_limits(self.state.team_limits)?;
        if let Some(reason) = self.team_message_blocked(index, id) {
            return Err(reason.into());
        }
        let room = self.room_data(index, id).ok_or("Sala indisponível.")?;
        if room.board.models.apply(&room.team) != queue.plan.team {
            return Err("A equipe mudou. Confira os papéis.".into());
        }
        if queue.plan.flow {
            autonomy::validate_full_flow(
                &room.team,
                &room.board,
                &queue.plan.items[queue.completed..],
            )?;
            return self.prepare_flow_async(ctx, queue);
        }
        autonomy::validate(
            &room.team,
            &room.board,
            &queue.plan.items[queue.completed..],
        )?;
        let (launch, run) =
            self.prepare_autonomous_card(index, &queue.plan, queue.item(), false, None, None)?;
        self.install_autonomous_card(index, queue, launch, run)
    }

    pub(super) fn advance_autonomy(
        &mut self,
        ctx: &eframe::egui::Context,
        index: usize,
        id: u64,
        card: Option<u64>,
    ) {
        if !matches!(self.teams.autonomy.get(&id), Some(Batch::Active(_))) {
            return;
        }
        let Some(Batch::Active(mut queue)) = self.teams.autonomy.remove(&id) else {
            return;
        };
        let Some(run) = self.room_data(index, id).and_then(|r| r.run.as_ref()) else {
            return;
        };
        let review_valid = !queue.plan.flow || !room_card_not_reviewed(self, index, id, card);
        let previous_completed = queue.completed;
        let outcome = queue.record(run, card);
        let outcome = if review_valid {
            outcome
        } else {
            queue.completed = previous_completed;
            Err("O cartão não possui evidência válida para revisão. Confira o fluxo.".into())
        };
        let result = match outcome {
            Err(reason) => reason,
            Ok(()) if queue.completed == queue.plan.items.len() => "Lote concluído.".to_owned(),
            Ok(()) => match self.next_autonomous_card(ctx, index, &mut queue) {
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
                    if queue.preparing.is_none()
                        && let Some(run) = &room.run
                    {
                        for step in &run.steps {
                            if let Some(tokens) = step.usage.and_then(|usage| usage.tokens) {
                                status.tokens = status.tokens.saturating_add(tokens.total());
                            } else if step.started_task().is_some() {
                                status.partial = true;
                            }
                        }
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
            if queue.preparing.is_none()
                && let Some(room) = self.room_data_mut(index, id)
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

fn room_card_not_reviewed(app: &App, index: usize, id: u64, card: Option<u64>) -> bool {
    card.and_then(|card| app.room_data(index, id)?.board.get(card))
        .is_none_or(|card| {
            card.status != crate::team::board::Status::Review || card.review.is_none()
        })
}

#[cfg(test)]
mod tests;
