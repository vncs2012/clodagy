//! Local comparison against the pinned base, scoped to the project's subdirectory.
use crate::git;
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, PathBuf},
};

pub(crate) struct Snapshot {
    pub head: String,
    pub fingerprint: String,
    pub patches: BTreeMap<String, String>,
}

fn query(dir: &Path, args: &[&str], limit: usize) -> Result<Vec<u8>, String> {
    let mut command = git::local_command(dir);
    if args.first() == Some(&"diff") {
        command.args(["-c", "core.quotePath=true"]);
        let (status, keys) = git::capture(git::worktree_filter_query(dir), 16 * 1024)?;
        git::disable_worktree_filters(&mut command, status, &keys)?;
    }
    command.args(args);
    let (status, bytes) = git::capture(command, limit)?;
    if !status.success() {
        return Err("Não foi possível consultar os arquivos deste checkout.".into());
    }
    Ok(bytes)
}

fn head(dir: &Path) -> Result<String, String> {
    let output = query(dir, &["rev-parse", "--verify", "HEAD^{commit}"], 1024)
        .map_err(|_| "HEAD indisponível nesta pasta.")?;
    String::from_utf8(output)
        .map(|value| value.trim_end().to_owned())
        .map_err(|_| "O Git retornou um HEAD inválido.".into())
}

// Hold the parent directory open. A concurrent rename to a symlink must
// never turn the preview of a new file into a read outside its checkout.
pub(crate) fn local_entry(root: &File, path: &Path) -> io::Result<(File, PathBuf)> {
    let mut parent = root.try_clone()?;
    let mut parts = path.components().peekable();
    while let Some(component) = parts.next() {
        let Component::Normal(name) = component else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Caminho inválido na lista do Git.",
            ));
        };
        let child = PathBuf::from(format!("/proc/self/fd/{}", parent.as_raw_fd())).join(name);
        if parts.peek().is_none() {
            return Ok((parent, child));
        }
        parent = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
            .open(child)?;
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "Nome de arquivo vazio.",
    ))
}

const INVALID_NAME: &str = "A comparação contém um nome de arquivo fora de UTF-8.";
const INVALID_PATCH: &str =
    "O Git retornou um cabeçalho de diff que não foi possível associar a um arquivo.";

// Both filenames in a --no-prefix --no-renames header are identical,
// including their Git C-style quoting. Splitting at the middle also accepts
// spaces inside an unquoted filename.
fn patch_name(header: &[u8]) -> Result<String, String> {
    let mid = header.len() / 2;
    if header.get(mid) != Some(&b' ') || header[..mid] != header[mid + 1..] || mid == 0 {
        return Err(INVALID_PATCH.into());
    }
    let name = &header[..mid];
    if !name.starts_with(b"\"") {
        return std::str::from_utf8(name)
            .map(str::to_owned)
            .map_err(|_| INVALID_NAME.into());
    }
    let quoted = name
        .strip_prefix(b"\"")
        .and_then(|s| s.strip_suffix(b"\""))
        .ok_or(INVALID_PATCH)?;
    let mut decoded = Vec::with_capacity(quoted.len());
    let mut bytes = quoted.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            decoded.push(byte);
            continue;
        }
        let escape = bytes.next().ok_or(INVALID_PATCH)?;
        decoded.push(match escape {
            b'"' | b'\\' => escape,
            b'a' => 7,
            b'b' => 8,
            b't' => 9,
            b'n' => 10,
            b'v' => 11,
            b'f' => 12,
            b'r' => 13,
            b'0'..=b'3' => {
                let mut octal = escape - b'0';
                for _ in 0..2 {
                    let digit = bytes
                        .next()
                        .filter(|b| matches!(b, b'0'..=b'7'))
                        .ok_or(INVALID_PATCH)?;
                    octal = octal * 8 + (digit - b'0');
                }
                octal
            }
            _ => return Err(INVALID_PATCH.into()),
        });
    }
    String::from_utf8(decoded).map_err(|_| INVALID_NAME.into())
}

