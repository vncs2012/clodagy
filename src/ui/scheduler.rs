//! Scheduling is local to this process. Only definitions, due times and
//! receipts are persisted. A restored definition cannot authorize a new send.
mod dispatch;
mod grant;
#[cfg(test)]
mod tests;

use super::App;
use crate::schedule::{self, Permission, Run, Schedule};
use eframe::egui;
use grant::Grant;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::Receiver,
    time::Duration,
};

const PREPARING: &str = "Preparando execução";
const STARTED: &str = "Em execução";
const MISSING: &str = "Agendamento indisponível. Atualize a lista.";
const BUSY: &str = "Aguarde o término da execução em andamento.";
const FUTURE: &str = "Escolha um horário futuro para a próxima execução.";

#[derive(Default)]
pub(super) struct Runtime {
    armed: HashMap<u64, Grant>,
    saving: HashMap<u64, Reservation>,
    running: HashMap<u64, (u64, Grant)>,
    finishing_chats: HashSet<u64>,
    notified: HashSet<u64>,
}

struct Reservation {
    grant: Grant,
    saved: Receiver<Result<(), String>>,
}

impl Runtime {
    pub(super) fn needs_clock(&self) -> bool {
        !self.armed.is_empty()
            || !self.saving.is_empty()
            || !self.running.is_empty()
            || !self.finishing_chats.is_empty()
    }
}

fn due(item: &Schedule, now: i64) -> bool {
    !item.paused && item.next_at.is_some_and(|at| at <= now)
}

// A manual preview before the due time is extra. A pending occurrence is
// consumed once, even after suspend or when several periods were missed.
fn consume(item: &mut Schedule, now: i64, status: &str) {
    if due(item, now) {
        item.next_at = item.recurrence.next_after(now);
    }
    item.record(Run {
        at: now,
        status: status.into(),
        task: None,
    });
}

impl App {
    pub(super) fn restore_schedules(&mut self) {
        for item in &mut self.state.schedules {
            for run in &mut item.history {
                if matches!(run.status.as_str(), PREPARING | STARTED) {
                    run.status = "Interrompida ao fechar. Confira antes de repetir.".into();
                }
            }
        }
    }

    pub(super) fn pending_schedules(&self) -> usize {
        let now = schedule::now();
        self.state
            .schedules
            .iter()
            .filter(|s| due(s, now) && !self.schedule_armed(s.id))
            .count()
    }

    fn schedule_index(&self, id: u64) -> Result<usize, String> {
        let mut matches = self
            .state
            .schedules
            .iter()
            .enumerate()
            .filter(|(_, s)| s.id == id);
        let (index, _) = matches.next().ok_or(MISSING)?;
        if id == 0 || matches.next().is_some() {
            return Err("Identificador de agendamento inválido.".into());
        }
        Ok(index)
    }

    pub(super) fn schedule_busy(&self, id: u64) -> bool {
        self.scheduler.saving.contains_key(&id) || self.scheduler.running.contains_key(&id)
    }

    pub(super) fn schedule_armed(&self, id: u64) -> bool {
        self.scheduler.armed.contains_key(&id)
    }

    pub(super) fn schedule_save(&mut self, mut item: Schedule, trust: bool) -> Result<(), String> {
        let index = if item.id == 0 {
            if self.state.schedules.len() >= schedule::MAX_SCHEDULES {
                return Err(format!(
                    "Você já tem {} agendamentos.",
                    schedule::MAX_SCHEDULES
                ));
            }
            item.id = self
                .state
                .schedules
                .iter()
                .map(|s| s.id)
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or("Não há identificador disponível.")?;
            item.history.clear();
            None
        } else {
            let i = self.schedule_index(item.id)?;
            if self.schedule_busy(item.id) {
                return Err(BUSY.into());
            }
            item.history.clone_from(&self.state.schedules[i].history);
            Some(i)
        };
        let id = item.id;
        let next = item.recurrence.next_after(schedule::now()).ok_or(FUTURE)?;
        item.next_at = (!item.paused).then_some(next);
        let grant = self.schedule_grant(&item)?;
        let automatic = item.permission == Permission::Automatic && !item.paused;
        if automatic {
            self.trust_schedule(&grant, trust)?;
        }
        if let Some(i) = index {
            self.state.schedules[i] = item;
        } else {
            self.state.schedules.push(item);
        }
        self.scheduler.notified.remove(&id);
        self.scheduler.armed.remove(&id);
        if automatic {
            self.scheduler.armed.insert(id, grant);
        }
        self.dirty = true;
        Ok(())
    }

