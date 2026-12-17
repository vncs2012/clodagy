use super::{App, Job, Key, Validation, evidence, job, receive};
use crate::ui::Page;
use eframe::egui;
use std::{
    collections::{BTreeSet, HashMap},
    time::{Duration, Instant},
};

type Reading = Result<Option<evidence::Observation>, String>;

struct Request {
    key: Key,
    task: Option<u64>,
    terminal_ended: bool,
}

#[derive(Default)]
pub(super) struct Results {
    visible: Option<u64>,
    read: Option<Job<Vec<(Request, Reading)>>>,
    next: Option<Instant>,
    active: HashMap<Key, u64>,
    terminals: HashMap<Key, u64>,
    observed: HashMap<Key, evidence::Observation>,
    checked: BTreeSet<Key>,
}

impl Results {
    pub(super) fn select(&mut self) {
        self.visible = None;
        self.next = None;
        self.checked.clear();
        self.observed
            .retain(|key, entry| entry.running || self.active.contains_key(key));
    }

    pub(super) fn started(&mut self, key: Key, task: u64) {
        self.active.insert(key, task);
        self.terminals.insert(key, task);
        self.observed.remove(&key);
        self.next = None;
    }

    pub(super) fn busy(&self, key: &Key) -> bool {
        self.active.contains_key(key) || self.observed.get(key).is_some_and(|report| report.running)
    }

    pub(super) fn ready(&self, key: &Key) -> bool {
        self.checked.contains(key)
    }

    pub(super) fn observation(&self, key: &Key) -> Option<&evidence::Observation> {
        self.observed.get(key)
    }

    pub(super) fn terminal(&self, key: &Key) -> Option<u64> {
        self.terminals.get(key).copied()
    }
}

impl App {
    pub(super) fn poll_comparison_results(&mut self, ctx: &egui::Context) {
        let visible = (self.page == Page::Compare)
            .then_some(self.comparison.selected)
            .flatten();
        if let Some(result) = self.comparison.results.read.as_ref().and_then(receive) {
            self.comparison.results.read = None;
            match result {
                Ok(readings) => {
                    for (request, reading) in readings {
                        self.apply_comparison_result(request, reading, visible, ctx);
                    }
                }
                Err(error) => {
                    self.notice = Some(error);
                    self.comparison.results.visible = None;
                }
            }
        }

        let results = &mut self.comparison.results;
        if results.read.is_some() {
            return;
        }
        let mut keys: BTreeSet<_> = results.active.keys().copied().collect();
        keys.extend(
            results
                .observed
                .iter()
                .filter_map(|(&key, record)| record.running.then_some(key)),
        );
        if visible != results.visible {
            results.visible = visible;
            if let Some(id) = visible {
                keys.extend([(id, 0), (id, 1)]);
                results.next = None;
            }
        }
        if keys.is_empty() {
            return;
        }
        let now = Instant::now();
        if let Some(next) = results.next
            && now < next
        {
            ctx.request_repaint_after(next - now);
            return;
        }
        let root = self.store.root.clone();
        let requests: Vec<_> = keys
            .into_iter()
            .map(|key| {
                let task = results.active.get(&key).copied();
                let terminal_ended = task.is_some_and(|id| {
                    self.sessions
                        .get(&id)
                        .is_none_or(|session| !session.status().running())
                });
                Request {
                    key,
                    task,
                    terminal_ended,
                }
            })
            .collect();
        results.read = Some(job(ctx, move || {
            Ok(requests
                .into_iter()
                .map(|request| {
                    let key = request.key;
                    let value = evidence::read(&root, key.0, key.1).map_err(|err| err.to_string());
                    (request, value)
                })
                .collect())
        }));
        results.next = Some(now + Duration::from_millis(350));
    }

    fn apply_comparison_result(
        &mut self,
        request: Request,
        reading: Reading,
        visible: Option<u64>,
        ctx: &egui::Context,
    ) {
        let key = request.key;
        let Some((project, index)) = self.comparison_location(key.0) else {
            self.comparison.results.active.remove(&key);
            self.comparison.results.observed.remove(&key);
            return;
        };
        let results = &mut self.comparison.results;
        if visible == Some(key.0) {
            results.checked.insert(key);
        }
        let current = &mut self.state.projects[project].comparisons[index].attempts[key.1];
        let local = results.active.get(&key).copied();
        if request.task != local {
            return;
        }
        // An older disk read can race the last write even when the PTY now
        // reports completion. Give the finished process a fresh read.
        let process_pending = local.is_some() && !request.terminal_ended;
        let pending = current.validation.as_ref();
        let mut final_result = false;
        match reading {
            Ok(Some(observation))
                if pending.is_none_or(|saved| {
                    observation.record.task > saved.task
                        || (observation.record.task == saved.task
                            && saved.ticket.as_deref() == Some(&observation.record.ticket))
                }) =>
            {
                let record = &observation.record;
                let capture = record.checkout.as_ref();
                let error = record.error.clone().or_else(|| {
                    (record.code.is_none() && !observation.running)
                        .then(|| "A execução terminou antes de gravar o resultado.".into())
                });
                let check = Validation {
                    task: record.task,
                    ticket: Some(record.ticket.clone()),
                    head: capture.map_or_else(String::new, |state| state.head.clone()),
                    fingerprint: capture
                        .map_or_else(String::new, |state| state.fingerprint.clone()),
                    started_at: record.started_at.unwrap_or_default(),
                    elapsed_ms: record
                        .run_ms
                        .map(|run| run.saturating_add(record.wait_ms.unwrap_or(0))),
                    code: record.code,
                    error,
                };
                self.state.next = self.state.next.max(record.task.saturating_add(1));
                let running = observation.running;
                if running || Some(key.0) == visible || local.is_some() {
                    results.observed.insert(key, observation);
                } else {
                    results.observed.remove(&key);
                }
                final_result = !process_pending && !running;
                if current.validation.as_ref() != Some(&check) {
                    current.validation = Some(check);
                    self.dirty = true;
                }
            }
            Ok(_) | Err(_) if process_pending => {}
            missing => {
                results.observed.remove(&key);
                if let Some(check) = &mut current.validation
                    && check.ticket.is_some()
                    && check.code.is_none()
                    && check.error.is_none()
                {
                    check.error = Some(match missing {
                        Err(error) => format!("Não foi possível recuperar a evidência ({error})."),
                        _ => "A execução terminou antes de gravar a evidência.".into(),
                    });
                    self.dirty = true;
                }
                final_result = true;
            }
        }
        if final_result && results.active.remove(&key).is_some() && visible == Some(key.0) {
            let _ = self.compare_snapshot(key, ctx);
        }
    }
}
