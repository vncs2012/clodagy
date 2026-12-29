//! Nonvisual session lifecycle, bounded input and the VT processor.
use crate::{chat::attachment::DraftFile, process};
use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::Dimensions,
    term::{Config, Osc52},
    vte::ansi::{Processor, Rgb, StdSyncHandler},
};
use std::{
    collections::VecDeque,
    ffi::OsString,
    io::{self, Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
    thread,
    time::{Duration, Instant},
};

const INPUT_LIMIT: usize = 1 << 20;
// Bound time spent on output before checking input, resize and stop again.
const OUTPUT_BATCH_LIMIT: usize = 64 * 1024;
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Size(pub u16, pub u16);
impl Dimensions for Size {
    fn columns(&self) -> usize {
        self.0 as usize
    }
    fn screen_lines(&self) -> usize {
        self.1 as usize
    }
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Starting,
    Live(u32),
    Stopping,
    Ended(i32),
    Failed(String),
}
impl Status {
    pub fn running(&self) -> bool {
        matches!(self, Self::Starting | Self::Live(_) | Self::Stopping)
    }
    pub fn label(&self) -> String {
        match self {
            Self::Starting => "Iniciando…".into(),
            Self::Live(pid) => format!("Ativo · PID {pid}"),
            Self::Stopping => "Encerrando…".into(),
            Self::Ended(n) => format!("Encerrado · código {n}"),
            Self::Failed(s) => format!("Falha · {s}"),
        }
    }
}
#[derive(Clone)]
pub struct Replies(Arc<Mutex<Vec<u8>>>, Arc<Mutex<Size>>);
impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        let answer = match event {
            Event::PtyWrite(s) => s,
            Event::TextAreaSizeRequest(f) => {
                let Size(cols, rows) = *self.1.lock().unwrap();
                f(WindowSize {
                    num_cols: cols,
                    num_lines: rows,
                    cell_width: 8,
                    cell_height: 16,
                })
            }
            Event::ColorRequest(i, f) => {
                let [r, g, b] = crate::palette::rgb(i);
                f(Rgb { r, g, b })
            }
            _ => return,
        };
        self.0.lock().unwrap().extend_from_slice(answer.as_bytes());
    }
}
struct Pending {
    input: VecDeque<u8>,
    size: Option<Size>,
    stop: bool,
}
// The parser must see every byte, but many PTY reads can feed one frame.
// Only drawing the terminal rearms the notification, before locking its grid.
#[derive(Default)]
struct FrameRequest(AtomicBool);

impl FrameRequest {
    fn schedule(&self, visible: bool) -> bool {
        visible && !self.0.swap(true, Ordering::Relaxed)
    }

