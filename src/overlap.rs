//! Compare changed file names across local worktrees of the same repository.

use crate::{git, process};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

const REPORT_TIMEOUT: Duration = Duration::from_secs(8);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(3);
const PATH_OUTPUT_LIMIT: usize = 1024 * 1024;
const MAX_CANDIDATES: usize = 64;
const MAX_REPORT_PATHS: usize = 8_192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    pub task: u64,
    pub dir: PathBuf,
    pub base: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Overlap {
    pub task: u64,
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub matches: Vec<Overlap>,
    pub skipped: usize,
    /// Number of compared checkouts with no recorded base, including the primary.
    pub partial: usize,
}

struct Scope {
    root: PathBuf,
    common_dir: PathBuf,
    prefix: PathBuf,
}

impl Scope {
    fn resolve(dir: &Path, deadline: Instant) -> Result<Self, String> {
        let dir = dir
            .canonicalize()
            .map_err(|_| "A pasta da tarefa está indisponível.")?;
        let root = git_dir(&dir, "--show-toplevel", deadline)?;
        let common_dir = git_dir(&root, "--git-common-dir", deadline)?;
        let prefix = dir
            .strip_prefix(&root)
            .map_err(|_| "A pasta da tarefa está fora da worktree.")?
            .to_owned();
        Ok(Self {
            root,
            common_dir,
            prefix,
        })
    }

    fn changed_paths(
        &self,
        base: Option<&str>,
        deadline: Instant,
    ) -> Result<BTreeSet<PathBuf>, String> {
        let mut paths = BTreeSet::new();
        if let Some(base) = base {
            if !matches!(base.len(), 40 | 64) || !base.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return Err("O commit base salvo para a worktree é inválido.".into());
            }
            self.diff(
                &[base, "HEAD"],
                "Não foi possível comparar o commit base salvo com HEAD.",
                &mut paths,
                deadline,
            )?;
        }
        // A file can be changed at more than one layer. Keep each name even if
        // an unstaged edit has reversed a change recorded in the index or HEAD.
        self.diff(
            &["--cached"],
            "Não foi possível consultar as alterações preparadas.",
            &mut paths,
            deadline,
        )?;
        self.diff(
            &[],
            "Não foi possível consultar as alterações da worktree.",
            &mut paths,
            deadline,
        )?;
        let mut command = git::local_command(&self.root);
        command.args([
            "ls-files",
            "--others",
            "--exclude-standard",
            "--full-name",
            "-z",
        ]);
        self.add_paths(
            command,
            "Não foi possível consultar os arquivos novos da worktree.",
            &mut paths,
            deadline,
        )?;
        Ok(paths)
    }

    fn diff(
        &self,
        revisions: &[&str],
        failure: &str,
        paths: &mut BTreeSet<PathBuf>,
        deadline: Instant,
    ) -> Result<(), String> {
        let mut command = git::local_command(&self.root);
        command
            .args([
                "diff",
                "--name-only",
                "-z",
                "--no-renames",
                "--no-relative",
                "--no-ext-diff",
                "--no-textconv",
                "--ignore-submodules=dirty",
            ])
            .args(revisions);
        if revisions.is_empty() {
            let output =
                capture_output(git::worktree_filter_query(&self.root), 16 * 1024, deadline)?;
            git::disable_worktree_filters(&mut command, output.status, &output.stdout)?;
        }
        self.add_paths(command, failure, paths, deadline)
    }

    fn add_paths(
        &self,
        mut command: Command,
        failure: &str,
        paths: &mut BTreeSet<PathBuf>,
        deadline: Instant,
    ) -> Result<(), String> {
        command.arg("--");
        if !self.prefix.as_os_str().is_empty() {
            command.arg(&self.prefix);
        }
        let output = capture(command, PATH_OUTPUT_LIMIT, deadline, failure)?;
        for path in output
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
        {
            paths.insert(PathBuf::from(OsStr::from_bytes(path)));
        }
        Ok(())
    }
}

/// Each team checkout is scanned once, irrespective of how many peers it has.
#[derive(Default)]
pub struct TeamReport {
    pub pairs: Vec<(u64, Overlap)>,
    pub incomplete: bool,
}

pub fn observe_team(checkouts: &[Checkout]) -> TeamReport {
    let deadline = Instant::now() + REPORT_TIMEOUT;
    let mut report = TeamReport::default();
    let mut scanned = Vec::new();
    let mut remaining = MAX_REPORT_PATHS;
    for checkout in checkouts {
        let Ok(scope) = Scope::resolve(&checkout.dir, deadline) else {
            report.incomplete = true;
            continue;
        };
        let Ok(paths) = scope.changed_paths(checkout.base.as_deref(), deadline) else {
            report.incomplete = true;
            continue;
        };
        report.incomplete |= checkout.base.is_none();
        for (other, dir, repo, changed) in &scanned {
            if dir == &scope.root || repo != &scope.common_dir {
                report.incomplete = true;
                continue;
            }
            let mut shared: Vec<_> = paths
                .intersection(changed)
                .take(remaining + 1)
                .cloned()
                .collect();
            if shared.len() > remaining {
                report.incomplete = true;
                shared.truncate(remaining);
            }
            if !shared.is_empty() {
                remaining -= shared.len();
                report.pairs.push((
                    *other,
                    Overlap {
                        task: checkout.task,
                        paths: shared,
                    },
                ));
            }
        }
        scanned.push((checkout.task, scope.root, scope.common_dir, paths));
    }
    report
}

