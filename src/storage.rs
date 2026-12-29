use crate::workspace::Workspace;
use std::{
    collections::VecDeque,
    env,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
};

const WORKSPACE_FILE: &str = "workspace.json";
const BACKUP_FILE: &str = "workspace.json.bak";

pub(crate) fn config_directory() -> io::Result<PathBuf> {
    match env::var_os("CLODAGY_CONFIG_DIR").map(PathBuf::from) {
        Some(path) if path.is_absolute() => Ok(path),
        Some(_) => Err(io::Error::other(
            "CLODAGY_CONFIG_DIR precisa ser um caminho absoluto.",
        )),
        None => env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
            .map(|p| p.join("clodagy"))
            .ok_or_else(|| io::Error::other("Diretório de configuração indisponível.")),
    }
}

struct WorkspaceLock(File);

impl Drop for WorkspaceLock {
    fn drop(&mut self) {
        // A forked CLI can still own a duplicate descriptor until exec. Release
        // the shared open-file description as soon as our writer is finished.
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

pub struct Store {
    pub root: PathBuf,
    _lock: WorkspaceLock,
    pending: Arc<Mutex<VecDeque<SaveRequest>>>,
    notify: Option<mpsc::SyncSender<()>>,
    worker: Option<thread::JoinHandle<()>>,
    pub error: Arc<Mutex<Option<String>>>,
}

struct SaveRequest {
    state: Workspace,
    confirmed: Option<SaveConfirmation>,
}

struct SaveConfirmation {
    result: mpsc::Sender<Result<(), String>>,
    wake: Box<dyn FnOnce() + Send>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileRevision {
    device: u64,
    inode: u64,
    bytes: u64,
    change_time: (i64, i64),
}

impl From<fs::Metadata> for FileRevision {
    fn from(metadata: fs::Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            bytes: metadata.len(),
            change_time: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

#[derive(Default)]
struct SaveState {
    primary: Option<FileRevision>,
    backup_checked: bool,
}

impl Store {
    pub fn load(
        on_save_error: impl Fn() + Send + 'static,
    ) -> io::Result<(Workspace, Store, Option<String>)> {
        Self::load_at(config_directory()?, on_save_error)
    }

    fn load_at(
        root: PathBuf,
        on_save_error: impl Fn() + Send + 'static,
    ) -> io::Result<(Workspace, Store, Option<String>)> {
        // Protect new profiles without changing the mode of existing directories.
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&root)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(root.join("workspace.lock"))?;
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } < 0 {
            return Err(io::Error::other(
                "Outra janela do Clodagy já está usando esta configuração.",
            ));
        }
        let lock = WorkspaceLock(lock);
        let path = root.join(WORKSPACE_FILE);
        let backup = root.join(BACKUP_FILE);
        let (mut state, mut notice, primary) = load_workspace(&path, &backup)?;
        state.version = 3;
        let interrupted = state.interrupt_on_restore();
        if interrupted > 0 {
            let message = if interrupted == 1 {
                "Um turno estava em execução quando o Clodagy encerrou.".into()
            } else {
                format!("{interrupted} turnos estavam em execução quando o Clodagy encerrou.")
            };
            notice = Some(match notice {
                Some(recovery) => format!("{recovery} {message}"),
                None => message,
            });
        }
        crate::chat::claude_history::recover(&mut state);
        let pending = Arc::new(Mutex::new(VecDeque::<SaveRequest>::new()));
        let queued = pending.clone();
        let error = Arc::new(Mutex::new(None));
        let report = error.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            let mut saved = SaveState {
                primary,
                ..SaveState::default()
            };
            while rx.recv().is_ok() {
                loop {
                    let request = queued.lock().unwrap().pop_front();
                    let Some(request) = request else { break };
                    let result = save(&path, &backup, &request.state, &mut saved)
                        .map_err(|e| format!("{} ({e})", path.display()));
                    if let Err(error) = &result {
                        *report.lock().unwrap() = Some(error.clone());
                        on_save_error();
                    }
                    if let Some(confirmation) = request.confirmed {
                        let _ = confirmation.result.send(result);
                        (confirmation.wake)();
                    }
                }
            }
        });
        Ok((
            state,
            Self {
                root,
                _lock: lock,
                pending,
                notify: Some(tx),
                worker: Some(worker),
                error,
            },
            notice,
        ))
    }
    pub fn submit(&self, state: &Workspace) {
        self.enqueue(state, None);
    }

    pub fn submit_confirmed(
        &self,
        state: &Workspace,
        wake: impl FnOnce() + Send + 'static,
    ) -> mpsc::Receiver<Result<(), String>> {
        let (result, receipt) = mpsc::channel();
        self.enqueue(
            state,
            Some(SaveConfirmation {
                result,
                wake: Box::new(wake),
            }),
        );
        receipt
    }

    fn enqueue(&self, state: &Workspace, confirmed: Option<SaveConfirmation>) {
        let request = SaveRequest {
            state: state.clone(),
            confirmed,
        };
        let mut pending = self.pending.lock().unwrap();
        if pending
            .back()
            .is_some_and(|request| request.confirmed.is_none())
        {
            pending.pop_back();
        }
        pending.push_back(request);
        drop(pending);
        let _ = self.notify.as_ref().unwrap().try_send(());
    }

    pub fn create_conversation_directory(&self) -> io::Result<PathBuf> {
        let parent = self.root.join("conversas");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&parent)?;
        let directory = parent.canonicalize()?.join(crate::chat::memory::new_key()?);
        fs::DirBuilder::new().mode(0o700).create(&directory)?;
        Ok(directory)
    }
}
impl Drop for Store {
    fn drop(&mut self) {
        self.notify.take();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}
fn read_workspace(path: &Path) -> io::Result<(Workspace, Vec<u8>, FileRevision)> {
    use std::io::Read;

    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::other(
            "O caminho da organização precisa ser um arquivo.",
        ));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let state: Workspace = match serde_json::from_slice(&bytes) {
        Ok(state) if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') => state,
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Objeto JSON esperado.",
            ));
        }
        Err(error) => {
            // A newer schema can fail to deserialize before its version is checked.
            #[derive(serde::Deserialize)]
            struct Version {
                version: u64,
            }
            if let Ok(header) = serde_json::from_slice::<Version>(&bytes) {
                check_version(header.version)?;
            }
            return Err(io::Error::new(io::ErrorKind::InvalidData, error));
        }
    };
    check_version(u64::from(state.version))?;
    Ok((state, bytes, metadata.into()))
}

