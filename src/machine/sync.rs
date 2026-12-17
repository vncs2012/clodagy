//! One reviewed Git snapshot per launch. Transfer only a bounded patch over
//! stdin. Each task uses its own checkout, including on native session resume.
use super::{Machine, quoted, ssh};
use crate::{git, process};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, Seek, Write},
    os::fd::FromRawFd,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

const LIMIT: usize = 4 * 1024 * 1024;
const CHANGED: &str = "A pasta, o commit ou os arquivos locais mudaram desde a revisão. Confira o projeto antes de sincronizar.";
const DIFF: &str = "diff --no-relative --no-color --binary --full-index --no-ext-diff --no-textconv --no-renames --ignore-submodules=all --src-prefix=a/ --dst-prefix=b/";
const REMOTE_GIT: &str = "git -c core.hooksPath=/dev/null -c core.quotePath=false -c core.fsmonitor=false -c submodule.recurse=false";
const ENV: &str = "set -eu; umask 077; export GIT_TERMINAL_PROMPT=0 GIT_NO_LAZY_FETCH=1 GIT_NO_REPLACE_OBJECTS=1 GIT_ALLOW_PROTOCOL=file; unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR";

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct Origin {
    root: PathBuf,
    commit: String,
    fingerprint: String,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) struct Session {
    origin: Origin,
    id: String,
}

pub(crate) struct Snapshot {
    origin: Origin,
    pub changes: Changes,
}

#[derive(Debug)]
pub(crate) struct Changes {
    pub summary: Vec<String>,
    pub patch: Vec<u8>,
    lines: Vec<u32>,
}

fn input(data: &[u8]) -> io::Result<File> {
    // An anonymous seekable file avoids a writer blocking on an unresponsive SSH client.
    let fd = unsafe { libc::memfd_create(c"clodagy-sync".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: memfd_create just returned a fresh descriptor owned by this function.
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(data)?;
    file.rewind()?;
    Ok(file)
}

fn run(mut cmd: Command, data: &[u8], reason: &str) -> Result<Vec<u8>, String> {
    cmd.stdin(input(data).map_err(|e| e.to_string())?)
        .stderr(Stdio::null());
    let output = process::collect(cmd, LIMIT, Duration::from_secs(60)).map_err(|e| {
        if e.kind() == io::ErrorKind::FileTooLarge {
            "O patch excedeu 4 MiB. Reduza o conjunto de alterações.".to_owned()
        } else {
            format!("{reason} ({e})")
        }
    })?;
    if !output.status.success() {
        return Err(reason.into());
    }
    Ok(output.stdout)
}

fn local(root: &Path, args: &[&str], data: &[u8]) -> Result<Vec<u8>, String> {
    let mut cmd = git::local_command(root);
    cmd.args(["-c", "core.quotePath=false"])
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_NAMESPACE")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    if matches!(args.first(), Some(&"diff" | &"apply")) {
        let (status, filters) = git::capture(git::worktree_filter_query(root), 128 * 1024)?;
        git::disable_worktree_filters(&mut cmd, status, &filters)?;
    }
    cmd.args(args);
    run(
        cmd,
        data,
        "O Git não conseguiu processar a sincronização. Confira a raiz do repositório, conflitos e permissões.",
    )
}

fn id(bytes: &[u8]) -> Result<String, String> {
    let s = String::from_utf8_lossy(bytes);
    let hash = s.trim_end();
    if !matches!(hash.len(), 40 | 64) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Identificador Git inválido.".into());
    }
    Ok(hash.into())
}

