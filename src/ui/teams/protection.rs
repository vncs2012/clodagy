use super::Folder;
use crate::{
    checkpoint::{self, Record},
    comparison::evidence::Stamp,
    git,
    team::candidate,
};
use eframe::egui;
use std::{
    collections::HashMap,
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
};

const CHANGED: &str = "O checkout mudou durante o checkpoint automático. Confira a pasta antes de iniciar outra rodada.";

#[derive(Default)]
pub(super) struct Protection {
    jobs: HashMap<usize, Job>,
}

impl Protection {
    pub(super) fn prepare(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        folder: &Folder,
        branch: Option<&str>,
        task: u64,
        role: &str,
    ) -> Result<bool, String> {
        let job = self.jobs.entry(index).or_insert_with(|| {
            Job::start(
                ctx,
                Request {
                    folder: folder.clone(),
                    branch: branch.map(str::to_owned),
                    task,
                    label: format!("Automático · Antes de {role}"),
                },
            )
        });
        if &job.request.folder != folder
            || job.request.branch.as_deref() != branch
            || job.request.task != task
        {
            return Err(CHANGED.into());
        }
        job.poll()
    }

    fn prepared(&self, index: usize) -> Option<&Prepared> {
        match &self.jobs.get(&index)?.state {
            State::Finished(Ok(prepared)) => Some(prepared),
            _ => None,
        }
    }

    pub(super) fn expected(&self, index: usize) -> Option<&Stamp> {
        Some(&self.prepared(index)?.stamp)
    }

    pub(super) fn record(&self, index: usize) -> Option<&Record> {
        Some(&self.prepared(index)?.record)
    }

    /// An empty branch denotes a detached HEAD.
    pub(super) fn branch(&self, index: usize) -> Option<&str> {
        Some(&self.prepared(index)?.branch)
    }
}

#[derive(Clone)]
struct Request {
    folder: Folder,
    branch: Option<String>,
    task: u64,
    label: String,
}

#[derive(PartialEq, Eq)]
struct Identity {
    root: Folder,
    branch: String,
}

impl Request {
    fn identity(&self) -> Result<Identity, String> {
        let path = self.folder.path();
        if Folder::resolve(path).as_ref().ok() != Some(&self.folder) {
            return Err("A pasta da etapa mudou.".into());
        }
        let root = checkpoint::checkout_root(path)
            .map_err(|error| format!("O checkout Git da etapa está indisponível. {error}"))?;
        let root = Folder::resolve(&root)
            .map_err(|error| format!("A raiz Git da etapa está indisponível ({error})."))?;
        let branch = read_branch(root.path())?;
        if self
            .branch
            .as_ref()
            .is_some_and(|expected| expected != &branch)
        {
            return Err("A branch Git da etapa mudou.".into());
        }
        Ok(Identity { root, branch })
    }

    fn stamp(&self) -> Result<Stamp, String> {
        candidate::capture(self.folder.path())?
            .ok_or_else(|| "A pasta da etapa precisa de um checkout Git.".into())
    }

    fn save(
        &self,
        create: impl FnOnce(&Path, u64, &str) -> Result<Record, String>,
    ) -> Result<Prepared, String> {
        let identity = self.identity()?;
        let stamp = self.stamp()?;
        if self.identity()? != identity {
            return Err(CHANGED.into());
        }
        let record = create(self.folder.path(), self.task, &self.label)?;
        if self.stamp()? != stamp || self.identity()? != identity {
            return Err(CHANGED.into());
        }
        Ok(Prepared {
            record,
            stamp,
            branch: identity.branch,
        })
    }
}