fn check_version(version: u64) -> io::Result<()> {
    if (1..=3).contains(&version) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("Versão {version} do arquivo de organização incompatível."),
    ))
}

fn load_workspace(
    path: &Path,
    backup: &Path,
) -> io::Result<(Workspace, Option<String>, Option<FileRevision>)> {
    let primary_error = match read_workspace(path) {
        Ok((state, _, revision)) => return Ok((state, None, Some(revision))),
        Err(error) => error,
    };
    let missing = primary_error.kind() == io::ErrorKind::NotFound;
    if !missing && primary_error.kind() != io::ErrorKind::InvalidData {
        return Err(workspace_error(path, &primary_error));
    }
    let (state, bytes, _) = match read_workspace(backup) {
        Ok(saved) => saved,
        Err(error) if missing && error.kind() == io::ErrorKind::NotFound => {
            return Ok((Workspace::default(), None, None));
        }
        Err(error) => {
            return Err(io::Error::new(
                error.kind(),
                format!(
                    "{} Não foi possível usar a cópia de segurança {} ({error}).",
                    workspace_error(path, &primary_error),
                    backup.display(),
                ),
            ));
        }
    };
    let directory = File::open(path.parent().unwrap())?;
    let temp = Scratch::new(path.with_extension("tmp"))?;
    let restored = temp.write_bytes(&bytes)?;
    let archive = if missing {
        None
    } else {
        let archive = archive_file(path, "corrompido")?;
        // The original must have a durable name before replacing it.
        directory.sync_all()?;
        Some(archive)
    };
    fs::rename(&temp.0, path)?;
    directory.sync_all()?;
    let notice = match archive {
        Some(archive) => format!(
            "Organização restaurada da cópia de segurança. Arquivo inválido preservado em {}.",
            archive.display(),
        ),
        None => "Organização restaurada da cópia de segurança.".into(),
    };
    Ok((
        state,
        Some(notice),
        restored.metadata().ok().map(Into::into),
    ))
}

