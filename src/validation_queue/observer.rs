//! Private, ephemeral status channel for this desktop's own wrappers.
//! Only the desktop holds a cancellation endpoint. No command arguments,
//! process lists, cancellation files or signals are involved.
use super::TOOLS;
use crate::process;
use std::{
    env, fs,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        linux::net::SocketAddrExt,
        unix::{
            fs::{MetadataExt, OpenOptionsExt},
            net::{SocketAddr, UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

const OBSERVER: &str = "CLODAGY_VALIDATION_OBSERVER";
static ADDRESS: OnceLock<String> = OnceLock::new();
const ROUTE: &str = "CLODAGY_VALIDATION_ROUTE";
static PANES: Mutex<Vec<(u32, OwnedFd)>> = Mutex::new(Vec::new());

pub(crate) fn persistent_observer(cmd: &mut Command, root: &Path) {
    cmd.env_remove(OBSERVER)
        .env(ROUTE, root.join("tmux-terminals/observer"));
}

fn reap_panes(panes: &mut Vec<(u32, OwnedFd)>) {
    panes.retain(|(_, fd)| {
        let mut fds = [process::poll_fd(fd.as_raw_fd(), libc::POLLIN)];
        process::poll(&mut fds, 0).is_ok() && fds[0].revents == 0
    });
}

pub(crate) fn register_pane(pid: u32, root: &Path) {
    let Some(name) = ADDRESS.get() else { return };
    {
        let mut panes = PANES.lock().unwrap();
        reap_panes(&mut panes);
        if panes.iter().any(|(n, _)| *n == pid) {
            return;
        }
        let Ok(fd) = process::pidfd(pid) else { return };
        panes.push((pid, fd));
    }
    let dir = root.join("tmux-terminals");
    let publish = || -> io::Result<()> {
        let temp = dir.join(format!(".observer-{}", crate::chat::memory::new_key()?));
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&temp)?;
        let result = file
            .write_all(name.as_bytes())
            .and_then(|()| fs::rename(&temp, dir.join("observer")));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    };
    let _ = publish();
}

const WAIT_FLAG: u8 = 1;
const RECIPE_FLAG: u8 = 2;
const ACCEPTED: u8 = b'+';
const CANCEL: u8 = b'-';
const RUNNING: u8 = b'R';
const HANDSHAKE: Duration = Duration::from_millis(350);

pub fn observe(command: &mut Command) {
    command.env_remove(ROUTE);
    if let Some(address) = ADDRESS.get() {
        command.env(OBSERVER, address);
    } else {
        command.env_remove(OBSERVER);
    }
}

pub(crate) fn same_user_peer(stream: &UnixStream) -> io::Result<u32> {
    let mut cred = std::mem::MaybeUninit::<libc::ucred>::uninit();
    let mut len = size_of::<libc::ucred>() as libc::socklen_t;
    // SO_PEERCRED is supplied by the kernel at connect time.
    unsafe {
        process::checked(libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            cred.as_mut_ptr().cast(),
            &mut len,
        ))?;
        if len as usize == size_of::<libc::ucred>() {
            let cred = cred.assume_init();
            if cred.uid == libc::geteuid() && cred.pid > 0 {
                return Ok(cred.pid as u32);
            }
        }
    }
    Err(io::Error::other("Origem da validação desconhecida."))
}

// A wrapper may be several shells below Claude or in a new session.
// Follow only its ancestry, stopping at the supervisor below this desktop.
fn origin(mut pid: u32) -> Option<(u32, u32)> {
    let mut panes = PANES.lock().ok()?;
    reap_panes(&mut panes);
    let mut child = None;
    for _ in 0..64 {
        if panes.iter().any(|(n, _)| *n == pid) {
            return Some((pid, pid));
        }
        let stat = fs::read(format!("/proc/{pid}/stat")).ok()?;
        let fields = stat.rsplit(|&byte| byte == b')').next()?;
        let parent = std::str::from_utf8(fields)
            .ok()?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()?;
        if parent == std::process::id() {
            return child.map(|pid| (pid, std::process::id()));
        }
        if parent <= 1 {
            break;
        }
        child = Some(pid);
        pid = parent;
    }
    None
}

pub struct Validation {
    pub wrapper: u32,
    pub source: u32,
    pub tool: &'static str,
    pub directory: PathBuf,
    pub recipe: bool,
    pidfd: OwnedFd,
    waiting: Option<UnixStream>,
    pub cancelling: bool,
}

impl Validation {
    fn accept(mut stream: UnixStream) -> io::Result<Self> {
        let pid = same_user_peer(&stream)?;
        let pidfd = process::pidfd(pid)?;
        let wrapper = fs::metadata(format!("/proc/{pid}/exe"))?;
        let (source, owner) =
            origin(pid).ok_or_else(|| io::Error::other("Sessão desconhecida."))?;
        let desktop = fs::metadata(format!("/proc/{owner}/exe"))?;
        if (wrapper.dev(), wrapper.ino()) != (desktop.dev(), desktop.ino()) {
            return Err(io::Error::other("Comando externo à fila."));
        }
        let directory = fs::read_link(format!("/proc/{pid}/cwd"))?;
        stream.set_read_timeout(Some(HANDSHAKE))?;
        let mut frame = [0; 2];
        stream.read_exact(&mut frame)?;
        let recipe = frame[1] & RECIPE_FLAG != 0;
        let tool = if recipe && frame[0] as usize == TOOLS.len() {
            "/bin/sh"
        } else {
            *TOOLS
                .get(frame[0] as usize)
                .ok_or_else(|| io::Error::other("Ferramenta inválida."))?
        };
        stream.set_nonblocking(true)?;
        stream.write_all(&[ACCEPTED])?;
        Ok(Self {
            wrapper: pid,
            source,
            tool,
            directory,
            recipe,
            pidfd,
            waiting: (frame[1] & WAIT_FLAG != 0).then_some(stream),
            cancelling: false,
        })
    }

    pub fn waiting(&self) -> bool {
        self.waiting.is_some()
    }

    pub fn cancel_wait(&mut self) -> io::Result<()> {
        if let Some(stream) = &mut self.waiting
            && !self.cancelling
        {
            stream.write_all(&[CANCEL])?;
            self.cancelling = true;
        }
        Ok(())
    }

    // Nonblocking. Once the wrapper execs, only the pidfd remains.
    pub fn refresh(&mut self) -> bool {
        let mut watch = [process::poll_fd(self.pidfd.as_raw_fd(), libc::POLLIN)];
        if process::poll(&mut watch, 0).is_err() || watch[0].revents != 0 {
            return false;
        }
        if let Some(stream) = &mut self.waiting {
            let mut event = [0];
            match stream.read(&mut event) {
                Ok(1) if event[0] == RUNNING => self.waiting = None,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                _ => return false,
            }
        }
        true
    }
}

pub fn listen(
    repaint: impl Fn() + Send + 'static,
) -> io::Result<async_channel::Receiver<Validation>> {
    let name = format!("{}-{}", std::process::id(), crate::chat::memory::new_key()?);
    let listener = UnixListener::bind_addr(&SocketAddr::from_abstract_name(name.as_bytes())?)?;
    let (tx, rx) = async_channel::bounded(128);
    std::thread::Builder::new()
        .name("validation-events".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let stream = match stream {
                    Ok(stream) => stream,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(200));
                        continue;
                    }
                };
                if tx.is_closed() {
                    break;
                }
                if let Ok(entry) = Validation::accept(stream)
                    && tx.try_send(entry).is_ok()
                {
                    repaint();
                }
            }
        })?;
    ADDRESS
        .set(name)
        .map_err(|_| io::Error::other("Fila já registrada."))?;
    Ok(rx)
}