fn read_branch(dir: &Path) -> Result<String, String> {
    let mut command = git::local_command(dir);
    command.args(["symbolic-ref", "--quiet", "HEAD"]);
    let (status, output) = git::capture(command, 8192)?;
    if status.code() == Some(1) && output.is_empty() {
        return Ok(String::new());
    }
    if status.success()
        && let Some(branch) = output
            .strip_prefix(b"refs/heads/")
            .and_then(|branch| branch.strip_suffix(b"\n"))
            .filter(|branch| !branch.is_empty())
        && let Ok(branch) = std::str::from_utf8(branch)
    {
        return Ok(branch.to_owned());
    }
    Err("Não foi possível confirmar a branch Git da etapa.".into())
}

struct Prepared {
    record: Record,
    stamp: Stamp,
    branch: String,
}

enum State {
    Pending(Receiver<Result<Prepared, String>>),
    Finished(Result<Prepared, String>),
}

struct Job {
    request: Request,
    state: State,
}

impl Job {
    fn start(ctx: &egui::Context, request: Request) -> Self {
        let worker = request.clone();
        let repaint = ctx.clone();
        let (tx, rx) = mpsc::channel();
        let state = match std::thread::Builder::new()
            .name("checkpoint-equipe".into())
            .spawn(move || {
                let result = worker
                    .save(checkpoint::create)
                    .map_err(|error| format!("Falha no checkpoint automático. {error}"));
                let _ = tx.send(result);
                repaint.request_repaint();
            }) {
            Ok(_) => State::Pending(rx),
            Err(error) => State::Finished(Err(format!(
                "Não foi possível iniciar o checkpoint automático ({error})."
            ))),
        };
        Self { request, state }
    }