    fn drawing(&self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

struct Shared {
    term: Mutex<Term<Replies>>,
    pending: Mutex<Pending>,
    status: Mutex<Status>,
    visible: AtomicBool,
    frame: FrameRequest,
    wake_ui: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn output_changed(&self) {
        if self.frame.schedule(self.visible.load(Ordering::Relaxed)) {
            (self.wake_ui)();
        }
    }
}

pub(crate) enum PasteInput {
    Paths(Vec<PathBuf>),
    Text(String),
    Image(DraftFile),
}

pub struct Session {
    shared: Arc<Shared>,
    wake: UnixStream,
    worker: Option<thread::JoinHandle<()>>,
    pub requested: Size,
    pub(crate) pending_paste: Option<Receiver<io::Result<Option<PasteInput>>>>,
    pub(crate) clipboard_images: Vec<DraftFile>,
}
pub struct Launch {
    pub config_home: Option<crate::agents::ConfigHome>,
    pub validation_lock: Option<PathBuf>,
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub path: OsString,
    pub history: usize,
}
impl Session {
    pub fn new(spec: Launch, wake_ui: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        Self::with_source(spec, None, wake_ui)
    }

    pub(crate) fn with_source(
        spec: Launch,
        source: Option<u32>,
        wake_ui: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let size = Size(80, 24);
        let replies = Replies(Default::default(), Arc::new(Mutex::new(size)));
        let term = Term::new(
            Config {
                scrolling_history: spec.history.clamp(0, 10000),
                kitty_keyboard: false,
                osc52: Osc52::Disabled,
                ..Config::default()
            },
            &size,
            replies.clone(),
        );
        let (wake, receiver) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        receiver.set_nonblocking(true)?;
        let shared = Arc::new(Shared {
            term: Mutex::new(term),
            pending: Mutex::new(Pending {
                input: Default::default(),
                size: None,
                stop: false,
            }),
            status: Mutex::new(Status::Starting),
            visible: true.into(),
            frame: FrameRequest::default(),
            wake_ui: Box::new(wake_ui),
        });
        let state = shared.clone();
        let worker = thread::Builder::new()
            .name("terminal".into())
            .spawn(move || {
                let result = run(spec, source, receiver, &state, replies);
                let status = match result {
                    Ok(code) => Status::Ended(code),
                    Err(e) => Status::Failed(e.to_string()),
                };
                // Retain the last screen for inspection while releasing the scrollback.
                state.term.lock().unwrap().set_options(Config {
                    scrolling_history: 0,
                    ..Config::default()
                });
                *state.status.lock().unwrap() = status;
                (state.wake_ui)();
            })?;
        Ok(Self {
            shared,
            wake,
            worker: Some(worker),
            requested: size,
            pending_paste: None,
            clipboard_images: Vec::new(),
        })
    }
    pub fn term(&self) -> std::sync::MutexGuard<'_, Term<Replies>> {
        self.shared.term.lock().unwrap()
    }
    pub fn status(&self) -> Status {
        self.shared.status.lock().unwrap().clone()
    }
    pub fn visible(&self, yes: bool) {
        if yes {
            self.shared.frame.drawing();
        }
        self.shared.visible.store(yes, Ordering::Relaxed);
    }
    fn notify(&self) {
        let _ = (&self.wake).write(&[1]);
    }
    pub fn input(&self, data: &[u8]) -> Result<(), &'static str> {
        let mut p = self.shared.pending.lock().unwrap();
        if data.len() > INPUT_LIMIT.saturating_sub(p.input.len()) {
            return Err("Entrada ocupada ou colagem maior que 1 MiB. Tente novamente em partes.");
        }
        p.input.extend(data);
        drop(p);
        self.notify();
        Ok(())
    }
    pub fn resize(&mut self, size: Size) {
        if self.requested != size {
            self.requested = size;
            self.shared.pending.lock().unwrap().size = Some(size);
            self.notify();
        }
    }
    pub fn stop(&self) {
        let mut status = self.shared.status.lock().unwrap();
        if status.running() {
            *status = Status::Stopping;
            self.shared.pending.lock().unwrap().stop = true;
            self.notify();
        }
    }
    pub fn join(&mut self) {
        self.stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    spec: Launch,
    source: Option<u32>,
    wake: UnixStream,
    state: &Shared,
    replies: Replies,
) -> io::Result<i32> {
    crate::agents::validate(&spec.exe)?;
    let p = process::start(
        &spec.exe,
        &spec.args,
        &spec.cwd,
        &spec.path,
        spec.config_home.as_ref(),
        spec.validation_lock.as_deref(),
        source.is_some(),
    )?;
    {
        let mut status = state.status.lock().unwrap();
        if *status != Status::Stopping {
            *status = Status::Live(source.unwrap_or(p.pid));
        }
    }
    (state.wake_ui)();
    run_pty(p, wake, state, replies)
}

fn read_output(master: &mut impl Read, buf: &mut [u8]) -> (usize, io::Result<bool>) {
    let mut len = 0;
    while len < buf.len() {
        match master.read(&mut buf[len..]) {
            Ok(0) => return (len, Ok(true)),
            Ok(n) => len += n,
            Err(e) if e.raw_os_error() == Some(libc::EIO) => return (len, Ok(true)),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return (len, Err(e)),
        }
    }
    (len, Ok(false))
}

fn run_pty(
    mut p: process::Process,
    mut wake: UnixStream,
    state: &Shared,
    replies: Replies,
) -> io::Result<i32> {
    let fd = p.master.as_raw_fd();
    unsafe {
        process::checked(libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK))?;
    }
    let helper = process::pidfd(p.helper.id())?;
    let mut parser = Processor::<StdSyncHandler>::new();
    let mut outgoing = VecDeque::new();
    let mut buf = [0; OUTPUT_BATCH_LIMIT];
    let mut eof = false;
    let mut writes_closed = false;
    loop {
        let (stop, size) = {
            let mut pending = state.pending.lock().unwrap();
            if writes_closed || eof {
                pending.input.clear();
            } else if outgoing.len() < INPUT_LIMIT {
                outgoing.append(&mut pending.input);
            }
            (pending.stop, pending.size.take())
        };
        if stop {
            p.helper.stdin.take();
        }
        if let Some(s) = size {
            state.term.lock().unwrap().resize(s);
            *replies.1.lock().unwrap() = s;
            unsafe {
                process::checked(libc::ioctl(fd, libc::TIOCSWINSZ, &process::size(s.1, s.0)))?;
            }
            state.output_changed();
        }
        let mut events = if writes_closed || outgoing.len() < INPUT_LIMIT {
            libc::POLLIN
        } else {
            0
        };
        if !writes_closed && !outgoing.is_empty() {
            events |= libc::POLLOUT;
        }
        let mut fds = [
            process::poll_fd(if eof { -1 } else { fd }, events),
            process::poll_fd(wake.as_raw_fd(), libc::POLLIN),
            process::poll_fd(helper.as_raw_fd(), if eof { libc::POLLIN } else { 0 }),
        ];
        let timeout = parser.sync_timeout().sync_timeout().map_or(-1, |t| {
            t.saturating_duration_since(Instant::now()).as_millis() as i32 + 1
        });
        process::poll(&mut fds, timeout)?;
        if fds[1].revents != 0 {
            let _ = wake.read(&mut buf);
        }
        let ready = fds[0].revents;
        if ready & libc::POLLHUP != 0 {
            writes_closed = true;
        }
        let (read, end) = if ready & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            read_output(&mut p.master, &mut buf)
        } else {
            (0, Ok(false))
        };
        let end_of_output = !matches!(end, Ok(false));
        let sync_expired = |parser: &Processor<StdSyncHandler>| {
            parser
                .sync_timeout()
                .sync_timeout()
                .is_some_and(|deadline| end_of_output || deadline <= Instant::now())
        };
        if read != 0 || sync_expired(&parser) {
            let mut term = state.term.lock().unwrap();
            if read != 0 {
                parser.advance(&mut *term, &buf[..read]);
            }
            let sync_flushed = sync_expired(&parser);
            if sync_flushed {
                parser.stop_sync(&mut *term);
            }
            drop(term);
            let mut responses = replies.0.lock().unwrap();
            if writes_closed || end_of_output {
                responses.clear();
            } else {
                outgoing.extend(responses.drain(..));
            }
            drop(responses);
            // Synchronized updates request a frame when they reach the grid.
            if sync_flushed || parser.sync_bytes_count() < read {
                state.output_changed();
            }
        }
        eof |= end?;
        if writes_closed || eof {
            outgoing.clear();
        }
        if !writes_closed && !eof && ready & libc::POLLOUT != 0 && !outgoing.is_empty() {
            match p.master.write(outgoing.as_slices().0) {
                Ok(n) => {
                    outgoing.drain(..n);
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                // A write failure can precede draining the last output from the slave.
                Err(e) if e.raw_os_error() == Some(libc::EIO) => writes_closed = true,
                Err(e) => return Err(e),
            }
        }
        if eof && fds[2].revents != 0 {
            return Ok(p.helper.wait()?.code().unwrap_or(1));
        }
    }
}