fn register(tool: &str, recipe: bool, waiting: bool) -> Option<UnixStream> {
    let name = if let Some(route) = env::var_os(ROUTE) {
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(route)
            .ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.mode() & 0o077 != 0 || meta.uid() != unsafe { libc::geteuid() } {
            return None;
        }
        let mut name = String::new();
        file.take(100).read_to_string(&mut name).ok()?;
        name
    } else {
        env::var(OBSERVER).ok()?
    };
    let owner = name.split_once('-')?.0.parse::<u32>().ok()?;
    let addr = SocketAddr::from_abstract_name(name.as_bytes()).ok()?;
    let mut stream = UnixStream::connect_addr(&addr).ok()?;
    if same_user_peer(&stream).ok()? != owner {
        return None;
    }
    let code = TOOLS
        .iter()
        .position(|name| *name == tool)
        .unwrap_or(TOOLS.len());
    let flags = (u8::from(waiting) * WAIT_FLAG) | (u8::from(recipe) * RECIPE_FLAG);
    stream.set_read_timeout(Some(HANDSHAKE)).ok()?;
    stream.write_all(&[code as u8, flags]).ok()?;
    let mut reply = [0];
    stream.read_exact(&mut reply).ok()?;
    (reply[0] == ACCEPTED).then_some(stream)
}

