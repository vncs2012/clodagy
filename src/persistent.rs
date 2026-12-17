//! Explicit, per-terminal tmux servers. Query and attachment never create one.
use crate::{
    agents,
    chat::memory::new_key,
    process,
    session::{Launch, Session},
    validation_queue,
};
use serde::{Deserialize, Serialize};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read, Write},
    net::Shutdown,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        linux::net::SocketAddrExt,
        unix::{
            ffi::OsStrExt,
            fs::{DirBuilderExt, FileTypeExt, MetadataExt, symlink},
            net::{SocketAddr, UnixListener, UnixStream},
            process::ExitStatusExt,
        },
    },
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Duration,
};

pub const PANE: &str = "--clodagy-persistent-pane";
const TARGET: &str = "=clodagy";
const TIMEOUT: Duration = Duration::from_secs(5);
const LIMIT: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Key(String);

impl Key {
    pub fn new() -> io::Result<Self> {
        Ok(Self(new_key()?))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Key {
    type Error = &'static str;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() == 32
            && value
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            Ok(Self(value))
        } else {
            Err("Chave de terminal persistente inválida.")
        }
    }
}

#[derive(Clone)]
pub struct Backend {
    exe: PathBuf,
    root: PathBuf,
    path: OsString,
}

fn checked_dir(path: &Path, create: bool) -> io::Result<fs::Metadata> {
    if create {
        match fs::DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Pasta de terminais sem privacidade ou com proprietário incorreto.",
        ));
    }
    Ok(meta)
}

fn failure(out: &Output) -> io::Error {
    let reason = String::from_utf8_lossy(&out.stderr);
    let reason = reason.trim();
    io::Error::other(if reason.is_empty() {
        "O tmux não concluiu a operação.".into()
    } else {
        format!("tmux: {reason}")
    })
}