    pub(super) fn schedule_pause(&mut self, id: u64, pause: bool) -> Result<(), String> {
        let i = self.schedule_index(id)?;
        if self.scheduler.saving.contains_key(&id) {
            return Err(BUSY.into());
        }
        let item = &mut self.state.schedules[i];
        if item.paused == pause {
            return Ok(());
        }
        item.next_at = if pause {
            None
        } else {
            Some(item.recurrence.next_after(schedule::now()).ok_or(FUTURE)?)
        };
        item.paused = pause;
        self.scheduler.armed.remove(&id);
        self.scheduler.notified.remove(&id);
        self.dirty = true;
        Ok(())
    }

    pub(super) fn schedule_delete(&mut self, id: u64) -> Result<(), String> {
        let i = self.schedule_index(id)?;
        if self.schedule_busy(id) {
            return Err(BUSY.into());
        }
        self.state.schedules.remove(i);
        self.scheduler.armed.remove(&id);
        self.scheduler.notified.remove(&id);
        self.dirty = true;
        Ok(())
    }

    pub(super) fn schedule_arm(&mut self, id: u64, trust: bool) -> Result<(), String> {
        let item = &self.state.schedules[self.schedule_index(id)?];
        if item.paused || item.permission != Permission::Automatic || item.next_at.is_none() {
            return Err("Revise o modo e a próxima execução.".into());
        }
        if due(item, schedule::now()) {
            return Err("Execute ou pule a ocorrência pendente antes de ativar.".into());
        }
        let grant = self.schedule_grant(item)?;
        self.trust_schedule(&grant, trust)?;
        self.scheduler.armed.insert(id, grant);
        Ok(())
    }

    pub(super) fn schedule_skip(&mut self, id: u64) -> Result<(), String> {
        let i = self.schedule_index(id)?;
        let now = schedule::now();
        if self.schedule_busy(id) || !due(&self.state.schedules[i], now) {
            return Err("Nenhuma ocorrência disponível para pular.".into());
        }
        consume(&mut self.state.schedules[i], now, "Ignorada por você");
        self.scheduler.notified.remove(&id);
        if self.state.schedules[i].next_at.is_none() {
            self.scheduler.armed.remove(&id);
        }
        self.dirty = true;
        Ok(())
    }

    pub(super) fn schedule_run(&mut self, id: u64, trust: bool) -> Result<(), String> {
        let i = self.schedule_index(id)?;
        if self.schedule_busy(id) {
            return Err(BUSY.into());
        }
        let grant = self.schedule_grant(&self.state.schedules[i])?;
        self.trust_schedule(&grant, trust)?;
        self.reserve_schedule(i, grant, schedule::now());
        Ok(())
    }

    pub(super) fn schedule_open(&mut self, task: u64) {
        let Some((index, meta)) = self
            .state
            .projects
            .iter()
            .enumerate()
            .find_map(|(index, p)| Some((index, p.sessions.get(&task)?)))
        else {
            self.notice = Some("A conversa desta execução não está mais disponível.".into());
            return;
        };
        if meta.team_chat.is_some() {
            self.open_dashboard_room(index, task);
        } else {
            self.open_inbox_task(task);
        }
    }

    pub(super) fn poll_schedules(&mut self, ctx: &egui::Context) {
        self.finish_schedules();
        if self.state.schedules.is_empty() {
            return;
        }
        if self.scan.is_none() {
            self.dispatch_saved(ctx);
        }
        let now = schedule::now();
        let mut delay = 60;
        for i in 0..self.state.schedules.len() {
            let item = &self.state.schedules[i];
            if item.paused {
                continue;
            }
            let Some(at) = item.next_at else { continue };
            if at > now {
                delay = delay.min(at.saturating_sub(now));
                continue;
            }
            let id = item.id;
            if !self.schedule_armed(id) {
                if self.scheduler.notified.insert(id) {
                    self.notice = Some(format!(
                        "Agendamento pendente · {} · Painel › Agendamentos",
                        item.name
                    ));
                    ctx.request_repaint();
                }
                continue;
            }
            if self.scan.is_some() || self.schedule_busy(id) || self.schedules.reviewing(id) {
                continue;
            }
            if let Some(grant) = self.scheduler.armed.get(&id).cloned() {
                self.reserve_schedule(i, grant, now);
            }
        }
        if !self.scheduler.saving.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if self
            .state
            .schedules
            .iter()
            .any(|s| !s.paused && s.next_at.is_some_and(|t| t > now))
        {
            ctx.request_repaint_after(Duration::from_secs(delay as u64));
        }
    }
}
