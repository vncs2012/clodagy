//! Limit concurrent one-shot validations across sessions and worktrees.
pub mod metrics;
mod observer;
pub use observer::{Validation, listen, observe};
pub(crate) use observer::{persistent_observer, register_pane, same_user_peer};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{
            fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::Command,
};

pub const LOCK_FILE: &str = "claude-validation.lock";
pub const MAX_CAPACITY: usize = 8;
const CAPACITY_FILE: &str = "claude-validation.capacity";
const ADMISSION_FILE: &str = "claude-validation.admission.lock";
pub const LOCK_ENV: &str = "CLODAGY_VALIDATION_LOCK";
pub const RECIPE: &str = "validation-recipe";
pub const RECIPE_EVIDENCE: &str = "validation-recipe-evidence";
pub const RUN: &str = "--clodagy-run-validation";
const BIN_ENV: &str = "CLODAGY_VALIDATION_BIN";
const OWNER_ENV: &str = "CLODAGY_VALIDATION_OWNER";
const TOOLS: &[&str] = &[
    "npm",
    "npx",
    "pnpm",
    "yarn",
    "bun",
    "bunx",
    "tsc",
    "vue-tsc",
    "jest",
    "vitest",
    "eslint",
    "expo",
    "expo-doctor",
    "cargo",
    "gradle",
    "pytest",
];

pub struct Queue(PathBuf);

impl Queue {
    pub fn new(lock: &Path, command: &mut Command) -> io::Result<Self> {
        let path = env::var_os("PATH").unwrap_or_default();
        let directory = lock.with_file_name(format!(
            ".claude-validation-{}",
            crate::chat::memory::new_key()?
        ));
        fs::DirBuilder::new().mode(0o700).create(&directory)?;
        let queue = Self(directory);
        let supervisor = std::process::id();
        for tool in TOOLS {
            if executable(&path, OsStr::new(tool), None).is_none() {
                continue;
            }
            let shim = queue.0.join(tool);
            fs::write(
                &shim,
                format!("#!/bin/sh\nexec /proc/{supervisor}/exe {RUN} {tool} \"$@\"\n"),
            )?;
            fs::set_permissions(shim, fs::Permissions::from_mode(0o700))?;
        }
        let path = env::join_paths(std::iter::once(queue.0.clone()).chain(env::split_paths(&path)))
            .map_err(io::Error::other)?;
        command
            .env("PATH", path)
            .env(BIN_ENV, &queue.0)
            .env_remove(OWNER_ENV);
        Ok(queue)
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn executable(path: &OsStr, tool: &OsStr, shim: Option<&Path>) -> Option<PathBuf> {
    env::split_paths(path)
        .filter(|dir| Some(dir.as_path()) != shim)
        .map(|dir| dir.join(tool))
        .find(|file| {
            file.metadata()
                .is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
        })
        .and_then(|file| std::path::absolute(file).ok())
}

fn positional(args: &[OsString]) -> impl Iterator<Item = &str> {
    let mut args = args.iter();
    std::iter::from_fn(move || {
        while let Some(arg) = args.next().and_then(|arg| arg.to_str()) {
            match arg {
                "--prefix" | "--workspace" | "-w" | "--filter" | "-F" | "--dir" | "-C"
                | "--cwd" | "--package" | "-p" | "--cache" => {
                    args.next();
                }
                arg if arg.starts_with(['-', '+']) => {}
                arg => return Some(arg),
            }
        }
        None
    })
}

fn validation_script(name: &str) -> bool {
    matches!(
        name.split(':').next(),
        Some(
            "build"
                | "check"
                | "typecheck"
                | "type-check"
                | "lint"
                | "test"
                | "validate"
                | "verify"
        )
    )
}

fn invoked_tool(tool: Option<&str>, action: Option<&str>) -> bool {
    match tool {
        Some("expo") => matches!(action, Some("export" | "export:embed" | "prebuild")),
        Some("vitest") => action == Some("run"),
        Some("tsc" | "vue-tsc" | "jest" | "eslint" | "expo-doctor" | "pytest") => true,
        _ => false,
    }
}

fn heavy(tool: &str, args: &[OsString]) -> bool {
    if args.iter().any(|arg| {
        matches!(
            arg.to_str(),
            Some("--watch" | "--watchAll" | "--watch-all" | "--version" | "--help")
        )
    }) {
        return false;
    }
    let mut words = positional(args);
    let action = words.next();
    match tool {
        "npm" | "pnpm" | "yarn" | "bun" => match action {
            Some("ci" | "install" | "i" | "add" | "rebuild") => true,
            Some("run" | "run-script") => words.next().is_some_and(validation_script),
            Some("exec" | "dlx" | "x") => invoked_tool(words.next(), words.next()),
            Some(action) => validation_script(action) || invoked_tool(Some(action), words.next()),
            None => tool == "yarn" && args.is_empty(),
        },
        "npx" | "bunx" => invoked_tool(action, words.next()),
        "cargo" => matches!(
            action,
            Some("build" | "check" | "clippy" | "test" | "bench" | "rustc")
        ),
        "gradle" => action.is_some_and(|action| {
            let task = action.rsplit(':').next().unwrap_or_default();
            matches!(task, "build" | "check" | "test")
                || ["assemble", "bundle", "lint", "test"]
                    .iter()
                    .any(|prefix| task.starts_with(prefix))
        }),
        _ => invoked_tool(Some(tool), action),
    }
}

pub fn capacity(root: &Path) -> io::Result<usize> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(root.join(CAPACITY_FILE))
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(1),
        Err(error) => return Err(error),
    };
    let mut value = String::new();
    if file.metadata()?.is_file() {
        file.take(32).read_to_string(&mut value)?;
    }
    value
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|count| value.len() < 32 && (1..=MAX_CAPACITY).contains(count))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Limite de validações inválido."))
}