impl Backend {
    pub fn discover(root: &Path, path: &OsStr) -> io::Result<Self> {
        let mut error = io::Error::new(io::ErrorKind::NotFound, "tmux não encontrado no PATH.");
        for dir in env::split_paths(path).filter(|d| d.is_absolute()) {
            let exe = dir.join("tmux");
            match fs::metadata(&exe) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => {
                    error = e;
                    continue;
                }
                Ok(_) => {}
            }
            match agents::validate(&exe) {
                Ok(_) => {
                    return Ok(Self {
                        exe,
                        root: root.canonicalize()?,
                        path: path.into(),
                    });
                }
                Err(e) => error = e,
            }
        }
        Err(error)
    }

    fn directory(&self) -> PathBuf {
        self.root.join("tmux-terminals")
    }

    // Real socket files live below the configuration folder. A short private
    // alias also works for paths exceeding sockaddr_un.sun_path.
    fn socket(&self, key: &Key, create: bool) -> io::Result<PathBuf> {
        let directory = self.directory();
        let meta = checked_dir(&directory, create)?;
        let direct = directory.join(key.as_str());
        if direct.as_os_str().as_bytes().len() < 104 && direct.to_str().is_some() {
            return Ok(direct);
        }
        let short = PathBuf::from(format!("/tmp/clodagy-tmux-{}", unsafe { libc::geteuid() }));
        checked_dir(&short, true)?;
        use std::hash::{Hash, Hasher};
        let mut hash = std::hash::DefaultHasher::new();
        (meta.dev(), meta.ino(), &directory).hash(&mut hash);
        let alias = short.join(format!("{:016x}", hash.finish()));
        match symlink(&directory, &alias) {
            Ok(()) => {}
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && fs::read_link(&alias)? == directory => {}
            Err(e) => return Err(e),
        }
        Ok(alias.join(key.as_str()))
    }

    fn command(&self, socket: &Path) -> Command {
        let mut cmd = Command::new(&self.exe);
        cmd.args(["-f", "/dev/null", "-S"])
            .arg(socket)
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stderr(Stdio::piped());
        cmd
    }

    pub fn inventory(&self) -> io::Result<Vec<(Key, u32)>> {
        let dir = self.directory();
        match checked_dir(&dir, false) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            other => {
                other?;
            }
        }
        let mut sessions = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let Some(key) = entry
                .file_name()
                .into_string()
                .ok()
                .and_then(|s| Key::try_from(s).ok())
            else {
                continue;
            };
            if let Some(pid) = self.probe(&key)? {
                sessions.push((key, pid));
            }
        }
        sessions.sort_unstable();
        Ok(sessions)
    }

    pub fn probe(&self, key: &Key) -> io::Result<Option<u32>> {
        let socket = match self.socket(key, false) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            value => value?,
        };
        if !available(&socket)? {
            return Ok(None);
        }
        let mut cmd = self.command(&socket);
        cmd.args([
            "-N",
            "list-panes",
            "-t",
            TARGET,
            "-F",
            "#{pane_pid} #{pane_dead}",
        ]);
        let out = process::collect_tmux(cmd, 16384, TIMEOUT)?;
        if !out.status.success() {
            return if available(&socket)? {
                Err(failure(&out))
            } else {
                Ok(None)
            };
        }
        let line = std::str::from_utf8(&out.stdout).unwrap_or("").trim();
        match line.split_once(' ') {
            Some((pid, "0")) => {
                let pid = pid
                    .parse::<u32>()
                    .ok()
                    .filter(|v| *v > 0)
                    .ok_or_else(|| io::Error::other("PID de painel tmux inválido."))?;
                validation_queue::register_pane(pid, &self.root);
                Ok(Some(pid))
            }
            Some((_, "1")) => Ok(None),
            _ => Err(io::Error::other("Inventário de painéis tmux inválido.")),
        }
    }

    pub fn create(&self, key: &Key, spec: &Launch) -> io::Result<()> {
        self.create_with(key, spec, |command, name| {
            command
                .arg(format!("/proc/{}/exe", std::process::id()))
                .arg(PANE)
                .arg(name);
        })
    }

    fn create_with(
        &self,
        key: &Key,
        spec: &Launch,
        pane: impl FnOnce(&mut Command, &str),
    ) -> io::Result<()> {
        agents::validate(&spec.exe)?;
        if !spec.cwd.is_absolute() || !spec.cwd.is_dir() {
            return Err(io::Error::other("Pasta do terminal indisponível."));
        }
        let socket = self.socket(key, true)?;
        // A duplicate create must never attach to or replace a live terminal.
        if available(&socket)? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "O terminal persistente já existe.",
            ));
        }
        let rendezvous = format!("clodagy-pane-{}", new_key()?);
        let listener =
            UnixListener::bind_addr(&SocketAddr::from_abstract_name(rendezvous.as_bytes())?)?;
        let mut command = self.command(&socket);
        command
            .env("PATH", &spec.path)
            .env("CLODAGY_CONFIG_DIR", &self.root)
            .env_remove(validation_queue::LOCK_ENV)
            .env_remove("CLODAGY_VALIDATION_OWNER")
            .env_remove("CLODAGY_VALIDATION_BIN")
            .env_remove("CLODAGY_VALIDATION_OBSERVER")
            .env_remove("LC_ALL")
            .arg("-u");
        // Only control queries use the C locale. The new server and its CLI
        // inherit the family of locale variables supplied by the desktop.
        if let Some(locale) = env::var_os("LC_ALL") {
            command.env("LC_ALL", locale);
        }
        if let Some(config) = &spec.config_home {
            if !config.path().is_dir() {
                return Err(io::Error::other("Pasta do perfil indisponível."));
            }
            command.env(config.variable(), config.path());
        }
        if let Some(lock) = &spec.validation_lock {
            command.env(validation_queue::LOCK_ENV, lock);
            validation_queue::persistent_observer(&mut command, &self.root);
        }
        // Only safe constant arguments and a random rendezvous name enter the
        // tmux command parser. cwd, argv and executable are passed byte-for-byte.
        command.args(["new-session", "-d", "-s", "clodagy", "-x", "80", "-y", "24"]);
        pane(&mut command, &rendezvous);
        command.args([
            ";",
            "set-option",
            "-g",
            "status",
            "off",
            ";",
            "set-option",
            "-g",
            "prefix",
            "None",
            ";",
            "set-option",
            "-g",
            "set-clipboard",
            "off",
        ]);
        let out = process::collect_tmux(command, 16384, TIMEOUT)?;
        if !out.status.success() {
            return Err(failure(&out));
        }
        let result = self.probe(key).and_then(|pid| {
            let pid = pid.ok_or_else(|| io::Error::other("Painel encerrado antes de iniciar."))?;
            handoff(&listener, spec, &self.root, pid)
        });
        if let Err(error) = result {
            // The helper has no argv until handoff. If start or acknowledgement
            // fails, stop only this new server. Preserve any cleanup error.
            if let Err(cleanup) = self.stop(key) {
                return Err(io::Error::other(format!(
                    "{error}. Falha ao encerrar a criação incompleta: {cleanup}"
                )));
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn attach(
        &self,
        key: &Key,
        history: usize,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Session> {
        let pid = self.probe(key)?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "O processo persistente terminou.")
        })?;
        let socket = self.socket(key, false)?;
        let spec = Launch {
            exe: self.exe.clone(),
            path: self.path.clone(),
            cwd: self.root.clone(),
            args: vec![
                "-u".into(),
                "-N".into(),
                "-f".into(),
                "/dev/null".into(),
                "-S".into(),
                socket
                    .into_os_string()
                    .into_string()
                    .map_err(|_| io::Error::other("Caminho inválido."))?,
                "attach-session".into(),
                "-E".into(),
                "-t".into(),
                TARGET.into(),
            ],
            history,
            config_home: None,
            validation_lock: None,
        };
        Session::with_source(spec, Some(pid), wake)
    }

    pub fn stop(&self, key: &Key) -> io::Result<()> {
        let socket = match self.socket(key, false) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            result => result?,
        };
        if !available(&socket)? {
            return Ok(());
        }
        let life = match self.probe(key)? {
            None => return Ok(()),
            Some(pid) => match process::pidfd(pid) {
                Ok(fd) => Some(fd),
                Err(e) if e.raw_os_error() == Some(libc::ESRCH) => None,
                Err(e) => return Err(e),
            },
        };
        let mut cmd = self.command(&socket);
        cmd.args(["-N", "kill-session", "-t", TARGET]);
        let out = process::collect_tmux(cmd, 16384, TIMEOUT)?;
        if !out.status.success() && available(&socket)? {
            return Err(failure(&out));
        }
        if let Some(fd) = life {
            let mut watch = [process::poll_fd(fd.as_raw_fd(), libc::POLLIN)];
            process::poll(&mut watch, TIMEOUT.as_millis() as i32)?;
            if watch[0].revents == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Aguardando o encerramento do processo persistente.",
                ));
            }
        }
        Ok(())
    }
}

