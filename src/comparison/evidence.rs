//! Records written by the validation process, independently of the desktop.

use super::checkout;
use crate::validation_queue::RECIPE_EVIDENCE;
use serde::{Deserialize, Serialize};
use std::{
    ffi::{OsStr, OsString},
    fs::{self, DirBuilder, File, OpenOptions, TryLockError},
    io::{self, Read},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{
            fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
            process::ExitStatusExt,
        },
    },
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const DIRECTORY: &str = "comparison-evidence";
const MAX_RECORD_BYTES: u64 = 64 * 1024;
const TEAM_RECIPE: &str = "team-v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub head: String,
    pub fingerprint: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub task: u64,
    pub ticket: String,
    pub checkout: Option<Stamp>,
    pub capture_error: Option<String>,
    pub queued_at: i64,
    pub started_at: Option<i64>,
    pub wait_ms: Option<u64>,
    pub run_ms: Option<u64>,
    pub code: Option<i32>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub record: Record,
    pub running: bool,
}

pub fn args(
    command: &str,
    comparison: u64,
    side: usize,
    task: u64,
    ticket: &str,
    tree: &Path,
    base: &str,
) -> Result<Vec<String>, String> {
    let tree = tree
        .to_str()
        .ok_or("A pasta da worktree não está em UTF-8.")?;
    let args = vec![
        comparison.to_string(),
        side.to_string(),
        task.to_string(),
        ticket.to_owned(),
        tree.to_owned(),
        base.to_owned(),
        command.to_owned(),
    ];
    Spec::parse(args.iter().map(OsStr::new)).map_err(|e| e.to_string())?;
    Ok(std::iter::once(RECIPE_EVIDENCE.to_owned())
        .chain(args)
        .collect())
}

pub fn team_args(
    command: &str,
    task: u64,
    ticket: &str,
    tree: &Path,
    expected: &Stamp,
) -> Result<Vec<String>, String> {
    let tree = tree
        .to_str()
        .ok_or("A pasta candidata não está em UTF-8.")?;
    let args = vec![
        TEAM_RECIPE.to_owned(),
        task.to_string(),
        ticket.to_owned(),
        tree.to_owned(),
        expected.head.clone(),
        expected.fingerprint.clone(),
        command.to_owned(),
    ];
    Spec::parse(args.iter().map(OsStr::new)).map_err(|e| e.to_string())?;
    Ok(std::iter::once(RECIPE_EVIDENCE.to_owned())
        .chain(args)
        .collect())
}

enum Slot {
    Comparison(u64, usize),
    Team(u64),
}

enum Candidate<'a> {
    Comparison { base: &'a str },
    Team { head: &'a str, fingerprint: &'a str },
}

struct Spec<'a> {
    slot: Slot,
    task: u64,
    ticket: &'a str,
    tree: &'a Path,
    candidate: Candidate<'a>,
    command: &'a str,
}

