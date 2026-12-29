//! Local snapshots of tracked worktree files, scoped to a task and checkout.
mod blobs;
use crate::{chat::memory::new_key, git};
use base64::{Engine, engine::general_purpose::STANDARD};
use blobs::Blobs;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, Read, Seek, Write},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::{OsStrExt, OsStringExt},
            fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink},
        },
    },
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_CONTENTS: usize = 64 * 1024 * 1024;
const MAX_INDEX: usize = 64 * 1024 * 1024;
const MAX_RECORD: usize = 96 * 1024 * 1024;
const MAX_HEADER: u64 = 8 * 1024;
const MAX_DIFF: usize = 512 * 1024;
const INDEX_CHANGED: &str =
    "O índice do Git mudou desde o checkpoint. A restauração foi bloqueada.";
const STALE_PREVIEW: &str = "A pasta ou os arquivos mudaram desde a prévia. Gere uma nova prévia.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Record {
    pub id: String,
    pub label: String,
    pub created: i64,
}

#[derive(Clone)]
pub(crate) struct Preview {
    pub files: Vec<String>,
    pub diff: String,
    id: String,
    task: u64,
    before: Arc<State>,
    target: Arc<Saved>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Identity {
    path: PathBuf,
    dev: u64,
    ino: u64,
}

impl Identity {
    fn read(path: PathBuf) -> Result<Self, String> {
        let metadata = fs::metadata(&path).map_err(io_error)?;
        if !metadata.is_dir() {
            return Err("Pasta Git inválida.".into());
        }
        Ok(Self {
            path,
            dev: metadata.dev(),
            ino: metadata.ino(),
        })
    }
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
struct Binding {
    root: Identity,
    admin: Identity,
    head: String,
    branch: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Contents {
    Indexed {
        mode: u32,
    },
    Regular {
        mode: u32,
        #[serde(with = "encoded")]
        bytes: Vec<u8>,
    },
    Symlink(#[serde(with = "encoded")] Vec<u8>),
}

impl Contents {
    fn len(&self) -> usize {
        match self {
            Contents::Indexed { .. } => 0,
            Contents::Regular { bytes, .. } | Contents::Symlink(bytes) => bytes.len(),
        }
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        match self {
            Contents::Indexed { .. } => {
                Err(io::Error::other("Conteúdo do índice ainda não carregado."))
            }
            Contents::Regular { mode, bytes } => {
                let mut file = OpenOptions::new()
                    .write(true)
                    .mode(0o600)
                    .create_new(true)
                    .open(path)?;
                file.write_all(bytes)?;
                file.set_permissions(fs::Permissions::from_mode(*mode))?;
                file.sync_all()
            }
            Contents::Symlink(bytes) => symlink(std::ffi::OsStr::from_bytes(bytes), path),
        }
    }
}

mod encoded {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(value: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(value))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        let value = String::deserialize(deserializer)?;
        STANDARD.decode(value).map_err(serde::de::Error::custom)
    }
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    compact: bool,
    binding: Binding,
    index: String,
    files: BTreeMap<String, Option<Contents>>,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
struct Header {
    record: Record,
    task: u64,
}

#[derive(PartialEq, Eq)]
struct Saved {
    header: Header,
    state: State,
}

struct Checkout {
    root: Identity,
    admin: Identity,
    handle: File,
}

impl Checkout {
    fn open(dir: &Path) -> Result<Self, String> {
        let given = dir.canonicalize().map_err(io_error)?;
        let root = Identity::read(git_path(&given, "--show-toplevel")?)?;
        if !given.starts_with(&root.path) {
            return Err("A pasta informada está fora do checkout do Git.".into());
        }
        let admin = Identity::read(git_path(&given, "--absolute-git-dir")?)?;
        let handle = open_directory(&root.path).map_err(io_error)?;
        let metadata = handle.metadata().map_err(io_error)?;
        if (metadata.dev(), metadata.ino()) != (root.dev, root.ino) {
            return Err(STALE_PREVIEW.into());
        }
        Ok(Self {
            root,
            admin,
            handle,
        })
    }

    fn binding(&self) -> Result<Binding, String> {
        if !Self::open(&self.root.path)
            .is_ok_and(|checkout| checkout.root == self.root && checkout.admin == self.admin)
        {
            return Err(STALE_PREVIEW.into());
        }
        let (status, head) = query(&self.root.path, &["rev-parse", "--verify", "HEAD"], 1024)?;
        if !status.success() {
            return Err("O checkpoint precisa de um repositório com pelo menos um commit.".into());
        }
        let (status, branch) = query(&self.root.path, &["symbolic-ref", "--quiet", "HEAD"], 8192)?;
        if !status.success() && status.code() != Some(1) {
            return Err("Não foi possível consultar a branch do checkout.".into());
        }
        Ok(Binding {
            root: self.root.clone(),
            admin: self.admin.clone(),
            head: git_text(head)?,
            branch: git_text(branch)?,
        })
    }

    fn capture(&self, compact: bool) -> Result<State, String> {
        let binding = self.binding()?;
        let index = self.index()?;
        let mut blobs = compact.then(|| Blobs::open(&self.root.path)).transpose()?;
        let mut remaining = MAX_CONTENTS;
        let mut files = BTreeMap::new();
        for entry in index.split_terminator('\0') {
            let (metadata, path) = entry
                .split_once('\t')
                .ok_or("Entrada inválida no índice do Git.")?;
            let mut fields = metadata.split(' ');
            let flag = fields.next().unwrap_or_default();
            let mode = fields.next().unwrap_or_default();
            let oid = fields.next().unwrap_or_default();
            let stage = fields.next().unwrap_or_default();
            let flags = fields.next().unwrap_or_default();
            if !matches!(flag, "H" | "h")
                || !matches!(mode, "100644" | "100755" | "120000")
                || oid.is_empty()
                || stage != "0"
                || !matches!(flags, "0" | "1")
                || fields.next().is_some()
                || files.contains_key(path)
            {
                return Err(
                    "O índice contém conflitos, submódulos ou caminhos fora do checkout suportado."
                        .into(),
                );
            }

            let value = self
                .target(path)?
                .map(|target| {
                    read_contents(&target.path(), remaining, blobs.as_mut().map(|b| (b, oid)))
                })
                .transpose()?
                .flatten();
            remaining -= value.as_ref().map_or(0, Contents::len);
            files.insert(path.to_owned(), value);
        }
        if self.binding()? != binding || self.index()? != index {
            return Err("O checkout mudou durante a captura. Tente novamente.".into());
        }
        Ok(State {
            compact,
            binding,
            index,
            files,
        })
    }

    fn index(&self) -> Result<String, String> {
        let (_, output) = query_success(
            &self.root.path,
            &["ls-files", "--cached", "--stage", "-v", "--debug", "-z"],
            MAX_INDEX,
        )?;
        let output = git_text(output)?;
        let mut rest = output.as_str();
        let mut index = String::new();
        let malformed = "Resposta inválida do índice do Git.";
        while !rest.is_empty() {
            let (entry, debug) = rest.split_once('\0').ok_or(malformed)?;
            let (metadata, path) = entry.split_once('\t').ok_or(malformed)?;
            // Ignore stat-cache refreshes, but distinguish an intent-to-add entry
            // from staging an empty blob with the same Git object and mode.
            let mut debug_lines = debug.splitn(6, '\n');
            let flags = debug_lines
                .nth(4)
                .and_then(|line| line.split_once("\tflags: "))
                .ok_or(malformed)?
                .1;
            let flags = u32::from_str_radix(flags, 16).map_err(|_| malformed)?;
            rest = debug_lines.next().ok_or(malformed)?;
            index.push_str(metadata);
            index.push_str(if flags & 0x2000_0000 == 0 {
                " 0\t"
            } else {
                " 1\t"
            });
            index.push_str(path);
            index.push('\0');
        }
        Ok(index)
    }

    fn target(&self, path: &str) -> Result<Option<Target>, String> {
        let mut parts = Path::new(path).components().peekable();
        let mut handle = self.handle.try_clone().map_err(io_error)?;
        while let Some(component) = parts.next() {
            let Component::Normal(name) = component else {
                return Err("Caminho inválido no checkpoint.".into());
            };
            if name.as_bytes().eq_ignore_ascii_case(b".git") || name.as_bytes().contains(&0) {
                return Err("Caminho inválido no checkpoint.".into());
            }
            if parts.peek().is_none() {
                return Ok(Some(Target {
                    directory: handle,
                    leaf: name.into(),
                }));
            }
            match open_directory(&fd_path(&handle).join(name)) {
                Ok(next) => {
                    match fs::symlink_metadata(fd_path(&next).join(".git")) {
                        Ok(_) => {
                            return Err(format!(
                                "O caminho pertence a outro repositório ({path})."
                            ));
                        }
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) => return Err(io_error(error)),
                    }
                    handle = next;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => {
                    return Err(format!(
                        "Não foi possível acessar o caminho rastreado ({path}): {error}"
                    ));
                }
            }
        }
        Err("Caminho vazio no checkpoint.".into())
    }

    fn storage(&self, task: u64, create: bool) -> Result<Option<PathBuf>, String> {
        let storage = self.admin.path.join("clodagy-checkpoints");
        let task_path = storage.join(task.to_string());
        for path in [&storage, &task_path] {
            if create {
                let result = fs::DirBuilder::new().mode(0o700).create(path);
                if let Err(error) = result
                    && error.kind() != io::ErrorKind::AlreadyExists
                {
                    return Err(io_error(error));
                }
            }
            match fs::symlink_metadata(path) {
                Ok(meta) if meta.is_dir() && meta.mode() & 0o077 == 0 => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound && !create => {
                    return Ok(None);
                }
                Err(error) => return Err(io_error(error)),
                _ => return Err("O diretório dos checkpoints precisa ser privado.".into()),
            }
        }
        Ok(Some(task_path))
    }
}

struct Target {
    directory: File,
    leaf: std::ffi::OsString,
}

impl Target {
    fn path(&self) -> PathBuf {
        fd_path(&self.directory).join(&self.leaf)
    }
}

fn fd_path(directory: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()))
}

fn open_directory(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

fn read_contents(
    path: &Path,
    limit: usize,
    indexed: Option<(&mut Blobs, &str)>,
) -> Result<Option<Contents>, String> {
    let initial = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(error)),
    };
    let contents = if initial.is_symlink() {
        let bytes = fs::read_link(path)
            .map_err(io_error)?
            .into_os_string()
            .into_vec();
        Contents::Symlink(bytes)
    } else if initial.is_file() {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(io_error)?;
        let metadata = file.metadata().map_err(io_error)?;
        if !metadata.is_file() || !same_file(&initial, &metadata) {
            return Err(STALE_PREVIEW.into());
        }
        if metadata.mode() & 0o7000 != 0 {
            return Err(
                "O checkpoint não suporta arquivos com bits especiais de permissão.".into(),
            );
        }
        let mode = metadata.mode() & 0o777;
        if let Some((blobs, oid)) = indexed
            && blobs.matches(oid, &mut file, metadata.len())?
        {
            Contents::Indexed { mode }
        } else {
            if metadata.len() > limit as u64 {
                return Err(blobs::TOO_LARGE.into());
            }
            file.rewind().map_err(io_error)?;
            let mut bytes = Vec::new();
            file.take((limit + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(io_error)?;
            Contents::Regular { mode, bytes }
        }
    } else {
        return Err("Um caminho rastreado virou uma pasta ou um arquivo especial.".into());
    };
    if contents.len() > limit {
        return Err(blobs::TOO_LARGE.into());
    }
    if !same_file(&initial, &fs::symlink_metadata(path).map_err(io_error)?) {
        return Err(STALE_PREVIEW.into());
    }
    Ok(Some(contents))
}

fn same_file(left: &fs::Metadata, right: &fs::Metadata) -> bool {
    left.dev() == right.dev()
        && left.ino() == right.ino()
        && left.mode() == right.mode()
        && left.len() == right.len()
        && left.mtime() == right.mtime()
        && left.mtime_nsec() == right.mtime_nsec()
        && left.ctime() == right.ctime()
        && left.ctime_nsec() == right.ctime_nsec()
}

fn query(
    dir: &Path,
    args: &[&str],
    limit: usize,
) -> Result<(std::process::ExitStatus, Vec<u8>), String> {
    let mut command = git::local_command(dir);
    command.env_remove("GIT_NAMESPACE").args(args);
    git::capture(command, limit)
}

fn query_success(
    dir: &Path,
    args: &[&str],
    limit: usize,
) -> Result<(std::process::ExitStatus, Vec<u8>), String> {
    let (status, output) = query(dir, args, limit)?;
    if !status.success() {
        return Err("Não foi possível consultar o checkout local do Git.".into());
    }
    Ok((status, output))
}

fn git_text(output: Vec<u8>) -> Result<String, String> {
    String::from_utf8(output).map_err(|_| "O checkpoint precisa de caminhos Git em UTF-8.".into())
}

fn git_path(dir: &Path, flag: &str) -> Result<PathBuf, String> {
    let (_, output) = query_success(dir, &["rev-parse", flag], 16 * 1024)?;
    let name = output.strip_suffix(b"\n").unwrap_or(&output);
    fs::canonicalize(Path::new(std::ffi::OsStr::from_bytes(name))).map_err(io_error)
}

fn io_error(error: io::Error) -> String {
    format!("Falha no checkpoint local ({error}).")
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(parent: &Path) -> Result<Self, String> {
        let path = parent.join(format!(".temporario-{}", new_key().map_err(io_error)?));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(io_error)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn persist(checkout: &Checkout, task: u64, label: &str, state: &State) -> Result<Record, String> {
    let record = Record {
        id: new_key().map_err(io_error)?,
        label: label.to_owned(),
        created: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_secs() as i64,
    };
    let header = serde_json::to_vec(&Header {
        record: record.clone(),
        task,
    })
    .map_err(|error| io_error(error.into()))?;
    if header.len() as u64 >= MAX_HEADER {
        return Err("O rótulo excede o tamanho do checkpoint.".into());
    }
    let storage = checkout
        .storage(task, true)?
        .ok_or("Pasta do checkpoint indisponível.")?;
    let temporary = Scratch::new(&storage)?;
    let path = temporary.0.join("checkpoint.json");
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .map_err(io_error)?;
    let mut writer = io::BufWriter::new(&mut file);
    writer.write_all(&header).map_err(io_error)?;
    writer.write_all(b"\n").map_err(io_error)?;
    serde_json::to_writer(&mut writer, state).map_err(|error| io_error(error.into()))?;
    writer.flush().map_err(io_error)?;
    drop(writer);
    if file.metadata().map_err(io_error)?.len() > MAX_RECORD as u64 {
        return Err("Os metadados excedem o limite do checkpoint.".into());
    }
    file.sync_all().map_err(io_error)?;
    fs::hard_link(path, storage.join(format!("{}.json", record.id))).map_err(io_error)?;
    open_directory(&storage)
        .and_then(|directory| directory.sync_all())
        .map_err(io_error)?;
    Ok(record)
}

fn open_record(path: &Path) -> Result<File, String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(io_error)?;
    let metadata = file.metadata().map_err(io_error)?;
    if !metadata.is_file() || metadata.mode() & 0o077 != 0 || metadata.len() > MAX_RECORD as u64 {
        return Err("Registro de checkpoint inválido.".into());
    }
    Ok(file)
}

fn load(checkout: &Checkout, task: u64, id: &str) -> Result<Saved, String> {
    if !valid_id(id) {
        return Err("Identificador de checkpoint inválido.".into());
    }
    let storage = checkout
        .storage(task, false)?
        .ok_or("O checkpoint não existe nesta tarefa.")?;
    let mut reader = io::BufReader::new(open_record(&storage.join(format!("{id}.json")))?);
    let header = read_header(&mut reader, task, id)?;
    let state: State = serde_json::from_reader(reader.take(MAX_RECORD as u64))
        .map_err(|error| io_error(error.into()))?;
    let mut total = 0;
    for contents in state.files.values().flatten() {
        total += contents.len();
        if let Contents::Regular { mode, .. } | Contents::Indexed { mode } = contents
            && *mode & !0o777 != 0
        {
            return Err("Permissões inválidas no checkpoint.".into());
        }
    }
    if total > MAX_CONTENTS {
        return Err(blobs::TOO_LARGE.into());
    }
    Ok(Saved { header, state })
}

fn read_header(reader: &mut impl BufRead, task: u64, id: &str) -> Result<Header, String> {
    let mut line = Vec::new();
    reader
        .take(MAX_HEADER)
        .read_until(b'\n', &mut line)
        .map_err(io_error)?;
    if !line.ends_with(b"\n") {
        return Err("Registro de checkpoint inválido.".into());
    }
    let header: Header = serde_json::from_slice(&line).map_err(|error| io_error(error.into()))?;
    if header.task != task || header.record.id != id {
        return Err("O checkpoint não pertence a esta tarefa.".into());
    }
    Ok(header)
}

pub(crate) fn create(dir: &Path, task: u64, label: &str) -> Result<Record, String> {
    let checkout = Checkout::open(dir)?;
    let state = checkout.capture(true)?;
    if checkout.capture(true)? != state {
        return Err("Os arquivos mudaram durante a captura. Tente novamente.".into());
    }
    persist(&checkout, task, label, &state)
}

pub(crate) fn checkout_root(dir: &Path) -> Result<PathBuf, String> {
    Ok(Checkout::open(dir)?.root.path)
}

pub(crate) fn list(dir: &Path, task: u64) -> Result<Vec<Record>, String> {
    let checkout = Checkout::open(dir)?;
    let Some(storage) = checkout.storage(task, false)? else {
        return Ok(Vec::new());
    };
    let mut records = Vec::new();
    for entry in fs::read_dir(storage).map_err(io_error)? {
        let entry = entry.map_err(io_error)?;
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|name| name.strip_suffix(".json"))
            .filter(|id| valid_id(id))
        else {
            continue;
        };
        let mut reader = io::BufReader::new(open_record(&entry.path())?);
        records.push(read_header(&mut reader, task, id)?.record);
    }
    records.sort_by(|left, right| {
        right
            .created
            .cmp(&left.created)
            .then_with(|| right.id.cmp(&left.id))
    });
    Ok(records)
}

fn validate(before: &State, to: &State) -> Result<(), String> {
    if before.binding != to.binding {
        return Err(
            "O checkout ou o HEAD mudou desde o checkpoint. A restauração foi bloqueada.".into(),
        );
    }
    if before.index != to.index {
        return Err(INDEX_CHANGED.into());
    }
    if !before.files.keys().eq(to.files.keys()) {
        return Err("Os caminhos do checkpoint não correspondem ao índice do Git.".into());
    }
    Ok(())
}

fn changes<'a>(before: &'a State, to: &'a State) -> Vec<&'a str> {
    before
        .files
        .iter()
        .filter(|(path, value)| to.files.get(*path) != Some(*value))
        .map(|(path, _)| path.as_str())
        .collect()
}

type ChangedFiles = BTreeMap<String, Option<Contents>>;

// Only called after validate() has checked the entire index and path set.
// Resolve each reference from that path's verified index entry, never from
// an object name supplied separately by a saved record.
fn materialize(checkout: &Checkout, files: &[&str], state: &State) -> Result<ChangedFiles, String> {
    let mut result = BTreeMap::new();
    let mut remaining = MAX_CONTENTS;
    let mut blobs = None;
    for entry in state.index.split_terminator('\0') {
        let (metadata, path) = entry.split_once('\t').ok_or(INDEX_CHANGED)?;
        if files.binary_search(&path).is_err() {
            continue;
        }
        let value = match &state.files[path] {
            Some(Contents::Indexed { mode }) => {
                let oid = metadata.split(' ').nth(2).ok_or(INDEX_CHANGED)?;
                if blobs.is_none() {
                    blobs = Some(Blobs::open(&checkout.root.path)?);
                }
                let bytes = blobs.as_mut().unwrap().read(oid, &mut remaining)?;
                Some(Contents::Regular { mode: *mode, bytes })
            }
            other => other.clone(),
        };
        result.insert(path.to_owned(), value);
    }
    if result.len() != files.len() {
        return Err(INDEX_CHANGED.into());
    }
    Ok(result)
}

fn diff(checkout: &Checkout, files: &[&str], before: &State, to: &State) -> Result<String, String> {
    if files.is_empty() {
        return Ok(String::new());
    }
    let scratch = Scratch::new(&checkout.admin.path)?;
    for (folder, state) in [("atual", before), ("checkpoint", to)] {
        let directory = scratch.0.join(folder);
        fs::create_dir(&directory).map_err(io_error)?;
        for (name, value) in materialize(checkout, files, state)? {
            if let Some(contents) = value {
                let path = directory.join(name);
                fs::create_dir_all(path.parent().ok_or("Caminho inválido no checkpoint.")?)
                    .map_err(io_error)?;
                contents.write(&path).map_err(io_error)?;
            }
        }
    }
    let mut command = git::local_command(&scratch.0);
    command.args([
        "diff",
        "--no-index",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--no-color",
        "--",
        "atual",
        "checkpoint",
    ]);
    let output = crate::process::collect(command, MAX_DIFF, std::time::Duration::from_secs(5));
    match output {
        Ok(output) if output.status.success() || output.status.code() == Some(1) => {
            let diff = String::from_utf8_lossy(&output.stdout).into_owned();
            if diff.is_empty() {
                Ok("Alterações nas permissões dos arquivos.".into())
            } else {
                Ok(diff)
            }
        }
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Ok(
            "A diferença excede o limite da prévia. Os caminhos afetados estão listados acima."
                .into(),
        ),
        Err(error) => Err(io_error(error)),
        _ => Err("Não foi possível gerar a diferença do checkpoint.".into()),
    }
}

pub(crate) fn preview(dir: &Path, task: u64, id: &str) -> Result<Preview, String> {
    let checkout = Checkout::open(dir)?;
    let target = load(&checkout, task, id)?;
    let before = checkout.capture(target.state.compact)?;
    validate(&before, &target.state)?;
    let files = changes(&before, &target.state);
    for path in &files {
        if checkout.target(path)?.is_none() {
            return Err(format!(
                "A pasta do arquivo rastreado está ausente ({path})."
            ));
        }
    }
    let diff = diff(&checkout, &files, &before, &target.state)?;
    Ok(Preview {
        files: files.into_iter().map(str::to_owned).collect(),
        diff,
        id: id.to_owned(),
        task,
        before: Arc::new(before),
        target: Arc::new(target),
    })
}

struct IndexLock {
    path: PathBuf,
    handle: File,
}

impl IndexLock {
    fn take(checkout: &Checkout) -> Result<Self, String> {
        let path = checkout.admin.path.join("index.lock");
        let handle = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|error| {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    "O índice do Git está em uso. Tente novamente.".into()
                } else {
                    io_error(error)
                }
            })?;
        Ok(Self { path, handle })
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        if let (Ok(ours), Ok(on_disk)) = (self.handle.metadata(), fs::symlink_metadata(&self.path))
            && (ours.dev(), ours.ino()) == (on_disk.dev(), on_disk.ino())
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn replace(
    checkout: &Checkout,
    path: &str,
    expected: &Option<Contents>,
    to: &Option<Contents>,
) -> Result<(), String> {
    let target = checkout.target(path)?.ok_or(STALE_PREVIEW)?;
    let destination = target.path();
    // Stage the replacement in the same directory so Git paths are never
    // followed through a symlink and an existing regular file changes atomically.
    let staged = to
        .as_ref()
        .map(|contents| {
            let temporary = Scratch::new(&fd_path(&target.directory))?;
            contents
                .write(&temporary.0.join("arquivo"))
                .map_err(io_error)?;
            Ok::<_, String>(temporary)
        })
        .transpose()?;
    if &read_contents(&destination, MAX_CONTENTS, None)? != expected {
        return Err(STALE_PREVIEW.into());
    }
    match (expected, staged) {
        (None, Some(pending)) => {
            fs::hard_link(pending.0.join("arquivo"), destination).map_err(io_error)
        }
        (Some(_), Some(pending)) => {
            fs::rename(pending.0.join("arquivo"), destination).map_err(io_error)
        }
        (Some(_), None) => fs::remove_file(destination).map_err(io_error),
        (None, None) => Ok(()),
    }
}

pub(crate) fn restore(dir: &Path, task: u64, plan: &Preview) -> Result<Record, String> {
    if task != plan.task {
        return Err("A prévia pertence a outra tarefa.".into());
    }
    let checkout = Checkout::open(dir)?;
    if checkout.root != plan.before.binding.root || checkout.admin != plan.before.binding.admin {
        return Err(STALE_PREVIEW.into());
    }
    let _lock = IndexLock::take(&checkout)?;
    let target = load(&checkout, task, &plan.id)?;
    if target != *plan.target {
        return Err("O checkpoint mudou desde a prévia. Gere uma nova prévia.".into());
    }
    let before = checkout.capture(target.state.compact)?;
    validate(&before, &target.state)?;
    if before != *plan.before {
        return Err(STALE_PREVIEW.into());
    }
    let files = changes(&before, &target.state);
    if files.is_empty() {
        return Err("O checkout já está no estado deste checkpoint.".into());
    }
    for path in &files {
        if checkout.target(path)?.is_none() {
            return Err(STALE_PREVIEW.into());
        }
    }
    let originals = materialize(&checkout, &files, &before)?;
    let replacements = materialize(&checkout, &files, &target.state)?;
    let backup = persist(&checkout, task, "Antes da restauração", &before)?;
    if checkout.capture(target.state.compact)? != before {
        return Err(STALE_PREVIEW.into());
    }
    for (index, path) in files.iter().enumerate() {
        if let Err(error) = replace(&checkout, path, &originals[*path], &replacements[*path]) {
            let mut pending = Vec::new();
            for path in files[..index].iter().rev() {
                if replace(&checkout, path, &replacements[*path], &originals[*path]).is_err() {
                    pending.push(*path);
                }
            }
            if pending.is_empty() {
                return Err(format!(
                    "Restauração interrompida. O checkpoint de segurança foi salvo. {error}"
                ));
            }
            return Err(format!(
                "Restauração interrompida. Consulte o checkpoint de segurança para os arquivos {}. {error}",
                pending.join(", ")
            ));
        }
    }
    Ok(backup)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    struct Repository(Scratch);

    impl Repository {
        fn new() -> Self {
            let scratch = Scratch::new(Path::new("/tmp")).unwrap();
            let repo = Self(scratch);
            repo.git(&["init", "-q", "-b", "main"]);
            repo.write("arquivo.txt", "original\n");
            repo.write("binario", [0, 2, 1]);
            repo.write("apagar", "presente\n");
            repo.write("ausente", "presente no HEAD\n");
            fs::create_dir(repo.path().join("pasta")).unwrap();
            repo.write("pasta/rastreado", "interno\n");
            symlink("arquivo.txt", repo.path().join("link")).unwrap();
            repo.git(&["add", "--all"]);
            repo.git(&["commit", "-qm", "Primeiro"]);
            repo
        }

        fn path(&self) -> &Path {
            &self.0.0
        }

        fn write(&self, name: &str, bytes: impl AsRef<[u8]>) {
            fs::write(self.path().join(name), bytes).unwrap();
        }

        fn git(&self, args: &[&str]) -> Vec<u8> {
            git_in(self.path(), args)
        }
    }

    fn git_in(dir: &Path, args: &[&str]) -> Vec<u8> {
        let output = git::local_command(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "-c",
                "user.name=Checkpoint Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }

    #[test]
    fn compact_checkpoint_reuses_large_blobs_and_restores_local_bytes() {
        let repo = Repository::new();
        File::create(repo.path().join("large"))
            .unwrap()
            .set_len(MAX_CONTENTS as u64 + 1)
            .unwrap();
        repo.git(&["add", "large"]);
        repo.write("arquivo.txt", "original!");
        let record = create(repo.path(), 7, "Grande").unwrap();
        let checkout = Checkout::open(repo.path()).unwrap();
        let state = load(&checkout, 7, &record.id).unwrap().state;
        assert!(matches!(
            state.files["large"],
            Some(Contents::Indexed { .. })
        ));
        assert!(matches!(
            state.files["arquivo.txt"],
            Some(Contents::Regular { .. })
        ));
        repo.write("arquivo.txt", "depois");
        repo.write("binario", "mudou");
        let plan = preview(repo.path(), 7, &record.id).unwrap();
        assert_eq!(plan.files, ["arquivo.txt", "binario"]);
        restore(repo.path(), 7, &plan).unwrap();
        assert_eq!(
            fs::read(repo.path().join("arquivo.txt")).unwrap(),
            b"original!"
        );
        assert_eq!(fs::read(repo.path().join("binario")).unwrap(), [0, 2, 1]);
        OpenOptions::new()
            .append(true)
            .open(repo.path().join("large"))
            .unwrap()
            .write_all(b"x")
            .unwrap();
        assert_eq!(
            create(repo.path(), 7, "Limite").unwrap_err(),
            blobs::TOO_LARGE
        );
    }

    #[test]
    fn restores_full_checkpoints_from_before_compaction() {
        let repo = Repository::new();
        let checkout = Checkout::open(repo.path()).unwrap();
        let state = checkout.capture(false).unwrap();
        let record = persist(&checkout, 9, "Original", &state).unwrap();
        let path = checkout
            .storage(9, false)
            .unwrap()
            .unwrap()
            .join(format!("{}.json", record.id));
        let original = fs::read_to_string(&path)
            .unwrap()
            .replace("\"compact\":false,", "");
        fs::write(&path, original).unwrap();
        repo.write("arquivo.txt", "alterado");
        let plan = preview(repo.path(), 9, &record.id).unwrap();
        assert_eq!(plan.files, ["arquivo.txt"]);
        restore(repo.path(), 9, &plan).unwrap();
        assert_eq!(
            fs::read(repo.path().join("arquivo.txt")).unwrap(),
            b"original\n"
        );
    }

    #[test]
    fn restores_prior_worktree_bytes_and_can_undo_the_restore() {
        let repo = Repository::new();
        repo.write("arquivo.txt", "local e preparado\n");
        repo.git(&["add", "arquivo.txt"]);
        repo.write("arquivo.txt", "local antes do agente\n");
        fs::remove_file(repo.path().join("ausente")).unwrap();
        let head = repo.git(&["rev-parse", "HEAD"]);
        let branch = repo.git(&["symbolic-ref", "HEAD"]);
        let index = fs::read(repo.path().join(".git/index")).unwrap();

        let checkpoint = create(repo.path(), 7, "Antes do agente").unwrap();
        assert_eq!(list(repo.path(), 7).unwrap(), vec![checkpoint.clone()]);
        assert!(list(repo.path(), 8).unwrap().is_empty());
        assert_eq!(fs::read(repo.path().join(".git/index")).unwrap(), index);
        assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);

        repo.write("arquivo.txt", "mudança do agente\n");
        fs::set_permissions(
            repo.path().join("arquivo.txt"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        repo.write("binario", [0, 99, 1]);
        fs::remove_file(repo.path().join("apagar")).unwrap();
        repo.write("ausente", "recriado pelo agente\n");
        repo.write("novo", "não rastreado\n");
        fs::remove_file(repo.path().join("link")).unwrap();
        symlink("novo", repo.path().join("link")).unwrap();

        let preview = preview(repo.path(), 7, &checkpoint.id).unwrap();
        assert_eq!(
            preview.files,
            ["apagar", "arquivo.txt", "ausente", "binario", "link"]
        );
        assert!(preview.diff.contains("+local antes do agente"));
        assert!(preview.diff.contains("-mudança do agente"));
        assert!(preview.diff.contains("Binary files"));
        let recovery = restore(repo.path(), 7, &preview).unwrap();

        assert_eq!(
            fs::read(repo.path().join("arquivo.txt")).unwrap(),
            b"local antes do agente\n"
        );
        assert_eq!(
            fs::metadata(repo.path().join("arquivo.txt"))
                .unwrap()
                .mode()
                & 0o111,
            0
        );
        assert_eq!(fs::read(repo.path().join("binario")).unwrap(), [0, 2, 1]);
        assert!(repo.path().join("apagar").exists());
        assert!(!repo.path().join("ausente").exists());
        assert_eq!(
            fs::read(repo.path().join("novo")).unwrap(),
            "não rastreado\n".as_bytes()
        );
        assert_eq!(
            fs::read_link(repo.path().join("link")).unwrap(),
            Path::new("arquivo.txt")
        );
        assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
        assert_eq!(repo.git(&["symbolic-ref", "HEAD"]), branch);
        assert_eq!(fs::read(repo.path().join(".git/index")).unwrap(), index);

        let undo = super::preview(repo.path(), 7, &recovery.id).unwrap();
        restore(repo.path(), 7, &undo).unwrap();
        assert_eq!(
            fs::read(repo.path().join("arquivo.txt")).unwrap(),
            "mudança do agente\n".as_bytes()
        );
        assert_eq!(
            fs::metadata(repo.path().join("arquivo.txt"))
                .unwrap()
                .mode()
                & 0o111,
            0o111
        );
        assert_eq!(
            fs::read_link(repo.path().join("link")).unwrap(),
            Path::new("novo")
        );
        assert!(repo.path().join("ausente").exists());
        assert!(!repo.path().join("apagar").exists());
    }

    #[test]
    fn refuses_stale_previews_changes_to_index_and_new_commits() {
        let repo = Repository::new();
        let checkpoint = create(repo.path(), 3, "Inicial").unwrap();
        repo.write("arquivo.txt", "agente\n");
        let plan = preview(repo.path(), 3, &checkpoint.id).unwrap();
        repo.write("pasta/rastreado", "alteração concorrente\n");
        assert!(
            restore(repo.path(), 3, &plan)
                .err()
                .unwrap()
                .contains("prévia")
        );
        assert_eq!(
            fs::read(repo.path().join("arquivo.txt")).unwrap(),
            b"agente\n"
        );

        let plan = preview(repo.path(), 3, &checkpoint.id).unwrap();
        repo.git(&["add", "arquivo.txt"]);
        let staged_index = fs::read(repo.path().join(".git/index")).unwrap();
        assert!(
            preview(repo.path(), 3, &checkpoint.id)
                .err()
                .unwrap()
                .contains("índice")
        );
        assert!(
            restore(repo.path(), 3, &plan)
                .err()
                .unwrap()
                .contains("índice")
        );
        assert_eq!(
            fs::read(repo.path().join(".git/index")).unwrap(),
            staged_index
        );

        repo.git(&["commit", "-qm", "Trabalho do usuário"]);
        let head = repo.git(&["rev-parse", "HEAD"]);
        assert!(
            preview(repo.path(), 3, &checkpoint.id)
                .err()
                .unwrap()
                .contains("HEAD")
        );
        assert!(restore(repo.path(), 3, &plan).is_err());
        assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
        assert_eq!(list(repo.path(), 3).unwrap().len(), 1);
    }

    #[test]
    fn detects_intent_to_add_becoming_a_staged_empty_file() {
        let repo = Repository::new();
        repo.write("vazio", []);
        repo.git(&["add", "-N", "vazio"]);
        let pending = repo.git(&["ls-files", "--stage", "vazio"]);
        let checkpoint = create(repo.path(), 3, "Antes de preparar").unwrap();

        repo.git(&["add", "vazio"]);
        assert_eq!(repo.git(&["ls-files", "--stage", "vazio"]), pending);
        assert!(
            preview(repo.path(), 3, &checkpoint.id)
                .err()
                .unwrap()
                .contains("índice")
        );
    }

    #[test]
    fn checkpoints_raw_bytes_without_invoking_repository_filters() {
        let repo = Repository::new();
        repo.write(".gitattributes", "arquivo.txt filter=checkpoint-test\n");
        repo.git(&["add", ".gitattributes"]);
        repo.git(&["commit", "-qm", "Atributos"]);
        let marker = repo.path().join(".git/executou-filtro");
        let filter = format!("touch {}; cat", marker.display());
        repo.git(&["config", "filter.checkpoint-test.clean", &filter]);
        repo.git(&["config", "filter.checkpoint-test.smudge", &filter]);
        repo.git(&["config", "filter.checkpoint-test.required", "true"]);
        repo.write("arquivo.txt", b"antes\r\n");
        let checkpoint = create(repo.path(), 3, "Antes").unwrap();
        repo.write("arquivo.txt", b"depois\r\n");
        let plan = preview(repo.path(), 3, &checkpoint.id).unwrap();
        restore(repo.path(), 3, &plan).unwrap();

        assert!(!marker.exists());
        assert_eq!(
            fs::read(repo.path().join("arquivo.txt")).unwrap(),
            b"antes\r\n"
        );
    }

    #[test]
    fn scopes_checkpoints_and_previews_to_the_task_and_worktree() {
        let repo = Repository::new();
        let worktree = Scratch::new(Path::new("/tmp")).unwrap();
        let checkout = worktree.0.join("checkout");
        let checkout_path = checkout.to_str().unwrap();
        repo.git(&["worktree", "add", "-qb", "paralela", checkout_path]);
        let checkpoint = create(repo.path(), 4, "Principal").unwrap();
        repo.write("arquivo.txt", "agente\n");
        let plan = preview(repo.path(), 4, &checkpoint.id).unwrap();

        assert!(list(&checkout, 4).unwrap().is_empty());
        assert!(preview(&checkout, 4, &checkpoint.id).is_err());
        assert!(restore(&checkout, 4, &plan).is_err());
        assert!(restore(repo.path(), 5, &plan).is_err());
        assert!(preview(repo.path(), 4, "../index").is_err());

        let other = create(&checkout, 4, "Paralela").unwrap();
        assert_eq!(list(&checkout, 4).unwrap(), vec![other]);
        assert_eq!(list(repo.path(), 4).unwrap(), vec![checkpoint]);
        assert_eq!(
            fs::read(checkout.join("arquivo.txt")).unwrap(),
            b"original\n"
        );
        assert_eq!(
            fs::read(repo.path().join("arquivo.txt")).unwrap(),
            b"agente\n"
        );
    }

    #[test]
    fn does_not_follow_git_configuration_into_another_checkout() {
        let repo = Repository::new();
        let other = Repository::new();
        repo.git(&["config", "core.worktree", other.path().to_str().unwrap()]);
        assert!(create(repo.path(), 7, "Fora do checkout").is_err());
        assert!(list(other.path(), 7).unwrap().is_empty());
    }

    #[test]
    fn rejects_symlinked_parents_nested_repositories_and_existing_index_lock() {
        let repo = Repository::new();
        let checkpoint = create(repo.path(), 5, "Inicial").unwrap();
        repo.write("arquivo.txt", "agente\n");
        let plan = preview(repo.path(), 5, &checkpoint.id).unwrap();
        repo.write(".git/index.lock", "outro processo");
        assert!(
            restore(repo.path(), 5, &plan)
                .err()
                .unwrap()
                .contains("em uso")
        );
        assert_eq!(
            fs::read(repo.path().join(".git/index.lock")).unwrap(),
            b"outro processo"
        );
        fs::remove_file(repo.path().join(".git/index.lock")).unwrap();

        let other = Repository::new();
        fs::rename(repo.path().join("pasta"), repo.path().join("antiga")).unwrap();
        symlink(other.path(), repo.path().join("pasta")).unwrap();
        assert!(restore(repo.path(), 5, &plan).is_err());
        assert!(preview(repo.path(), 5, &checkpoint.id).is_err());
        assert_eq!(
            fs::read(other.path().join("pasta/rastreado")).unwrap(),
            b"interno\n"
        );

        fs::remove_file(repo.path().join("pasta")).unwrap();
        fs::rename(repo.path().join("antiga"), repo.path().join("pasta")).unwrap();
        git_in(&repo.path().join("pasta"), &["init", "-q"]);
        assert!(restore(repo.path(), 5, &plan).is_err());
        assert!(preview(repo.path(), 5, &checkpoint.id).is_err());
        assert_eq!(
            fs::read(repo.path().join("arquivo.txt")).unwrap(),
            b"agente\n"
        );
    }
}