fn available(socket: &Path) -> io::Result<bool> {
    let meta = match fs::symlink_metadata(socket) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        value => value?,
    };
    if !meta.file_type().is_socket() || meta.uid() != unsafe { libc::geteuid() } {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Socket de terminal inválido.",
        ));
    }
    // A wedged server can fill its AF_UNIX listen backlog. Do not let a
    // blocking connect suspend an inventory or shutdown worker indefinitely.
    let path = socket.as_os_str().as_bytes();
    let mut addr = unsafe { std::mem::zeroed::<libc::sockaddr_un>() };
    if path.len() >= addr.sun_path.len() || path.contains(&0) {
        return Err(io::Error::other("Caminho de socket inválido."));
    }
    addr.sun_family = libc::AF_UNIX as _;
    for (dst, src) in addr.sun_path.iter_mut().zip(path) {
        *dst = *src as _;
    }
    let result = unsafe {
        let fd = OwnedFd::from_raw_fd(process::checked(libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            0,
        ))?);
        process::checked(libc::connect(
            fd.as_raw_fd(),
            std::ptr::addr_of!(addr).cast(),
            (std::mem::offset_of!(libc::sockaddr_un, sun_path) + path.len() + 1) as _,
        ))
    };
    match result {
        Ok(_) => Ok(true),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

// Both sides are local. A one-shot abstract name avoids files with commands,
// including when the GUI is killed between server creation and exec.
fn handoff(listener: &UnixListener, spec: &Launch, root: &Path, expected: u32) -> io::Result<()> {
    let mut fds = [process::poll_fd(listener.as_raw_fd(), libc::POLLIN)];
    process::poll(&mut fds, TIMEOUT.as_millis() as i32)?;
    if fds[0].revents == 0 {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "O painel tmux não confirmou a inicialização.",
        ));
    }
    let (mut stream, _) = listener.accept()?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let pid = validation_queue::same_user_peer(&stream)?;
    if pid != expected {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Conexão fora do painel esperado.",
        ));
    }
    let exe = fs::metadata(format!("/proc/{pid}/exe"))?;
    let ours = fs::metadata("/proc/self/exe")?;
    if (exe.dev(), exe.ino()) != (ours.dev(), ours.ino()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Painel tmux inesperado.",
        ));
    }
    validation_queue::register_pane(pid, root);
    let fields = std::iter::once(spec.cwd.as_os_str())
        .chain(std::iter::once(spec.exe.as_os_str()))
        .chain(spec.args.iter().map(OsStr::new))
        .map(OsStr::as_bytes)
        .collect::<Vec<_>>();
    if fields.iter().any(|f| f.contains(&0)) {
        return Err(io::Error::other("Argumento com byte NUL inválido."));
    }
    if fields
        .iter()
        .try_fold(0usize, |sum, field| sum.checked_add(field.len() + 1))
        .is_none_or(|size| size > LIMIT)
    {
        return Err(io::Error::other("Argumentos de terminal muito longos."));
    }
    let payload = fields.join(&0u8);
    stream.write_all(&(payload.len() as u32).to_be_bytes())?;
    stream.write_all(&payload)?;
    stream.shutdown(Shutdown::Write)?;
    let mut ack = [0];
    stream.read_exact(&mut ack).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("O painel não confirmou o início do terminal ({e})."),
        )
    })?;
    if ack != [b'+'] {
        return Err(io::Error::other("A CLI não iniciou no painel tmux."));
    }
    Ok(())
}

