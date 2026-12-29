//! Bind a confirmed round (or a reviewed repeat) to the actual stage folders.
//! Archived records are evidence only. No disk checkout is recreated on restore.
use super::{App, Folder, Launch, Run, isolation};
use crate::{comparison::evidence::Stamp, worktree::Worktree};

#[derive(Clone, PartialEq)]
pub(super) struct Reuse {
    folder: Folder,
    tree: Worktree,
    writer: Option<usize>,
    combined: bool,
}

const MIXED: &str = "As etapas dependem de pastas diferentes. Integre as alterações manualmente e prepare uma nova rodada na versão escolhida.";

fn repeat_destination(
    old: &Run,
    indices: &[usize],
    repair: Option<usize>,
) -> Result<Option<Reuse>, String> {
    if !old.steps.iter().any(|s| s.checkout.is_some()) {
        return Ok(None);
    }
    // Never relaunch a join that previously had no single candidate. In
    // particular, an absent checkout at that join is not the main folder.
    let items = indices
        .iter()
        .map(|&i| old.steps.get(i).ok_or(MIXED))
        .collect::<Result<Vec<_>, _>>()?;
    if !items.is_empty() && items.iter().all(|s| s.checkout.is_none()) {
        // A main-folder retry is valid only when none of its dependencies
        // originates in a worktree. Ambiguous joins also have no checkout.
        let mut isolated = Vec::with_capacity(old.steps.len());
        for step in &old.steps {
            let inherited = step
                .after
                .iter()
                .any(|&i| isolated.get(i).copied().unwrap_or(true));
            isolated.push(step.checkout.is_some() || inherited);
        }
        if indices.iter().all(|&i| !isolated[i]) {
            return Ok(None);
        }
    }
    let tree = items
        .first()
        .and_then(|s| s.checkout.as_ref())
        .ok_or(MIXED)?;
    if items.iter().any(|s| s.checkout.as_ref() != Some(tree)) {
        return Err(MIXED.into());
    }
    let folder = Folder::resolve(&tree.dir)
        .map_err(|_| "A worktree da rodada está indisponível. Prepare uma nova execução.")?;
    let identity = folder.confirmation(old.parent, &tree.branch);
    if items
        .iter()
        .any(|s| s.checkout_identity.as_deref() != Some(&identity))
    {
        return Err(
            "A worktree original mudou. Verifique a pasta antes de preparar outra rodada.".into(),
        );
    }
    let writer = repair.or_else(|| items.iter().position(|s| s.checkout_writer));
    Ok(Some(Reuse {
        folder,
        tree: tree.clone(),
        combined: items.iter().all(|s| s.combined),
        writer,
    }))
}

impl Launch {
    pub(super) fn execution_notice(&self, ui: &mut eframe::egui::Ui) {
        if !self.machines.is_empty() {
            ui.weak("O Clodagy coordena a rodada neste computador. Cada agente trabalha na pasta escolhida para sua etapa.");
        } else if self.sequential() {
            ui.weak("Uma etapa por vez na mesma pasta. Cada conversa pode consumir cota.");
        } else if (0..self.team.steps.len()).any(|i| self.parallel.join(i).is_some()) {
            ui.weak(
                "Validação na worktree conjunta. A integração no destino exige sua confirmação.",
            );
        } else if (0..self.team.steps.len()).any(|i| self.parallel.owner(i).is_some()) {
            ui.weak("Integração manual das branches. Cada conversa pode consumir cota.");
        } else if self.room.is_some() {
            ui.weak("As etapas usam a mesma pasta. Cada conversa pode consumir cota.");
        } else {
            ui.colored_label(ui.visuals().warn_fg_color, "Todas as etapas usam a mesma pasta. Edições paralelas podem se sobrepor. Cada conversa pode consumir cota.");
        }
    }

    pub(super) fn step_folder(&self, i: usize) -> Result<&Folder, String> {
        if let Some(reuse) = &self.reuse {
            return Ok(&reuse.folder);
        }
        if self.parallel.join(i).is_some() {
            return self
                .joined(i)
                .map(|j| &j.folder)
                .ok_or_else(|| "Aguardando a worktree conjunta.".into());
        }
        self.parallel.folder(i, &self.folder)
    }

    pub(super) fn repeat_folder(&self) -> &Folder {
        self.reuse.as_ref().map_or(&self.folder, |r| &r.folder)
    }

    pub(super) fn step_tree(&self, i: usize) -> Option<&Worktree> {
        self.reuse
            .as_ref()
            .map(|r| &r.tree)
            .or_else(|| self.joined(i).map(|j| &j.tree))
            .or_else(|| self.parallel.tree(i))
    }

    pub(super) fn tree_owner(&self, i: usize) -> Option<usize> {
        if let Some(column) = &self.column
            && self.parallel.owner(i).is_some()
        {
            return column.writer;
        }
        self.reuse
            .as_ref()
            .map_or_else(|| self.parallel.owner(i), |r| r.writer)
    }

    pub(super) fn step_base_stamp(&self, i: usize) -> Option<&Stamp> {
        self.column
            .as_ref()
            .and_then(|c| c.retry_stamp.as_ref())
            .or_else(|| self.parallel.stamp(i))
    }

