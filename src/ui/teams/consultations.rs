//! A helper borrows the caller's slot until the answer comes back.
//! Only a reviewed chat round owns this capability. Nothing here is serialized.
use super::*;
use crate::{
    chat::{History, meter::Total},
    team::{
        Step,
        consult::{self, Request},
        limits::Budget,
        room::{Post, Speaker},
    },
};

const MAX_DEPTH: usize = 2;

#[cfg(test)]
mod tests;

pub(super) struct Helper {
    pub(super) member: usize,
    pub(super) step: Step,
    pub(super) profile: Agent,
    pub(super) enabled: bool,
}

impl Helper {
    fn matches(&self, other: &Self) -> bool {
        self.member == other.member && self.profile == other.profile && self.step == other.step
    }
}

#[derive(Default)]
pub(super) struct Consultations {
    pub(super) helpers: Vec<Helper>,
    // A mention or coordinator plan can reorder the original room members.
    chains: HashMap<usize, Chain>,
}

#[derive(Default)]
struct Chain {
    /// Transcript length of the root when this round began.
    start: usize,
    origin: usize,
    stack: Vec<Call>,
    returned: bool,
    finished: Total,
}

struct Call {
    caller: u64,
    request: Request,
    usage: Total,
}

pub(super) enum Transfer {
    Ask(Request),
    Return,
}

impl Chain {
    fn contains(&self, member: usize) -> bool {
        self.origin == member || self.stack.iter().any(|c| c.request.member == member)
    }

    fn next(&self, history: &History) -> Result<Option<Transfer>, String> {
        let answer = delegation::last_answer(history);
        let request = answer.map(consult::parse).transpose()?.flatten();
        if request.is_none() && self.stack.is_empty() && !self.returned {
            return Ok(None);
        }
        // A caller has one question/answer pair before the return. Intervening
        // messages invalidate the automatic handoff.
        let previous = if self.stack.is_empty() { self.start } else { 0 };
        let expected = previous.saturating_add(if self.returned { 4 } else { 2 });
        if history.count() != expected || answer.is_none() {
            return Err("A conversa mudou ou terminou sem resposta durante a consulta.".into());
        }
        if let Some(request) = request {
            if self.contains(request.member) {
                return Err("Esse papel já participou desta consulta. Ciclo interrompido.".into());
            }
            if self.returned || self.stack.len() >= MAX_DEPTH {
                return Err("A consulta atingiu o limite de delegações.".into());
            }
            return Ok(Some(Transfer::Ask(request)));
        }
        Ok((!self.stack.is_empty()).then_some(Transfer::Return))
    }

    // CLI totals include the caller's first turn when it resumes. Count each
    // suspended or finished conversation exactly once.
    fn usage(&self, current: Total) -> Total {
        let mut total = self.finished;
        for entry in &self.stack {
            total.add(entry.usage);
        }
        total.add(current);
        total
    }
}

pub(super) fn snapshot(history: Option<&History>) -> Total {
    let mut usage = history.map(|h| h.meter.total).unwrap_or_default();
    usage.partial |= usage.tokens.is_none();
    usage
}

fn origin(team: &Template, step: &Step) -> Option<usize> {
    if !consult::eligible(step) {
        return None;
    }
    // A direct @mention may have removed a dependency in the proposed plan.
    let mut matching = team
        .steps
        .iter()
        .enumerate()
        .filter(|(_, s)| s.role == step.role);
    let (member, saved) = matching.next()?;
    (matching.next().is_none() && consult::eligible(saved) && saved.agent == step.agent)
        .then_some(member)
}

fn allowed_in_plan(plan: &Template, helper: &Step) -> bool {
    // A helper may be outside a direct @mention. If included, keep every
    // gate added during review, even if the saved role had none.
    plan.steps
        .iter()
        .filter(|s| s.role == helper.role)
        .all(consult::eligible)
}

impl Controller {
    pub(in crate::ui) fn waiting_for_consultation(&self, id: u64) -> bool {
        self.live
            .values()
            .any(|live| live.consultations.waiting(id))
    }
}

