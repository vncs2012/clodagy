use crate::{git, process};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::Read,
    os::unix::{ffi::OsStrExt, fs::DirBuilderExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    pub dir: PathBuf,
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_commit: Option<String>,
}

// A manual task's slug cannot contain a slash, so its branch cannot match
// either reserved namespace for team candidates.
pub(crate) const COMBINED_BRANCH_PREFIX: &str = "clodagy/integracao/";
pub(crate) const FLOW_CARD_BRANCH_PREFIX: &str = "clodagy/lote/";

impl Worktree {
    pub fn create(project: &Path, storage: &Path, name: &str) -> Result<Self, String> {
        Base::resolve(project)?.create(storage, name)
    }
}

/// The checkout must use the exact commit previewed by the user, even if
/// another task moves HEAD while the delegation dialog is open.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Base {
    root: PathBuf,
    prefix: PathBuf,
    commit: String,
}

impl Base {
    fn resolve(project: &Path) -> Result<Self, String> {
        Self::from_revision(project, "HEAD")
    }

    pub(crate) fn pinned(project: &Path, oid: &str) -> Result<Self, String> {
        if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("O commit salvo para a comparação é inválido.".into());
        }
        Self::from_revision(project, oid)
    }

    fn from_revision(project: &Path, revision: &str) -> Result<Self, String> {
        let project = project.canonicalize().map_err(|_| {
            format!(
                "A pasta {} está indisponível. Confira o caminho e tente novamente.",
                project.display()
            )
        })?;
        let mut locate = local_command(&project);
        locate.args(["rev-parse", "--show-toplevel"]);
        let (status, root) = git::capture(locate, 16 * 1024)?;
        if !status.success() {
            return Err("A pasta precisa estar em um repositório Git acessível.".into());
        }
        let root = PathBuf::from(OsStr::from_bytes(root.strip_suffix(b"\n").unwrap_or(&root)));
        let prefix = project
            .strip_prefix(&root)
            .map_err(|_| "A pasta do projeto está fora da raiz retornada pelo Git.")?;
        let mut resolve = local_command(&root);
        resolve.args([
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{revision}^{{commit}}"),
        ]);
        let (status, commit) = git::capture(resolve, 1024)?;
        if !status.success() {
            return Err(if revision == "HEAD" {
                "Faça o primeiro commit do projeto antes de criar uma worktree.".into()
            } else {
                "O commit base da comparação não está disponível neste repositório.".into()
            });
        }
        let commit = String::from_utf8(commit).map_err(|e| e.to_string())?;
        let commit = commit.trim();
        if !prefix.as_os_str().is_empty() {
            let mut object = OsString::from(format!("{commit}:"));
            object.push(prefix);
            let mut command = local_command(&root);
            command.args(["cat-file", "-t"]).arg(object);
            let (status, kind) = git::capture(command, 1024)?;
            if !status.success() || kind != b"tree\n" {
                return Err(
                    "A pasta do projeto precisa existir no commit atual para criar a worktree."
                        .into(),
                );
            }
        }

        Ok(Self {
            prefix: prefix.to_owned(),
            root,
            commit: commit.to_owned(),
        })
    }

    pub(crate) fn inspect(project: &Path) -> Result<(Self, bool), String> {
        let base = Self::resolve(project)?;
        let (filter_status, filters) =
            git::capture(git::worktree_filter_query(&base.root), 16 * 1024)?;
        let mut status = local_command(&base.root);
        git::disable_worktree_filters(&mut status, filter_status, &filters)?;
        status.args([
            "status",
            "--porcelain=v1",
            "--untracked-files=normal",
            // Inspect recorded submodule commits without running status in their checkouts.
            "--ignore-submodules=dirty",
            "-z",
        ]);
        let (status, changes) = git::capture(status, 4 * 1024 * 1024)?;
        if !status.success() {
            return Err("Não foi possível conferir as alterações locais.".into());
        }
        if Self::resolve(project)? != base {
            return Err("O commit mudou durante a consulta. Consulte a base novamente.".into());
        }
        Ok((base, !changes.is_empty()))
    }

    pub(crate) fn commit(&self) -> &str {
        &self.commit
    }

    pub(crate) fn create(&self, storage: &Path, name: &str) -> Result<Worktree, String> {
        self.create_using(storage, name, false, "clodagy/")
    }

    pub(crate) fn create_unfiltered(&self, storage: &Path, name: &str) -> Result<Worktree, String> {
        self.create_using(storage, name, true, "clodagy/")
    }

    pub(crate) fn create_combined(&self, storage: &Path) -> Result<Worktree, String> {
        self.create_using(storage, "integracao-equipe", true, COMBINED_BRANCH_PREFIX)
    }

    pub(crate) fn create_for_card(&self, storage: &Path) -> Result<Worktree, String> {
        self.create_using(storage, "cartao", true, FLOW_CARD_BRANCH_PREFIX)
    }

    fn create_using(
        &self,
        storage: &Path,
        name: &str,
        unfiltered: bool,
        branch_prefix: &str,
    ) -> Result<Worktree, String> {
        let parent = storage.join("worktrees");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&parent)
            .map_err(|e| format!("Não foi possível preparar a pasta de worktrees ({e})."))?;
        let mut random = [0; 8];
        File::open("/dev/urandom")
            .and_then(|mut file| file.read_exact(&mut random))
            .map_err(|e| e.to_string())?;
        let label = name
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join("-")
            .to_ascii_lowercase();
        let slug = if label.is_empty() {
            "tarefa"
        } else {
            &label[..label.len().min(32)]
        };
        let key = format!("{slug}-{:016x}", u64::from_ne_bytes(random));
        let branch = format!("{branch_prefix}{key}");
        let checkout = parent.join(key);
        let mut command = if unfiltered {
            local_command(&self.root)
        } else {
            git::command(&self.root)
        };
        command
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_LFS_SKIP_SMUDGE", "1")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "submodule.recurse=false",
            ])
            .args(["worktree", "add", "--quiet"]);
        if unfiltered {
            command.arg("--no-checkout");
        }
        command
            .args(["-b", &branch, "--"])
            .arg(&checkout)
            .arg(&self.commit)
            .stderr(Stdio::piped());
        let failure = |detail: &str| {
            format!(
                "Falha ao preparar a branch {branch} em {}. Se o Git criou a branch ou arquivos, foram preservados. {}",
                checkout.display(),
                detail.trim()
            )
        };
        let output = process::collect(command, 1024 * 1024, Duration::from_secs(180))
            .map_err(|error| failure(&error.to_string()))?;
        if !output.status.success() {
            return Err(failure(&String::from_utf8_lossy(&output.stderr)));
        }
        if unfiltered {
            materialize(&checkout, &self.commit).map_err(|error| failure(&error))?;
        }
        if !checkout.join(&self.prefix).is_dir() {
            return Err(failure("A subpasta do projeto não está disponível."));
        }
        Ok(Worktree {
            dir: checkout.join(&self.prefix),
            branch,
            base_commit: Some(self.commit.clone()),
        })
    }
}