fn read_launch(stream: &mut impl Read) -> io::Result<Vec<u8>> {
    // EOF can arrive halfway through argv if the creating desktop exits.
    let mut prefix = [0; 4];
    stream.read_exact(&mut prefix)?;
    let length = u32::from_be_bytes(prefix) as usize;
    if length > LIMIT {
        return Err(io::Error::other("Argumentos inválidos."));
    }
    let mut payload = vec![0; length];
    stream.read_exact(&mut payload)?;
    Ok(payload)
}

// HUP from a closing PTY is process-directed. Whichever thread Linux
// chooses must wake the supervisor instead of terminating it before waitpid.
static PANE_SIGNAL_WRITER: std::sync::OnceLock<OwnedFd> = std::sync::OnceLock::new();

extern "C" fn pane_signal(signal: libc::c_int) {
    if matches!(signal, libc::SIGHUP | libc::SIGTERM)
        && let Some(fd) = PANE_SIGNAL_WRITER.get()
    {
        let byte = signal as u8;
        unsafe {
            let errno = libc::__errno_location();
            let previous = *errno;
            libc::write(fd.as_raw_fd(), std::ptr::addr_of!(byte).cast(), 1);
            *errno = previous;
        }
    }
}

fn pane_signals() -> io::Result<fs::File> {
    let mut fds = [-1; 2];
    unsafe {
        process::checked(libc::pipe2(
            fds.as_mut_ptr(),
            libc::O_CLOEXEC | libc::O_NONBLOCK,
        ))?;
        let reader = fs::File::from_raw_fd(fds[0]);
        let writer = OwnedFd::from_raw_fd(fds[1]);
        // The dedicated helper exits immediately after reaping. Keep its
        // handler's descriptor valid until exit, including on error.
        PANE_SIGNAL_WRITER
            .set(writer)
            .map_err(|_| io::Error::other("Canal de sinais já instalado."))?;
        let mut action: libc::sigaction = std::mem::zeroed();
        libc::sigemptyset(&mut action.sa_mask);
        action.sa_sigaction = pane_signal as *const () as usize;
        action.sa_flags = libc::SA_RESTART;
        for sig in [libc::SIGHUP, libc::SIGTERM, libc::SIGINT, libc::SIGQUIT] {
            process::checked(libc::sigaction(sig, &action, std::ptr::null_mut()))?;
        }
        // exec restores defaults for caught signals in the CLI, including
        // Ctrl+C and Ctrl+\, while the helper can always finish cleanup.
        Ok(reader)
    }
}