impl Consultations {
    pub(super) fn check_prompts(&self, launch: &Launch) -> Result<(), String> {
        for (&i, chain) in &self.chains {
            for helper in self.helpers.iter().filter(|h| h.member != chain.origin) {
                // The actual question is unknown until dispatch. Reject an
                // impossible route now and recheck the exact question later.
                let next = self.options(chain, Some(helper.member));
                let prompt = consult::helper_prompt(
                    &helper.step,
                    &launch.goal,
                    &launch.team.constraints,
                    &launch.team.criteria,
                    "?",
                    &next,
                );
                if prompt.len() + launch.continuity.context(i, &helper.step).len()
                    > crate::chat::MAX_PROMPT_BYTES
                {
                    return Err(format!(
                        "O apoio de {} ultrapassa 64 kB. Reduza o contexto ou desmarque o papel.",
                        helper.step.role
                    ));
                }
            }
        }
        Ok(())
    }

    fn waiting(&self, id: u64) -> bool {
        self.chains
            .values()
            .any(|chain| chain.stack.iter().any(|call| call.caller == id))
    }

    pub(super) fn finish(&mut self, i: usize) {
        self.chains.remove(&i);
    }

    pub(super) fn refresh(&mut self, mut updated: Self) {
        for h in &mut updated.helpers {
            h.enabled = self.helpers.iter().any(|old| old.enabled && old.matches(h));
        }
        *self = updated;
    }

    fn options(&self, chain: &Chain, exclude: Option<usize>) -> Vec<(usize, &str)> {
        self.helpers
            .iter()
            .filter(|h| h.enabled && !chain.contains(h.member) && exclude != Some(h.member))
            .map(|h| (h.member, h.step.role.as_str()))
            .collect()
    }

    pub(super) fn instructions(&self, i: usize) -> String {
        self.chains
            .get(&i)
            .map(|chain| consult::instructions(&self.options(chain, None)))
            .unwrap_or_default()
    }

    pub(super) fn needs_claude(&self, i: usize) -> bool {
        self.chains.get(&i).is_some_and(|chain| {
            self.helpers
                .iter()
                .any(|h| h.enabled && h.profile.family == "claude" && h.member != chain.origin)
        })
    }

    fn helper(&self, member: usize) -> Option<&Helper> {
        self.helpers
            .iter()
            .find(|h| h.member == member && h.enabled)
    }

    fn participant<'a>(
        &'a self,
        i: usize,
        live: &'a Launch,
        call: Option<&Call>,
    ) -> (&'a Step, &'a Agent) {
        match call.and_then(|c| self.helper(c.request.member)) {
            Some(h) => (&h.step, &h.profile),
            None => (&live.team.steps[i], &live.profiles[i]),
        }
    }

    pub(super) fn current<'a>(&'a self, i: usize, live: &'a Launch) -> (&'a str, &'a Agent) {
        let call = self.chains.get(&i).and_then(|c| c.stack.last());
        let (step, profile) = self.participant(i, live, call);
        (&step.role, profile)
    }

    pub(super) fn set_start(&mut self, i: usize, count: usize) {
        if let Some(chain) = self.chains.get_mut(&i) {
            chain.start = count;
        }
    }

    pub(super) fn usage(&self, i: usize, usage: Total) -> Option<Total> {
        let usage = self
            .chains
            .get(&i)
            .map_or(usage, |chain| chain.usage(usage));
        usage.tokens.map(|_| usage)
    }

    pub(super) fn transition(
        &self,
        i: usize,
        history: &History,
    ) -> Option<Result<Transfer, String>> {
        self.chains.get(&i)?.next(history).transpose()
    }
}

impl App {
    pub(super) fn consultation_options(
        &self,
        index: usize,
        id: u64,
        plan: &Template,
    ) -> Consultations {
        let mut options = Consultations::default();
        let meta = &self.state.projects[index].sessions[&id];
        let (Some(room), Some(chat)) = (&meta.team_chat, &meta.chat) else {
            return options;
        };
        for (i, step) in plan.steps.iter().enumerate() {
            if let Some(member) = origin(&room.team, step) {
                options.chains.insert(
                    i,
                    Chain {
                        origin: member,
                        ..Default::default()
                    },
                );
            }
        }
        for (member, step) in room.team.steps.iter().enumerate() {
            if origin(&room.team, step).is_none()
                || !allowed_in_plan(plan, step)
                || !options.chains.values().any(|c| c.origin != member)
            {
                continue;
            }
            if let Some(profile) = self
                .catalog
                .agents
                .iter()
                .find(|a| a.id == step.agent && delegation::can_execute(a, chat))
            {
                options.helpers.push(Helper {
                    member,
                    step: step.clone(),
                    profile: profile.clone(),
                    enabled: false,
                });
            }
        }
        options
    }

