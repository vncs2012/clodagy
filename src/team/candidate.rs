//! Read-only version capture for the candidate selected by a team.

use crate::{
    comparison::{checkout::local_entry, evidence::Stamp},
    git, process,
};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs::{self, File, Metadata, OpenOptions},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

const LIST_LIMIT: usize = 32 * 1024 * 1024;
const FILE_LIMIT: u64 = 256 * 1024 * 1024;
const CHANGED: &str = "O candidato mudou durante a captura. Tente novamente.";

pub fn capture(dir: &Path) -> Result<Option<Stamp>, String> {
    let deadline = Instant::now() + Duration::from_secs(8);
    let dir = dir
        .canonicalize()
        .map_err(|error| format!("Pasta candidata indisponível ({error})."))?;
    let Some(tree) = find_tree(&dir, deadline)? else {
        return Ok(None);
    };
    let root = directory(&tree).map_err(|error| format!("Raiz Git indisponível ({error})."))?;
    let mut capture = Capture {
        hash: DefaultHasher::new(),
        budget: FILE_LIMIT,
        deadline,
        buffer: [0; 64 * 1024],
    };
    let head = capture.tree(&root, 0)?;
    let root_meta = root.metadata().map_err(|error| error.to_string())?;
    let tree_meta = fs::symlink_metadata(&tree).map_err(|error| error.to_string())?;
    if (root_meta.dev(), root_meta.ino()) != (tree_meta.dev(), tree_meta.ino()) {
        return Err(CHANGED.into());
    }
    Ok(Some(Stamp {
        head,
        fingerprint: format!("v1:{:016x}", capture.hash.finish()),
    }))
}

pub(crate) fn capture_flow_commit(dir: &Path, base: &str) -> Result<Stamp, String> {
    if !matches!(base.len(), 40 | 64) || !base.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("O commit de partida do cartão é inválido.".into());
    }
    let stamp = capture(dir)?.ok_or("O cartão ficou sem uma versão Git.")?;
    let deadline = Instant::now() + Duration::from_secs(8);
    let check = query(
        dir,
        &["merge-base", "--is-ancestor", base, &stamp.head],
        4096,
        deadline,
    )?;
    if !check.status.success() || stamp.head == base {
        return Err(
            "A implementação precisa gerar um commit local a partir da base revisada.".into(),
        );
    }
    let root = find_tree(dir, deadline)?.ok_or("A worktree do cartão deixou de existir.")?;
    let filters = collect(
        git::worktree_filter_query(&root),
        "config",
        16 * 1024,
        deadline,
    )?;
    let mut status = git::local_command(&root);
    git::disable_worktree_filters(&mut status, filters.status, &filters.stdout)?;
    status.args([
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=normal",
        "--ignore-submodules=none",
    ]);
    let changes = collect(status, "status", LIST_LIMIT, deadline)?;
    if !changes.status.success() || !changes.stderr.is_empty() {
        return Err(diagnostics("status", &changes));
    }
    if !changes.stdout.is_empty() {
        return Err(
            "A worktree do cartão tem alterações sem commit. Valide um commit local limpo.".into(),
        );
    }
    if head(&root, deadline)? != stamp.head {
        return Err(CHANGED.into());
    }
    Ok(stamp)
}

fn query(dir: &Path, args: &[&str], limit: usize, deadline: Instant) -> Result<Output, String> {
    let mut command = git::local_command(dir);
    command.args(args);
    collect(command, args[0], limit, deadline)
}

fn collect(
    mut command: Command,
    name: &str,
    limit: usize,
    deadline: Instant,
) -> Result<Output, String> {
    command
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .stderr(Stdio::piped());
    let timeout = deadline
        .saturating_duration_since(Instant::now())
        .min(Duration::from_secs(5));
    if timeout.is_zero() {
        return Err("Tempo limite ao ler a pasta candidata. Tente novamente.".into());
    }
    process::collect(command, limit, timeout)
        .map_err(|error| format!("Falha em git {name} ({error})."))
}

fn diagnostics(command: &str, output: &Output) -> String {
    let detail = String::from_utf8_lossy(&output.stderr);
    let detail = detail.trim().chars().take(512).collect::<String>();
    if detail.is_empty() {
        return format!("Falha em git {command} ({}).", output.status);
    }
    format!("Falha em git {command} ({detail}).")
}

fn git_output(
    dir: &Path,
    args: &[&str],
    limit: usize,
    deadline: Instant,
) -> Result<Vec<u8>, String> {
    let output = query(dir, args, limit, deadline)?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Err(diagnostics(args[0], &output));
    }
    Ok(output.stdout)
}