    fn poll(&mut self) -> Result<bool, String> {
        if let State::Pending(rx) = &self.state {
            self.state = State::Finished(match rx.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => {
                    Err("O checkpoint automático foi interrompido.".into())
                }
            });
        }
        match &self.state {
            State::Finished(result) => result.as_ref().map(|_| true).map_err(Clone::clone),
            State::Pending(_) => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        time::{Duration, Instant},
    };

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "clodagy-team-protection-{}",
                crate::chat::memory::new_key().unwrap()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn repository(&self) -> PathBuf {
            let path = self.0.join("repo");
            fs::create_dir(&path).unwrap();
            git(&path, &["init", "-b", "base"]);
            fs::write(path.join("source"), "original\n").unwrap();
            git(&path, &["add", "source"]);
            git(&path, &["commit", "-m", "Base"]);
            path
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn git(dir: &Path, args: &[&str]) {
        let output = git::local_command(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "user.name=Teste",
                "-c",
                "user.email=fixture@example.com",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?} falhou em {dir:?}");
    }

    fn prepare(
        protection: &mut Protection,
        folder: &Folder,
        branch: Option<&str>,
        task: u64,
    ) -> Result<(), String> {
        let ctx = egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(20);
        while !protection.prepare(&ctx, 0, folder, branch, task, "Implementação")? {
            assert!(Instant::now() < deadline, "Checkpoint não terminou");
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    #[test]
    fn saves_once_for_the_reserved_task_in_the_selected_worktree_and_restores_dirty_bytes() {
        let temp = Temp::new();
        let repo = temp.repository();
        let tree = temp.0.join("isolada");
        git(
            &repo,
            &["worktree", "add", "-b", "equipe", tree.to_str().unwrap()],
        );
        fs::write(tree.join("source"), "edição antes da equipe\n").unwrap();
        let folder = Folder::resolve(&tree).unwrap();
        let expected = candidate::capture(&tree).unwrap().unwrap();
        let mut protection = Protection::default();
        prepare(&mut protection, &folder, Some("equipe"), 42).unwrap();
        prepare(&mut protection, &folder, Some("equipe"), 42).unwrap();

        let receipt = protection.record(0).unwrap();
        assert_eq!(receipt.label, "Automático · Antes de Implementação");
        assert_eq!(protection.expected(0), Some(&expected));
        assert_eq!(protection.branch(0), Some("equipe"));
        assert_eq!(
            checkpoint::list(&tree, 42).unwrap().as_slice(),
            std::slice::from_ref(receipt)
        );
        assert!(checkpoint::list(&tree, 41).unwrap().is_empty());
        assert!(checkpoint::list(&repo, 42).unwrap().is_empty());
        assert_eq!(
            fs::read_to_string(tree.join("source")).unwrap(),
            "edição antes da equipe\n"
        );

        fs::write(tree.join("source"), "alteração da equipe\n").unwrap();
        fs::write(tree.join("novo"), "arquivo novo\n").unwrap();
        let preview = checkpoint::preview(&tree, 42, &receipt.id).unwrap();
        assert_eq!(preview.files, ["source"]);
        assert!(preview.diff.contains("+edição antes da equipe"));
        assert!(preview.diff.contains("-alteração da equipe"));
        checkpoint::restore(&tree, 42, &preview).unwrap();
        assert_eq!(
            fs::read_to_string(tree.join("source")).unwrap(),
            "edição antes da equipe\n"
        );
        assert_eq!(
            fs::read_to_string(tree.join("novo")).unwrap(),
            "arquivo novo\n"
        );
        assert_eq!(
            fs::read_to_string(repo.join("source")).unwrap(),
            "original\n"
        );
    }

    #[test]
    fn blocks_missing_checkout_wrong_branch_and_storage_failure() {
        let temp = Temp::new();
        let no_git = Folder::resolve(&temp.0).unwrap();
        let mut protection = Protection::default();
        let error = prepare(&mut protection, &no_git, None, 42).unwrap_err();
        assert!(error.contains("checkout Git"));
        assert!(protection.expected(0).is_none());

        let repo = temp.repository();
        let folder = Folder::resolve(&repo).unwrap();
        let mut protection = Protection::default();
        let error = prepare(&mut protection, &folder, Some("outra"), 42).unwrap_err();
        assert!(error.contains("branch"));
        assert!(checkpoint::list(&repo, 42).unwrap().is_empty());

        let storage = repo.join(".git/clodagy-checkpoints");
        fs::write(&storage, "bloqueio").unwrap();
        let mut protection = Protection::default();
        let error = prepare(&mut protection, &folder, None, 42).unwrap_err();
        assert!(error.contains("checkpoint automático"));
        assert!(protection.record(0).is_none());
        fs::remove_file(storage).unwrap();
        assert_eq!(prepare(&mut protection, &folder, None, 42), Err(error));
        assert!(checkpoint::list(&repo, 42).unwrap().is_empty());
    }

    #[test]
    fn blocks_a_change_after_creating_the_checkpoint() {
        let temp = Temp::new();
        let repo = temp.repository();
        let request = Request {
            folder: Folder::resolve(&repo).unwrap(),
            branch: None,
            task: 42,
            label: "Automático · Antes de Implementação".into(),
        };
        let result = request.save(|dir, task, label| {
            let checkpoint = checkpoint::create(dir, task, label)?;
            fs::write(dir.join("source"), "mudança durante o checkpoint").unwrap();
            Ok(checkpoint)
        });
        assert!(matches!(result, Err(error) if error == CHANGED));
    }

    #[test]
    fn detects_same_commit_branch_changes_and_preserves_detached_head() {
        let temp = Temp::new();
        let repo = temp.repository();
        let folder = Folder::resolve(&repo).unwrap();
        let request = Request {
            folder: folder.clone(),
            branch: None,
            task: 42,
            label: "Automático · Antes de Implementação".into(),
        };
        let result = request.save(|dir, task, label| {
            let checkpoint = checkpoint::create(dir, task, label)?;
            git(dir, &["switch", "--detach", "HEAD"]);
            Ok(checkpoint)
        });
        assert!(matches!(result, Err(error) if error == CHANGED));

        let mut protection = Protection::default();
        prepare(&mut protection, &folder, None, 43).unwrap();
        assert_eq!(protection.branch(0), Some(""));
    }
}