fn workspace_error(path: &Path, error: &io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("Não foi possível ler {} ({error}).", path.display()),
    )
}

fn check_backup(backup: &Path, directory: &File) -> io::Result<bool> {
    let label = match read_workspace(backup) {
        Ok(_) => return Ok(true),
        Err(error) => match error.kind() {
            io::ErrorKind::NotFound => return Ok(false),
            io::ErrorKind::InvalidData => "corrompido",
            io::ErrorKind::Unsupported => "incompativel",
            _ => return Err(workspace_error(backup, &error)),
        },
    };
    archive_file(backup, label)?;
    directory.sync_all()?;
    Ok(false)
}

// Old profiles can contain world-readable files. Never propagate those modes
// to new backups or archives, or chmod a shared inode in place.
fn private_snapshot(path: &Path, destination: &Path) -> io::Result<()> {
    let mut source = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let metadata = source.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::other("O estado não é um arquivo regular."));
    }
    if metadata.mode() & 0o077 == 0 && metadata.uid() == unsafe { libc::geteuid() } {
        return fs::hard_link(path, destination);
    }
    let mut copy = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(destination)?;
    if let Err(error) = io::copy(&mut source, &mut copy).and_then(|_| copy.sync_all()) {
        let _ = fs::remove_file(destination);
        return Err(error);
    }
    Ok(())
}

