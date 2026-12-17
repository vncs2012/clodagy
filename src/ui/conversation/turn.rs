//! Observations of the working directory, not a record of which process wrote a file.
use crate::git::{capture, command, repository_root};
use eframe::egui;
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

const LIMIT: usize = 128 * 1024;
const MAX_FILES: usize = 512;
const UNAVAILABLE: &str = "Sem comparação do turno para esta pasta.";
const TOO_LARGE: &str = "Muitas alterações para comparar o turno.";

#[derive(PartialEq, Eq)]
struct Stamp {
    status: Vec<u8>,
    // A changed worktree file may stay marked M across the entire turn.
    metadata: Option<(u64, i64, i64)>,
}

struct Snapshot {
    root: PathBuf,
    head: Vec<u8>,
    branch: Vec<u8>,
    files: BTreeMap<PathBuf, Stamp>,
}

fn paths(dir: &Path, args: &[&str]) -> Result<Vec<u8>, &'static str> {
    let mut cmd = command(dir);
    cmd.args(args);
    let (status, bytes) = capture(cmd, LIMIT).map_err(|_| UNAVAILABLE)?;
    if status.success() && (bytes.is_empty() || bytes.last() == Some(&0)) {
        Ok(bytes)
    } else {
        Err(UNAVAILABLE)
    }
}

impl Snapshot {
    fn read(dir: &Path) -> Result<Self, &'static str> {
        let root = repository_root(dir).map_err(|_| UNAVAILABLE)?;
        let bytes = paths(
            &root,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--no-ahead-behind",
                "--no-renames",
                "--untracked-files=all",
                "--ignore-submodules=all",
            ],
        )?;
        let mut head = None;
        let mut branch = None;
        let mut files = BTreeMap::new();
        for row in bytes.split(|&b| b == 0).filter(|r| !r.is_empty()) {
            if let Some(oid) = row.strip_prefix(b"# branch.oid ") {
                head = Some(oid.to_owned());
                continue;
            }
            if let Some(name) = row.strip_prefix(b"# branch.head ") {
                branch = Some(name.to_owned());
                continue;
            }
            let fields = match row[0] {
                b'#' => continue,
                b'?' => 2,
                b'1' => 9,
                b'u' => 11,
                _ => return Err(UNAVAILABLE),
            };
            if files.len() >= MAX_FILES {
                return Err(TOO_LARGE);
            }
            let name = row
                .splitn(fields, |&b| b == b' ')
                .nth(fields - 1)
                .ok_or(UNAVAILABLE)?;
            let path = PathBuf::from(OsStr::from_bytes(name));
            let metadata = match root.join(&path).symlink_metadata() {
                Ok(m) => Some((m.len(), m.ctime(), m.ctime_nsec())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(_) => return Err(UNAVAILABLE),
            };
            files.insert(
                path,
                Stamp {
                    status: row[..row.len() - name.len()].to_owned(),
                    metadata,
                },
            );
        }
        Ok(Self {
            root,
            head: head.ok_or(UNAVAILABLE)?,
            branch: branch.ok_or(UNAVAILABLE)?,
            files,
        })
    }

    fn compare(self, after: Self) -> Result<Observed, &'static str> {
        if self.root != after.root || self.branch != after.branch {
            return Err("A pasta ou branch mudou durante o turno.");
        }
        let mut changed: BTreeSet<_> = self
            .files
            .keys()
            .chain(after.files.keys())
            .filter(|p| self.files.get(*p) != after.files.get(*p))
            .cloned()
            .collect();
        if self.head != after.head {
            let oid = |s: &[u8]| {
                if !matches!(s.len(), 40 | 64) || !s.iter().all(u8::is_ascii_hexdigit) {
                    return Err(UNAVAILABLE);
                }
                Ok(String::from_utf8_lossy(s).into_owned())
            };
            let names = paths(
                &self.root,
                &[
                    "diff",
                    "--name-only",
                    "-z",
                    "--no-renames",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-relative",
                    "--ignore-submodules=all",
                    &oid(&self.head)?,
                    &oid(&after.head)?,
                    "--",
                ],
            )?;
            for name in names.split(|&b| b == 0).filter(|s| !s.is_empty()) {
                changed.insert(PathBuf::from(OsStr::from_bytes(name)));
                if changed.len() > MAX_FILES {
                    return Err(TOO_LARGE);
                }
            }
        }
        Ok(Observed {
            root: self.root,
            changed,
        })
    }
}

pub(super) struct Observed {
    root: PathBuf,
    pub changed: BTreeSet<PathBuf>,
}

pub(super) struct Capture {
    before: Receiver<Result<Snapshot, &'static str>>,
    ctx: egui::Context,
}