impl<'a> Spec<'a> {
    fn parse(args: impl Iterator<Item = &'a OsStr>) -> io::Result<Self> {
        let values = args.map(OsStr::to_str).collect::<Option<Vec<_>>>();
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Evidência de validação inválida.",
            )
        };
        let values = values.ok_or_else(invalid)?;
        let (slot, task, ticket, tree, candidate, command) = match *values.as_slice() {
            [TEAM_RECIPE, task, ticket, tree, head, fingerprint, command]
                if hex(head, &[40, 64])
                    && fingerprint
                        .strip_prefix("v1:")
                        .is_some_and(|value| hex(value, &[16])) =>
            {
                let task = task.parse().map_err(|_| invalid())?;
                (
                    Slot::Team(task),
                    task,
                    ticket,
                    tree,
                    Candidate::Team { head, fingerprint },
                    command,
                )
            }
            [comparison, side, task, ticket, tree, base, command] if hex(base, &[40, 64]) => {
                let comparison = comparison.parse().map_err(|_| invalid())?;
                let side = side.parse().map_err(|_| invalid())?;
                let task = task.parse().map_err(|_| invalid())?;
                if side >= 2 {
                    return Err(invalid());
                }
                (
                    Slot::Comparison(comparison, side),
                    task,
                    ticket,
                    tree,
                    Candidate::Comparison { base },
                    command,
                )
            }
            _ => return Err(invalid()),
        };
        let tree = Path::new(tree);
        if !hex(ticket, &[32])
            || !tree.is_absolute()
            || tree.as_os_str().as_encoded_bytes().contains(&0)
            || command.trim().is_empty()
            || command.contains('\0')
        {
            return Err(invalid());
        }
        Ok(Self {
            slot,
            task,
            ticket,
            tree,
            candidate,
            command,
        })
    }

    fn snapshot(&self) -> Result<Stamp, String> {
        let tree = self.tree.canonicalize().map_err(|e| e.to_string())?;
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        if !cwd.starts_with(&tree) {
            return Err("A pasta de execução está fora da pasta validada.".into());
        }
        match self.candidate {
            Candidate::Comparison { base } => {
                let snapshot = checkout::snapshot(&tree, base)?;
                Ok(Stamp {
                    head: snapshot.head,
                    fingerprint: snapshot.fingerprint,
                })
            }
            Candidate::Team { head, fingerprint } => {
                let actual = crate::team::candidate::capture(&cwd)?;
                matching_stamp(actual, head, fingerprint)
            }
        }
    }
}

fn matching_stamp(actual: Option<Stamp>, head: &str, fingerprint: &str) -> Result<Stamp, String> {
    let actual = actual.ok_or("O candidato Git não está disponível para a receita.")?;
    if actual.head != head || actual.fingerprint != fingerprint {
        return Err("O candidato mudou enquanto a receita aguardava na fila.".into());
    }
    Ok(actual)
}