fn materialize(checkout: &Path, commit: &str) -> Result<(), String> {
    // The linked checkout may load additional conditional config. Query it
    // after registration but before any files can run smudge or process filters.
    let mut query = local_command(checkout);
    query.args([
        "config",
        "--null",
        "--name-only",
        "--get-regexp",
        r"^filter\..*\.(clean|smudge|process|required)$",
    ]);
    let (status, filters) = git::capture(query, 16 * 1024)?;
    let mut command = local_command(checkout);
    git::disable_worktree_filters(&mut command, status, &filters)?;
    command
        .args(["read-tree", "-m", "-u", commit])
        .stderr(Stdio::piped());
    let output = process::collect(command, 1024 * 1024, Duration::from_secs(180))
        .map_err(|error| error.to_string())?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    Ok(())
}

fn local_command(dir: &Path) -> Command {
    let mut command = git::local_command(dir);
    command.env("GIT_NO_REPLACE_OBJECTS", "1");
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn run(dir: &Path, args: &[&str]) -> String {
        let output = git::command(dir)
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "user.name=Clodagy",
                "-c",
                "user.email=fixture@example.com",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {}", output.status);
        String::from_utf8(output.stdout).unwrap()
    }

    fn with_repo(test: impl FnOnce(&Path, &Path)) {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sandbox =
            std::env::temp_dir().join(format!("clodagy-worktree-{}-{unique}", std::process::id()));
        fs::create_dir(&sandbox).unwrap();
        struct Cleanup<'a>(&'a Path);
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(self.0);
            }
        }
        let _cleanup = Cleanup(&sandbox);
        let repo = sandbox.join("repo");
        let config = sandbox.join("config");
        fs::create_dir(&repo).unwrap();
        run(&repo, &["init", "-b", "principal"]);
        run(&repo, &["config", "core.hooksPath", "/dev/null"]);
        test(&repo, &config);
    }

    #[test]
    fn isolates_the_checkout_and_restores_the_task_directory() {
        with_repo(|repo, config| {
            assert!(
                Worktree::create(repo, config, "Revisar")
                    .err()
                    .unwrap()
                    .contains("primeiro commit")
            );
            let project = repo.join("subpasta do projeto");
            fs::create_dir(&project).unwrap();
            fs::write(project.join("app.txt"), "commit\n").unwrap();
            run(repo, &["add", "."]);
            run(repo, &["commit", "-m", "Base"]);
            fs::write(project.join("app.txt"), "principal\n").unwrap();
            fs::write(project.join("local.txt"), "").unwrap();
            let untracked_project = repo.join("não versionada");
            fs::create_dir(&untracked_project).unwrap();
            assert!(Worktree::create(&untracked_project, config, "Revisar").is_err());
            let first = Worktree::create(&project, config, "Revisar").unwrap();
            let second = Worktree::create(&project, config, "Revisar").unwrap();
            assert_ne!(first.branch, second.branch);
            assert_ne!(first.dir, second.dir);
            assert!(first.dir.ends_with("subpasta do projeto"));
            assert_eq!(
                run(&first.dir, &["branch", "--show-current"]).trim(),
                first.branch
            );
            assert_eq!(run(repo, &["branch", "--show-current"]).trim(), "principal");
            assert_eq!(
                fs::read_to_string(first.dir.join("app.txt")).unwrap(),
                "commit\n"
            );
            assert!(!first.dir.join("local.txt").exists());
            fs::write(first.dir.join("only-first.txt"), "").unwrap();
            assert_eq!(
                run(&first.dir, &["status", "--porcelain"]),
                "?? \"subpasta do projeto/only-first.txt\"\n"
            );
            assert!(run(&second.dir, &["status", "--porcelain"]).is_empty());
            assert_eq!(
                fs::read_to_string(project.join("app.txt")).unwrap(),
                "principal\n"
            );

            use crate::workspace::{AgentRun, Meta};
            let mut task = Meta::new(
                "Revisar".into(),
                AgentRun {
                    tool: "Codex CLI".into(),
                    agent: "codex".into(),
                },
            );
            let dir = first.dir.clone();
            task.worktree = Some(first);
            let restored: Meta =
                serde_json::from_value(serde_json::to_value(task).unwrap()).unwrap();
            assert_eq!(restored.directory(&project), dir);
        });
    }

    #[test]
    fn an_untracked_file_is_dirty_and_a_failed_checkout_leaves_the_original_intact() {
        with_repo(|repo, config| {
            fs::write(repo.join("arquivo"), "original").unwrap();
            run(repo, &["add", "."]);
            run(repo, &["commit", "-m", "Base"]);
            fs::write(repo.join("rascunho"), "local").unwrap();
            let (base, dirty) = Base::inspect(repo).unwrap();
            assert!(dirty);
            fs::write(config, "preservar").unwrap();
            assert!(base.create(config, "Subtarefa").is_err());
            assert_eq!(run(repo, &["branch", "--show-current"]).trim(), "principal");
            assert_eq!(fs::read_to_string(repo.join("rascunho")).unwrap(), "local");
            assert_eq!(fs::read_to_string(config).unwrap(), "preservar");
        });
    }

    #[test]
    fn team_worktree_does_not_run_configured_checkout_filters() {
        with_repo(|repo, config| {
            fs::write(repo.join(".gitattributes"), "arquivo filter=fixture\n").unwrap();
            fs::write(repo.join("arquivo"), "commit\n").unwrap();
            run(repo, &["add", "."]);
            run(repo, &["commit", "-m", "Base"]);
            // Leave a changed file so an ordinary status would invoke clean.
            fs::write(repo.join("arquivo"), "local\n").unwrap();
            run(repo, &["config", "filter.fixture.clean", "tee clean-ran"]);
            run(repo, &["config", "filter.fixture.smudge", "tee smudge-ran"]);
            run(repo, &["config", "filter.fixture.required", "true"]);
            let (base, dirty) = Base::inspect(repo).unwrap();
            assert!(dirty);
            assert!(!repo.join("clean-ran").exists());

            let tree = base.create_unfiltered(config, "Equipe").unwrap();
            assert_eq!(
                fs::read_to_string(tree.dir.join("arquivo")).unwrap(),
                "commit\n"
            );
            assert!(!tree.dir.join("smudge-ran").exists());
            assert!(!repo.join("smudge-ran").exists());
        });
    }

    #[test]
    fn two_delegates_edit_independently_from_a_dirty_parent_worktree_at_the_previewed_commit() {
        with_repo(|repo, config| {
            let project = repo.join("app");
            fs::create_dir(&project).unwrap();
            fs::write(project.join("arquivo"), "original").unwrap();
            run(repo, &["add", "."]);
            run(repo, &["commit", "-m", "Original"]);
            let parent = Worktree::create(&project, config, "Principal").unwrap();
            let dir = &parent.dir;
            fs::write(dir.join("arquivo"), "base do pai").unwrap();
            run(dir, &["commit", "-am", "Base do pai"]);
            assert!(!Base::inspect(dir).unwrap().1);

            fs::write(dir.join("arquivo"), "no índice").unwrap();
            run(dir, &["add", "arquivo"]);
            fs::write(dir.join("arquivo"), "sem commit").unwrap();
            fs::write(dir.join("local.txt"), "fora da base").unwrap();
            let (base, dirty) = Base::inspect(dir).unwrap();
            assert!(dirty);
            assert_ne!(parent.base_commit.as_deref(), Some(base.commit()));

            // A new commit in the parent after preview must not change the base.
            run(dir, &["commit", "-m", "Pai avançou"]);
            assert_ne!(run(dir, &["rev-parse", "HEAD"]).trim(), base.commit());
            let (one, two) = std::thread::scope(|scope| {
                let spawn = || scope.spawn(|| base.create(config, "Revisar").unwrap());
                let first = spawn();
                let second = spawn();
                (first.join().unwrap(), second.join().unwrap())
            });
            assert_ne!(one.branch, two.branch);
            assert_ne!(one.dir, two.dir);
            for child in [&one, &two] {
                assert_eq!(child.base_commit.as_deref(), Some(base.commit()));
                assert_eq!(
                    run(&child.dir, &["rev-parse", "HEAD"]).trim(),
                    base.commit()
                );
                assert!(child.dir.ends_with("app"));
                assert_eq!(
                    fs::read_to_string(child.dir.join("arquivo")).unwrap(),
                    "base do pai"
                );
                assert!(!child.dir.join("local.txt").exists());
            }
            fs::write(one.dir.join("arquivo"), "primeira").unwrap();
            fs::write(two.dir.join("arquivo"), "segunda").unwrap();
            for (folder, expected) in [
                (&one.dir, "primeira"),
                (&two.dir, "segunda"),
                (dir, "sem commit"),
                (&project, "original"),
            ] {
                assert_eq!(
                    fs::read_to_string(folder.join("arquivo")).unwrap(),
                    expected
                );
            }
            assert_eq!(
                fs::read_to_string(dir.join("local.txt")).unwrap(),
                "fora da base"
            );
            assert_eq!(
                run(dir, &["branch", "--show-current"]).trim(),
                parent.branch
            );
        });
    }
}
