//! Linux PTY and a per-session subreaper. Only the agent inherits the slave.
//! The parent's control pipe closing also cleans up after a GUI crash.
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

pub const CHAT: &str = "--clodagy-protocol";
pub const PROBE: &str = "--clodagy-inspect";
pub const HELPER: &str = "--clodagy-supervisor";
pub const BROWSER: &str = "--clodagy-preview-browser";
pub fn checked(n: i32) -> io::Result<i32> {
    if n < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(n)
    }
}
pub fn size(rows: u16, cols: u16) -> libc::winsize {
    libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

pub struct Process {
    pub helper: Child,
    pub master: File,
    pub pid: u32,
}

impl Drop for Process {
    fn drop(&mut self) {
        self.helper.stdin.take();
        let _ = self.helper.wait();
    }
}

pub fn start(
    exe: &Path,
    args: &[String],
    cwd: &Path,
    path: &std::ffi::OsStr,
    config: Option<&crate::agents::ConfigHome>,
    validation_lock: Option<&Path>,
    tmux_client: bool,
) -> io::Result<Process> {
    if !exe.is_absolute() || !cwd.is_absolute() || !cwd.is_dir() {
        return Err(io::Error::other(
            "Executável e diretório do projeto precisam de caminhos absolutos válidos.",
        ));
    }
    // Allocate with CLOEXEC atomically: simultaneous sessions must never inherit another PTY.
    let master_file = File::options().read(true).write(true).open("/dev/ptmx")?;
    let master = master_file.as_raw_fd();
    let slave = unsafe {
        checked(libc::grantpt(master))?;
        checked(libc::unlockpt(master))?;
        checked(libc::ioctl(
            master,
            libc::TIOCGPTPEER,
            libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC,
        ))?
    };
    let slave_file = unsafe { File::from_raw_fd(slave) };
    unsafe {
        checked(libc::ioctl(master, libc::TIOCSWINSZ, &size(24, 80)))?;
    }
    spawn(
        exe,
        args,
        cwd,
        Some((master_file, slave_file)),
        HELPER,
        Environment {
            tmux_client,
            path,
            config,
            validation_lock,
        },
    )
}

pub fn capture(exe: &Path, flag: &str, path: &std::ffi::OsStr) -> io::Result<Process> {
    spawn(
        exe,
        &[flag.to_owned()],
        Path::new("/"),
        None,
        PROBE,
        Environment {
            tmux_client: false,
            path,
            config: None,
            validation_lock: None,
        },
    )
}

/// AF_UNIX streams are full duplex. The supervisor keeps a separate parent-liveness pipe.
pub fn protocol(
    exe: &Path,
    args: &[String],
    cwd: &Path,
    path: &std::ffi::OsStr,
    config: Option<&crate::agents::ConfigHome>,
    validation_lock: Option<&Path>,
) -> io::Result<Process> {
    crate::agents::validate(exe)?;
    let (parent, child) = std::os::unix::net::UnixStream::pair()?;
    parent.set_nonblocking(true)?;
    spawn(
        exe,
        args,
        cwd,
        Some((
            File::from(OwnedFd::from(parent)),
            File::from(OwnedFd::from(child)),
        )),
        CHAT,
        Environment {
            tmux_client: false,
            path,
            config,
            validation_lock,
        },
    )
}

pub fn browser(exe: &Path) -> io::Result<Process> {
    let (parent, child) = std::os::unix::net::UnixStream::pair()?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    spawn(
        exe,
        &[],
        Path::new("/"),
        Some((
            File::from(OwnedFd::from(parent)),
            File::from(OwnedFd::from(child)),
        )),
        BROWSER,
        Environment {
            tmux_client: false,
            path: &path,
            config: None,
            validation_lock: None,
        },
    )
}

struct Environment<'a> {
    tmux_client: bool,
    path: &'a std::ffi::OsStr,
    config: Option<&'a crate::agents::ConfigHome>,
    validation_lock: Option<&'a Path>,
}

