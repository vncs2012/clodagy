use super::App;
use crate::remote::Job;
use async_channel::Receiver;
use eframe::egui;
use futures_lite::future;
use std::{
    io,
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
    thread::{self, JoinHandle},
    time::Duration,
};

pub struct Desktop {
    app: Arc<Mutex<App>>,
    remote: Option<JoinHandle<()>>,
    clock: Option<ScheduleClock>,
}

impl Desktop {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        dir: Option<PathBuf>,
        system_titlebar: bool,
        icon: &egui::IconData,
    ) -> io::Result<Self> {
        Ok(Self {
            app: Arc::new(Mutex::new(App::new(cc, dir, system_titlebar, icon)?)),
            remote: None,
            clock: None,
        })
    }

    fn join_remote(&mut self) {
        if let Some(worker) = self.remote.take() {
            let _ = worker.join();
        }
    }
}

impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let mut app = self.app.lock().expect("estado do Clodagy");
        app.draw(ctx, frame);
        if app.scheduler.needs_clock() && !app.quit {
            if self.clock.is_none() {
                match ScheduleClock::start(Arc::downgrade(&self.app), ctx.clone()) {
                    Ok(clock) => self.clock = Some(clock),
                    Err(_) => app.notice = Some("O temporizador em segundo plano está indisponível. Mantenha a janela visível.".into()),
                }
            }
        } else {
            self.clock = None;
        }
        if let Some(server) = &app.remote {
            if self.remote.is_none() {
                let jobs = server.jobs.clone();
                let shared = Arc::downgrade(&self.app);
                let worker_ctx = ctx.clone();
                match thread::Builder::new()
                    .name("clodagy-acesso-remoto".into())
                    .spawn(move || run_remote(shared, jobs, worker_ctx))
                {
                    Ok(worker) => self.remote = Some(worker),
                    Err(_) => {
                        app.remote = None;
                        app.remote_error =
                            Some("Não foi possível atender ao painel remoto.".into());
                        ctx.request_repaint();
                    }
                }
            }
        } else {
            drop(app);
            self.join_remote();
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.clock = None;
        self.app.lock().expect("estado do Clodagy").shutdown();
        self.join_remote();
    }
}

// Compositors may stop repainting a minimized window. Keep a timer only
// while the current desktop session has authorized work to do.
struct ScheduleClock {
    stop: std::sync::mpsc::Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl ScheduleClock {
    fn start(shared: Weak<Mutex<App>>, ctx: egui::Context) -> io::Result<Self> {
        use std::sync::mpsc::{self, RecvTimeoutError};
        let (stop, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("clodagy-agenda".into())
            .spawn(move || {
                while let Err(RecvTimeoutError::Timeout) = rx.recv_timeout(Duration::from_secs(1)) {
                    let Some(shared) = shared.upgrade() else {
                        break;
                    };
                    // Never queue behind a frame. The visible desktop drives the
                    // same state machine while holding this mutex.
                    let Ok(mut app) = shared.try_lock() else {
                        continue;
                    };
                    if app.quit {
                        break;
                    }
                    if !app.scheduler.needs_clock() {
                        continue;
                    }
                    if app.dialog.is_some() || ctx.input(|i| i.viewport().close_requested()) {
                        continue;
                    }
                    if app.remote.is_none() {
                        app.receive();
                        app.process_chats(&ctx);
                    }
                    app.poll_schedules(&ctx);
                    app.poll_teams(&ctx);
                    if app.dirty {
                        ctx.request_repaint();
                    }
                    app.save_if_dirty(&ctx);
                }
            })?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for ScheduleClock {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run_remote(shared: Weak<Mutex<App>>, jobs: Receiver<Job>, ctx: egui::Context) {
    // Wayland can withhold redraws while the desktop is locked or the window is hidden.
    // The timer also drains agent events while the browser is between requests.
    const CHAT_INTERVAL: Duration = Duration::from_millis(100);
    while let Ok(first) =
        future::block_on(future::race(async { jobs.recv().await.map(Some) }, async {
            async_io::Timer::after(CHAT_INTERVAL).await;
            Ok(None)
        }))
    {
        let Some(shared) = shared.upgrade() else {
            break;
        };
        let mut app = shared.lock().expect("estado do Clodagy");
        if jobs.is_closed() || app.quit {
            break;
        }
        app.receive();
        app.process_chats(&ctx);
        if app.dialog.is_none() && !ctx.input(|i| i.viewport().close_requested()) {
            app.poll_teams(&ctx);
        }
        for job in first
            .into_iter()
            .chain(std::iter::from_fn(|| jobs.try_recv().ok()))
            .take(8)
        {
            app.handle_remote_job(job, &ctx);
        }
        if app.dirty {
            ctx.request_repaint();
        }
        app.save_if_dirty(&ctx);
    }
}