impl Changes {
    fn new(root: &Path, patch: Vec<u8>) -> Result<Self, String> {
        let summary = if patch.is_empty() {
            Vec::new()
        } else {
            let stat = local(root, &["apply", "--numstat", "-"], &patch)?;
            String::from_utf8_lossy(&stat)
                .lines()
                .map(|line| {
                    let mut fields = line.splitn(3, '\t');
                    match (fields.next(), fields.next(), fields.next()) {
                        (Some("-"), Some("-"), Some(path)) => format!("Binário   {path}"),
                        (Some(added), Some(removed), Some(path)) => {
                            format!("+{added}  −{removed}   {path}")
                        }
                        _ => line.to_owned(),
                    }
                })
                .collect()
        };
        // Each patch is bounded to 4 MiB by process::collect. Index once on
        // the worker so the desktop only lays out rows that are in view.
        let mut lines = vec![0];
        for (i, &b) in patch.iter().enumerate() {
            if b == b'\n' {
                lines.push((i + 1) as u32);
            }
        }
        if lines.last().copied() != Some(patch.len() as u32) {
            lines.push(patch.len() as u32);
        }
        Ok(Self {
            summary,
            patch,
            lines,
        })
    }

    pub fn rows(&self) -> usize {
        self.lines.len() - 1
    }

    pub fn line(&self, i: usize) -> std::borrow::Cow<'_, str> {
        let bytes = &self.patch[self.lines[i] as usize..self.lines[i + 1] as usize];
        String::from_utf8_lossy(bytes.strip_suffix(b"\n").unwrap_or(bytes))
    }
}

impl Snapshot {
    pub fn read(dir: &Path) -> Result<Self, String> {
        let root = dir
            .canonicalize()
            .map_err(|_| "Pasta local indisponível.")?;
        if local(&root, &["rev-parse", "--show-prefix"], &[])? != b"\n"
            || local(&root, &["rev-parse", "--is-inside-work-tree"], &[])? != b"true\n"
        {
            return Err("Abra a raiz do repositório Git para sincronizar os arquivos.".into());
        }
        if !local(&root, &["ls-files", "-u", "-z"], &[])?.is_empty() {
            return Err("Resolva os conflitos locais antes de sincronizar.".into());
        }
        let commit = id(&local(
            &root,
            &["rev-parse", "--verify", "HEAD^{commit}"],
            &[],
        )?)?;
        let args: Vec<_> = DIFF
            .split_whitespace()
            .chain([commit.as_str(), "--"])
            .collect();
        let patch = local(&root, &args, &[])?;
        let fingerprint = id(&local(&root, &["hash-object", "--stdin"], &patch)?)?;
        let changes = Changes::new(&root, patch)?;
        Ok(Self {
            origin: Origin {
                root,
                commit,
                fingerprint,
            },
            changes,
        })
    }

    pub fn commit(&self) -> &str {
        &self.origin.commit[..12]
    }

    pub fn session(&self) -> Result<Session, String> {
        Ok(Session {
            origin: self.origin.clone(),
            id: crate::chat::memory::new_key().map_err(|e| e.to_string())?,
        })
    }
}

impl Session {
    pub fn directory(&self, machine: &Machine) -> Result<String, String> {
        machine.validate()?;
        if self.id.len() != 32
            || !self.id.bytes().all(|b| b.is_ascii_hexdigit())
            || id(self.origin.commit.as_bytes())? != self.origin.commit
        {
            return Err("Identificador da cópia remota inválido.".into());
        }
        let parent = Path::new(&machine.directory)
            .parent()
            .ok_or("Escolha uma pasta remota com diretório pai.")?;
        let dir = parent.join(format!(".clodagy-{}", self.id));
        let text = dir.to_string_lossy();
        if text.len() > 1024 {
            return Err("O caminho da cópia remota é longo demais.".into());
        }
        Ok(text.into_owned())
    }

    fn verified(&self, dir: &Path) -> Result<Changes, String> {
        let current = Snapshot::read(dir)?;
        if current.origin != self.origin {
            return Err(CHANGED.into());
        }
        Ok(current.changes)
    }

    fn check(&self, machine: &Machine) -> Result<String, String> {
        let path = quoted(&self.directory(machine)?);
        Ok(format!(
            "{ENV}; cd {path}; test \"$(pwd -P)\" = \"$({REMOTE_GIT} rev-parse --show-toplevel)\"; {REMOTE_GIT} rev-parse --verify 'refs/clodagy/start-{}^{{tree}}' >/dev/null",
            self.id
        ))
    }

