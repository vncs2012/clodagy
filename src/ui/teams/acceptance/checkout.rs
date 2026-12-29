use super::*;
use crate::git;
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Clone, Hash, PartialEq, Eq)]
pub(super) struct Checkout {
    pub(super) folder: Folder,
    branch: Option<String>,
    flow_base: Option<String>,
}

impl Checkout {
    pub(super) fn main(folder: &Folder) -> Self {
        Self {
            folder: folder.clone(),
            branch: None,
            flow_base: None,
        }
    }

    pub(super) fn step(live: &Launch, index: usize) -> Result<Self, String> {
        Ok(Self {
            folder: live.step_folder(index)?.clone(),
            branch: live
                .step_tree(index)
                .map(|tree| tree.branch.clone())
                .or_else(|| {
                    live.coordination
                        .protection
                        .branch(index)
                        .map(str::to_owned)
                }),
            flow_base: None,
        })
    }

    pub(super) fn candidate(live: &Launch, index: usize) -> Result<Self, String> {
        let mut checkout = Self::step(live, index)?;
        if !live.column_before_commit(index)
            && let Some(tree) = live.step_tree(index)
            && tree
                .branch
                .starts_with(crate::worktree::FLOW_CARD_BRANCH_PREFIX)
        {
            checkout.flow_base = Some(
                tree.base_commit
                    .clone()
                    .ok_or("A worktree do cartão está sem o commit de partida.")?,
            );
        }
        Ok(checkout)
    }

    pub(super) fn check_folder(&self) -> Result<(), String> {
        if Folder::resolve(self.folder.path()).as_ref().ok() != Some(&self.folder) {
            return Err("A pasta candidata mudou. Confira a pasta antes de prosseguir.".into());
        }
        Ok(())
    }

    pub(super) fn check_identity(&self) -> Result<(), String> {
        self.check_folder()?;
        if let Some(branch) = &self.branch {
            let mut command = git::local_command(self.folder.path());
            command.args(["symbolic-ref", "--quiet", "HEAD"]);
            let (status, output) = git::capture(command, 4096)?;
            if branch.is_empty() && status.code() == Some(1) {
                return Ok(());
            }
            let expected = format!("refs/heads/{branch}\n");
            if !status.success() || output.as_slice() != expected.as_bytes() {
                return Err(
                    "A branch da worktree mudou. Confira a versão antes de prosseguir.".into(),
                );
            }
        }
        Ok(())
    }

    fn capture(&self) -> Snapshot {
        self.check_identity()?;
        let result = match &self.flow_base {
            Some(base) => Some(candidate::capture_flow_commit(self.folder.path(), base)?),
            None => candidate::capture(self.folder.path())?,
        };
        self.check_identity()?;
        Ok(result)
    }
}

enum State {
    Pending(Receiver<Snapshot>),
    Captured(Snapshot),
}

struct Job<W> {
    work: W,
    state: State,
}

pub(super) struct Queue<W>(HashMap<Checkout, Job<W>>);

impl<W> Default for Queue<W> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<W: PartialEq> Queue<W> {
    pub(super) fn pending(&self) -> bool {
        !self.0.is_empty()
    }

    pub(super) fn update(&mut self, ctx: &egui::Context, requests: HashMap<Checkout, W>) {
        let mut previous = std::mem::take(&mut self.0);
        for (checkout, work) in requests {
            let state = match previous.remove(&checkout) {
                Some(old) if old.work == work => match old.state {
                    State::Pending(rx) => match rx.try_recv() {
                        Ok(result) => State::Captured(result),
                        Err(TryRecvError::Empty) => State::Pending(rx),
                        Err(TryRecvError::Disconnected) => {
                            State::Captured(Err("Verificação da versão interrompida.".into()))
                        }
                    },
                    done => done,
                },
                _ => start(ctx, &checkout),
            };
            self.0.insert(checkout, Job { work, state });
        }
    }

    pub(super) fn result(&self, checkout: &Checkout) -> Option<&Snapshot> {
        match &self.0.get(checkout)?.state {
            State::Pending(_) => None,
            State::Captured(result) => Some(result),
        }
    }

    pub(super) fn discard(&mut self, checkout: &Checkout) {
        self.0.remove(checkout);
    }
}

fn start(ctx: &egui::Context, target: &Checkout) -> State {
    let (tx, rx) = mpsc::channel();
    let checkout = target.clone();
    let repaint = ctx.clone();
    match std::thread::Builder::new()
        .name("versao-equipe".into())
        .spawn(move || {
            let _ = tx.send(checkout.capture());
            repaint.request_repaint();
        }) {
        Ok(_) => State::Pending(rx),
        Err(e) => State::Captured(Err(format!("Não foi possível conferir a versão. {e}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn same_path_with_replacement_directory_invalidates_the_checkout() {
        let root = std::env::temp_dir().join(format!(
            "clodagy-team-checkout-{}",
            crate::chat::memory::new_key().unwrap()
        ));
        let dir = root.join("checkout");
        fs::create_dir_all(&dir).unwrap();
        let previous = Checkout::main(&Folder::resolve(&dir).unwrap());
        assert!(previous.check_identity().is_ok());

        fs::rename(&dir, root.join("before")).unwrap();
        fs::create_dir(&dir).unwrap();
        let current = Checkout::main(&Folder::resolve(&dir).unwrap());
        assert!(previous != current);
        assert!(previous.check_identity().is_err());
        assert!(current.check_identity().is_ok());
        fs::remove_dir_all(root).unwrap();
    }
}