fn spawn(
    exe: &Path,
    args: &[String],
    cwd: &Path,
    channel: Option<(File, File)>,
    mode: &str,
    environment: Environment<'_>,
) -> io::Result<Process> {
    let (master, output) = match channel {
        Some((master, slave)) => (Some(master), Stdio::from(slave)),
        None => (None, Stdio::piped()),
    };
    // Reuse this Linux executable even if a build or upgrade replaced its directory entry.
    let mut command = Command::new("/proc/self/exe");
    if environment.tmux_client {
        command.env_remove("TMUX").env_remove("TMUX_PANE");
    }
    if let Some(config) = environment.config {
        if !config.path().is_dir() {
            return Err(io::Error::other("Pasta do perfil indisponível."));
        }
        command.env(config.variable(), config.path());
    }
    if let Some(lock) = environment.validation_lock {
        command.env(crate::validation_queue::LOCK_ENV, lock);
        crate::validation_queue::observe(&mut command);
    } else {
        command.env_remove(crate::validation_queue::LOCK_ENV);
    }
    let mut helper = command
        .arg(mode)
        .arg(exe)
        .args(args)
        .current_dir(cwd)
        .env("PATH", environment.path)
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .stdin(Stdio::piped())
        .stdout(output)
        .stderr(Stdio::piped())
        .spawn()?;
    let master_file =
        master.unwrap_or_else(|| File::from(OwnedFd::from(helper.stdout.take().unwrap())));
    let result = (|| {
        let mut line = String::new();
        io::BufReader::new(helper.stderr.take().unwrap()).read_line(&mut line)?;
        line.trim().parse::<u32>().map_err(|_| {
            io::Error::other(if line.is_empty() {
                "O supervisor encerrou antes de iniciar a CLI.".into()
            } else {
                line.trim().to_owned()
            })
        })
    })();
    match result {
        Ok(pid) => Ok(Process {
            helper,
            master: master_file,
            pid,
        }),
        Err(err) => {
            helper.stdin.take();
            let _ = helper.wait();
            Err(err)
        }
    }
}

pub fn pidfd(pid: u32) -> io::Result<OwnedFd> {
    let fd = unsafe { checked(libc::syscall(libc::SYS_pidfd_open, pid, 0) as i32)? };
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}
fn children() -> io::Result<Vec<i32>> {
    // Grandchildren adopted by a subreaper can be assigned to another
    // thread in the same process. Include each thread's direct children.
    let mut children = Vec::new();
    for task in fs::read_dir("/proc/self/task")? {
        let path = task?.path().join("children");
        match fs::read_to_string(path) {
            Ok(list) => children.extend(
                list.split_whitespace()
                    .filter_map(|s| s.parse::<i32>().ok()),
            ),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(children)
}

pub(crate) fn reap_tree() -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_millis(400);
    loop {
        let mut status = 0;
        match unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) } {
            n if n > 0 => continue,
            -1 => {
                let e = io::Error::last_os_error();
                if e.raw_os_error() == Some(libc::ECHILD) {
                    return Ok(());
                }
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            _ => {}
        }
        let sig = if Instant::now() >= deadline {
            libc::SIGKILL
        } else {
            libc::SIGTERM
        };
        for pid in children()? {
            // This supervisor is the sole waiter. The PID cannot be reused
            // between enumerating this child and waiting for it above.
            unsafe {
                libc::kill(pid, sig);
            }
        }
        // An empty procfs snapshot during reparenting does not establish
        // completion. Only waitpid returning ECHILD establishes that.
        std::thread::sleep(Duration::from_millis(15));
    }
}