fn tracked_patches(diff: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let mut patches = BTreeMap::new();
    let mut lines = diff.split_inclusive(|&c| c == b'\n').peekable();
    while let Some(line) = lines.next() {
        let header = line.strip_prefix(b"diff --git ").ok_or(INVALID_PATCH)?;
        let name = patch_name(header.strip_suffix(b"\n").unwrap_or(header))?;
        // A change from a regular file to a symlink produces two sections for
        // the same name. Keep both together in the same bounded preview.
        let mut section = Vec::new();
        while lines
            .peek()
            .is_some_and(|line| !line.starts_with(b"diff --git "))
        {
            section.extend_from_slice(lines.next().unwrap());
        }
        let patch = String::from_utf8_lossy(&section);
        let preview = if patch.lines().any(|line| line == "GIT binary patch") {
            "Arquivo binário alterado.".to_owned()
        } else {
            let mut hunk = false;
            let mut content = patch.lines().filter(|line| {
                hunk |= line.starts_with("@@ ");
                hunk || !line.starts_with("index ")
                    && !line.starts_with("--- ")
                    && !line.starts_with("+++ ")
            });
            let mut preview = content
                .by_ref()
                .take(40)
                .map(|line| line.chars().take(240).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n");
            if content.next().is_some() {
                preview.push_str("\n… prévia limitada a 40 linhas");
            }
            preview
        };
        let entry = patches.entry(name).or_insert_with(String::new);
        if !entry.is_empty() {
            entry.push('\n');
        }
        entry.push_str(&preview);
    }
    Ok(patches)
}

pub(crate) fn snapshot(dir: &Path, base: &str) -> Result<Snapshot, String> {
    if !matches!(base.len(), 40 | 64) || !base.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Base Git inválida.".into());
    }
    let commit = head(dir)?;
    let diff = query(
        dir,
        &[
            "diff",
            "--patch",
            "--no-prefix",
            "--submodule=short",
            "--ignore-submodules=dirty",
            "--relative",
            "--no-renames",
            "--binary",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            base,
            "--",
            ".",
        ],
        8 * 1024 * 1024,
    )?;
    let others = query(
        dir,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            ".",
        ],
        1024 * 1024,
    )?;
    let mut hash = DefaultHasher::new();
    commit.hash(&mut hash);
    diff.hash(&mut hash);
    let mut patches = tracked_patches(&diff)?;
    let root = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(dir)
        .map_err(|e| e.to_string())?;
    let mut budget = 32 * 1024 * 1024u64;

    for path in others.split(|&c| c == 0).filter(|s| !s.is_empty()) {
        let filename = std::str::from_utf8(path).map_err(|_| INVALID_NAME)?;
        let path = OsStr::new(filename);
        let (_parent, full) = local_entry(&root, Path::new(path)).map_err(|e| e.to_string())?;
        let metadata = fs::symlink_metadata(&full).map_err(|e| e.to_string())?;
        let mut new_preview = "Arquivo novo".to_owned();
        path.hash(&mut hash);
        metadata.mode().hash(&mut hash);
        if metadata.is_symlink() {
            let dest: OsString = fs::read_link(&full).map_err(|e| e.to_string())?.into();
            dest.hash(&mut hash);
            new_preview.push_str(" · link simbólico");
        } else if metadata.is_file() {
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(&full)
                .map_err(|e| e.to_string())?;
            if metadata.len() > budget || !file.metadata().map_err(|e| e.to_string())?.is_file() {
                return Err("Arquivos novos excedem o limite de leitura de 32 MiB ou mudaram durante a consulta.".into());
            }
            let mut bytes = Vec::new();
            file.take(budget + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            budget = budget
                .checked_sub(bytes.len() as u64)
                .ok_or("Arquivos novos excedem 32 MiB.")?;
            bytes.hash(&mut hash);
            if !bytes.contains(&0) {
                new_preview.push('\n');
                let text = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
                for line in text.lines().take(12) {
                    new_preview.push('+');
                    new_preview.push_str(&line.chars().take(240).collect::<String>());
                    new_preview.push('\n');
                }
            }
        } else {
            return Err(format!("Tipo de arquivo não comparável: {filename}"));
        }
        if patches.insert(filename.to_owned(), new_preview).is_some() {
            return Err(
                "O arquivo mudou de estado durante a leitura. Atualize os arquivos.".into(),
            );
        }
    }
    if head(dir).as_ref() != Ok(&commit) {
        return Err("O HEAD mudou durante a leitura. Atualize os arquivos.".into());
    }
    Ok(Snapshot {
        head: commit,
        fingerprint: format!("{:016x}", hash.finish()),
        patches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_compares_with_the_fixed_base_and_tracks_untracked_content_in_the_project_only() {
        let dir = std::env::temp_dir().join(format!(
            "clodagy-compare-{}",
            crate::chat::memory::new_key().unwrap()
        ));
        fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let git = |args: &[&str]| {
            assert!(
                git::command(&dir)
                    .args([
                        "-c",
                        "core.hooksPath=/dev/null",
                        "-c",
                        "commit.gpgsign=false",
                        "-c",
                        "user.name=Teste",
                        "-c",
                        "user.email=fixture@example.com"
                    ])
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        git(&["init", "-b", "teste"]);
        let sub = dir.join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("app"), "base\n").unwrap();
        fs::write(dir.join(".gitignore"), "*.ignore\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "base"]);
        let oid = crate::git::resolve_commit(&dir, "HEAD").unwrap();
        fs::write(sub.join("app"), "mudou\n").unwrap();
        git(&["commit", "-am", "Tentativa"]);
        fs::write(dir.join("fora"), "fora").unwrap();
        fs::write(sub.join("novo"), "um").unwrap();
        std::os::unix::fs::symlink(&dir, sub.join("link.ignore")).unwrap();
        let root = File::open(&sub).unwrap();
        assert!(local_entry(&root, Path::new("link.ignore/fora")).is_err());
        fs::write(sub.join("cred.ignore"), "secreto").unwrap();
        let a = snapshot(&sub, &oid).unwrap();
        assert_eq!(
            a.patches.keys().cloned().collect::<Vec<_>>(),
            ["app", "novo"]
        );
        assert!(
            a.patches["app"].contains("-base")
                && a.patches["app"].contains("+mudou")
                && a.patches["novo"].contains("+um")
        );
        fs::write(sub.join("novo"), "ou").unwrap();
        let b = snapshot(&sub, &oid).unwrap();
        assert_eq!(b.head, a.head);
        assert_ne!(b.fingerprint, a.fingerprint);
        assert_eq!(b.fingerprint, snapshot(&sub, &oid).unwrap().fingerprint);
        fs::write(dir.join("fora"), "novo fora").unwrap();
        assert_eq!(b.fingerprint, snapshot(&sub, &oid).unwrap().fingerprint);
        assert!(snapshot(&sub, "HEAD").is_err());

        let quoted_name = "página com espaço\n\t\"aspas\"";
        fs::write(sub.join(quoted_name), "só nesta página\n").unwrap();
        fs::write(sub.join("outro arquivo"), "apenas outro\n").unwrap();
        git(&["add", "sub"]);
        let cases = snapshot(&sub, &oid).unwrap();
        assert!(cases.patches[quoted_name].contains("+só nesta página"));
        assert!(cases.patches["outro arquivo"].contains("+apenas outro"));
        assert!(cases.patches["app"].contains("+mudou"));
        fs::remove_file(sub.join("app")).unwrap();
        std::os::unix::fs::symlink("outro arquivo", sub.join("app")).unwrap();
        let changed_type = snapshot(&sub, &oid).unwrap();
        assert!(changed_type.patches["app"].contains("-base"));
        assert!(changed_type.patches["app"].contains("+outro arquivo"));

        use std::os::unix::ffi::OsStrExt;
        for byte in [0xfe, 0xff] {
            fs::write(sub.join(OsStr::from_bytes(&[b'x', byte])), "novo").unwrap();
        }
        assert_eq!(snapshot(&sub, &oid).err().as_deref(), Some(INVALID_NAME));
        git(&["add", "sub"]);
        assert_eq!(snapshot(&sub, &oid).err().as_deref(), Some(INVALID_NAME));
    }
}