pub fn set_capacity(root: &Path, count: usize) -> io::Result<()> {
    if !(1..=MAX_CAPACITY).contains(&count) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Limite de validações fora do intervalo permitido.",
        ));
    }
    let temp = root.join(format!(
        ".{CAPACITY_FILE}-{}",
        crate::chat::memory::new_key()?
    ));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp)?;
    let result = (|| {
        writeln!(file, "{count}")?;
        file.sync_all()?;
        let admission = open_lock(&root.join(ADMISSION_FILE), true)?;
        admission.lock()?;
        fs::rename(&temp, root.join(CAPACITY_FILE))
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn open_lock(path: &Path, create: bool) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

fn slots(base: &Path) -> impl Iterator<Item = PathBuf> {
    std::iter::once(base.to_path_buf()).chain((1..MAX_CAPACITY).map(move |index| {
        let mut path = base.as_os_str().to_owned();
        path.push(format!(".slot-{index}"));
        PathBuf::from(path)
    }))
}

fn already_locked(base: &Path) -> Option<()> {
    let owner = env::var(OWNER_ENV).ok()?;
    let (pid, fd) = owner.split_once('/')?;
    let pid = pid.parse::<u32>().ok()?;
    let fd = fd.parse::<u32>().ok()?;
    let owner = fs::metadata(format!("/proc/{pid}/fd/{fd}")).ok()?;
    slots(base)
        .any(|path| {
            path.symlink_metadata()
                .is_ok_and(|slot| slot.dev() == owner.dev() && slot.ino() == owner.ino())
        })
        .then_some(())
}

fn try_acquire(base: &Path, root: &Path) -> io::Result<Option<File>> {
    let admission = open_lock(&root.join(ADMISSION_FILE), true)?;
    match admission.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(error)) => return Err(error),
    }
    let capacity = capacity(root)?;
    let mut occupied = 0;
    let mut available = None;
    // Inspect slots above the current limit too. A lower limit never evicts
    // an active validation, and no waiter can overtake that reduction.
    for path in slots(base) {
        let file = match open_lock(&path, available.is_none()) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound && available.is_some() => {
                continue;
            }
            Err(error) => return Err(error),
        };
        match file.try_lock() {
            Ok(()) => {
                if available.is_none() {
                    available = Some(file);
                }
            }
            Err(TryLockError::WouldBlock) => {
                occupied += 1;
                if occupied >= capacity {
                    return Ok(None);
                }
            }
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
    Ok(available)
}

// Never send arbitrary shell text or paths to the desktop. The shell remains
// the displayed executable when a recipe starts with anything unrecognized.
fn recipe_tool(script: &OsStr) -> &'static str {
    let first = script.to_str().and_then(|s| s.split_whitespace().next());
    TOOLS
        .iter()
        .copied()
        .find(|name| Some(*name) == first)
        .unwrap_or("/bin/sh")
}