pub fn supervise(mode: &str, mut args: impl Iterator<Item = OsString>) -> io::Result<i32> {
    let interactive = mode == HELPER;
    let protocol = mode == CHAT;
    let browser = mode == BROWSER;
    let exe = args
        .next()
        .ok_or_else(|| io::Error::other("Executável ausente."))?;
    unsafe {
        checked(libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0))?;
    }
    let tty = std::os::fd::AsFd::as_fd(&io::stdout()).try_clone_to_owned()?;
    let mut args = args.peekable();
    let lock = std::env::var_os(crate::validation_queue::LOCK_ENV);
    let validation = interactive
        && lock.is_some()
        && exe == "/bin/sh"
        && args.peek().is_some_and(|arg| {
            arg == crate::validation_queue::RECIPE
                || arg == crate::validation_queue::RECIPE_EVIDENCE
        });
    let mut cmd = if validation {
        let mut runner = Command::new("/proc/self/exe");
        runner.arg(crate::validation_queue::RUN);
        runner
    } else {
        Command::new(exe)
    };
    let queue = lock
        .filter(|_| !validation)
        .map(|lock| crate::validation_queue::Queue::new(Path::new(&lock), &mut cmd))
        .transpose()?;
    let scratch = if browser {
        Scratch::for_browser()?
    } else {
        Scratch::new(&crate::storage::config_directory()?)?
    };
    scratch.configure(&mut cmd);
    let pipe = if browser {
        let mut directory = OsString::from("--user-data-dir=");
        directory.push(scratch.0.join("preview"));
        cmd.args([
            "--headless",
            "--remote-debugging-pipe",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-sync",
            "--disable-breakpad",
            "--disable-gpu",
        ])
        .arg(directory)
        .arg("about:blank");
        // Chromium takes the input/output channel on descriptors 3 and 4.
        let fd = unsafe { checked(libc::fcntl(tty.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 5))? };
        Some(unsafe { OwnedFd::from_raw_fd(fd) })
    } else {
        None
    };
    cmd.args(args)
        .stdin(if interactive || protocol {
            Stdio::from(tty.try_clone()?)
        } else {
            Stdio::null()
        })
        .stdout(if browser {
            Stdio::null()
        } else {
            Stdio::from(tty.try_clone()?)
        })
        .stderr(if protocol || browser {
            Stdio::null()
        } else {
            Stdio::from(tty)
        });
    unsafe {
        cmd.pre_exec(move || {
            checked(libc::setsid())?;
            if interactive {
                checked(libc::ioctl(0, libc::TIOCSCTTY, 0))?;
            }
            if let Some(pipe) = &pipe {
                checked(libc::dup2(pipe.as_raw_fd(), 3))?;
                checked(libc::dup2(pipe.as_raw_fd(), 4))?;
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    drop(cmd);
    let result = (|| -> io::Result<i32> {
        let fd = pidfd(child.id())?;
        writeln!(io::stderr().lock(), "{}", child.id())?;
        // Remove the supervisor's last slave reference.
        let null = File::options().write(true).open("/dev/null")?;
        unsafe {
            checked(libc::dup2(null.as_raw_fd(), 1))?;
        }
        let mut watch = [
            poll_fd(0, libc::POLLIN),
            poll_fd(fd.as_raw_fd(), libc::POLLIN),
        ];
        poll(&mut watch, -1)?;
        if watch[1].revents != 0 {
            let s = child.wait()?;
            Ok(s.code().unwrap_or(128 + s.signal().unwrap_or(1)))
        } else {
            Ok(0)
        }
    })();
    reap_tree()?;
    drop(queue);
    result
}

pub(crate) struct Scratch(PathBuf);

impl Scratch {
    fn for_browser() -> io::Result<Self> {
        // Chrome appends its own directory and SingletonSocket to TMPDIR.
        // Keep the AF_UNIX pathname within Linux's 108-byte sun_path, even
        // when the desktop configuration is below a long home directory.
        let path =
            Path::new("/tmp").join(format!("clodagy-web-{}", crate::chat::memory::new_key()?));
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }

    pub fn new(config: &Path) -> io::Result<Self> {
        let parent = config.join("temporarios");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&parent)?;
        let path = parent.canonicalize()?.join(crate::chat::memory::new_key()?);
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }

    pub fn configure(&self, command: &mut Command) {
        command
            .env("TMPDIR", &self.0)
            .env("TMP", &self.0)
            .env("TEMP", &self.0);
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0)
            && error.kind() != io::ErrorKind::NotFound
        {
            eprintln!("Falha ao limpar os arquivos temporários do Clodagy: {error}");
        }
    }
}

pub fn poll_fd(fd: i32, events: i16) -> libc::pollfd {
    libc::pollfd {
        fd,
        events,
        revents: 0,
    }
}
pub fn poll(fds: &mut [libc::pollfd], timeout: i32) -> io::Result<()> {
    loop {
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, timeout) };
        if n >= 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

struct QueryState {
    config: Option<PathBuf>,
    closing: bool,
    running: usize,
}

static QUERIES: Mutex<QueryState> = Mutex::new(QueryState {
    config: None,
    closing: false,
    running: 0,
});
static QUERY_FINISHED: Condvar = Condvar::new();

pub(crate) fn configure_queries(config: PathBuf) {
    QUERIES.lock().unwrap().config = Some(config);
}

pub(crate) fn stop_queries() {
    QUERIES.lock().unwrap().closing = true;
}

pub(crate) fn join_queries() {
    drop(
        QUERY_FINISHED
            .wait_while(QUERIES.lock().unwrap(), |state| state.running != 0)
            .unwrap(),
    );
}

pub(crate) struct Query;

impl Query {
    pub fn start() -> io::Result<Self> {
        let mut state = QUERIES.lock().unwrap();
        if state.closing {
            return Err(Self::cancelled());
        }
        state.running += 1;
        Ok(Self)
    }

    fn cancelled() -> io::Error {
        io::Error::new(io::ErrorKind::Interrupted, "O Clodagy está encerrando.")
    }

    pub fn wait(&self, fds: &mut [libc::pollfd], deadline: Instant) -> io::Result<()> {
        loop {
            if QUERIES.lock().unwrap().closing {
                return Err(Self::cancelled());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Tempo de consulta excedido.",
                ));
            }
            poll(fds, remaining.as_millis().clamp(1, 100) as i32)?;
            if fds.iter().any(|fd| fd.revents != 0) {
                return Ok(());
            }
        }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        let mut state = QUERIES.lock().unwrap();
        state.running -= 1;
        QUERY_FINISHED.notify_all();
    }
}

