//! A round owns the jobs and the immutable destination of each dependency set.
use super::{App, Folder, Launch, Run, State, Template, egui, isolation, protection::Protection};
use crate::{
    comparison::evidence::Stamp,
    team::{combine, correction},
    worktree::Worktree,
};
use std::{collections::HashMap, path::Path, sync::mpsc::Receiver};

#[derive(Default)]
pub(super) struct Coordination {
    pub(super) protection: Protection,
    pub(super) enabled: Vec<Option<bool>>,
    pub(super) git: bool,
    open: bool,
    reserved: HashMap<usize, u64>,
    saving: Option<Receiver<Result<(), String>>>,
    save_error: Option<String>,
    joins: HashMap<Vec<usize>, Job>,
}

pub(super) struct Joined {
    pub(super) folder: Folder,
    pub(super) tree: Worktree,
    pub(super) stamp: Stamp,
}

enum Job {
    Pending(Receiver<Result<Joined, String>>),
    Finished(Result<Joined, String>),
}

impl Coordination {
    pub(super) fn new(folder: &Folder, team: &Template, project: bool) -> Self {
        Self {
            enabled: vec![None; team.steps.len()],
            git: project
                && folder.path().ancestors().any(|dir| {
                    let git = dir.join(".git");
                    git.is_file() || git.join("HEAD").is_file()
                }),
            ..Default::default()
        }
    }

    pub(super) fn reserved(&self, i: usize) -> Option<u64> {
        self.reserved.get(&i).copied()
    }

    pub(super) fn checkpoint(&self, team: &Template, parallel: &isolation::Plan, i: usize) -> bool {
        self.enabled[i].unwrap_or_else(|| {
            parallel.owner(i) == Some(i) || (self.git && correction::is_developer(&team.steps[i]))
        })
    }

    pub(super) fn controls(
        &mut self,
        ui: &mut egui::Ui,
        team: &Template,
        parallel: &isolation::Plan,
        machines: &std::collections::BTreeMap<usize, crate::machine::Machine>,
    ) {
        let count = (0..team.steps.len())
            .filter(|&i| !machines.contains_key(&i) && self.checkpoint(team, parallel, i))
            .count();
        ui.toggle_value(&mut self.open, format!("Checkpoints · {count}"))
            .on_hover_text("Escolha as etapas que salvam os arquivos rastreados antes do envio.");
    }

    pub(super) fn settings(
        &mut self,
        ui: &mut egui::Ui,
        team: &Template,
        parallel: &isolation::Plan,
        machines: &std::collections::BTreeMap<usize, crate::machine::Machine>,
    ) {
        if !self.open {
            return;
        }
        crate::ui::style::settings_card(ui).show(ui, |ui| {
            ui.strong("Checkpoint antes de iniciar a etapa");
            ui.weak("Salva os arquivos rastreados na pasta da etapa, inclusive edições locais. Requer Git com commit. Se a cópia falhar, o agente não inicia.");
            ui.horizontal_wrapped(|ui| {
                for (i, step) in team.steps.iter().enumerate() {
                    if machines.contains_key(&i) {
                        ui.weak(format!("{}  {} · SSH, sem checkpoint local",i+1,step.role));
                        continue;
                    }
                    let mut on = self.checkpoint(team, parallel, i);
                    if ui.checkbox(&mut on, format!("{}  {}", i+1, step.role)).changed() {
                        self.enabled[i] = Some(on);
                    }
                }
            });
            if ui.small_button("Usar padrões").clicked() {
                self.enabled.fill(None);
            }
        });
    }
}

impl Launch {
    pub(super) fn joined(&self, i: usize) -> Option<&Joined> {
        match self.coordination.joins.get(self.parallel.join(i)?)? {
            Job::Finished(Ok(joined)) => Some(joined),
            _ => None,
        }
    }