pub fn observe(primary: &Checkout, candidates: &[Checkout]) -> Result<Report, String> {
    let deadline = Instant::now() + REPORT_TIMEOUT;
    let scope = Scope::resolve(&primary.dir, deadline)?;
    let paths = scope.changed_paths(primary.base.as_deref(), deadline)?;
    let mut report = Report {
        partial: usize::from(primary.base.is_none()),
        ..Report::default()
    };
    if paths.is_empty() {
        return Ok(report);
    }

    let mut remaining_paths = MAX_REPORT_PATHS;
    let mut others = candidates
        .iter()
        .filter(|candidate| candidate.task != primary.task);
    for candidate in others.by_ref().take(MAX_CANDIDATES) {
        if Instant::now() >= deadline {
            report.skipped += 1;
            continue;
        }
        let Ok(other) = Scope::resolve(&candidate.dir, deadline) else {
            report.skipped += 1;
            continue;
        };
        if scope.root == other.root || scope.common_dir != other.common_dir {
            continue;
        }
        let Ok(changed) = other.changed_paths(candidate.base.as_deref(), deadline) else {
            report.skipped += 1;
            continue;
        };
        let common: Vec<_> = paths
            .intersection(&changed)
            .take(remaining_paths + 1)
            .cloned()
            .collect();
        if common.len() > remaining_paths {
            report.skipped += 1;
            continue;
        }
        report.partial += usize::from(candidate.base.is_none());
        if !common.is_empty() {
            remaining_paths -= common.len();
            report.matches.push(Overlap {
                task: candidate.task,
                paths: common,
            });
        }
    }
    report.skipped += others.count();
    Ok(report)
}

fn git_dir(dir: &Path, field: &str, deadline: Instant) -> Result<PathBuf, String> {
    let mut command = git::local_command(dir);
    command.args(["rev-parse", "--path-format=absolute", field]);
    let output = capture(
        command,
        16 * 1024,
        deadline,
        "A pasta precisa estar em uma worktree Git acessível.",
    )?;
    let path = Path::new(OsStr::from_bytes(
        output.strip_suffix(b"\n").unwrap_or(&output),
    ));
    if !path.is_absolute() {
        return Err("O Git retornou um caminho inesperado para a worktree.".into());
    }
    path.canonicalize()
        .map_err(|_| "O caminho retornado pelo Git está indisponível.".into())
}

fn capture(
    command: Command,
    limit: usize,
    deadline: Instant,
    failure: &str,
) -> Result<Vec<u8>, String> {
    let output = capture_output(command, limit, deadline)?;
    if !output.status.success() {
        return Err(failure.to_owned());
    }
    Ok(output.stdout)
}