pub(crate) fn has_repository(dir: &Path) -> Result<bool, String> {
    Ok(find_tree(dir, Instant::now() + Duration::from_secs(8))?.is_some())
}

fn find_tree(dir: &Path, deadline: Instant) -> Result<Option<PathBuf>, String> {
    let output = query(dir, &["rev-parse", "--show-toplevel"], 16 * 1024, deadline)?;
    if !output.status.success() {
        if output.stderr.starts_with(b"fatal: not a git repository") {
            // A malformed .git directory can produce the same error as a
            // directory that never belonged to a repository.
            for ancestor in dir.ancestors() {
                match fs::symlink_metadata(ancestor.join(".git")) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(format!("Falha ao localizar .git ({error}).")),
                    // Some sandboxes mount empty .git placeholders in shared
                    // ancestors. A marker in the candidate itself, a gitfile,
                    // or a non-empty/broken repository still fails closed.
                    Ok(meta)
                        if ancestor != dir
                            && meta.is_dir()
                            && fs::read_dir(ancestor.join(".git"))
                                .is_ok_and(|mut entries| entries.next().is_none()) =>
                    {
                        continue;
                    }
                    Ok(_) => return Err(diagnostics("rev-parse", &output)),
                }
            }
            return Ok(None);
        }
        return Err(diagnostics("rev-parse", &output));
    }
    let path = output
        .stdout
        .strip_suffix(b"\n")
        .ok_or("Raiz Git inválida.")?;
    let tree = PathBuf::from(OsStr::from_bytes(path));
    if !tree.is_absolute() || !dir.starts_with(&tree) {
        return Err("A pasta candidata está fora da raiz Git detectada.".into());
    }
    Ok(Some(tree))
}

fn head(dir: &Path, deadline: Instant) -> Result<String, String> {
    let value = git_output(
        dir,
        &["rev-parse", "--verify", "HEAD^{commit}"],
        4096,
        deadline,
    )?;
    let head = std::str::from_utf8(&value).map_err(|_| "O Git retornou um HEAD inválido.")?;
    let head = head.trim_end_matches('\n');
    if !matches!(head.len(), 40 | 64) || !head.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("O Git retornou um HEAD inválido.".into());
    }
    Ok(head.to_owned())
}

fn listing(dir: &Path, deadline: Instant) -> Result<Vec<u8>, String> {
    git_output(
        dir,
        &[
            "ls-files",
            "-v",
            "--stage",
            "--others",
            "--exclude-standard",
            "-z",
        ],
        LIST_LIMIT,
        deadline,
    )
}

fn staged(dir: &Path, head: &str, deadline: Instant) -> Result<Vec<u8>, String> {
    // A file added with -N can have the same index blob as a staged empty
    // file. Include the staged diff with intent-to-add entries suppressed.
    git_output(
        dir,
        &[
            "diff",
            "--cached",
            "--raw",
            "-z",
            "--no-abbrev",
            "--no-renames",
            "--ita-invisible-in-index",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=none",
            head,
            "--",
        ],
        LIST_LIMIT,
        deadline,
    )
}

fn worktree_diff(dir: &Path, deadline: Instant) -> Result<Vec<u8>, String> {
    let filters = collect(
        git::worktree_filter_query(dir),
        "config",
        16 * 1024,
        deadline,
    )?;
    if !filters.stderr.is_empty() {
        return Err(diagnostics("config", &filters));
    }
    let mut command = git::local_command(dir);
    git::disable_worktree_filters(&mut command, filters.status, &filters.stdout)?;
    command.args([
        "-c",
        "core.filemode=true",
        "-c",
        "core.trustctime=true",
        "-c",
        "core.checkStat=default",
        "-c",
        "core.ignoreStat=false",
        // diff-files treats a stale stat cache as a content change, even
        // after restoring identical bytes. Porcelain status checks the content.
        // local_command uses --no-optional-locks to keep the index read-only.
        "status",
        "--porcelain=v1",
        "-z",
        "--no-branch",
        "--no-ahead-behind",
        "--no-renames",
        "--untracked-files=no",
        "--ignore-submodules=all",
        "--",
    ]);
    let output = collect(command, "status", LIST_LIMIT, deadline)?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Err(diagnostics("status", &output));
    }
    Ok(output.stdout)
}