pub fn pane(name: Option<OsString>) -> io::Result<i32> {
    let name = name.ok_or_else(|| io::Error::other("Painel sem origem."))?;
    let mut stream = UnixStream::connect_addr(&SocketAddr::from_abstract_name(name.as_bytes())?)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    validation_queue::same_user_peer(&stream)?;
    let payload = read_launch(&mut stream)?;
    let mut fields = payload.split(|&b| b == 0).map(OsStr::from_bytes);
    let cwd = fields
        .next()
        .ok_or_else(|| io::Error::other("Pasta ausente."))?;
    let exe = fields
        .next()
        .ok_or_else(|| io::Error::other("Executável ausente."))?;
    // The inventory exposes this long-lived pane PID for task recovery.
    // Enter the work directory before launching the CLI or acknowledging it.
    env::set_current_dir(cwd)?;
    let mut cmd = Command::new(exe);
    cmd.args(fields);
    let _queue = env::var_os(validation_queue::LOCK_ENV)
        .map(|lock| validation_queue::Queue::new(Path::new(&lock), &mut cmd))
        .transpose()?;
    let scratch = process::Scratch::new(&crate::storage::config_directory()?)?;
    scratch.configure(&mut cmd);
    unsafe {
        process::checked(libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0))?;
    }
    let mut signals = pane_signals()?;
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            let _ = stream.write_all(b"!");
            return Err(e);
        }
    };
    let child_fd = match process::pidfd(child.id()) {
        Ok(fd) => fd,
        Err(e) => {
            let _ = stream.write_all(b"!");
            let _ = child.kill();
            let _ = child.wait();
            process::reap_tree()?;
            return Err(e);
        }
    };
    if let Err(e) = stream.write_all(b"+") {
        let _ = child.kill();
        let _ = child.wait();
        process::reap_tree()?;
        return Err(e);
    }
    drop(stream);
    let result = (|| {
        let mut fds = [
            process::poll_fd(child_fd.as_raw_fd(), libc::POLLIN),
            process::poll_fd(signals.as_raw_fd(), libc::POLLIN),
        ];
        loop {
            process::poll(&mut fds, -1)?;
            if fds[0].revents != 0 {
                let status = child.wait()?;
                return Ok(status
                    .code()
                    .unwrap_or_else(|| 128 + status.signal().unwrap_or(1)));
            }
            if fds[1].revents != 0 {
                let mut signal = [0];
                signals.read_exact(&mut signal)?;
                return Ok(128 + i32::from(signal[0]));
            }
        }
    })();
    process::reap_tree()?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::PermissionsExt, thread, time::Instant};

    #[test]
    fn interrupted_handoff_rejects_an_incomplete_last_argument() {
        let payload = b"/tmp\0/bin/sh\0-c\0echo completo";
        let mut data = (payload.len() as u32).to_be_bytes().to_vec();
        data.extend_from_slice(payload);
        assert_eq!(read_launch(&mut &data[..]).unwrap(), payload);
        data.pop();
        assert_eq!(
            read_launch(&mut &data[..]).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }

    #[test]
    fn keys_are_stable_and_cannot_be_interpreted_as_paths_or_tmux_targets() {
        let a = Key::new().unwrap();
        let b = Key::new().unwrap();
        assert_ne!(a, b);
        assert_eq!(
            a,
            serde_json::from_str::<Key>(&serde_json::to_string(&a).unwrap()).unwrap()
        );
        for bad in [
            "",
            "../server",
            "=clodagy",
            &"A".repeat(32),
            &"0".repeat(33),
        ] {
            assert!(serde_json::from_value::<Key>(serde_json::json!(bad)).is_err());
        }
    }

    #[test]
    fn missing_tmux_and_unknown_session_are_distinct() {
        let dir = env::temp_dir().join(format!("clodagy-persist-unit-{}", new_key().unwrap()));
        fs::create_dir(&dir).unwrap();
        let result = Backend::discover(&dir, dir.as_os_str());
        assert!(matches!(result,Err(e) if e.kind()==io::ErrorKind::NotFound));
        let tmux = dir.join("tmux");
        fs::write(&tmux, "unused").unwrap();
        assert!(Backend::discover(&dir, dir.as_os_str()).is_err());
        fs::set_permissions(&tmux, fs::Permissions::from_mode(0o700)).unwrap();
        let backend = Backend::discover(&dir, dir.as_os_str()).unwrap();
        let key = Key::new().unwrap();
        assert!(backend.inventory().unwrap().is_empty());
        assert!(backend.probe(&key).unwrap().is_none());
        assert!(backend.stop(&key).is_ok());
        assert!(matches!(backend.attach(&key,10,||{}),Err(e) if e.kind()==io::ErrorKind::NotFound));
        assert!(!backend.directory().exists());
        let control = backend.socket(&key, true).unwrap();
        symlink(&tmux, &control).unwrap();
        assert!(matches!(backend.probe(&key),Err(e) if e.kind()==io::ErrorKind::PermissionDenied));
        assert!(backend.stop(&key).is_err());
        assert!(tmux.is_file());
        fs::remove_dir_all(&dir).unwrap();
    }

    // Runs in the controlling PTY of the scoped, test-only tmux server.
    #[test]
    #[ignore = "Invocado exclusivamente pelo tmux isolado do teste"]
    fn pane_child() {
        if let Some(name) = env::var_os("CLODAGY_PANE_TEST_RENDEZVOUS") {
            std::process::exit(pane(Some(name)).unwrap());
        }
    }

    #[test]
    #[ignore = "Requer CLODAGY_TEST_TMUX absoluto e suporte Linux a PTY/socket/pidfd"]
    fn real_tmux_preserves_pid_input_arguments_scope_and_explicit_stop() {
        let tmux =
            PathBuf::from(env::var_os("CLODAGY_TEST_TMUX").expect("indique um tmux de teste"));
        assert!(tmux.is_absolute());
        let root = env::temp_dir().join(format!("clodagy-persist-test-{}", new_key().unwrap()));
        let config =
            root.join("pasta de configuração com um nome comprido para exercitar o caminho Unix");
        let cwd = root.join("projeto com espaço");
        let profile = root.join("perfil pessoal");
        for path in [&config, &cwd, &profile] {
            fs::create_dir_all(path).unwrap();
        }
        let path = env::join_paths([
            tmux.parent().unwrap(),
            Path::new("/usr/bin"),
            Path::new("/bin"),
        ])
        .unwrap();
        let backend = Backend::discover(&config, &path).unwrap();
        let key = Key::new().unwrap();
        struct Cleanup(Backend, Key, PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.stop(&self.1);
                if let Ok(socket) = self.0.socket(&self.1, false)
                    && let Some(alias) = socket.parent()
                    && fs::read_link(alias).ok().as_ref() == Some(&self.0.directory())
                {
                    let _ = fs::remove_file(alias);
                }
                let _ = fs::remove_dir_all(&self.2);
            }
        }
        let _cleanup = Cleanup(backend.clone(), key.clone(), root.clone());
        let spec = Launch {
            exe: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                r#"/bin/sh -c 'trap "" HUP TERM; echo "$$" >> descendants; exec /bin/sleep 8' &
printf '%s\n' "$$" >> starts
printf '%s\n' "$1" "$2" "$3" "$4" "$CODEX_HOME" "$PWD" > args
while IFS= read -r line; do [ "$line" != bye ] || exit 0; printf '%s\n' "$line" >> input; done"#
                    .into(),
                "simulado".into(),
                "com espaço".into(),
                ";".into(),
                "$HOME".into(),
                "".into(),
            ],
            path,
            config_home: Some(agents::ConfigHome::Codex(profile.clone())),
            validation_lock: None,
            cwd: cwd.clone(),
            history: 100,
        };
        let launch_fixture = |cmd: &mut Command, name: &str| {
            cmd.env("CLODAGY_PANE_TEST_RENDEZVOUS", name)
                .arg(format!("/proc/{}/exe", std::process::id()))
                .args([
                    "--ignored",
                    "--exact",
                    "persistent::tests::pane_child",
                    "--nocapture",
                ]);
        };
        let create = |key: &Key| backend.create_with(key, &spec, launch_fixture);
        create(&key).unwrap();
        let wait = |f: &dyn Fn() -> bool| {
            let until = Instant::now() + TIMEOUT;
            while !f() {
                assert!(Instant::now() < until, "tempo de teste excedido");
                thread::sleep(Duration::from_millis(15));
            }
        };
        // Shell redirection creates the file before printf writes its contents.
        wait(&|| {
            fs::read_to_string(cwd.join("args"))
                .is_ok_and(|data| data.ends_with('\n') && data.lines().count() >= 6)
        });
        assert_eq!(
            fs::read_to_string(cwd.join("args")).unwrap(),
            format!(
                "com espaço\n;\n$HOME\n\n{}\n{}\n",
                profile.display(),
                cwd.display()
            )
        );
        let process = fs::read_to_string(cwd.join("starts")).unwrap();
        wait(&|| {
            fs::read_to_string(cwd.join("descendants")).is_ok_and(|data| !data.trim().is_empty())
        });
        let descendant = fs::read_to_string(cwd.join("descendants")).unwrap();
        let pid = backend.probe(&key).unwrap().unwrap();
        assert_ne!(env::current_dir().unwrap(), cwd);
        assert_eq!(
            fs::read_link(format!("/proc/{pid}/cwd")).unwrap(),
            cwd.canonicalize().unwrap()
        );
        assert!(matches!(create(&key),Err(e) if e.kind()==io::ErrorKind::AlreadyExists));
        let reopened = Backend::discover(&config, &spec.path).unwrap();
        assert_eq!(reopened.inventory().unwrap(), [(key.clone(), pid)]);
        let other = Backend::discover(&root, &spec.path).unwrap();
        assert!(other.inventory().unwrap().is_empty());
        assert!(other.probe(&key).unwrap().is_none());
        let mut input = reopened.command(&reopened.socket(&key, false).unwrap());
        input.args(["-N", "send-keys", "-t", "=clodagy:0.0", "resposta", "Enter"]);
        let output = input.output().unwrap();
        assert!(output.status.success(), "{}", failure(&output));
        wait(&|| fs::read_to_string(cwd.join("input")).is_ok_and(|data| data.ends_with('\n')));
        assert_eq!(fs::read_to_string(cwd.join("input")).unwrap(), "resposta\n");
        assert_eq!(fs::read_to_string(cwd.join("starts")).unwrap(), process);
        reopened.stop(&key).unwrap();
        wait(&|| reopened.probe(&key).unwrap().is_none());
        for (role, pid) in [("CLI", process.trim()), ("descendente", descendant.trim())] {
            match fs::read_to_string(format!("/proc/{pid}/stat")) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                state => panic!("{role} após encerrar o painel: {state:?}"),
            }
        }
        assert!(reopened.inventory().unwrap().is_empty());
        assert!(reopened.attach(&key, 50, || {}).is_err());
        assert_eq!(fs::read_to_string(cwd.join("starts")).unwrap(), process);

        // Natural completion is terminal as well. Reattach never turns into
        // new-session when the pane has gone away.
        let second = Key::new().unwrap();
        create(&second).unwrap();
        let mut finish = reopened.command(&reopened.socket(&second, false).unwrap());
        finish.args(["-N", "send-keys", "-t", "=clodagy:0.0", "bye", "Enter"]);
        assert!(finish.status().unwrap().success());
        wait(&|| reopened.probe(&second).is_ok_and(|pid| pid.is_none()));
        assert!(reopened.attach(&second, 50, || {}).is_err());
        assert!(reopened.stop(&second).is_ok());
        assert_eq!(
            fs::read_to_string(cwd.join("starts"))
                .unwrap()
                .lines()
                .count(),
            2
        );

        // The selected folder may disappear between validation and handoff.
        // Recovery must never show a pane running in the creator's folder.
        let vanished = root.join("pasta temporária");
        fs::create_dir(&vanished).unwrap();
        let invalid = Launch {
            cwd: vanished.clone(),
            ..spec
        };
        let failed = Key::new().unwrap();
        assert!(
            backend
                .create_with(&failed, &invalid, |cmd, name| {
                    fs::remove_dir(&vanished).unwrap();
                    launch_fixture(cmd, name);
                })
                .is_err()
        );
        wait(&|| reopened.probe(&failed).is_ok_and(|pid| pid.is_none()));
        assert!(reopened.inventory().unwrap().is_empty());
    }
}