fn capture_output(command: Command, limit: usize, deadline: Instant) -> Result<Output, String> {
    let timeout = deadline
        .saturating_duration_since(Instant::now())
        .min(COMMAND_TIMEOUT);
    if timeout.is_zero() {
        return Err("Tempo da consulta de sobreposição excedido.".into());
    }
    process::collect(command, limit, timeout).map_err(|error| match error.kind() {
        io::ErrorKind::TimedOut => "Tempo da consulta de sobreposição excedido.".into(),
        io::ErrorKind::FileTooLarge => {
            "A lista de alterações ultrapassou o limite da consulta.".into()
        }
        io::ErrorKind::NotFound => "Git ou pasta da tarefa indisponível.".into(),
        _ => format!("Falha na consulta ao Git ({error})."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            loop {
                let path = std::env::temp_dir().join(format!(
                    "clodagy-overlap-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("could not create test directory: {error}"),
                }
            }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = git::local_command(dir)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args([
                "-c",
                "user.name=Overlap Test",
                "-c",
                "user.email=overlap@example.test",
            ])
            .args(args)
            .stderr(std::process::Stdio::piped())
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
        String::from_utf8(output.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    }

    fn write(dir: &Path, path: impl AsRef<Path>, data: &str) {
        fs::write(dir.join(path), data).unwrap();
    }

    fn checkout(task: u64, dir: PathBuf, base: Option<&str>) -> Checkout {
        Checkout {
            task,
            dir,
            base: base.map(str::to_owned),
        }
    }

    #[test]
    fn compares_changed_names_in_scoped_distinct_worktrees_of_the_same_repo() {
        let temp = TempDir::new();
        let repo = temp.0.join("first");
        let linked = temp.0.join("second");
        let different = temp.0.join("different");
        let alias = temp.0.join("alias");
        let alias_linked = temp.0.join("linked-alias");
        let prefix = "scope[1]";
        let scoped = repo.join(prefix);
        let odd = Path::new(prefix).join(OsStr::from_bytes(b"name\n\xff.txt"));
        fs::create_dir_all(&scoped).unwrap();
        git(&repo, &["init", "-q"]);
        for file in [
            "committed.txt",
            "staged.txt",
            "reverted.txt",
            "unstaged.txt",
            "primary-only.txt",
        ] {
            write(&scoped, file, "old\n");
        }
        write(&repo, "outside.txt", "old\n");
        write(&repo, ".gitignore", "ignored.txt\n");
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "base"]);
        let base = git(&repo, &["rev-parse", "HEAD"]);
        git(
            &repo,
            &[
                "worktree",
                "add",
                "--detach",
                "--quiet",
                linked.to_str().unwrap(),
                &base,
            ],
        );
        git(
            &temp.0,
            &[
                "clone",
                "--quiet",
                "--no-hardlinks",
                repo.to_str().unwrap(),
                different.to_str().unwrap(),
            ],
        );
        symlink(&scoped, &alias).unwrap();
        symlink(linked.join(prefix), &alias_linked).unwrap();

        write(
            &repo,
            format!("{prefix}/committed.txt"),
            "committed by primary\n",
        );
        git(&repo, &["commit", "-qam", "primary commit"]);
        write(&scoped, "staged.txt", "staged by primary\n");
        write(&scoped, "reverted.txt", "staged then reversed\n");
        git(
            &repo,
            &[
                "add",
                &format!("{prefix}/staged.txt"),
                &format!("{prefix}/reverted.txt"),
            ],
        );
        write(&scoped, "reverted.txt", "old\n");
        write(&scoped, "unstaged.txt", "unstaged by primary\n");
        write(&scoped, "primary-only.txt", "only here\n");

        for dir in [&repo, &linked, &different] {
            write(dir, &odd, "new\n");
            write(dir, "outside.txt", "outside the scope\n");
            write(&dir.join(prefix), "ignored.txt", "ignored\n");
        }
        for file in [
            "committed.txt",
            "staged.txt",
            "reverted.txt",
            "unstaged.txt",
        ] {
            write(&linked.join(prefix), file, "candidate change\n");
        }

        let team = observe_team(&[
            checkout(1, scoped.clone(), Some(&base)),
            checkout(2, alias_linked.clone(), Some(&base)),
            checkout(3, temp.0.join("missing"), Some(&base)),
        ]);
        assert!(team.incomplete);
        assert_eq!(team.pairs.len(), 1);
        assert_eq!(team.pairs[0].0, 1);
        let report = observe(
            &checkout(1, scoped, Some(&base)),
            &[
                checkout(2, alias_linked, Some(&base)),
                checkout(3, alias, Some(&base)),
                checkout(4, different, Some(&base)),
                checkout(5, temp.0.join("missing"), Some(&base)),
                checkout(6, linked, Some("invalid")),
            ],
        )
        .unwrap();
        assert_eq!(team.pairs[0].1, report.matches[0]);
        let expected = [
            "committed.txt",
            "reverted.txt",
            "staged.txt",
            "unstaged.txt",
        ]
        .into_iter()
        .map(|name| Path::new(prefix).join(name))
        .chain([odd])
        .collect::<BTreeSet<_>>();
        assert_eq!(
            report,
            Report {
                matches: vec![Overlap {
                    task: 2,
                    paths: expected.into_iter().collect()
                }],
                skipped: 2,
                partial: 0,
            }
        );
    }

    #[test]
    fn legacy_records_report_local_changes_and_do_not_run_clean_filters() {
        let temp = TempDir::new();
        let repo = temp.0.join("first");
        let linked = temp.0.join("second");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        write(&repo, ".gitattributes", "*.txt filter=record\n");
        write(&repo, "both.txt", "old\n");
        write(&repo, "already-committed.txt", "old\n");
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "base"]);
        let base = git(&repo, &["rev-parse", "HEAD"]);
        git(
            &repo,
            &[
                "worktree",
                "add",
                "--detach",
                "--quiet",
                linked.to_str().unwrap(),
                &base,
            ],
        );
        write(&repo, "already-committed.txt", "committed locally\n");
        git(&repo, &["commit", "-qam", "local commit"]);
        write(&linked, "already-committed.txt", "candidate change\n");
        git(
            &repo,
            &["config", "filter.record.clean", "touch filter-was-run; cat"],
        );
        git(&repo, &["config", "filter.record.required", "true"]);
        for dir in [&repo, &linked] {
            write(dir, "both.txt", "new\n");
        }

        let report = observe(
            &checkout(1, repo.clone(), None),
            &[checkout(2, linked.clone(), None)],
        )
        .unwrap();
        assert_eq!(
            report,
            Report {
                matches: vec![Overlap {
                    task: 2,
                    paths: vec![PathBuf::from("both.txt")]
                }],
                skipped: 0,
                partial: 2,
            }
        );
        assert!(!repo.join("filter-was-run").exists());
        assert!(!linked.join("filter-was-run").exists());
    }
}
