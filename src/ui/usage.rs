use super::style;
use crate::{
    agents::Agent,
    chat::{
        Adapter, Event, Link, Query, Start, now_timestamp,
        usage::{Signal, Window, local_time},
    },
    session::FRAME_DELAY,
};
use eframe::egui;
use std::{
    ffi::OsStr,
    path::Path,
    sync::mpsc::TryRecvError,
    thread::JoinHandle,
    time::{Duration, Instant},
};

const QUOTA_TTL: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Debug)]
pub(super) struct Quota {
    pub used: Option<f64>,
    pub warning: bool,
    pub exhausted: bool,
    pub reset: Option<String>,
    pub observed: Instant,
    reset_at: Option<i64>,
}

impl Quota {
    pub(super) fn exhausted_now() -> Self {
        Self {
            used: None,
            warning: false,
            exhausted: true,
            reset: None,
            observed: Instant::now(),
            reset_at: None,
        }
    }

    pub(super) fn current(&self) -> bool {
        self.current_at(Instant::now(), now_timestamp())
    }

    fn current_at(&self, now: Instant, timestamp: Option<i64>) -> bool {
        now.saturating_duration_since(self.observed) < QUOTA_TTL
            && self
                .reset_at
                .zip(timestamp)
                .is_none_or(|(reset, now)| reset > now)
    }

    pub(super) fn from_signal(signal: Signal, observed: Instant) -> Option<Self> {
        if signal.used.is_none() && !signal.warning && !signal.exhausted {
            return None;
        }
        let quota = Self {
            used: signal.used,
            warning: signal.warning,
            exhausted: signal.exhausted,
            reset: signal.reset_at.and_then(local_time),
            observed,
            reset_at: signal.reset_at,
        };
        quota.current().then_some(quota)
    }
}

/// One volatile readout per catalog profile or project conversation.
#[derive(Default)]
pub(super) struct Usage {
    pub open: bool,
    worker: Option<(Link, Instant)>,
    rows: Vec<Window>,
    checked: Option<String>,
    observation: Option<(Instant, bool)>,
    error: Option<String>,
}

impl Usage {
    pub(super) fn observed(&self) -> Option<Instant> {
        self.observation.map(|(observed, _)| observed)
    }

    pub(super) fn failed_or_empty(&self) -> bool {
        self.observation.is_some() && !self.reading() && self.quota().is_none()
    }

    pub(super) fn quota(&self) -> Option<Quota> {
        let (observed, true) = self.observation? else {
            return None;
        };
        let now = now_timestamp();
        let window = self
            .rows
            .iter()
            .filter(|row| {
                row.general && row.reset_at.zip(now).is_none_or(|(reset, now)| reset > now)
            })
            .max_by(|a, b| a.used.total_cmp(&b.used))?;
        Quota::from_signal(Signal::window(window.used, window.reset_at), observed)
    }

    fn failure(&mut self, reason: String, observed: Instant) {
        self.error = Some(reason);
        self.observation = Some((observed, false));
    }