    fn start_join(
        &self,
        ctx: &egui::Context,
        run: &Run,
        sources: &[usize],
        storage: &Path,
    ) -> Result<Job, String> {
        let inputs = sources
            .iter()
            .map(|&i| {
                let step = &run.steps[i];
                let tree = step
                    .checkout
                    .as_ref()
                    .ok_or("Worktree de origem ausente.")?;
                if step.state != State::Done
                    || !step.checkout_writer
                    || Some(tree) != self.step_tree(i)
                    || Folder::resolve(&tree.dir).as_ref().ok() != Some(self.step_folder(i)?)
                {
                    return Err("A origem da integração mudou. Confira as worktrees.".to_owned());
                }
                Ok((
                    tree.clone(),
                    step.candidate.clone().ok_or("Versão de origem ausente.")?,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let main = self.folder.clone();
        let storage = storage.to_owned();
        isolation::background(ctx, move || {
            if Folder::resolve(main.path()).as_ref().ok() != Some(&main) {
                return Err("A pasta principal mudou.".into());
            }
            let (tree, stamp) = combine::prepare(main.path(), &storage, &inputs)?;
            let folder =
                Folder::resolve(&tree.dir).map_err(|_| "A pasta conjunta está indisponível.")?;
            Ok(Joined {
                folder,
                tree,
                stamp,
            })
        })
        .map(Job::Pending)
    }

    pub(super) fn prepare_joins(
        &mut self,
        ctx: &egui::Context,
        run: &mut Run,
        storage: &Path,
    ) -> bool {
        let mut changed = false;
        for i in 0..run.steps.len() {
            let step = &run.steps[i];
            if !step.combined
                || step.checkout.is_some()
                || !matches!(step.state, State::Waiting | State::AwaitingApproval)
                || !step
                    .after
                    .iter()
                    .all(|&n| run.steps[n].state == State::Done)
            {
                continue;
            }
            let Some(sources) = self.parallel.join(i) else {
                continue;
            };
            if !self.coordination.joins.contains_key(sources) {
                let job = self
                    .start_join(ctx, run, sources, storage)
                    .unwrap_or_else(|error| Job::Finished(Err(error)));
                self.coordination.joins.insert(sources.to_vec(), job);
            }
            let job = self.coordination.joins.get_mut(sources).unwrap();
            if let Job::Pending(rx) = job {
                let Some(result) = isolation::receive(rx) else {
                    continue;
                };
                *job = Job::Finished(
                    result.unwrap_or_else(|()| Err("Integração interrompida.".into())),
                );
            }
            let step = &mut run.steps[i];
            match job {
                Job::Finished(Ok(joined)) => {
                    step.checkout = Some(joined.tree.clone());
                    step.checkout_identity =
                        Some(joined.folder.confirmation(run.parent, &joined.tree.branch));
                    step.candidate = Some(joined.stamp.clone());
                }
                Job::Finished(Err(reason)) => {
                    step.state = State::Blocked;
                    step.error = Some(format!("Integração bloqueada. {reason}"));
                }
                Job::Pending(_) => unreachable!(),
            }
            changed = true;
        }
        changed
    }
}

impl App {
    pub(super) fn checkpoint_ready(
        &mut self,
        ctx: &egui::Context,
        run: &mut Run,
        live: &mut Launch,
        i: usize,
    ) -> Result<bool, String> {
        let folder = live.step_folder(i)?.clone();
        let branch = live.step_tree(i).map(|tree| tree.branch.clone());
        // Persist the high-water mark once per round, before writing any files
        // keyed by task ID. A crash must not attach an orphan copy to a new task.
        let coordination = &mut live.coordination;
        if coordination.reserved.is_empty() {
            for (index, step) in run.steps.iter().enumerate() {
                if step.auto_checkpoint {
                    let task = live
                        .continuity
                        .dispatch_task(index)
                        .unwrap_or_else(|| self.state.id());
                    coordination.reserved.insert(index, task);
                }
            }
            let repaint = ctx.clone();
            coordination.saving =
                Some(self.submit_confirmed_workspace(move || repaint.request_repaint()));
        }
        if let Some(rx) = &coordination.saving {
            let Some(result) = isolation::receive(rx) else {
                return Ok(false);
            };
            coordination.saving = None;
            coordination.save_error = result
                .unwrap_or_else(|()| Err("Gravação interrompida.".into()))
                .err();
        }
        if let Some(error) = &coordination.save_error {
            return Err(format!(
                "Não foi possível reservar a tarefa para o checkpoint. {error}"
            ));
        }
        let task = coordination
            .reserved(i)
            .ok_or("O checkpoint requer uma tarefa reservada.")?;
        let protection = &mut coordination.protection;
        if !protection.prepare(ctx, i, &folder, branch.as_deref(), task, &run.steps[i].role)? {
            return Ok(false);
        }
        if run.steps[i].checkpoint.is_none() {
            run.steps[i].checkpoint = protection.record(i).cloned();
            self.dirty = true;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::Step;
    use std::fs;

    #[test]
    fn defaults_follow_the_project_and_role_and_allow_explicit_overrides() {
        let root = std::env::temp_dir().join(crate::chat::memory::new_key().unwrap());
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("sub")).unwrap();
        let folder = Folder::resolve(&root.join("sub")).unwrap();
        let team = Template {
            steps: ["Implementação", "QA"]
                .map(|role| Step {
                    role: role.into(),
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        };
        let parallel = isolation::Plan::default();
        let plain = Coordination::new(&folder, &team, true);
        assert!(!plain.checkpoint(&team, &parallel, 0));
        fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let mut project = Coordination::new(&folder, &team, true);
        assert!(project.checkpoint(&team, &parallel, 0));
        assert!(!project.checkpoint(&team, &parallel, 1));
        assert!(!Coordination::new(&folder, &team, false).checkpoint(&team, &parallel, 0));
        project.enabled = vec![Some(false), Some(true)];
        assert!(!project.checkpoint(&team, &parallel, 0));
        assert!(project.checkpoint(&team, &parallel, 1));
        fs::remove_dir_all(root).unwrap();
    }
}