    fn upload(&self, machine: &Machine, patch: bool) -> Result<String, String> {
        let source = quoted(&machine.directory);
        let dest = quoted(&self.directory(machine)?);
        let base = &self.origin.commit;
        let apply = if patch {
            format!("{REMOTE_GIT} apply --index --whitespace=nowarn -;")
        } else {
            String::new()
        };
        // The copy borrows the source's Git objects. No checkout, ref, or index
        // in the configured repository is changed. Never reuse an existing path.
        Ok(format!(
            "{ENV}; cd {source}; {REMOTE_GIT} cat-file -e '{base}^{{commit}}'; mkdir -m 700 -- {dest}; \
            {REMOTE_GIT} clone --quiet --shared --no-checkout --template= -- \"$(pwd -P)\" {dest}; \
            cd {dest}; {REMOTE_GIT} checkout --quiet --detach {base}; {apply} \
            tree=$({REMOTE_GIT} write-tree); {REMOTE_GIT} update-ref refs/clodagy/start-{} \"$tree\"; printf clodagy-ready",
            self.id
        ))
    }

    fn remote(
        machine: &Machine,
        script: String,
        data: &[u8],
        reason: &str,
    ) -> Result<Vec<u8>, String> {
        let mut cmd = Command::new(ssh().map_err(|e| e.to_string())?);
        cmd.args(machine.shell(script).map_err(|e| e.to_string())?);
        run(cmd, data, reason)
    }

    pub fn prepare(&self, machine: &Machine, dir: &Path, initial: bool) -> Result<Machine, String> {
        let mut target = machine.clone();
        target.directory = self.directory(machine)?;
        if initial {
            let changes = self.verified(dir)?;
            let script = self.upload(machine, !changes.patch.is_empty())?;
            if Self::remote(
                machine,
                script,
                &changes.patch,
                "Não foi possível preparar a cópia. Confira o Git, o commit de base e a permissão para criar uma pasta ao lado do projeto remoto.",
            )? != b"clodagy-ready"
            {
                return Err("Resposta inesperada ao preparar a cópia remota.".into());
            }
        } else {
            if dir.canonicalize().ok().as_ref() != Some(&self.origin.root) {
                return Err(CHANGED.into());
            }
            Self::remote(
                machine,
                self.check(machine)?,
                &[],
                "A cópia remota desta conversa não está mais disponível.",
            )?;
        }
        Ok(target)
    }

    fn download(&self, machine: &Machine) -> Result<String, String> {
        let check = self.check(machine)?;
        Ok(format!(
            "{check}; {REMOTE_GIT} {DIFF} refs/clodagy/start-{} --",
            self.id
        ))
    }

    pub fn preview(&self, machine: &Machine, dir: &Path) -> Result<Changes, String> {
        let script = self.download(machine)?;
        let patch = Self::remote(
            machine,
            script,
            &[],
            "Não foi possível ler as mudanças na cópia remota.",
        )?;
        Changes::new(dir, patch)
    }

    pub fn apply(&self, dir: &Path, changes: &Changes) -> Result<(), String> {
        if changes.patch.is_empty() {
            return Err("Nenhuma mudança para aplicar.".into());
        }
        self.verified(dir)?;
        // Git checks paths, existing files and context. Never use --reject,
        // --unsafe-paths or --index here. Apply only the reviewed bytes.
        local(
            dir,
            &["apply", "--check", "--whitespace=nowarn", "-"],
            &changes.patch,
        )
        .map_err(|_| "O patch conflita com os arquivos locais. Nenhuma mudança foi aplicada.")?;
        local(dir, &["apply", "--whitespace=nowarn", "-"], &changes.patch).map_err(
            |_| "Não foi possível aplicar o patch. Confira as permissões e os arquivos locais.",
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
