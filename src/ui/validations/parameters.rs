use super::{Entry, style};
use crate::validation_queue::{
    self, MAX_CAPACITY,
    metrics::{Sampler, Usage},
};
use eframe::egui;
use std::{
    collections::HashMap,
    io,
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

struct LimitJob {
    response: Receiver<io::Result<usize>>,
    saving: bool,
}

pub(super) struct Limit {
    pub(super) saved: Option<usize>,
    draft: usize,
    attempted: bool,
    job: Option<LimitJob>,
    error: Option<String>,
}

impl Default for Limit {
    fn default() -> Self {
        Self {
            saved: None,
            draft: 1,
            attempted: false,
            job: None,
            error: None,
        }
    }
}

impl Limit {
    pub(super) fn applying(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.saving)
    }

    pub(super) fn load(&mut self, ctx: &egui::Context, root: &Path) {
        if !self.attempted && self.job.is_none() {
            self.start(ctx, root, None);
        }
    }

    pub(super) fn apply(&mut self, ctx: &egui::Context, root: &Path) {
        if self.job.is_none() && self.saved != Some(self.draft) {
            self.start(ctx, root, Some(self.draft));
        }
    }

    fn start(&mut self, ctx: &egui::Context, root: &Path, requested: Option<usize>) {
        let root = root.to_path_buf();
        let repaint = ctx.clone();
        let (send, response) = mpsc::channel();
        let saving = requested.is_some();
        thread::spawn(move || {
            let result = match requested {
                None => validation_queue::capacity(&root),
                Some(limit) => validation_queue::set_capacity(&root, limit).map(|()| limit),
            };
            let _ = send.send(result);
            repaint.request_repaint();
        });
        self.error = None;
        self.job = Some(LimitJob { response, saving });
    }

    pub(super) fn poll(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        let result = match job.response.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err(io::Error::other("Operação com o limite interrompida."))
            }
        };
        self.attempted = true;
        self.job = None;
        match result {
            Ok(limit) => {
                self.saved = Some(limit);
                self.draft = limit;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, entries: &[Entry]) -> bool {
        let apply = ui.horizontal_wrapped(|ui| {
            let label = ui.strong("Validações simultâneas");
            ui.add_enabled(
                self.job.is_none(),
                egui::DragValue::new(&mut self.draft).range(1..=MAX_CAPACITY),
            )
            .labelled_by(label.id)
            .on_hover_text(
                "Limite de validações desta configuração. Digite ou arraste para ajustar.",
            );
            let apply = ui
                .add_enabled(
                    self.job.is_none() && self.saved != Some(self.draft),
                    style::secondary("Aplicar"),
                )
                .clicked();
            if self.job.is_some() {
                ui.spinner();
            }
            apply
        });
        let waiting = entries
            .iter()
            .filter(|entry| entry.validation.waiting())
            .count();
        let running = entries.len() - waiting;
        if let Some(limit) = self.saved {
            ui.horizontal_wrapped(|ui| {
                let light = !ui.visuals().dark_mode;
                let warn = ui.visuals().warn_fg_color;
                let accent = style::accent(light);
                let color = if running > limit { warn } else { accent };
                if ui.available_width() >= 380. {
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(100., 10.), egui::Sense::hover());
                    let step = (rect.width() + 3.) / limit as f32;
                    for i in 0..limit {
                        let x = rect.left() + step * i as f32;
                        let slot = egui::Rect::from_min_size(
                            egui::pos2(x, rect.top()),
                            egui::vec2(step - 3., 10.),
                        );
                        ui.painter().rect_filled(
                            slot,
                            3.,
                            if i < running {
                                color
                            } else {
                                style::line(light)
                            },
                        );
                    }
                    response.on_hover_text(
                        "Vagas ocupadas nesta janela em relação ao limite aplicado.",
                    );
                }
                ui.colored_label(color, format!("{running} de {limit} em execução"));
                ui.weak("·");
                let text = format!("{waiting} aguardando");
                if waiting > 0 {
                    ui.colored_label(warn, text);
                } else {
                    ui.weak(text);
                }
            });
        }
        if let Some(error) = &self.error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("Limite da fila · {error}"),
            );
        }
        apply.inner
    }
}

#[derive(Default)]
struct Sample {
    sampler: Sampler,
    usage: HashMap<u64, Usage>,
}

#[derive(Default)]
pub(super) struct Measurements {
    sampler: Sampler,
    pending: Option<Receiver<Sample>>,
    next: Option<Instant>,
    identities: HashMap<u32, u64>,
    pub(super) usage: HashMap<u64, Usage>,
}

impl Measurements {
    pub(super) fn clear(&mut self) {
        if self.next.is_some() {
            *self = Self::default();
        }
    }

    pub(super) fn update(&mut self, ctx: &egui::Context, entries: &[Entry]) {
        if !entries.iter().any(|entry| !entry.validation.waiting()) {
            self.clear();
            return;
        }
        if let Some(response) = &self.pending {
            match response.try_recv() {
                Ok(sample) => {
                    self.sampler = sample.sampler;
                    self.usage = sample.usage;
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => self.pending = None,
                Err(TryRecvError::Empty) => return,
            }
        }
        let now = Instant::now();
        if let Some(next) = self.next
            && next > now
        {
            ctx.request_repaint_after(next - now);
            return;
        }
        let active: HashMap<_, _> = entries
            .iter()
            .filter(|entry| !entry.validation.waiting())
            .map(|entry| (entry.validation.wrapper, entry.id))
            .collect();
        let previous = std::mem::replace(&mut self.identities, active.clone());
        let mut sampler = std::mem::take(&mut self.sampler);
        let (send, response) = mpsc::channel();
        let repaint = ctx.clone();
        thread::spawn(move || {
            for (&pid, id) in &active {
                if previous.get(&pid).is_some_and(|old| old != id) {
                    sampler.forget(pid);
                }
            }
            let pids: Vec<_> = active.keys().copied().collect();
            let mut values = sampler.sample(&pids);
            let usage = active
                .into_iter()
                .map(|(pid, id)| {
                    let value = values.remove(&pid).unwrap_or(Usage {
                        cpu_percent: None,
                        memory: None,
                    });
                    (id, value)
                })
                .collect();
            let _ = send.send(Sample { sampler, usage });
            repaint.request_repaint();
        });
        self.pending = Some(response);
        self.next = Some(now + Duration::from_secs(1));
    }
}