impl Capture {
    pub fn start(dir: &Path, ctx: &egui::Context) -> Self {
        let (tx, before) = mpsc::channel();
        let dir = dir.to_owned();
        let _ = thread::Builder::new().spawn(move || {
            let _ = tx.send(Snapshot::read(&dir));
        });
        Self {
            before,
            ctx: ctx.clone(),
        }
    }
}

#[derive(Default)]
pub(super) struct Turn {
    start: Option<Capture>,
    end: Option<Receiver<Result<Observed, &'static str>>>,
    result: Option<Result<Observed, &'static str>>,
    pub concurrent: bool,
}

impl Turn {
    pub fn begin(&mut self, capture: Capture) {
        *self = Self {
            start: Some(capture),
            ..Self::default()
        };
    }

    pub fn finish(&mut self) {
        let Some(Capture { before, ctx }) = self.start.take() else {
            return;
        };
        let initial = match before.try_recv() {
            Ok(Ok(snapshot)) => snapshot,
            result => {
                self.result = Some(Err(match result {
                    Ok(Err(message)) => message,
                    Err(TryRecvError::Empty) => {
                        "O turno terminou antes da primeira leitura do Git."
                    }
                    _ => UNAVAILABLE,
                }));
                return;
            }
        };
        let (tx, rx) = mpsc::channel();
        self.end = Some(rx);
        let _ = thread::Builder::new().spawn(move || {
            let result = Snapshot::read(&initial.root).and_then(|after| initial.compare(after));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    pub fn pending(&self) -> bool {
        self.start.is_some() || self.end.is_some()
    }

    pub fn observe(&mut self, concurrent: bool) {
        if self.start.is_some() || self.end.is_some() {
            self.concurrent |= concurrent;
        }
        if let Some(end) = &self.end {
            self.result = Some(match end.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err(UNAVAILABLE),
            });
            self.end = None;
        }
    }

    pub fn for_repo(&self, root: &Path) -> Result<&Observed, &'static str> {
        if self.start.is_some() {
            return Err("O filtro do turno fica disponível após a resposta.");
        }
        if self.end.is_some() {
            return Err("Comparando o último turno…");
        }
        match &self.result {
            Some(Ok(observed)) if observed.root == root => Ok(observed),
            Some(Err(reason)) => Err(reason),
            _ => Err(UNAVAILABLE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::conversation::git::tests::TestRepo;
    use std::fs;

    #[test]
    fn observes_dirty_files_and_new_commits_without_including_unchanged_edits() {
        let repo = TestRepo::new("main");
        let root = &repo.0;
        fs::write(root.join("app.txt"), "initial").unwrap();
        fs::write(root.join("commit.txt"), "initial").unwrap();
        repo.run(&["add", "."]);
        repo.run(&["commit", "-m", "base"]);
        fs::write(root.join("app.txt"), "dirty").unwrap();
        fs::write(root.join("unrelated.txt"), "unrelated").unwrap();
        let before = Snapshot::read(root).unwrap();
        fs::write(root.join("app.txt"), "changed again").unwrap();
        fs::write(root.join("commit.txt"), "committed").unwrap();
        repo.run(&["commit", "-m", "commit", "--", "commit.txt"]);
        fs::write(root.join("new file"), "new").unwrap();
        let result = before.compare(Snapshot::read(root).unwrap()).unwrap();
        assert_eq!(
            result.changed,
            BTreeSet::from([
                PathBuf::from("app.txt"),
                PathBuf::from("commit.txt"),
                PathBuf::from("new file"),
            ])
        );
    }

    #[test]
    fn late_start_does_not_guess_a_baseline_and_concurrent_activity_is_remembered() {
        let (_sender, before) = mpsc::channel();
        let mut turn = Turn::default();
        turn.begin(Capture {
            before,
            ctx: egui::Context::default(),
        });
        turn.observe(true);
        turn.observe(false);
        turn.finish();
        assert!(turn.concurrent);
        assert!(!turn.pending());
        assert!(turn.for_repo(Path::new("/")).is_err());
    }

    #[test]
    fn rejects_branch_change_and_other_worktrees() {
        let repo = TestRepo::new("main");
        let before = Snapshot::read(&repo.0).unwrap();
        let after = Snapshot::read(&repo.0).unwrap();
        let turn = Turn {
            result: Some(before.compare(after)),
            ..Default::default()
        };
        assert!(turn.for_repo(&repo.0).unwrap().changed.is_empty());
        assert!(turn.for_repo(&repo.0.join("elsewhere")).is_err());
        let before = Snapshot::read(&repo.0).unwrap();
        repo.run(&["switch", "-c", "other"]);
        assert!(before.compare(Snapshot::read(&repo.0).unwrap()).is_err());
    }
}