fn hex(value: &str, widths: &[usize]) -> bool {
    widths.contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

fn elapsed_ms(time: Instant) -> u64 {
    u64::try_from(time.elapsed().as_millis()).unwrap_or(u64::MAX)
}

struct Claim(File);

impl Claim {
    fn inherit(&self) -> io::Result<OwnedFd> {
        // Keep the claim held if the wrapper dies but its shell is still alive.
        let fd =
            unsafe { crate::process::checked(libc::fcntl(self.0.as_raw_fd(), libc::F_DUPFD, 64))? };
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        // A detached descendant with an inherited descriptor must not keep a
        // successfully completed execution claimed after the shell exits.
        let _ = self.0.unlock();
    }
}

struct TerminalSignal {
    number: libc::c_int,
    previous: libc::sigaction,
}

impl TerminalSignal {
    fn catch(number: libc::c_int) -> io::Result<Self> {
        extern "C" fn noop(_: libc::c_int) {}

        // A caught signal resets to the default across exec. This allows the
        // foreground shell to receive terminal interrupts while the wrapper
        // stays alive to save the shell's actual exit status.
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = noop as *const () as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        let mut previous = std::mem::MaybeUninit::uninit();
        unsafe {
            libc::sigemptyset(&mut action.sa_mask);
            crate::process::checked(libc::sigaction(number, &action, previous.as_mut_ptr()))?;
            Ok(Self {
                number,
                previous: previous.assume_init(),
            })
        }
    }
}

impl Drop for TerminalSignal {
    fn drop(&mut self) {
        unsafe { libc::sigaction(self.number, &self.previous, std::ptr::null_mut()) };
    }
}

struct Store {
    directory: File,
    stem: String,
}

impl Store {
    fn open(root: &Path, slot: &Slot, create: bool) -> io::Result<Self> {
        let stem = match slot {
            Slot::Comparison(comparison, side) if *side < 2 => format!("{comparison}-{side}"),
            Slot::Comparison(..) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Lado da comparação inválido.",
                ));
            }
            Slot::Team(task) => format!("team-{task}"),
        };
        let path = root.join(DIRECTORY);
        if create {
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => File::open(root)?.sync_all()?,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(path)?;
        let metadata = directory.metadata()?;
        // The store holds only records for the current user.
        if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "A pasta de evidências não é privada.",
            ));
        }
        Ok(Self { directory, stem })
    }

    fn path(&self, suffix: &str) -> PathBuf {
        PathBuf::from(format!(
            "/proc/self/fd/{}/{}{suffix}",
            self.directory.as_raw_fd(),
            self.stem
        ))
    }

    fn lock(&self, create: bool) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(create)
            .create(create)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.path(".lock"))?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Trava de evidência inválida.",
            ));
        }
        Ok(file)
    }

    fn claim(&self) -> io::Result<Claim> {
        let lock = self.lock(true)?;
        // Allow a simultaneous reader to finish probing the lock. A second
        // execution never waits in the queue for the same evidence record.
        let deadline = Instant::now() + Duration::from_millis(30);
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(Claim(lock)),
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "Já existe uma validação deste lado em execução.",
                    ));
                }
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
    }

    fn open_record(&self) -> io::Result<Option<File>> {
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.path(".json"))
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Arquivo de evidência inválido.",
            ));
        }
        Ok(Some(file))
    }

    fn read_record(file: File) -> io::Result<Record> {
        let mut data = Vec::new();
        file.take(MAX_RECORD_BYTES + 1).read_to_end(&mut data)?;
        if data.len() as u64 > MAX_RECORD_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Arquivo de evidência muito grande.",
            ));
        }
        serde_json::from_slice(&data).map_err(io::Error::other)
    }

    fn read(&self) -> io::Result<Option<Record>> {
        self.open_record()?.map(Self::read_record).transpose()
    }

    fn write(&self, record: &Record) -> io::Result<()> {
        let key = crate::chat::memory::new_key()?;
        let temp = self.path(&format!("-{key}.tmp"));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let result = (|| {
            serde_json::to_writer(&file, record).map_err(io::Error::other)?;
            file.sync_all()?;
            fs::rename(&temp, self.path(".json"))?;
            self.directory.sync_all()
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}

pub fn read(root: &Path, comparison: u64, side: usize) -> io::Result<Option<Observation>> {
    read_slot(root, &Slot::Comparison(comparison, side))
}

pub fn read_team(root: &Path, task: u64) -> io::Result<Option<Observation>> {
    read_slot(root, &Slot::Team(task))
}

fn read_slot(root: &Path, slot: &Slot) -> io::Result<Option<Observation>> {
    let store = match Store::open(root, slot, false) {
        Ok(store) => store,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let lock = match store.lock(false) {
        Ok(lock) => lock,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let running = match lock.try_lock_shared() {
        Ok(()) => false,
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(error)) => return Err(error),
    };
    // Anchor the record inode while probing the claim. Release the shared
    // lock before reading or parsing it so an ordinary launch is not delayed.
    let file = store.open_record()?;
    drop(lock);
    let record = file.map(Store::read_record).transpose()?;
    Ok(record.map(|record| Observation {
        running: running && record.code.is_none() && record.error.is_none(),
        record,
    }))
}

fn fail(store: &Store, record: &mut Record, error: io::Error) -> io::Result<i32> {
    record.error = Some(error.to_string());
    store.write(record)?;
    Err(error)
}

pub(crate) fn execute(
    args: &[OsString],
    root: &Path,
    admit: impl FnOnce(&OsStr, &mut Command) -> io::Result<Option<OwnedFd>>,
) -> io::Result<i32> {
    let spec = Spec::parse(args.iter().map(OsString::as_os_str))?;
    let store = Store::open(root, &spec.slot, true)?;
    let claim = store.claim()?;
    if store
        .read()?
        .is_some_and(|record| record.ticket == spec.ticket)
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Esta validação já foi registrada.",
        ));
    }
    let queued = Instant::now();
    let mut record = Record {
        task: spec.task,
        ticket: spec.ticket.to_owned(),
        checkout: None,
        capture_error: None,
        queued_at: unix_now(),
        started_at: None,
        wait_ms: None,
        run_ms: None,
        code: None,
        error: None,
    };
    store.write(&record)?;
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", spec.command]);
    let _slot = match admit(OsStr::new(spec.command), &mut shell) {
        Ok(slot) => slot,
        Err(error) => {
            record.wait_ms = Some(elapsed_ms(queued));
            return fail(&store, &mut record, error);
        }
    };
    record.wait_ms = Some(elapsed_ms(queued));
    match spec.snapshot() {
        Ok(stamp) => record.checkout = Some(stamp),
        Err(error) if matches!(spec.candidate, Candidate::Team { .. }) => {
            record.capture_error = Some(error.clone());
            return fail(&store, &mut record, io::Error::other(error));
        }
        Err(error) => record.capture_error = Some(error),
    }
    let prepare = || -> io::Result<_> {
        Ok((
            claim.inherit()?,
            TerminalSignal::catch(libc::SIGINT)?,
            TerminalSignal::catch(libc::SIGQUIT)?,
        ))
    };
    let (_shell_claim, _sigint, _sigquit) = match prepare() {
        Ok(resources) => resources,
        Err(error) => return fail(&store, &mut record, error),
    };
    record.started_at = Some(unix_now());
    store.write(&record)?;

    let started = Instant::now();
    let status = shell.status();
    record.run_ms = Some(elapsed_ms(started));
    let code = match status {
        Ok(status) => status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(1)),
        Err(error) => return fail(&store, &mut record, error),
    };
    record.code = Some(code);
    store.write(&record)?;
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp() -> Stamp {
        Stamp {
            head: "a".repeat(40),
            fingerprint: "v1:1234567890abcdef".into(),
        }
    }

    #[test]
    fn team_recipe_requires_a_complete_matching_candidate() {
        let expected = stamp();
        let ticket = "b".repeat(32);
        assert!(team_args("exit 0", 1, &ticket, Path::new("/repo"), &expected).is_ok());
        let missing_fingerprint = Stamp {
            fingerprint: String::new(),
            ..expected.clone()
        };
        assert!(
            team_args(
                "exit 0",
                1,
                &ticket,
                Path::new("/repo"),
                &missing_fingerprint
            )
            .is_err()
        );
        assert!(matching_stamp(None, &expected.head, &expected.fingerprint).is_err());
        assert!(
            matching_stamp(
                Some(expected.clone()),
                &expected.head,
                "v1:ffffffffffffffff"
            )
            .is_err()
        );
        assert_eq!(
            matching_stamp(
                Some(expected.clone()),
                &expected.head,
                &expected.fingerprint
            ),
            Ok(expected)
        );
    }

    #[test]
    fn failed_team_capture_after_admission_records_error_in_its_own_slot() {
        let root = std::env::temp_dir().join(crate::chat::memory::new_key().unwrap());
        fs::create_dir(&root).unwrap();
        let ticket = "b".repeat(32);
        let expected = stamp();
        let args = team_args("exit 0", 3, &ticket, &root.join("missing"), &expected).unwrap();
        let args = args
            .into_iter()
            .skip(1)
            .map(OsString::from)
            .collect::<Vec<_>>();
        let mut admitted = false;
        let result = execute(&args, &root, |_, _| {
            admitted = true;
            Ok(None)
        });
        assert!(admitted);
        assert!(result.is_err());
        let entry = read_team(&root, 3).unwrap().unwrap();
        assert!(!entry.running);
        assert_eq!(entry.record.task, 3);
        assert_eq!(entry.record.ticket, ticket);
        assert!(entry.record.started_at.is_none());
        assert!(entry.record.code.is_none());
        assert!(entry.record.error.is_some());
        assert!(read(&root, 3, 0).unwrap().is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
