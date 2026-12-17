use crate::process;
use async_channel::{Receiver, Sender};
use async_io::{Async, Timer};
use base64::{Engine, engine::general_purpose::STANDARD};
use eframe::egui::{ColorImage, Context};
use futures_lite::{
    future,
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::File,
    io,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

const FRAME_REFRESH: Duration = Duration::from_millis(200);
const IDLE_FRAME_REFRESH: Duration = Duration::from_secs(4);
const RESPONSE_LIMIT: usize = 16 * 1024 * 1024;
const VIEWPORT_LIMIT: [u32; 2] = [1600, 1200];

pub enum Command {
    Visible(bool),
    Resize([u32; 2]),
    Focus,
    Reload,
    Navigate(i32),
    Pick([f32; 2]),
    Input(&'static str, Value),
}

struct FrameSchedule {
    interval: Duration,
    next: Instant,
    unchanged_fallback: bool,
}

impl FrameSchedule {
    fn new(now: Instant) -> Self {
        Self {
            interval: FRAME_REFRESH,
            next: now + FRAME_REFRESH,
            unchanged_fallback: false,
        }
    }

    fn observe(&mut self, now: Instant, changed: bool, fallback: bool) {
        if changed {
            self.interval = FRAME_REFRESH;
            self.unchanged_fallback = false;
        } else if fallback {
            if self.unchanged_fallback {
                self.interval = (self.interval * 2).min(IDLE_FRAME_REFRESH);
            }
            self.unchanged_fallback = true;
        }
        self.next = now + self.interval;
    }

    fn wake(&mut self, now: Instant) {
        self.interval = FRAME_REFRESH;
        self.unchanged_fallback = false;
        // A burst of input should shorten the wait without postponing a due capture.
        self.next = self.next.min(now + FRAME_REFRESH);
    }
}

#[derive(Deserialize, Debug)]
pub struct Selection {
    pub url: String,
    pub selector: String,
    pub text: String,
    pub bounds: [f32; 4],
}

pub enum Event {
    Page(String),
    Picked(Option<Selection>),
    Failed(String),
}

pub struct Browser {
    commands: Sender<Command>,
    stop: Sender<()>,
    worker: Option<thread::JoinHandle<()>>,
    pub events: mpsc::Receiver<Event>,
    frame: Arc<Mutex<Option<ColorImage>>>,
}

impl Browser {
    pub fn start(ctx: &Context, url: String, size: [u32; 2]) -> Self {
        let (commands, input) = async_channel::unbounded();
        let (stop, stopped) = async_channel::bounded::<()>(1);
        let (output, events) = mpsc::channel();
        let frame = Arc::new(Mutex::new(None));
        let sink = Sink {
            ctx: ctx.clone(),
            output,
            frame: frame.clone(),
        };
        let worker = thread::spawn(move || {
            let result = async_io::block_on(future::race(run(&sink, input, url, size), async {
                let _ = stopped.recv().await;
                Ok(())
            }));
            if let Err(error) = result {
                sink.event(Event::Failed(error.to_string()));
            }
        });
        Self {
            commands,
            stop,
            worker: Some(worker),
            events,
            frame,
        }
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.try_send(command);
    }

    pub fn take_frame(&self) -> Option<ColorImage> {
        self.frame.lock().unwrap().take()
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.stop.close();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Sink {
    ctx: Context,
    output: mpsc::Sender<Event>,
    frame: Arc<Mutex<Option<ColorImage>>>,
}

impl Sink {
    fn event(&self, event: Event) {
        let _ = self.output.send(event);
        self.ctx.request_repaint();
    }

    fn show_frame(&self, data: &str) -> io::Result<()> {
        let bytes = STANDARD.decode(data).map_err(io::Error::other)?;
        let mut reader =
            image::ImageReader::with_format(io::Cursor::new(bytes), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(VIEWPORT_LIMIT[0]);
        limits.max_image_height = Some(VIEWPORT_LIMIT[1]);
        limits.max_alloc = Some(32 * 1024 * 1024);
        reader.limits(limits);
        let rgba = reader.decode().map_err(io::Error::other)?.into_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        *self.frame.lock().unwrap() = Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()));
        self.ctx.request_repaint();
        Ok(())
    }
}

fn executable() -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH").unwrap_or_default();
    [
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
    ]
    .into_iter()
    .flat_map(|name| {
        std::env::split_paths(&path)
            .filter(|dir| dir.is_absolute())
            .map(move |dir| dir.join(name))
    })
    .find(|file| {
        file.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

async fn run(
    sink: &Sink,
    commands: Receiver<Command>,
    url: String,
    size: [u32; 2],
) -> io::Result<()> {
    let exe = executable().ok_or_else(|| {
        io::Error::other("Instale o Google Chrome ou o Chromium para usar o preview embutido.")
    })?;
    let process = process::browser(&exe)
        .map_err(|e| io::Error::other(format!("Falha ao iniciar o navegador do preview ({e}).")))?;
    let socket = Async::new(process.master.try_clone()?)?;
    let mut browser = Protocol {
        socket: &socket,
        reader: BufReader::new(&socket),
        buffer: Vec::new(),
        serial: 0,
        session: None,
        main_frame: None,
        schedule: FrameSchedule::new(Instant::now()),
        visible: true,
        pending_url: None,
        last_image: String::new(),
        frame_errors: 0,
        sink,
    };
    browser
        .open(&url, size)
        .await
        .map_err(|e| io::Error::other(format!("O navegador do preview não respondeu ({e}).")))?;
    while !commands.is_closed() {
        let next_frame = browser.visible.then_some(browser.schedule.next);
        let pending = future::race(
            async {
                if let Some(deadline) = next_frame {
                    Timer::at(deadline).await;
                } else {
                    future::pending::<()>().await;
                }
                Input::Refresh
            },
            future::race(
                async { Input::Command(commands.recv().await.ok()) },
                async { Input::Browser(browser.receive().await) },
            ),
        )
        .await;
        match pending {
            Input::Command(None) => return Ok(()),
            Input::Command(Some(command)) => browser.react(command).await?,
            Input::Browser(frame) => browser.event(frame?).await?,
            Input::Refresh => browser.refresh().await?,
        }
    }
    Ok(())
}

enum Input {
    Command(Option<Command>),
    Browser(io::Result<Value>),
    Refresh,
}

struct Protocol<'a> {
    socket: &'a Async<File>,
    reader: BufReader<&'a Async<File>>,
    buffer: Vec<u8>,
    serial: u64,
    session: Option<String>,
    main_frame: Option<String>,
    schedule: FrameSchedule,
    visible: bool,
    pending_url: Option<String>,
    last_image: String,
    frame_errors: u8,
    sink: &'a Sink,
}

impl Protocol<'_> {
    async fn open(&mut self, url: &str, size: [u32; 2]) -> io::Result<()> {
        let targets = self.call("Target.getTargets", json!({})).await?;
        let target = targets["targetInfos"]
            .as_array()
            .and_then(|list| list.iter().find(|target| target["type"] == "page"))
            .and_then(|target| target["targetId"].as_str())
            .ok_or_else(|| io::Error::other("Nenhuma página inicial foi encontrada."))?;
        let attached = self
            .call(
                "Target.attachToTarget",
                json!({"targetId": target, "flatten": true}),
            )
            .await?;
        self.session = Some(
            attached["sessionId"]
                .as_str()
                .ok_or_else(|| io::Error::other("A página inicial não pôde ser aberta."))?
                .to_owned(),
        );
        self.call("Page.enable", json!({})).await?;
        self.call("Page.bringToFront", json!({})).await?;
        self.call("Emulation.setDeviceMetricsOverride", dimensions(size))
            .await?;
        self.start_frames().await?;
        self.call("Page.navigate", json!({ "url": url })).await?;
        Ok(())
    }

    async fn start_frames(&mut self) -> io::Result<()> {
        self.call(
            "Page.startScreencast",
            json!({
                "format": "png", "maxWidth": VIEWPORT_LIMIT[0], "maxHeight": VIEWPORT_LIMIT[1],
                "everyNthFrame": 1
            }),
        )
        .await?;
        Ok(())
    }

    async fn refresh(&mut self) -> io::Result<()> {
        // Chromium can stop sending frames when the contents are static or after a resize.
        let frame = self
            .call("Page.captureScreenshot", json!({"format":"png"}))
            .await;
        match frame {
            Ok(frame) => {
                if let Some(data) = frame["data"].as_str() {
                    self.show_frame(data, true)?;
                } else {
                    self.schedule = FrameSchedule::new(Instant::now());
                }
            }
            Err(error) => {
                self.schedule = FrameSchedule::new(Instant::now());
                self.frame_errors += 1;
                if self.frame_errors >= 5 {
                    return Err(error);
                }
                // A navigation can briefly replace the active renderer.
                self.send("Page.bringToFront", json!({})).await?;
            }
        }
        Ok(())
    }

    fn show_frame(&mut self, data: &str, fallback: bool) -> io::Result<()> {
        self.frame_errors = 0;
        let changed = data != self.last_image;
        self.schedule.observe(Instant::now(), changed, fallback);
        if changed {
            self.sink.show_frame(data)?;
            self.last_image.clear();
            self.last_image.push_str(data);
        }
        Ok(())
    }

    async fn react(&mut self, command: Command) -> io::Result<()> {
        self.schedule.wake(Instant::now());
        match command {
            Command::Visible(visible) => {
                if self.visible == visible {
                    return Ok(());
                }
                self.visible = visible;
                if visible {
                    if let Some(url) = self.pending_url.take() {
                        self.sink.event(Event::Page(url));
                    }
                    self.start_frames().await?;
                    // Static pages may not issue an initial screencast frame.
                    self.schedule.next = Instant::now();
                } else {
                    // Keep the page and form state. Only the pixel stream stops.
                    self.call("Page.stopScreencast", json!({})).await?;
                    self.last_image = String::new();
                    self.sink.frame.lock().unwrap().take();
                }
            }
            Command::Resize(size) => {
                self.send("Emulation.setDeviceMetricsOverride", dimensions(size))
                    .await?;
            }
            Command::Reload => {
                self.send("Page.reload", json!({})).await?;
            }
            Command::Navigate(delta) => {
                let history = self.call("Page.getNavigationHistory", json!({})).await?;
                if let Some(index) = history["currentIndex"].as_i64()
                    && let Ok(index) = usize::try_from(index + i64::from(delta))
                    && let Some(entry) = history["entries"].get(index)
                    && entry["url"].as_str().is_some_and(is_web_url)
                    && let Some(id) = entry["id"].as_i64()
                {
                    self.send("Page.navigateToHistoryEntry", json!({ "entryId": id }))
                        .await?;
                }
            }
            Command::Pick(point) => {
                let selection = self.pick(point).await.ok().flatten();
                self.sink.event(Event::Picked(selection));
            }
            Command::Input(method, params) => {
                self.send(method, params).await?;
            }
            Command::Focus => {}
        }
        Ok(())
    }

    async fn pick(&mut self, [x, y]: [f32; 2]) -> io::Result<Option<Selection>> {
        let frame_tree = self.call("Page.getFrameTree", json!({})).await?;
        let context = self
            .call(
                "Page.createIsolatedWorld",
                json!({
                    "frameId": frame_tree["frameTree"]["frame"]["id"],
                    "worldName": "ClodagyPreview"
                }),
            )
            .await?;
        let expression = format!("({})({x},{y})", include_str!("browser/inspect.js"));
        let result = self
            .call(
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "contextId": context["executionContextId"],
                    "returnByValue": true,
                }),
            )
            .await?;
        Ok(serde_json::from_value(result["result"]["value"].clone()).ok())
    }

    async fn event(&mut self, message: Value) -> io::Result<()> {
        let params = &message["params"];
        match message["method"].as_str() {
            Some("Page.screencastFrame") => {
                if self.visible
                    && let Some(data) = params["data"].as_str()
                {
                    self.show_frame(data, false)?;
                }
                self.send(
                    "Page.screencastFrameAck",
                    json!({"sessionId": params["sessionId"]}),
                )
                .await?;
            }
            Some("Page.frameNavigated") if params["frame"]["parentId"].is_null() => {
                self.schedule.wake(Instant::now());
                let frame = &params["frame"];
                self.main_frame = frame["id"].as_str().map(str::to_owned);
                if let Some(url) = frame["url"].as_str() {
                    let fragment = frame["urlFragment"].as_str().unwrap_or_default();
                    self.navigation_url(&format!("{url}{fragment}"));
                }
            }
            Some("Page.navigatedWithinDocument")
                if params["frameId"].as_str() == self.main_frame.as_deref() =>
            {
                self.schedule.wake(Instant::now());
                if let Some(url) = params["url"].as_str() {
                    self.navigation_url(url);
                }
            }
            Some("Page.javascriptDialogOpening") => {
                self.send("Page.handleJavaScriptDialog", json!({"accept": false}))
                    .await?;
            }
            _ => {}
        }
        Ok(())
    }

    fn navigation_url(&mut self, url: &str) {
        if is_web_url(url) {
            if self.visible {
                self.sink.event(Event::Page(url.to_owned()));
            } else {
                self.pending_url = Some(url.to_owned());
            }
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> io::Result<Value> {
        let serial = self.send(method, params).await?;
        future::race(
            async {
                loop {
                    let mut message = self.receive().await?;
                    if message["id"].as_u64() == Some(serial) {
                        return if message["error"].is_null() {
                            Ok(message["result"].take())
                        } else {
                            Err(io::Error::other(format!(
                                "{method}: {}",
                                message["error"]["message"]
                            )))
                        };
                    }
                    self.event(message).await?;
                }
            },
            async {
                Timer::after(Duration::from_secs(6)).await;
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Tempo de espera do navegador excedido.",
                ))
            },
        )
        .await
    }

    async fn send(&mut self, method: &str, params: Value) -> io::Result<u64> {
        self.serial += 1;
        let mut message = json!({"id": self.serial, "method": method, "params": params});
        if let Some(session) = &self.session {
            message["sessionId"] = Value::String(session.clone());
        }
        let mut data = serde_json::to_vec(&message)?;
        data.push(0);
        self.socket.write_all(&data).await?;
        Ok(self.serial)
    }

    async fn receive(&mut self) -> io::Result<Value> {
        loop {
            let bytes = self.reader.fill_buf().await?;
            if bytes.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "A sessão do navegador foi encerrada.",
                ));
            }
            let end = bytes.iter().position(|&byte| byte == 0);
            let length = end.unwrap_or(bytes.len());
            if self.buffer.len() + length > RESPONSE_LIMIT {
                return Err(io::Error::other(
                    "O navegador retornou uma imagem grande demais.",
                ));
            }
            self.buffer.extend_from_slice(&bytes[..length]);
            self.reader.consume(length + usize::from(end.is_some()));
            if end.is_some() {
                let message = serde_json::from_slice(&self.buffer)?;
                self.buffer.clear();
                return Ok(message);
            }
        }
    }
}