    pub fn supported(agent: &Agent) -> bool {
        Adapter::for_agent(agent).is_some_and(|adapter| adapter.supports_usage())
    }
    pub fn reading(&self) -> bool {
        self.worker.is_some()
    }
    pub fn requested(&self) -> bool {
        self.checked.is_some() || self.error.is_some() || self.reading()
    }
    pub fn start(&mut self, agent: &Agent, path: &OsStr, cwd: &Path, ctx: &egui::Context) {
        if self.reading() {
            return;
        }
        let observed = Instant::now();
        if !Self::supported(agent) {
            self.failure(
                "Consulta de limites indisponível para este perfil.".into(),
                observed,
            );
            return;
        }
        self.error = None;
        let ctx = ctx.clone();
        match Link::open(
            agent.clone(),
            path.to_owned(),
            cwd.to_owned(),
            Start::Inspect(Query::Usage),
            move || ctx.request_repaint_after(FRAME_DELAY),
        ) {
            Ok(link) => self.worker = Some((link, observed)),
            Err(e) => self.failure(format!("Falha ao consultar a CLI: {e}"), observed),
        }
    }
    pub fn stop(&mut self, retired: &mut Vec<JoinHandle<()>>) {
        if let Some((link, _)) = self.worker.take() {
            retired.push(link.stop());
        }
    }
    pub fn poll(&mut self, retired: &mut Vec<JoinHandle<()>>) {
        let Some((link, observed)) = &self.worker else {
            return;
        };
        let observed = *observed;
        let result = loop {
            match link.events.try_recv() {
                Ok(Event::Usage(result)) => break result,
                Ok(
                    Event::Notice(s) | Event::Disconnected(s) | Event::Failure { message: s, .. },
                ) => break Err(s),
                Ok(_) => continue,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    break Err("A CLI encerrou a consulta antes de informar os limites.".into());
                }
            }
        };
        match result {
            Ok(rows) => {
                self.rows = rows;
                self.error = None;
                self.checked = now_timestamp().and_then(local_time);
                self.observation = Some((observed, true));
            }
            Err(reason) => self.failure(reason, observed),
        }
        self.stop(retired);
    }

    pub fn details(&self, ui: &mut egui::Ui) {
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
        if self.reading() {
            ui.weak("Consultando a CLI local…");
        }
        if let Some(when) = &self.checked {
            ui.small(format!("Última leitura · {when} (hora local)"));
            if self.rows.is_empty() {
                ui.label("A CLI não informou percentuais para este perfil.");
            }
        }
        for row in &self.rows {
            ui.horizontal(|ui| {
                ui.strong(&row.name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!("{}% usado", row.used));
                });
            });
            ui.add(
                egui::ProgressBar::new((row.used / 100.).clamp(0., 1.) as f32)
                    .desired_width(ui.available_width())
                    .desired_height(5.)
                    .fill(style::accent(!ui.visuals().dark_mode)),
            );
            if let Some(reset) = row.reset_at.and_then(local_time) {
                ui.small(format!("Renovação · {reset} (hora local)"));
            }
            ui.add_space(5.);
        }
    }

    pub fn toggle_button(
        &mut self,
        ui: &mut egui::Ui,
        agent: &Agent,
        path: &OsStr,
        scanning: bool,
    ) {
        let known = self.requested();
        let label = if self.open {
            "Ocultar limites"
        } else if known {
            "Ver limites"
        } else {
            "Consultar limites"
        };
        if ui
            .add_enabled(
                !scanning,
                egui::Button::new(label)
                    .selected(self.open)
                    .min_size(egui::vec2(0., 31.))
                    .corner_radius(7),
            )
            .clicked()
        {
            self.open = !self.open;
            if self.open && !known {
                self.start(agent, path, Path::new("/"), ui.ctx());
            }
        }
    }

    pub fn inline_details(
        &mut self,
        ui: &mut egui::Ui,
        agent: &Agent,
        path: &OsStr,
        scanning: bool,
    ) {
        if !self.open {
            return;
        }
        let light = !ui.visuals().dark_mode;
        ui.add_space(3.);
        egui::Frame::new()
            .fill(ui.visuals().panel_fill)
            .stroke((1., style::line(light)))
            .inner_margin(10)
            .corner_radius(8)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Limites de uso");
                    if ui
                        .add_enabled(!scanning && !self.reading(), egui::Button::new("Atualizar"))
                        .clicked()
                    {
                        self.start(agent, path, Path::new("/"), ui.ctx());
                    }
                });
                ui.add_space(4.);
                self.details(ui);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(used: f64, reset_at: Option<i64>, general: bool) -> Window {
        Window {
            name: "Janela".into(),
            used,
            reset_at,
            general,
        }
    }

    #[test]
    fn quota_uses_only_current_general_windows_and_keeps_zero() {
        let mut usage = Usage {
            rows: vec![
                window(100., None, false),
                window(99., Some(1), true),
                window(0., None, true),
            ],
            observation: Some((Instant::now(), true)),
            ..Default::default()
        };
        let quota = usage.quota().unwrap();
        assert_eq!(quota.used, Some(0.));
        assert!(!quota.warning && !quota.exhausted);
        assert!(!usage.failed_or_empty());

        usage.rows.pop();
        assert!(usage.quota().is_none() && usage.failed_or_empty());
    }

    #[test]
    fn quota_expires_on_reset_or_fifteen_minutes_and_failed_reads_hide_old_values() {
        let now = Instant::now();
        let mut quota = Quota::exhausted_now();
        quota.observed = now;
        quota.reset_at = Some(50);
        assert!(quota.current_at(now, Some(49)));
        assert!(!quota.current_at(now, Some(50)));
        assert!(!quota.current_at(now + QUOTA_TTL, Some(49)));

        let mut usage = Usage {
            observation: Some((now, true)),
            rows: vec![window(92., None, true)],
            ..Default::default()
        };
        assert_eq!(usage.quota().unwrap().used, Some(92.));
        usage.failure("Falha".into(), now + Duration::from_secs(2));
        assert_eq!(usage.observed(), Some(now + Duration::from_secs(2)));
        assert!(usage.quota().is_none() && usage.failed_or_empty());
    }
}