fn paths<'a>(list: &'a [u8], diff: &'a [u8]) -> Result<BTreeMap<&'a Path, bool>, String> {
    let mut entries = BTreeMap::new();
    for row in list.split(|&byte| byte == 0).filter(|row| !row.is_empty()) {
        let (name, gitlink) = if let Some(name) = row.strip_prefix(b"? ") {
            (name, name.ends_with(b"/"))
        } else {
            let gitlink = row.get(2..9) == Some(b"160000 ");
            // git status skips files marked assume-unchanged or skip-worktree.
            if !gitlink && !matches!(row.first(), Some(b'S' | b'a'..=b'z')) {
                continue;
            }
            let tab = row
                .iter()
                .position(|&byte| byte == b'\t')
                .ok_or("Lista de arquivos Git inválida.")?;
            (&row[tab + 1..], gitlink)
        };
        let name = Path::new(OsStr::from_bytes(name));
        entries
            .entry(name)
            .and_modify(|nested| *nested |= gitlink)
            .or_insert(gitlink);
    }
    // With --no-renames each record is XY, a space and a single
    // NUL-terminated path. Staged-only changes are already in index_delta.
    for row in diff.split(|&byte| byte == 0).filter(|row| !row.is_empty()) {
        if row.len() < 4 || row[2] != b' ' {
            return Err("Lista de alterações Git inválida.".into());
        }
        if row[1] != b' ' {
            entries
                .entry(Path::new(OsStr::from_bytes(&row[3..])))
                .or_insert(false);
        }
    }
    Ok(entries)
}

fn identity(metadata: &Metadata) -> impl PartialEq + use<> {
    (
        metadata.dev(),
        metadata.ino(),
        metadata.mode(),
        metadata.len(),
        metadata.mtime(),
        metadata.mtime_nsec(),
        metadata.ctime(),
        metadata.ctime_nsec(),
    )
}

fn missing(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

fn directory(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(path)
}

fn descriptor_path(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}/.", dir.as_raw_fd()))
}

struct Capture {
    hash: DefaultHasher,
    budget: u64,
    deadline: Instant,
    buffer: [u8; 64 * 1024],
}