fn is_web_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

fn dimensions([width, height]: [u32; 2]) -> Value {
    json!({
        "width": width.clamp(1, VIEWPORT_LIMIT[0]),
        "height": height.clamp(1, VIEWPORT_LIMIT[1]),
        "deviceScaleFactor": 1,
        "mobile": false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_fallback_screenshots_back_off_and_activity_restores_the_normal_period() {
        let start = Instant::now();
        let mut schedule = FrameSchedule::new(start);
        assert_eq!(schedule.next, start + FRAME_REFRESH);

        // A single unchanged screencast frame is not a fallback probe.
        schedule.observe(start, false, false);
        assert_eq!(schedule.interval, FRAME_REFRESH);
        for interval in [200, 400, 800, 1600, 3200, 4000, 4000] {
            let time = schedule.next;
            schedule.observe(time, false, true);
            assert_eq!(schedule.next, time + Duration::from_millis(interval));
        }

        let interaction = schedule.next - IDLE_FRAME_REFRESH;
        schedule.wake(interaction);
        assert_eq!(schedule.next, interaction + FRAME_REFRESH);
        schedule.wake(interaction + Duration::from_millis(40));
        assert_eq!(schedule.next, interaction + FRAME_REFRESH);

        let time = schedule.next;
        schedule.observe(time, false, true);
        assert_eq!(schedule.interval, FRAME_REFRESH);
        schedule.observe(time + FRAME_REFRESH, false, true);
        assert_eq!(schedule.interval, FRAME_REFRESH * 2);
        let time = schedule.next;
        schedule.observe(time, true, false);
        assert_eq!(schedule.next, time + FRAME_REFRESH);

        let time = schedule.next;
        schedule.observe(time, false, true);
        let time = schedule.next;
        schedule.observe(time, true, true);
        assert_eq!(schedule.next, time + FRAME_REFRESH);
    }
}