    pub(super) fn confirm_consultations(
        &self,
        index: usize,
        id: u64,
        launch: &Launch,
    ) -> Result<Consultations, String> {
        let mut confirmed = self.consultation_options(index, id, &launch.team);
        for choice in launch.consultations.helpers.iter().filter(|h| h.enabled) {
            let helper = confirmed
                .helpers
                .iter_mut()
                .find(|h| h.matches(choice))
                .ok_or("O papel de apoio ou o perfil mudou. Descarte o plano e revise a equipe.")?;
            self.check_profile_quota(&helper.profile, None)?;
            helper.enabled = true;
        }
        confirmed.helpers.retain(|h| h.enabled);
        confirmed
            .chains
            .retain(|_, c| confirmed.helpers.iter().any(|h| h.member != c.origin));
        Ok(confirmed)
    }

    pub(super) fn transfer_consultation(
        &mut self,
        ctx: &egui::Context,
        parent: u64,
        i: usize,
        action: Result<Transfer, String>,
    ) {
        let Some(project) = self
            .state
            .projects
            .iter()
            .position(|p| p.sessions.contains_key(&parent))
        else {
            return;
        };
        let Some(mut live) = self.teams.live.remove(&parent) else {
            return;
        };
        let outcome =
            action.and_then(|transfer| self.handoff(ctx, project, parent, i, &mut live, transfer));
        if outcome.is_err() {
            live.consultations.finish(i);
        }
        // Intermediate messages are already visible in the room. Only the
        // final answer or an interruption needs attention from the user.
        if let Ok((_, post, _)) = &outcome
            && let Some(task) = post.task
            && let Some(meta) = self.state.projects[project].sessions.get_mut(&task)
        {
            meta.set_review(false);
        }
        self.teams.live.insert(parent, live);
        if let Some(room) = self.room_data_mut(project, parent)
            && let Some(run) = room.run.as_mut()
        {
            let receipt = &mut run.steps[i];
            match outcome {
                Ok((task, post, participation)) => {
                    if let Some(link) = participation {
                        receipt.consultations.push(link);
                    }
                    receipt.task = Some(task);
                    room.push(post);
                }
                Err(reason) => {
                    receipt.state = State::Interrupted;
                    receipt.error = Some(format!("Consulta interrompida. {reason}"));
                }
            }
        }
        self.dirty = true;
        ctx.request_repaint();
    }