pub fn run(mut args: impl Iterator<Item = OsString>) -> io::Result<i32> {
    let tool = args
        .next()
        .and_then(|tool| tool.into_string().ok())
        .filter(|tool| {
            matches!(tool.as_str(), RECIPE | RECIPE_EVIDENCE) || TOOLS.contains(&tool.as_str())
        })
        .ok_or_else(|| io::Error::other("Ferramenta de validação desconhecida."))?;
    let args: Vec<_> = args.collect();
    if tool == RECIPE_EVIDENCE {
        return crate::comparison::evidence::execute(
            &args,
            lock_root(&lock_path()?)?,
            |script, command| lock(recipe_tool(script), true, command),
        );
    }
    if tool == RECIPE {
        if args.len() != 2 || args[0] != "-c" {
            return Err(io::Error::other("Receita de validação inválida."));
        }
        let mut command = Command::new("/bin/sh");
        let label = recipe_tool(&args[1]);
        command.args(args);
        let _lock = lock(label, true, &mut command)?;
        return Err(command.exec());
    }
    let path = env::var_os("PATH").unwrap_or_default();
    let shim = env::var_os(BIN_ENV).map(PathBuf::from);
    let exe = executable(&path, OsStr::new(&tool), shim.as_deref()).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("{tool}: comando indisponível."),
        )
    })?;
    let mut command = Command::new(exe);
    command.args(&args);
    let _lock = if heavy(&tool, &args) {
        lock(&tool, false, &mut command)?
    } else {
        None
    };
    Err(command.exec())
}

fn lock_path() -> io::Result<PathBuf> {
    env::var_os(LOCK_ENV)
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("Fila de validações indisponível."))
}

fn lock_root(path: &Path) -> io::Result<&Path> {
    path.parent()
        .ok_or_else(|| io::Error::other("Fila de validações indisponível."))
}

fn lock(tool: &str, recipe: bool, command: &mut Command) -> io::Result<Option<OwnedFd>> {
    let path = lock_path()?;
    if already_locked(&path).is_some() {
        return Ok(None);
    }
    let root = lock_root(&path)?;
    let file = observer::acquire(|| try_acquire(&path, root), tool, recipe)?;
    // Keep the lock across exec so the real tool receives signals and releases its own slot.
    let fd = unsafe { crate::process::checked(libc::fcntl(file.as_raw_fd(), libc::F_DUPFD, 64))? };
    command.env(OWNER_ENV, format!("{}/{fd}", std::process::id()));
    Ok(Some(unsafe { OwnedFd::from_raw_fd(fd) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipe_labels_never_disclose_arbitrary_shell_words() {
        assert_eq!(recipe_tool(OsStr::new("  cargo test -- secret")), "cargo");
        assert_eq!(
            recipe_tool(OsStr::new("TOKEN=secret cargo test")),
            "/bin/sh"
        );
        assert_eq!(recipe_tool(OsStr::new("private-command arg")), "/bin/sh");
    }

    #[test]
    fn capacity_defaults_validates_and_replaces_the_saved_limit() {
        let root = env::temp_dir().join(format!(
            "clodagy-capacity-test-{}",
            crate::chat::memory::new_key().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        assert_eq!(capacity(&root).unwrap(), 1);
        set_capacity(&root, MAX_CAPACITY).unwrap();
        for invalid in [0, MAX_CAPACITY + 1] {
            assert_eq!(
                set_capacity(&root, invalid).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
        assert_eq!(capacity(&root).unwrap(), MAX_CAPACITY);
        fs::write(root.join(CAPACITY_FILE), "quebrado").unwrap();
        assert_eq!(
            capacity(&root).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        set_capacity(&root, 2).unwrap();
        assert_eq!(capacity(&root).unwrap(), 2);
        fs::remove_dir_all(root).unwrap();
    }
}