pub fn collect(command: Command, limit: usize, timeout: Duration) -> io::Result<Output> {
    collect_inner(command, limit, timeout, true)
}

// A tmux server may outlive the command that created it. Never give the
// server a TMPDIR removed as soon as this short client exits.
pub(crate) fn collect_tmux(
    command: Command,
    limit: usize,
    timeout: Duration,
) -> io::Result<Output> {
    collect_inner(command, limit, timeout, false)
}

fn collect_inner(
    mut command: Command,
    limit: usize,
    timeout: Duration,
    temporary: bool,
) -> io::Result<Output> {
    let query = Query::start()?;
    let config = QUERIES.lock().unwrap().config.clone();
    let scratch = config
        .as_deref()
        .filter(|_| temporary)
        .map(Scratch::new)
        .transpose()?;
    if let Some(scratch) = &scratch {
        scratch.configure(&mut command);
    }
    let mut child = command.process_group(0).stdout(Stdio::piped()).spawn()?;
    let mut readers = [
        child
            .stdout
            .take()
            .map(|pipe| File::from(OwnedFd::from(pipe))),
        child
            .stderr
            .take()
            .map(|pipe| File::from(OwnedFd::from(pipe))),
    ];
    let deadline = Instant::now() + timeout;
    let result = (|| {
        let mut outputs = [Vec::new(), Vec::new()];
        let mut buffer = [0; 8192];
        while readers.iter().any(Option::is_some) {
            let mut fds = readers
                .each_ref()
                .map(|r| poll_fd(r.as_ref().map_or(-1, File::as_raw_fd), libc::POLLIN));
            query.wait(&mut fds, deadline)?;
            for (i, fd) in fds.iter().enumerate() {
                if fd.revents == 0 {
                    continue;
                }
                let len = readers[i].as_mut().unwrap().read(&mut buffer)?;
                if len == 0 {
                    readers[i] = None;
                } else if outputs[i].len() + len > limit {
                    return Err(io::Error::new(
                        io::ErrorKind::FileTooLarge,
                        "Saída excede o tamanho de visualização.",
                    ));
                } else {
                    outputs[i].extend_from_slice(&buffer[..len]);
                }
            }
        }
        let pid = pidfd(child.id())?;
        query.wait(&mut [poll_fd(pid.as_raw_fd(), libc::POLLIN)], deadline)?;
        Ok(outputs)
    })();
    // Reap the process only after signalling its private group, while the PID still names it.
    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
    let status = child.wait();
    let [stdout, stderr] = result?;
    Ok(Output {
        status: status?,
        stdout,
        stderr,
    })
}

#[cfg(test)]
mod browser_scratch_tests {
    use super::*;
    use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};

    #[test]
    fn browser_uses_a_private_short_lived_directory_that_fits_chrome_sockets() {
        let scratch = Scratch::for_browser().unwrap();
        let path = scratch.0.clone();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let socket = path.join("com.google.Chrome.XXXXXX/SingletonSocket");
        assert!(socket.as_os_str().as_bytes().len() < 108);
        drop(scratch);
        assert!(!path.exists());
    }
}