fn archive_file(path: &Path, label: &str) -> io::Result<PathBuf> {
    for suffix in 1.. {
        let archive = path.with_extension(format!("{label}.{suffix}.json"));
        match private_snapshot(path, &archive) {
            Ok(()) => return Ok(archive),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    unreachable!()
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(path: PathBuf) -> io::Result<Self> {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(Self(path))
    }

    fn create(&self) -> io::Result<File> {
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&self.0)
    }

    fn write_bytes(&self, bytes: &[u8]) -> io::Result<File> {
        let mut file = self.create()?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(file)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn validate_primary(path: &Path, saved: Option<FileRevision>) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    // Reuse validation of the loaded or written inode while its contents are unchanged.
    if saved == Some(metadata.into()) {
        return Ok(());
    }
    read_workspace(path).map(|_| ())
}

fn save(path: &Path, backup: &Path, s: &Workspace, saved: &mut SaveState) -> io::Result<()> {
    let directory = File::open(path.parent().unwrap())?;
    let temp = Scratch::new(path.with_extension("tmp"))?;
    let f = temp.create()?;
    let mut writer = io::BufWriter::with_capacity(64 * 1024, &f);
    serde_json::to_writer_pretty(&mut writer, s)?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    f.sync_all()?;

    let primary = validate_primary(path, saved.primary);
    let has_primary = match &primary {
        Ok(()) => true,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::InvalidData
            ) =>
        {
            false
        }
        Err(error) => return Err(workspace_error(path, error)),
    };
    let mut keep_backup = false;
    if !saved.backup_checked || !has_primary {
        let has_backup = check_backup(backup, &directory)?;
        saved.backup_checked = true;
        keep_backup = !has_primary && has_backup;
    }
    let backup_temp = if keep_backup {
        None
    } else {
        let previous = Scratch::new(backup.with_extension("bak.tmp"))?;
        if has_primary {
            private_snapshot(path, &previous.0)?;
        } else {
            // Keep an independent copy when there is no valid prior snapshot.
            let mut snapshot = previous.create()?;
            io::copy(&mut File::open(&temp.0)?, &mut snapshot)?;
            snapshot.sync_all()?;
        }
        Some(previous)
    };
    if primary.is_err_and(|error| error.kind() == io::ErrorKind::InvalidData) {
        archive_file(path, "corrompido")?;
        directory.sync_all()?;
    }
    fs::rename(&temp.0, path)?;
    directory.sync_all()?;
    if let Some(previous) = backup_temp {
        fs::rename(&previous.0, backup)?;
        directory.sync_all()?;
    }
    saved.primary = f.metadata().ok().map(Into::into);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chat::{History, Outcome},
        workspace::{AgentRun, Meta, Project},
    };
    use std::os::unix::fs::PermissionsExt;

    struct Profile(PathBuf);

    impl Profile {
        fn new() -> Self {
            let root = env::temp_dir().join(format!(
                "clodagy-recuperacao-{}",
                crate::chat::memory::new_key().unwrap()
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }

        fn open(&self) -> io::Result<(Workspace, Store, Option<String>)> {
            Store::load_at(self.0.clone(), || ())
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for Profile {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn new_profiles_are_private_and_existing_parent_permissions_are_preserved() {
        let profile = Profile::new();
        let before = profile.0.metadata().unwrap().mode();
        let root = profile.path("new/clodagy");
        let (_, _store, _) = Store::load_at(root.clone(), || ()).unwrap();
        for path in [
            profile.path("new"),
            root.clone(),
            root.join("workspace.lock"),
        ] {
            assert_eq!(path.metadata().unwrap().mode() & 0o077, 0);
        }
        assert_eq!(profile.0.metadata().unwrap().mode(), before);
    }

    #[test]
    fn legacy_snapshots_are_private_without_changing_the_source() {
        let profile = Profile::new();
        let main = profile.path(WORKSPACE_FILE);
        let backup = profile.path(BACKUP_FILE);
        let original = profile.path("original");
        let (state, store, _) = profile.open().unwrap();
        store.submit(&state);
        drop(store);
        fs::set_permissions(&main, fs::Permissions::from_mode(0o644)).unwrap();
        fs::hard_link(&main, &original).unwrap();
        let (state, store, _) = profile.open().unwrap();
        store.submit(&state);
        drop(store);
        assert_eq!(backup.metadata().unwrap().mode() & 0o777, 0o600);
        assert_eq!(fs::read(&backup).unwrap(), fs::read(&original).unwrap());
        assert_eq!(original.metadata().unwrap().mode() & 0o777, 0o644);
        fs::write(&main, b"invalid").unwrap();
        fs::set_permissions(&main, fs::Permissions::from_mode(0o644)).unwrap();
        let (_, _store, notice) = profile.open().unwrap();
        assert!(notice.is_some());
        let archive = main.with_extension("corrompido.1.json");
        assert_eq!(archive.metadata().unwrap().mode() & 0o777, 0o600);
        assert_eq!(fs::read(archive).unwrap(), b"invalid");
    }

    #[test]
    fn closing_the_writer_releases_the_lock_even_with_an_inherited_descriptor() {
        let profile = Profile::new();
        let (_, store, _) = profile.open().unwrap();
        let inherited = store._lock.0.try_clone().unwrap();
        assert!(profile.open().is_err());
        drop(store);
        let (_, next, _) = profile.open().unwrap();
        drop(inherited);
        assert!(profile.open().is_err());
        drop(next);
    }

    #[test]
    fn recovers_the_previous_snapshot_and_preserves_invalid_bytes() {
        let profile = Profile::new();
        let main = profile.path(WORKSPACE_FILE);
        let backup = profile.path(BACKUP_FILE);
        let (mut state, store, notice) = profile.open().unwrap();
        assert!(notice.is_none());
        state.selected_agent = "primeira gravação".into();
        store.submit(&state);
        drop(store);
        assert_ne!(
            main.metadata().unwrap().ino(),
            backup.metadata().unwrap().ino()
        );
        assert_eq!(
            backup.metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            read_workspace(&backup).unwrap().0.selected_agent,
            "primeira gravação"
        );

        let (mut state, store, _) = profile.open().unwrap();
        state.selected_agent = "gravação mais recente".into();
        store.submit(&state);
        drop(store);
        assert_eq!(
            read_workspace(&main).unwrap().0.selected_agent,
            "gravação mais recente"
        );
        assert_eq!(
            read_workspace(&backup).unwrap().0.selected_agent,
            "primeira gravação"
        );

        let old_archive = profile.path("workspace.corrompido.1.json");
        fs::write(&old_archive, "preservado anteriormente").unwrap();
        let damaged = b"{\x00arquivo truncado";
        fs::write(&main, damaged).unwrap();
        fs::write(profile.path("workspace.tmp"), b"{").unwrap();
        let (restored, store, notice) = profile.open().unwrap();
        assert_eq!(restored.selected_agent, "primeira gravação");
        assert!(notice.unwrap().contains("workspace.corrompido.2.json"));
        assert_eq!(
            fs::read(&old_archive).unwrap(),
            "preservado anteriormente".as_bytes()
        );
        assert_eq!(
            fs::read(profile.path("workspace.corrompido.2.json")).unwrap(),
            damaged
        );
        assert_eq!(fs::read(&main).unwrap(), fs::read(&backup).unwrap());
        assert_ne!(
            main.metadata().unwrap().ino(),
            backup.metadata().unwrap().ino()
        );
        store.submit(&restored);
        drop(store);
        assert!(profile.open().unwrap().2.is_none());
    }

    #[test]
    fn restarts_from_backup_when_the_primary_is_missing() {
        let profile = Profile::new();
        let backup = r#"{"version":2,"selected_agent":"configuração anterior"}"#.as_bytes();
        fs::write(profile.path(BACKUP_FILE), backup).unwrap();
        let (state, store, notice) = profile.open().unwrap();
        assert_eq!(state.version, 3);
        assert_eq!(state.selected_agent, "configuração anterior");
        assert!(notice.unwrap().contains("restaurada"));
        assert_eq!(fs::read(profile.path(WORKSPACE_FILE)).unwrap(), backup);
        drop(store);
        assert!(profile.open().unwrap().2.is_none());
    }

    #[test]
    fn refuses_unrecoverable_or_future_workspaces_without_replacing_either_file() {
        let profile = Profile::new();
        let main = profile.path(WORKSPACE_FILE);
        let backup = profile.path(BACKUP_FILE);
        let invalid = b"{";
        let future = br#"{"version":4,"projects":"esquema alterado"}"#;
        let current = br#"{"version":3,"selected_agent":"codex"}"#;

        for (primary, snapshot, kind) in [
            (
                invalid.as_slice(),
                b"[]".as_slice(),
                io::ErrorKind::InvalidData,
            ),
            (
                invalid.as_slice(),
                future.as_slice(),
                io::ErrorKind::Unsupported,
            ),
            (
                future.as_slice(),
                current.as_slice(),
                io::ErrorKind::Unsupported,
            ),
        ] {
            fs::write(&main, primary).unwrap();
            fs::write(&backup, snapshot).unwrap();
            match profile.open() {
                Ok(_) => panic!("organização incompatível ou irrecuperável aceita"),
                Err(error) => assert_eq!(error.kind(), kind),
            }
            assert_eq!(fs::read(&main).unwrap(), primary);
            assert_eq!(fs::read(&backup).unwrap(), snapshot);
        }

        fs::write(&main, current).unwrap();
        fs::write(&backup, future).unwrap();
        let (state, store, _) = profile.open().unwrap();
        store.submit(&state);
        drop(store);
        assert_eq!(
            fs::read(profile.path("workspace.json.incompativel.1.json")).unwrap(),
            future
        );
        assert_eq!(fs::read(&backup).unwrap(), current);
    }

    #[test]
    fn restores_turns_without_changing_completed_or_idle_histories() {
        let profile = Profile::new();
        let (mut state, store, _) = profile.open().unwrap();
        let mut project = Project::new(profile.0.clone());
        for (id, pending, outcome) in [
            (1, true, None),
            (2, false, None),
            (3, true, Some(Outcome::Completed)),
        ] {
            let mut task = Meta::new(
                id.to_string(),
                AgentRun {
                    agent: "codex".into(),
                    tool: "Codex CLI".into(),
                },
            );
            let mut history = History {
                outcome,
                ..Default::default()
            };
            history.append_user_with_files("pergunta preservada".into(), None, vec![]);
            task.chat = Some(history);
            task.turn_pending = pending;
            task.draft = "rascunho preservado".into();
            project.sessions.insert(id, task);
        }
        state.projects.push(project);
        store.submit(&state);
        drop(store);

        let (state, store, notice) = profile.open().unwrap();
        assert!(notice.unwrap().contains("Um turno"));
        for (id, expected) in [
            (1, Some(Outcome::Interrupted)),
            (2, None),
            (3, Some(Outcome::Completed)),
        ] {
            let task = &state.projects[0].sessions[&id];
            let history = task.chat.as_ref().unwrap();
            assert!(history.outcome == expected);
            assert!(!task.turn_pending);
            assert_eq!(task.draft, "rascunho preservado");
            assert_eq!(history.messages[0].text, "pergunta preservada");
        }
        store.submit(&state);
        drop(store);
        assert!(profile.open().unwrap().2.is_none());
    }

    #[test]
    fn confirmed_save_reports_commit_or_failure_for_its_snapshot() {
        let profile = Profile::new();
        let (mut state, store, _) = profile.open().unwrap();
        let deadline = std::time::Duration::from_secs(2);
        state.selected_agent = "reserva".into();
        let (wake, woke) = mpsc::channel();
        let committed = store.submit_confirmed(&state, move || {
            let _ = wake.send(());
        });
        committed.recv_timeout(deadline).unwrap().unwrap();
        woke.recv_timeout(deadline).unwrap();
        let main = profile.path(WORKSPACE_FILE);
        assert_eq!(read_workspace(&main).unwrap().0.selected_agent, "reserva");

        let temp = profile.path("workspace.tmp");
        fs::create_dir(&temp).unwrap();
        state.selected_agent = "outra reserva".into();
        let failed = store.submit_confirmed(&state, || {});
        assert!(failed.recv_timeout(deadline).unwrap().is_err());
        assert_eq!(read_workspace(&main).unwrap().0.selected_agent, "reserva");
        fs::remove_dir(&temp).unwrap();
    }

    #[test]
    fn saving_with_a_damaged_or_missing_primary_keeps_the_recovered_backup() {
        let deadline = std::time::Duration::from_secs(2);
        for damage in [Some(b"{\x00arquivo truncado".as_slice()), None] {
            let profile = Profile::new();
            let main = profile.path(WORKSPACE_FILE);
            let backup = profile.path(BACKUP_FILE);
            let original = r#"{"version":3,"selected_agent":"organização anterior"}"#.as_bytes();
            fs::write(&backup, original).unwrap();
            let (mut state, store, notice) = profile.open().unwrap();
            assert!(notice.unwrap().contains("restaurada"));
            state.selected_agent = "organização atualizada".into();
            store
                .submit_confirmed(&state, || {})
                .recv_timeout(deadline)
                .unwrap()
                .unwrap();
            assert_eq!(fs::read(&backup).unwrap(), original);

            if let Some(bytes) = damage {
                fs::write(&main, bytes).unwrap();
            } else {
                fs::remove_file(&main).unwrap();
            }
            state.selected_agent = "organização mais recente".into();
            let temp = profile.path("workspace.tmp");
            fs::create_dir(&temp).unwrap();
            assert!(
                store
                    .submit_confirmed(&state, || {})
                    .recv_timeout(deadline)
                    .unwrap()
                    .is_err()
            );
            assert_eq!(fs::read(&backup).unwrap(), original);
            assert!(!profile.path("workspace.corrompido.1.json").exists());
            fs::remove_dir(&temp).unwrap();
            store
                .submit_confirmed(&state, || {})
                .recv_timeout(deadline)
                .unwrap()
                .unwrap();
            assert_eq!(
                read_workspace(&main).unwrap().0.selected_agent,
                state.selected_agent
            );
            assert_eq!(fs::read(&backup).unwrap(), original);
            if let Some(bytes) = damage {
                assert_eq!(
                    fs::read(profile.path("workspace.corrompido.1.json")).unwrap(),
                    bytes
                );
            }
            drop(store);

            fs::remove_file(&main).unwrap();
            let (restored, _, notice) = profile.open().unwrap();
            assert!(notice.unwrap().contains("restaurada"));
            assert_eq!(restored.selected_agent, "organização anterior");
        }
    }

    #[test]
    fn closing_drains_confirmed_saves_and_the_last_queued_snapshot() {
        let profile = Profile::new();
        let (mut state, store, _) = profile.open().unwrap();
        let deadline = std::time::Duration::from_secs(2);
        let (entered_wake, worker_waiting) = mpsc::channel();
        let (resume, release_worker) = mpsc::channel();
        state.selected_agent = "primeira confirmação".into();
        let first = store.submit_confirmed(&state, move || {
            entered_wake.send(()).unwrap();
            release_worker.recv_timeout(deadline).unwrap();
        });
        worker_waiting.recv_timeout(deadline).unwrap();
        first.recv_timeout(deadline).unwrap().unwrap();

        state.selected_agent = "segunda confirmação".into();
        let second = store.submit_confirmed(&state, || {});
        state.selected_agent = "temporária".into();
        store.submit(&state);
        state.selected_agent = "última gravação".into();
        store.submit(&state);

        resume.send(()).unwrap();
        drop(store);
        second.recv_timeout(deadline).unwrap().unwrap();
        let (restored, _, notice) = profile.open().unwrap();
        assert!(notice.is_none());
        assert_eq!(restored.selected_agent, "última gravação");
        assert_eq!(
            read_workspace(&profile.path(BACKUP_FILE))
                .unwrap()
                .0
                .selected_agent,
            "segunda confirmação"
        );
    }

    #[test]
    fn reports_write_failures_and_accepts_a_later_snapshot() {
        let profile = Profile::new();
        let main = profile.path(WORKSPACE_FILE);
        let backup = profile.path(BACKUP_FILE);
        let existing = Workspace {
            selected_agent: "organização anterior".into(),
            ..Default::default()
        };
        save(&main, &backup, &existing, &mut SaveState::default()).unwrap();

        let (tx, rx) = mpsc::channel();
        let (mut state, store, _) = Store::load_at(profile.0.clone(), move || {
            let _ = tx.send(());
        })
        .unwrap();
        let temp = profile.path("workspace.tmp");
        fs::create_dir(&temp).unwrap();
        state.selected_agent = "organização atualizada".into();
        store.submit(&state);
        rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert!(store.error.lock().unwrap().take().is_some());
        assert_eq!(
            read_workspace(&main).unwrap().0.selected_agent,
            existing.selected_agent
        );
        assert_eq!(
            read_workspace(&backup).unwrap().0.selected_agent,
            existing.selected_agent
        );

        fs::remove_dir(&temp).unwrap();
        store.submit(&state);
        drop(store);
        assert_eq!(
            read_workspace(&main).unwrap().0.selected_agent,
            state.selected_agent
        );
    }
}