impl Capture {
    fn time_left(&self) -> io::Result<()> {
        if Instant::now() >= self.deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Tempo limite ao ler a pasta candidata. Tente novamente.",
            ));
        }
        Ok(())
    }

    fn tree(&mut self, root: &File, depth: usize) -> Result<String, String> {
        if depth > 8 {
            return Err("O candidato excede o limite de repositórios Git aninhados.".into());
        }
        // Command resolves the child directory before exec closes the inherited FD.
        let tree = descriptor_path(root);
        let commit = head(&tree, self.deadline)?;
        let list = listing(&tree, self.deadline)?;
        let index_delta = staged(&tree, &commit, self.deadline)?;
        let worktree_delta = worktree_diff(&tree, self.deadline)?;
        commit.hash(&mut self.hash);
        list.hash(&mut self.hash);
        index_delta.hash(&mut self.hash);
        worktree_delta.hash(&mut self.hash);
        let paths = paths(&list, &worktree_delta)?;
        let mut seen = Vec::with_capacity(paths.len());
        for (path, nested) in paths {
            self.time_left().map_err(|error| error.to_string())?;
            let entry = local_entry(root, path).and_then(|(parent, full)| {
                let metadata = fs::symlink_metadata(&full)?;
                Ok((parent, full, metadata))
            });
            let error = |error| format!("Falha ao ler {} ({error}).", path.display());
            match entry {
                Ok((_parent, full, metadata)) => {
                    self.entry(&full, &metadata, nested, depth).map_err(error)?;
                    seen.push((path, Some(metadata)));
                }
                Err(error) if missing(&error) => {
                    0u32.hash(&mut self.hash);
                    seen.push((path, None));
                }
                Err(io_error) => return Err(error(io_error)),
            }
        }
        if listing(&tree, self.deadline)? != list
            || staged(&tree, &commit, self.deadline)? != index_delta
            || worktree_diff(&tree, self.deadline)? != worktree_delta
            || head(&tree, self.deadline)? != commit
        {
            return Err(CHANGED.into());
        }
        for (path, expected) in seen {
            self.time_left().map_err(|error| error.to_string())?;
            let actual =
                local_entry(root, path).and_then(|(_parent, full)| fs::symlink_metadata(full));
            match (expected, actual) {
                (Some(expected), Ok(actual)) if identity(&expected) == identity(&actual) => {}
                (None, Err(error)) if missing(&error) => {}
                _ => return Err(CHANGED.into()),
            }
        }
        Ok(commit)
    }

    fn entry(
        &mut self,
        path: &Path,
        metadata: &Metadata,
        nested: bool,
        depth: usize,
    ) -> io::Result<()> {
        metadata.mode().hash(&mut self.hash);
        if metadata.is_symlink() {
            fs::read_link(path)?.hash(&mut self.hash);
        } else if metadata.is_file() {
            self.file(path, metadata)?;
        } else if metadata.is_dir() {
            if nested {
                self.nested(&directory(path)?, depth)?;
            }
        } else {
            return Err(io::Error::other(
                "Tipo de arquivo incompatível com a captura.",
            ));
        }
        Ok(())
    }

    fn nested(&mut self, dir: &File, depth: usize) -> io::Result<()> {
        let path = descriptor_path(dir);
        match fs::symlink_metadata(path.join(".git")) {
            Ok(_) => self
                .tree(dir, depth + 1)
                .map(|_| ())
                .map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if fs::read_dir(path)?.next().transpose()?.is_some() {
                    return Err(io::Error::other(
                        "Submódulo com arquivos e sem metadados Git.",
                    ));
                }
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn file(&mut self, path: &Path, metadata: &Metadata) -> io::Result<()> {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        if identity(metadata) != identity(&file.metadata()?) {
            return Err(io::Error::other(CHANGED));
        }
        let len = metadata.len();
        self.budget = self.budget.checked_sub(len).ok_or_else(|| {
            io::Error::other("O candidato excede o limite de leitura de 256 MiB.")
        })?;
        len.hash(&mut self.hash);
        let mut remaining = len;
        while remaining != 0 {
            self.time_left()?;
            let size = remaining.min(self.buffer.len() as u64) as usize;
            file.read_exact(&mut self.buffer[..size])?;
            self.hash.write(&self.buffer[..size]);
            remaining -= size as u64;
        }
        if identity(metadata) != identity(&file.metadata()?) {
            return Err(io::Error::other(CHANGED));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "clodagy-team-candidate-{}",
                crate::chat::memory::new_key().unwrap()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn git(dir: &Path, args: &[&str]) {
        let output = git::local_command(dir)
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "user.name=Teste",
                "-c",
                "user.email=fixture@example.com",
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
    }

    #[test]
    fn distinguishes_missing_git_from_invalid_and_unborn_repositories() {
        let tmp = Temp::new();
        assert_eq!(capture(&tmp.0).unwrap(), None);
        assert!(capture(&tmp.0.join("ausente")).is_err());
        let marker = tmp.0.join(".git");
        fs::create_dir(&marker).unwrap();
        assert!(capture(&tmp.0).is_err());
        let subdir = tmp.0.join("child");
        fs::create_dir(&subdir).unwrap();
        assert_eq!(capture(&subdir).unwrap(), None);
        let config = marker.join("config");
        fs::write(&config, "[core]").unwrap();
        assert!(capture(&subdir).is_err());
        fs::remove_file(config).unwrap();
        fs::remove_dir(marker).unwrap();
        git(&tmp.0, &["init", "-b", "teste"]);
        assert!(capture(&tmp.0).unwrap_err().contains("rev-parse"));
    }

    #[test]
    fn detects_commit_index_worktree_and_untracked_changes_from_subdirectories() {
        let tmp = Temp::new();
        let dir = &tmp.0;
        let sub = dir.join("app");
        let source = sub.join("source");
        fs::create_dir(&sub).unwrap();
        git(dir, &["init", "-b", "teste"]);
        fs::write(&source, "inicial").unwrap();
        fs::write(dir.join(".gitignore"), "*.ignore\n").unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-m", "Base"]);
        let index = dir.join(".git/index");
        let index_before = fs::read(&index).unwrap();
        let clean = capture(&sub).unwrap().unwrap();
        assert_eq!(capture(dir).unwrap(), Some(clean.clone()));
        File::open(&source)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();
        assert_eq!(capture(&sub).unwrap(), Some(clean.clone()));
        assert_eq!(index_before, fs::read(index).unwrap());
        fs::write(dir.join("ignorado.ignore"), "ignorado").unwrap();
        assert_eq!(capture(dir).unwrap(), Some(clean.clone()));

        fs::write(&source, "mudança").unwrap();
        let unstaged = capture(dir).unwrap().unwrap();
        assert_ne!(unstaged, clean);
        git(dir, &["add", "app/source"]);
        let staged = capture(dir).unwrap().unwrap();
        assert_ne!(staged, unstaged);
        fs::write(&source, "inicial").unwrap();
        let opposite = capture(dir).unwrap().unwrap();
        assert_ne!(opposite, clean);
        assert_ne!(opposite, staged);

        git(dir, &["reset", "--", "app/source"]);
        assert_eq!(capture(dir).unwrap(), Some(clean.clone()));
        git(dir, &["update-index", "--assume-unchanged", "app/source"]);
        let assumed = capture(dir).unwrap().unwrap();
        fs::write(&source, "alteração reservada").unwrap();
        assert_ne!(capture(dir).unwrap().unwrap(), assumed);
        git(
            dir,
            &["update-index", "--no-assume-unchanged", "app/source"],
        );
        git(dir, &["update-index", "--skip-worktree", "app/source"]);
        let skipped = capture(dir).unwrap().unwrap();
        fs::write(&source, "alteração em sparse checkout").unwrap();
        assert_ne!(capture(dir).unwrap().unwrap(), skipped);
        git(dir, &["update-index", "--no-skip-worktree", "app/source"]);

        let untracked = sub.join(OsStr::from_bytes(b"nov\xff"));
        fs::write(&untracked, "conteúdo 1").unwrap();
        let first = capture(dir).unwrap().unwrap();
        fs::write(&untracked, "conteúdo 2").unwrap();
        assert_ne!(capture(dir).unwrap().unwrap(), first);
        fs::remove_file(untracked).unwrap();
        fs::write(&source, "inicial").unwrap();
        assert_eq!(capture(dir).unwrap(), Some(clean.clone()));

        fs::write(sub.join("vazio"), "").unwrap();
        git(dir, &["add", "-N", "app/vazio"]);
        let intent = capture(dir).unwrap().unwrap();
        git(dir, &["add", "app/vazio"]);
        assert_ne!(capture(dir).unwrap().unwrap(), intent);

        git(dir, &["commit", "-m", "Candidato"]);
        assert_ne!(capture(dir).unwrap().unwrap().head, clean.head);
    }

    #[test]
    fn captures_linked_worktree_and_untracked_nested_checkout() {
        let tmp = Temp::new();
        let source = tmp.0.join("source");
        fs::create_dir(&source).unwrap();
        git(&source, &["init", "-b", "teste"]);
        fs::write(source.join("file"), "original").unwrap();
        git(&source, &["add", "."]);
        git(&source, &["commit", "-m", "Base"]);
        let linked = tmp.0.join("linked");
        git(
            &source,
            &["worktree", "add", "--detach", linked.to_str().unwrap()],
        );
        assert!(linked.join(".git").is_file());
        assert_eq!(capture(&linked).unwrap(), capture(&source).unwrap());
        fs::write(linked.join("file"), "alterado").unwrap();
        assert_ne!(capture(&linked).unwrap(), capture(&source).unwrap());

        let nested = linked.join("nested");
        fs::create_dir(&nested).unwrap();
        git(&nested, &["init", "-b", "teste"]);
        fs::write(nested.join("file"), "inicial").unwrap();
        git(&nested, &["add", "."]);
        git(&nested, &["commit", "-m", "Base"]);
        let before = capture(&linked).unwrap().unwrap();
        fs::write(nested.join("file"), "novo").unwrap();
        assert_ne!(capture(&linked).unwrap().unwrap(), before);
    }

    #[test]
    fn skips_clean_blob_reads_and_disables_configured_clean_filters() {
        let tmp = Temp::new();
        let dir = &tmp.0;
        git(dir, &["init", "-b", "teste"]);
        fs::write(dir.join(".gitattributes"), "file filter=fixture\n").unwrap();
        fs::write(dir.join("file"), [b'a'; 4096]).unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-m", "Base"]);
        git(
            dir,
            &["config", "filter.fixture.clean", "tee .git/filter-ran"],
        );
        git(dir, &["config", "filter.fixture.required", "true"]);
        let root = directory(dir).unwrap();
        let mut capture = Capture {
            hash: DefaultHasher::new(),
            budget: 0,
            deadline: Instant::now() + Duration::from_secs(8),
            buffer: [0; 64 * 1024],
        };
        assert!(capture.tree(&root, 0).is_ok());
        fs::write(dir.join("file"), [b'b'; 4096]).unwrap();
        assert!(
            capture
                .tree(&root, 0)
                .unwrap_err()
                .contains("limite de leitura")
        );
        assert!(!dir.join(".git/filter-ran").exists());
    }
}