    pub(super) fn sequential(&self) -> bool {
        self.parallel.sequential()
    }

    pub(super) fn inherit_destination(
        &mut self,
        old: &Run,
        indices: &[usize],
        repair: Option<usize>,
    ) -> Result<(), String> {
        self.reuse = repeat_destination(old, indices, repair)?;
        for (i, &source) in indices.iter().enumerate() {
            if old.steps[source].auto_checkpoint
                || self.tree_owner(i) == Some(i)
                || (self.coordination.git && repair == Some(i))
            {
                self.coordination.enabled[i] = Some(true);
            }
        }
        if old.info.sequential {
            self.parallel = isolation::Plan::for_sequence();
        }
        Ok(())
    }

    pub(super) fn record_destinations(&self, run: &mut Run) -> Result<(), String> {
        self.parallel.ready()?;
        run.info.sequential = self.sequential();
        for (i, step) in run.steps.iter_mut().enumerate() {
            // A remote CLI never edits this desktop checkout.
            step.auto_checkpoint = self.column.as_ref().is_none_or(|c| c.writer == Some(i))
                && !self.machines.contains_key(&i)
                && self.coordination.checkpoint(&self.team, &self.parallel, i);
            step.combine_source = self.parallel.source(i);
            if self.parallel.join(i).is_some() {
                step.combined = true;
                step.requires_approval |= self.profiles[i].family == "claude";
                continue;
            }
            step.combined = self.reuse.as_ref().is_some_and(|r| r.combined);
            let folder = match self.step_folder(i) {
                Ok(folder) => folder,
                Err(reason) => {
                    step.state = super::State::Blocked;
                    step.error = Some(reason);
                    continue;
                }
            };
            if let Some(tree) = self.step_tree(i) {
                if Folder::resolve(&tree.dir).as_ref().ok() != Some(folder) {
                    return Err(
                        "Uma worktree preparada mudou. Confira as pastas antes de iniciar.".into(),
                    );
                }
                step.checkout = Some(tree.clone());
                step.checkout_identity = Some(folder.confirmation(run.parent, &tree.branch));
                step.checkout_writer = self.tree_owner(i) == Some(i);
            }
        }
        Ok(())
    }

    pub(super) fn claude_folders(&self) -> impl Iterator<Item = &Folder> {
        self.profiles
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                (p.family == "claude" && !self.machines.contains_key(i))
                    || self.consultations.needs_claude(*i)
            })
            .filter_map(|(i, _)| self.step_folder(i).ok())
    }

    pub(super) fn needs_folder_trust(&self, app: &App) -> bool {
        self.claude_folders()
            .any(|folder| !app.claude_trusted.contains(folder))
    }

    pub(super) fn explain_trust(&self, ui: &mut eframe::egui::Ui, app: &App) {
        let mut paths = std::collections::BTreeSet::new();
        for folder in self.claude_folders() {
            if folder != &self.folder && !app.claude_trusted.contains(folder) {
                paths.insert(folder.display());
            }
        }
        for path in paths {
            ui.add(eframe::egui::Label::new(path).wrap().selectable(true));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{Step, Template};

    fn sample() -> Run {
        let team = Template {
            name: "Equipe".into(),
            steps: [vec![], vec![0], vec![], vec![0, 2], vec![]]
                .into_iter()
                .enumerate()
                .map(|(i, after)| Step {
                    role: format!("Agente {i}"),
                    instruction: "Validar".into(),
                    agent: "codex".into(),
                    after,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut run = Run::new(60, &team, "Checar", false).unwrap();
        let folder = Folder::resolve(&std::env::temp_dir()).unwrap();
        for i in [0, 1, 2] {
            let branch = format!("clodagy/{}", i / 2);
            let item = &mut run.steps[i];
            item.checkout_identity = Some(folder.confirmation(run.parent, &branch));
            item.checkout_writer = i != 1;
            item.checkout = Some(Worktree {
                dir: folder.path().to_owned(),
                branch,
                base_commit: None,
            });
        }
        run
    }

    #[test]
    fn reuses_the_exact_branch_for_readers_and_corrections() {
        let run = sample();
        let reader = repeat_destination(&run, &[1], None).unwrap().unwrap();
        assert!(reader.writer.is_none());
        assert_eq!(reader.tree.branch, "clodagy/0");
        let correction = repeat_destination(&run, &[0, 1], Some(0)).unwrap().unwrap();
        assert_eq!(correction.writer, Some(0));
        assert!(repeat_destination(&run, &[4], None).unwrap().is_none());
    }

    #[test]
    fn a_join_or_a_replaced_worktree_cannot_fall_back_to_main() {
        let mut run = sample();
        for indices in [&[0, 2][..], &[0, 4], &[3], &[3, 4], &[6]] {
            assert!(repeat_destination(&run, indices, None).is_err());
        }
        run.steps[1].checkout_identity = None;
        assert!(repeat_destination(&run, &[0, 1], Some(0)).is_err());
        run.parent += 1;
        assert!(repeat_destination(&run, &[0], None).is_err());
    }
}