pub const FRAME_DELAY: Duration = Duration::from_millis(40);

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::{
        index::{Column, Line},
        vte::ansi::{Color, NamedColor},
    };
    use std::{
        fs::File,
        os::fd::FromRawFd,
        process::{Command, Stdio},
        sync::atomic::AtomicUsize,
    };

    #[test]
    fn one_repaint_per_visible_burst_until_the_grid_is_drawn() {
        let frames = FrameRequest::default();
        assert!(!frames.schedule(false));
        assert_eq!((0..1000).filter(|_| frames.schedule(true)).count(), 1);
        frames.drawing();
        assert!(frames.schedule(true));
        assert!(!frames.schedule(true));
        frames.drawing();
        assert!(!frames.schedule(false));
        assert!(frames.schedule(true));
    }

    #[test]
    fn output_batch_keeps_bytes_at_the_boundary_and_before_eio() {
        let mut steps = [
            Ok(&b"\x1b[31m\xc3"[..]),
            Ok(&b"\xa7\x1b"[..]),
            Ok(&b"[0m"[..]),
            Err(io::Error::from_raw_os_error(libc::EIO)),
        ]
        .into_iter();
        struct ChunkedReader<I>(I);
        impl<I: Iterator<Item = io::Result<&'static [u8]>>> Read for ChunkedReader<I> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let bytes = self.0.next().unwrap()?;
                buf[..bytes.len()].copy_from_slice(bytes);
                Ok(bytes.len())
            }
        }
        let mut reader = ChunkedReader(&mut steps);
        let mut buf = [0; 6];
        let (read, end) = read_output(&mut reader, &mut buf);
        assert_eq!(&buf[..read], b"\x1b[31m\xc3");
        assert!(!end.unwrap());
        let (read, end) = read_output(&mut reader, &mut buf);
        assert_eq!(&buf[..read], b"\xa7\x1b[0m");
        assert!(end.unwrap());
    }

    #[test]
    fn hidden_pty_processes_bursts_resize_interactive_io_and_last_screen() {
        let master = File::options()
            .read(true)
            .write(true)
            .open("/dev/ptmx")
            .unwrap();
        let fd = master.as_raw_fd();
        let mut slave = unsafe {
            process::checked(libc::grantpt(fd)).unwrap();
            process::checked(libc::unlockpt(fd)).unwrap();
            let slave = process::checked(libc::ioctl(
                fd,
                libc::TIOCGPTPEER,
                libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC,
            ))
            .unwrap();
            let mut mode = std::mem::zeroed();
            process::checked(libc::tcgetattr(slave, &mut mode)).unwrap();
            libc::cfmakeraw(&mut mode);
            process::checked(libc::tcsetattr(slave, libc::TCSANOW, &mode)).unwrap();
            File::from_raw_fd(slave)
        };
        let mut helper = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let helper_stdin = helper.stdin.take();
        let p = process::Process {
            pid: helper.id(),
            helper,
            master,
        };
        let size = Size(80, 24);
        let replies = Replies(Default::default(), Arc::new(Mutex::new(size)));
        let wakes = Arc::new(AtomicUsize::new(0));
        let state = Arc::new(Shared {
            term: Mutex::new(Term::new(Config::default(), &size, replies.clone())),
            pending: Mutex::new(Pending {
                input: b"comando\n".iter().copied().collect(),
                size: Some(Size(106, 32)),
                stop: false,
            }),
            status: Mutex::new(Status::Live(p.pid)),
            visible: false.into(),
            frame: FrameRequest::default(),
            wake_ui: Box::new({
                let wakes = wakes.clone();
                move || {
                    wakes.fetch_add(1, Ordering::Relaxed);
                }
            }),
        });
        let (_wake, receiver) = UnixStream::pair().unwrap();
        receiver.set_nonblocking(true).unwrap();
        let worker = thread::spawn({
            let state = state.clone();
            move || run_pty(p, receiver, &state, replies)
        });
        let read_slave = |slave: &mut File, expected: &[u8]| {
            let mut fds = [process::poll_fd(slave.as_raw_fd(), libc::POLLIN)];
            let mut bytes = vec![0; expected.len()];
            let mut read = 0;
            while read < bytes.len() {
                process::poll(&mut fds, 2000).unwrap();
                assert_ne!(fds[0].revents & libc::POLLIN, 0);
                let n = slave.read(&mut bytes[read..]).unwrap();
                assert_ne!(n, 0);
                read += n;
            }
            assert_eq!(bytes, expected);
        };
        read_slave(&mut slave, b"comando\n");
        let mut window = process::size(0, 0);
        unsafe {
            process::checked(libc::ioctl(
                slave.as_raw_fd(),
                libc::TIOCGWINSZ,
                &mut window,
            ))
            .unwrap();
        }
        assert_eq!((window.ws_col, window.ws_row), (106, 32));

        // Query after enough ordinary text to require several batches.
        let payload = b"0123456789abcdef\r\n".repeat(8192);
        slave.write_all(&payload).unwrap();
        slave.write_all(b"\x1b[18t").unwrap();
        read_slave(&mut slave, b"\x1b[8;32;106t");
        assert_eq!(wakes.load(Ordering::Relaxed), 0);

        // Close without sending a synchronized-update terminator.
        slave
            .write_all(b"\x1b[?2026h\x1b[2J\x1b[H\x1b[31m")
            .unwrap();
        slave.write_all("ação".as_bytes()).unwrap();
        drop(slave);
        drop(helper_stdin);
        assert_eq!(worker.join().unwrap().unwrap(), 0);
        let term = state.term.lock().unwrap();
        assert_eq!(term.columns(), 106);
        assert_eq!(term.screen_lines(), 32);
        let cells = &term.grid()[Line(0)];
        assert_eq!(
            (0..4).map(|c| cells[Column(c)].c).collect::<String>(),
            "ação"
        );
        assert_eq!(cells[Column(1)].fg, Color::Named(NamedColor::Red));
        assert_eq!(wakes.load(Ordering::Relaxed), 0);
    }
}