fn check_cancellation(stream: &mut Option<UnixStream>, timeout: i32) -> io::Result<()> {
    let Some(channel) = stream.as_mut() else {
        return Ok(());
    };
    let mut watch = [process::poll_fd(channel.as_raw_fd(), libc::POLLIN)];
    process::poll(&mut watch, timeout)?;
    if watch[0].revents != 0 {
        let mut reply = [0];
        if matches!(channel.read(&mut reply), Ok(1)) && reply[0] == CANCEL {
            return Err(io::Error::other("Espera de validação cancelada."));
        }
        *stream = None;
    }
    Ok(())
}

pub(super) fn acquire(
    mut try_acquire: impl FnMut() -> io::Result<Option<fs::File>>,
    tool: &str,
    recipe: bool,
) -> io::Result<fs::File> {
    if let Some(file) = try_acquire()? {
        drop(register(tool, recipe, false));
        return Ok(file);
    }
    eprintln!("Clodagy: {tool} aguardando outra validação terminar.");
    let persistent = env::var_os(ROUTE).is_some();
    let mut stream = register(tool, recipe, true);
    let mut retry = Instant::now() + Duration::from_secs(1);
    // Recheck capacity even without an observer, and let persistent panes
    // subscribe to the replacement GUI when their observer disconnects.
    loop {
        if stream.is_some() {
            check_cancellation(&mut stream, 100)?;
        } else {
            std::thread::sleep(Duration::from_millis(200));
            if persistent && Instant::now() >= retry {
                stream = register(tool, recipe, true);
                retry = Instant::now() + Duration::from_secs(1);
            }
        }
        if let Some(file) = try_acquire()? {
            check_cancellation(&mut stream, 0)?;
            if let Some(channel) = stream.as_mut() {
                let _ = channel.write_all(&[RUNNING]);
            }
            return Ok(file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_promoted_waiter_loses_its_cancel_channel() {
        let (desktop, mut wrapper) = UnixStream::pair().unwrap();
        desktop.set_nonblocking(true).unwrap();
        // A pollable stand-in for the pidfd keeps this state test independent
        // of permission to inspect processes in the test runner.
        let (lifetime, mut process_end) = UnixStream::pair().unwrap();
        let pid = std::process::id();
        let mut entry = Validation {
            source: pid,
            wrapper: pid,
            tool: "cargo",
            recipe: false,
            directory: PathBuf::new(),
            pidfd: lifetime.into(),
            waiting: Some(desktop),
            cancelling: false,
        };
        assert!(entry.refresh() && entry.waiting());
        wrapper.write_all(&[RUNNING]).unwrap();
        assert!(entry.refresh() && !entry.waiting());
        entry.cancel_wait().unwrap();
        assert!(!entry.cancelling);
        let mut byte = [0];
        assert_eq!(wrapper.read(&mut byte).unwrap(), 0);
        // Signal POLLIN directly. A concurrent fork can retain a copy of
        // the descriptor until exec, delaying EOF after a simple drop.
        process_end.write_all(&[1]).unwrap();
        assert!(!entry.refresh());
    }
}