    fn handoff(
        &mut self,
        ctx: &egui::Context,
        project: usize,
        parent: u64,
        i: usize,
        live: &mut Launch,
        transfer: Transfer,
    ) -> Result<(u64, Post, Option<consult::Participation>), String> {
        let p = &self.state.projects[project];
        let run = p.team_view(Some(parent)).ok_or("Rodada indisponível.")?;
        let current = run.steps[i].task.ok_or("Conversa indisponível.")?;
        let limit = self.state.team_limits.tokens;
        if limit > 0 && Budget::total(run).tokens >= limit {
            return Err("O consumo medido atingiu o limite de tokens da equipe.".into());
        }
        if p.sessions[&parent].finished || self.coordinator_folder(project, parent)? != live.folder
        {
            return Err("A pasta ou a conversa da equipe mudou.".into());
        }
        live.check_consultation_folder(i)?;
        let folder = live.step_folder(i)?;
        let options = &live.consultations;
        let chain = &options.chains[&i];
        let (source, profile) = options.participant(i, live, chain.stack.last());
        let history = self.checked_conversation(project, current, folder, source, profile)?;
        let usage = live.continuity.measured(i, current, Some(history));
        let answer = delegation::last_answer(history).ok_or("A consulta ficou sem resposta.")?;
        let (step, agent, destination, prompt, message) = match &transfer {
            Transfer::Ask(request) => {
                let helper = options
                    .helper(request.member)
                    .ok_or("O papel solicitado não foi autorizado na prévia desta rodada.")?;
                let next = if chain.stack.len() + 1 < MAX_DEPTH {
                    options.options(chain, Some(helper.member))
                } else {
                    Vec::new()
                };
                let mut prompt = consult::helper_prompt(
                    &helper.step,
                    &run.goal,
                    &run.constraints,
                    &run.criteria,
                    &request.task,
                    &next,
                );
                prompt.push_str(live.continuity.context(i, &helper.step));
                (
                    &helper.step,
                    &helper.profile,
                    None,
                    prompt,
                    format!(
                        "{} pediu apoio a {}.\n{}",
                        source.role, helper.step.role, request.task
                    ),
                )
            }
            Transfer::Return => {
                let (call, ancestors) = chain.stack.split_last().ok_or("Solicitante ausente.")?;
                let (step, agent) = options.participant(i, live, ancestors.last());
                let caller =
                    self.checked_conversation(project, call.caller, folder, step, agent)?;
                let previous = if ancestors.is_empty() { chain.start } else { 0 };
                if caller.count() != previous.saturating_add(2)
                    || delegation::last_answer(caller)
                        .and_then(|s| consult::parse(s).ok().flatten())
                        .as_ref()
                        != Some(&call.request)
                {
                    return Err("A conversa do solicitante mudou durante a consulta.".into());
                }
                let prompt = consult::return_prompt(&source.role, &call.request.task, answer);
                (
                    step,
                    agent,
                    Some(call.caller),
                    prompt,
                    format!("Resposta para {}\n{}", step.role, excerpt(answer, 8192)),
                )
            }
        };
        if prompt.len() > crate::chat::MAX_PROMPT_BYTES {
            return Err("O pedido de apoio ultrapassa 64 kB.".into());
        }
        if !self.catalog.agents.contains(agent)
            || !delegation::can_execute(
                agent,
                p.sessions[&parent]
                    .chat
                    .as_ref()
                    .ok_or("Sala indisponível.")?,
            )
            || (agent.family == "claude" && !self.claude_trusted.contains(folder))
        {
            return Err("O perfil ou a autorização da pasta mudou.".into());
        }
        self.check_profile_quota(agent, live.manual_quota)?;
        let post = Post {
            starts_round: false,
            speaker: Speaker::Member,
            name: source.role.clone(),
            text: message,
            time: crate::chat::now_timestamp(),
            task: Some(current),
            state: None,
        };
        let task = match destination {
            Some(id) => id,
            None => {
                let id = self.create_task(
                    ctx,
                    &agent.id,
                    &format!("Apoio · {}", step.role),
                    Mode::Chat,
                    TaskLocation::Subtask {
                        reserved: None,
                        project,
                        parent: current,
                        isolated: live.step_tree(i).cloned(),
                    },
                    TaskFocus::PreserveDesktop,
                )?;
                let chat = self.state.projects[project]
                    .sessions
                    .get_mut(&id)
                    .and_then(|m| m.chat.as_mut())
                    .ok_or("Conversa de apoio indisponível.")?;
                chat.model.clone_from(&step.model);
                chat.effort.clone_from(&step.effort);
                id
            }
        };
        self.send_message_in(
            project,
            task,
            &agent.id,
            Some(&prompt),
            InputSource::Internal,
            ctx,
        )?;
        if !self.chats.get(&task).is_some_and(|chat| chat.busy) {
            return Err("A autorização da pasta mudou antes do envio.".into());
        }
        let participation = destination.is_none().then(|| consult::Participation {
            caller: current,
            task,
            role: step.role.clone(),
            executor: page::executor(step, agent),
        });
        let chain = live.consultations.chains.get_mut(&i).unwrap();
        match transfer {
            Transfer::Ask(request) => chain.stack.push(Call {
                caller: current,
                request,
                usage,
            }),
            Transfer::Return => {
                chain.finished.add(usage);
                chain.stack.pop();
                chain.returned = true;
            }
        }
        Ok((task, post, participation))
    }

    fn checked_conversation(
        &self,
        project: usize,
        id: u64,
        folder: &Folder,
        step: &Step,
        profile: &Agent,
    ) -> Result<&History, String> {
        let p = &self.state.projects[project];
        let meta = p.sessions.get(&id).ok_or("Conversa indisponível.")?;
        let history = meta.chat.as_ref().ok_or("Conversa indisponível.")?;
        if meta.finished
            || history.agent != profile.id
            || history.profile_limited(profile)
            || history.model != step.model
            || history.effort != step.effort
            || !self.catalog.agents.contains(profile)
            || Folder::resolve(meta.directory(&p.dir)).as_ref().ok() != Some(folder)
            || !self
                .chats
                .get(&id)
                .is_some_and(|c| c.can_consult(folder, profile))
        {
            return Err("A conversa, o perfil ou a pasta mudou durante a consulta.".into());
        }
        Ok(history)
    }
}
