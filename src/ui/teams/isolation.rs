use super::{Folder, Template};
use crate::{
    comparison::evidence::Stamp,
    team::candidate,
    ui::style,
    worktree::{Base, Worktree},
};
use eframe::egui;
use std::{
    collections::BTreeSet,
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

const INTEGRATION: &str = "Esta etapa precisa de integração manual entre worktrees.";
const SELECT_ROOT: &str = "Marque pelo menos uma etapa para trabalhar em pasta própria.";
const PREPARE: &str = "Prepare as pastas antes de iniciar a equipe.";
const MAIN_CHANGED: &str = "A identidade da pasta principal mudou. Reabra a revisão.";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Shared,
    Sequential,
    Worktrees,
}

struct Preview {
    base: Base,
    dirty: bool,
}

/// The room's Git base shown in the batch preview and rechecked per card.
#[derive(Clone)]
pub(super) struct FullFlowBase {
    folder: Folder,
    base: Base,
    dirty: bool,
}

impl FullFlowBase {
    pub(super) fn inspect(folder: &Folder) -> Result<Self, String> {
        let Preview { base, dirty } = inspect(folder)?;
        Ok(Self {
            folder: folder.clone(),
            base,
            dirty,
        })
    }

    pub(super) fn commit(&self) -> &str {
        self.base.commit()
    }

    pub(super) fn dirty(&self) -> bool {
        self.dirty
    }

    /// Runs in the batch's preparation worker. Every step in the card uses
    /// this checkout, even when the team graph has more than one entry point.
    pub(super) fn create(
        &self,
        folder: &Folder,
        storage: &Path,
        team: &Template,
    ) -> Result<Plan, String> {
        if &self.folder != folder {
            return Err(MAIN_CHANGED.into());
        }
        if inspect(folder)?.base != self.base {
            return Err(
                "O commit de partida ou o repositório mudou. Revise o lote novamente.".into(),
            );
        }
        team.validate()?;
        let attempt =
            prepare_checkout_with(&self.base, folder, || self.base.create_for_card(storage));
        match &attempt {
            Attempt::Failed(error) => return Err(error.clone()),
            Attempt::Created(tree, Err(error)) => {
                return Err(format!(
                    "{} Pasta preservada: {}.",
                    error,
                    tree.dir.display()
                ));
            }
            Attempt::Created(_, Ok(_)) => {}
        }
        Ok(Plan {
            mode: Mode::Worktrees,
            roots: BTreeSet::from([0]),
            routes: vec![vec![0]; team.steps.len()],
            preparation: Preparation::Complete(Ok(vec![(0, attempt)])),
            ..Plan::default()
        })
    }
}

type Job<T> = Receiver<T>;

#[derive(Default)]
enum Inspection {
    #[default]
    Idle,
    Checking(Job<Result<Preview, String>>),
    Checked(Result<Preview, String>),
}

struct Checkout {
    folder: Folder,
    stamp: Stamp,
}

enum Attempt {
    Failed(String),
    Created(Worktree, Result<Checkout, String>),
}

type Attempts = Vec<(usize, Attempt)>;

#[derive(Default)]
enum Preparation {
    #[default]
    Idle,
    Creating(Job<Result<Attempts, String>>),
    Complete(Result<Attempts, String>),
}

#[derive(Default)]
pub(super) struct Plan {
    mode: Mode,
    integrate: bool,
    open: bool,
    roots: BTreeSet<usize>,
    routes: Vec<Vec<usize>>,
    inspection: Inspection,
    preparation: Preparation,
}

impl Plan {
    pub(super) fn uses_existing_folder(&self) -> bool {
        self.mode != Mode::Worktrees && matches!(self.preparation, Preparation::Idle)
    }

    pub(super) fn for_sequence() -> Self {
        Self {
            mode: Mode::Sequential,
            ..Self::default()
        }
    }

    pub(super) fn sequential(&self) -> bool {
        self.mode == Mode::Sequential
    }

    pub(super) fn owner(&self, i: usize) -> Option<usize> {
        match self.route(i) {
            [owner] => Some(*owner),
            _ => None,
        }
    }

    pub(super) fn tree(&self, i: usize) -> Option<&Worktree> {
        match self.attempt(self.owner(i)?)? {
            Attempt::Created(tree, _) => Some(tree),
            Attempt::Failed(_) => None,
        }
    }

    pub(super) fn stamp(&self, i: usize) -> Option<&Stamp> {
        self.checkout(self.owner(i)?)
            .map(|checkout| &checkout.stamp)
    }

    pub(super) fn folder<'a>(&'a self, i: usize, main: &'a Folder) -> Result<&'a Folder, String> {
        match self.route(i) {
            [] => Ok(main),
            [owner] => self
                .checkout(*owner)
                .map(|checkout| &checkout.folder)
                .ok_or_else(|| PREPARE.into()),
            _ => Err(INTEGRATION.into()),
        }
    }

    pub(super) fn ready(&self) -> Result<(), String> {
        if self.mode != Mode::Worktrees {
            return Ok(());
        }
        if self.roots.is_empty() {
            return Err(SELECT_ROOT.into());
        }
        match &self.preparation {
            Preparation::Complete(Ok(attempts))
                if attempts.len() == self.roots.len()
                    && attempts.iter().all(|(_, attempt)| {
                        matches!(attempt, Attempt::Created(_, Ok(_)))
                    }) =>
            {
                Ok(())
            }
            Preparation::Complete(_) => {
                Err("O preparo terminou com falhas. Confira as pastas preservadas ou escolha outro modo.".into())
            }
            _ => Err(PREPARE.into()),
        }
    }

    pub(super) fn creating(&self) -> bool {
        matches!(&self.preparation, Preparation::Creating(_))
    }

    pub(super) fn toggle(&mut self, ui: &mut egui::Ui) {
        let label = match self.mode {
            Mode::Shared => "Paralelismo",
            Mode::Sequential => "Paralelismo · Em sequência",
            Mode::Worktrees => "Paralelismo · Worktrees",
        };
        let enabled = !self.creating();
        ui.add_enabled_ui(enabled, |ui| ui.toggle_value(&mut self.open, label));
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        team: &Template,
        folder: &Folder,
        storage: &Path,
    ) {
        self.poll();
        if !self.open {
            return;
        }
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let editable = !self.creating();
            ui.add_enabled_ui(editable, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.mode, Mode::Shared, "Pasta compartilhada");
                    ui.selectable_value(&mut self.mode, Mode::Sequential, "Em sequência");
                    ui.selectable_value(&mut self.mode, Mode::Worktrees, "Worktrees");
                });
            });
            match self.mode {
                Mode::Shared => {
                    ui.weak("Etapas paralelas podem editar os mesmos arquivos.");
                    monospace(ui, folder.display());
                }
                Mode::Sequential => {
                    ui.weak("Uma etapa por vez, na pasta principal.");
                    monospace(ui, folder.display());
                }
                Mode::Worktrees => self.show_worktrees(ui, team, folder, storage),
            }
            if let Preparation::Complete(Ok(attempts)) = &self.preparation
                && self.mode != Mode::Worktrees
                && !attempts.is_empty()
            {
                ui.weak("O preparo anterior ainda está no disco.");
                for (i, attempt) in attempts {
                    ui.strong(&team.steps[*i].role);
                    show_attempt(ui, attempt);
                }
            }
        });
    }

    pub(super) fn join(&self, i: usize) -> Option<&[usize]> {
        let sources = self.route(i);
        (self.integrate && sources.len() > 1).then_some(sources)
    }

    pub(super) fn source(&self, i: usize) -> bool {
        self.routes
            .iter()
            .enumerate()
            .any(|(j, _)| self.join(j).is_some_and(|sources| sources.contains(&i)))
    }

    fn route(&self, i: usize) -> &[usize] {
        if self.mode == Mode::Worktrees {
            return self.routes.get(i).map_or(&[], Vec::as_slice);
        }
        &[]
    }

    fn attempt(&self, owner: usize) -> Option<&Attempt> {
        let Preparation::Complete(Ok(attempts)) = &self.preparation else {
            return None;
        };
        attempts
            .iter()
            .find_map(|(i, result)| (*i == owner).then_some(result))
    }

    fn checkout(&self, owner: usize) -> Option<&Checkout> {
        match self.attempt(owner)? {
            Attempt::Created(_, Ok(checkout)) => Some(checkout),
            _ => None,
        }
    }

    pub(super) fn poll(&mut self) {
        if let Inspection::Checking(rx) = &self.inspection
            && let Some(result) = receive(rx)
        {
            self.inspection = Inspection::Checked(
                result.unwrap_or_else(|_| Err("A consulta ao Git foi interrompida.".into())),
            );
        }
        if let Preparation::Creating(rx) = &self.preparation
            && let Some(result) = receive(rx)
        {
            self.preparation = match result {
                Ok(Ok(attempts)) => Preparation::Complete(Ok(attempts)),
                Ok(Err(error)) => {
                    self.inspection = Inspection::Checked(Err(error));
                    Preparation::Idle
                }
                Err(()) => Preparation::Complete(Err(
                    "Preparo interrompido. Confira as worktrees locais e branches clodagy/ antes de tentar novamente.".into(),
                )),
            };
        }
    }

    fn start_inspection(&mut self, ctx: &egui::Context, folder: &Folder) {
        let folder = folder.clone();
        self.inspection = match background(ctx, move || inspect(&folder)) {
            Ok(rx) => Inspection::Checking(rx),
            Err(error) => Inspection::Checked(Err(error)),
        };
    }

    fn show_worktrees(
        &mut self,
        ui: &mut egui::Ui,
        team: &Template,
        folder: &Folder,
        storage: &Path,
    ) {
        if matches!(self.inspection, Inspection::Idle) {
            self.start_inspection(ui.ctx(), folder);
        }
        let editable = matches!(&self.preparation, Preparation::Idle);
        ui.weak("Marque as etapas que escrevem em uma worktree própria. Revisão e testes seguem a pasta da dependência.");
        ui.weak("Cada worktree parte do commit de HEAD. Alterações sem commit e arquivos novos ou ignorados ficam de fora. As branches e pastas ficam no disco, sem merge nem limpeza automática.");
        ui.label("Pasta principal");
        monospace(ui, folder.display());
        ui.label("Destino das worktrees");
        monospace(ui, storage.join("worktrees").display().to_string());

        self.show_routes(ui, team, editable);
        if self.routes.iter().any(|sources| sources.len() > 1) {
            ui.checkbox(&mut self.integrate, "Integrar dependências").on_hover_text("Preparar uma worktree conjunta para os testes e a revisão sem alterar a branch principal.");
            if self.integrate {
                ui.weak("Cada combinação usa uma nova pasta. Inclui commits e alterações rastreadas. Adicione ao Git os arquivos novos. Conflitos interrompem a etapa. A integração no destino exige sua confirmação.");
            }
        }
        if self.roots.is_empty() {
            ui.weak(SELECT_ROOT);
        }

        match &self.inspection {
            Inspection::Idle => {}
            Inspection::Checking(_) => busy(ui, "Consultando HEAD…"),
            Inspection::Checked(Err(error)) => {
                warning(ui, error);
                if ui
                    .add(style::secondary("Consultar HEAD novamente"))
                    .clicked()
                {
                    self.start_inspection(ui.ctx(), folder);
                }
            }
            Inspection::Checked(Ok(preview)) => {
                ui.label("Commit base");
                monospace(ui, preview.base.commit());
                if preview.dirty {
                    warning(
                        ui,
                        "A pasta principal tem alterações locais. As worktrees usam apenas o commit acima.",
                    );
                }
                let mut prepare = false;
                if editable {
                    ui.horizontal_wrapped(|ui| {
                        prepare =
                            style::primary(ui, "Preparar pastas", !self.roots.is_empty()).clicked();
                        if ui
                            .add(style::secondary("Consultar HEAD novamente"))
                            .clicked()
                        {
                            self.start_inspection(ui.ctx(), folder);
                        }
                    });
                }
                if prepare {
                    self.start_preparation(ui.ctx(), folder, storage, team);
                }
            }
        }
        match &self.preparation {
            Preparation::Idle => {}
            Preparation::Creating(_) => busy(ui, "Preparando branches e pastas…"),
            Preparation::Complete(Err(error)) => warning(ui, error),
            Preparation::Complete(Ok(_)) => {
                if self.ready().is_ok() {
                    ui.strong("Pastas prontas para iniciar.");
                } else {
                    warning(
                        ui,
                        "Preparo incompleto. As branches e pastas já criadas foram preservadas.",
                    );
                }
            }
        }
    }

    fn show_routes(&mut self, ui: &mut egui::Ui, team: &Template, editable: bool) {
        self.routes = routes(team, &self.roots).expect("valid worktree roots");
        for (i, step) in team.steps.iter().enumerate() {
            ui.push_id(("team-worktree", i), |ui| {
                let mut selected = self.roots.contains(&i);
                let mut proposed = self.roots.clone();
                if selected {
                    proposed.remove(&i);
                } else {
                    proposed.insert(i);
                }
                let alternative = editable.then(|| routes(team, &proposed)).flatten();
                let checkbox = ui.add_enabled(
                    alternative.is_some(),
                    egui::Checkbox::new(&mut selected, format!("{}  {}", i + 1, step.role)),
                );
                if editable && alternative.is_none() {
                    checkbox.on_disabled_hover_text(
                        "Uma etapa e suas dependentes não podem abrir worktrees separadas.",
                    );
                } else if checkbox.changed() {
                    self.roots = proposed;
                    self.routes = alternative.expect("enabled root selection");
                }
                match self.routes[i].as_slice() {
                    [] => {
                        ui.weak("Pasta principal");
                    }
                    [owner] => {
                        if *owner != i {
                            ui.weak(format!("Usa a worktree de {}", team.steps[*owner].role));
                        } else if self.attempt(i).is_none() {
                            ui.weak("Worktree própria");
                        }
                        if let Some(attempt) = self.attempt(*owner) {
                            if *owner == i {
                                show_attempt(ui, attempt);
                            } else if let Attempt::Created(tree, _) = attempt {
                                monospace(ui, tree.dir.display().to_string());
                            }
                        }
                    }
                    owners => {
                        let names = owners
                            .iter()
                            .map(|&owner| team.steps[owner].role.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        if self.integrate {
                            ui.weak(format!("Worktree conjunta de {names}"));
                        } else {
                            warning(ui, format!("{INTEGRATION} Candidatos de {names}."));
                        }
                    }
                }
            });
        }
    }

    fn start_preparation(
        &mut self,
        ctx: &egui::Context,
        folder: &Folder,
        storage: &Path,
        team: &Template,
    ) {
        let Inspection::Checked(Ok(preview)) = &self.inspection else {
            return;
        };
        let expected = preview.base.clone();
        let roots: Vec<_> = self
            .roots
            .iter()
            .map(|&i| (i, team.steps[i].role.clone()))
            .collect();
        let folder = folder.clone();
        let storage = storage.to_owned();
        self.preparation = match background(ctx, move || {
            let current = inspect(&folder)?;
            if current.base != expected {
                return Err(
                    "O commit de HEAD ou o repositório mudou. Consulte a base novamente.".into(),
                );
            }
            Ok(roots
                .into_iter()
                .map(|(i, name)| (i, prepare_checkout(&expected, &folder, &storage, &name)))
                .collect())
        }) {
            Ok(rx) => Preparation::Creating(rx),
            Err(error) => {
                self.inspection = Inspection::Checked(Err(error));
                Preparation::Idle
            }
        };
    }
}

fn routes(team: &Template, roots: &BTreeSet<usize>) -> Option<Vec<Vec<usize>>> {
    let mut routes: Vec<Vec<usize>> = Vec::with_capacity(team.steps.len());
    for (i, step) in team.steps.iter().enumerate() {
        let mut inherited = BTreeSet::new();
        for &dependency in &step.after {
            inherited.extend(routes.get(dependency)?);
        }
        if roots.contains(&i) {
            if !inherited.is_empty() {
                return None;
            }
            inherited.insert(i);
        }
        routes.push(inherited.into_iter().collect());
    }
    Some(routes)
}

fn show_attempt(ui: &mut egui::Ui, attempt: &Attempt) {
    match attempt {
        Attempt::Failed(error) => warning(ui, error),
        Attempt::Created(tree, result) => {
            monospace(ui, &tree.branch);
            monospace(ui, tree.dir.display().to_string());
            if let Err(error) = result {
                warning(ui, error);
            }
        }
    }
}

fn warning(ui: &mut egui::Ui, text: impl Into<egui::RichText>) {
    ui.add(egui::Label::new(text.into().color(ui.visuals().warn_fg_color)).wrap());
}

fn monospace(ui: &mut egui::Ui, text: impl Into<egui::RichText>) {
    ui.add(
        egui::Label::new(text.into().monospace())
            .wrap()
            .selectable(true),
    );
}

fn busy(ui: &mut egui::Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.weak(text);
    });
}

fn check_main(folder: &Folder) -> Result<(), String> {
    if Folder::resolve(folder.path())
        .as_ref()
        .is_ok_and(|actual| actual == folder)
    {
        Ok(())
    } else {
        Err(MAIN_CHANGED.into())
    }
}

fn inspect(folder: &Folder) -> Result<Preview, String> {
    check_main(folder)?;
    let (base, dirty) = Base::inspect(folder.path())?;
    check_main(folder)?;
    Ok(Preview { base, dirty })
}

fn prepare_checkout(base: &Base, main: &Folder, storage: &Path, label: &str) -> Attempt {
    prepare_checkout_with(base, main, || base.create_unfiltered(storage, label))
}

fn prepare_checkout_with(
    base: &Base,
    main: &Folder,
    create: impl FnOnce() -> Result<Worktree, String>,
) -> Attempt {
    let tree = match check_main(main).and_then(|()| create()) {
        Ok(tree) => tree,
        Err(error) => return Attempt::Failed(error),
    };
    let checkout = (|| {
        let folder = Folder::resolve(&tree.dir)
            .map_err(|error| format!("Não foi possível confirmar a pasta criada ({error})."))?;
        let stamp =
            candidate::capture(folder.path())?.ok_or("A pasta criada não tem um candidato Git.")?;
        if stamp.head != base.commit() {
            return Err("O commit da worktree diverge do commit confirmado.".into());
        }
        if !Folder::resolve(&tree.dir).is_ok_and(|actual| actual == folder) {
            return Err("A identidade da pasta criada mudou durante a confirmação.".into());
        }
        Ok(Checkout { folder, stamp })
    })();
    Attempt::Created(tree, checkout)
}

pub(super) fn background<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<Job<T>, String> {
    let (tx, rx) = mpsc::channel();
    let repaint = ctx.clone();
    thread::Builder::new()
        .spawn(move || {
            let _ = tx.send(work());
            repaint.request_repaint();
        })
        .map_err(|error| {
            format!("Não foi possível iniciar a operação em segundo plano ({error}).")
        })?;
    Ok(rx)
}

pub(super) fn receive<T>(rx: &Job<T>) -> Option<Result<T, ()>> {
    match rx.try_recv() {
        Ok(value) => Some(Ok(value)),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err(())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::Step;
    use std::fs;

    #[test]
    fn sequential_plans_keep_the_existing_folder_but_worktrees_require_local_review() {
        assert!(Plan::default().uses_existing_folder());
        assert!(Plan::for_sequence().uses_existing_folder());
        let isolated = Plan {
            mode: Mode::Worktrees,
            ..Plan::default()
        };
        assert!(!isolated.uses_existing_folder());
    }

    fn team(dependencies: &[&[usize]]) -> Template {
        Template {
            steps: dependencies
                .iter()
                .map(|after| Step {
                    after: after.to_vec(),
                    ..Step::default()
                })
                .collect(),
            ..Template::default()
        }
    }

    #[test]
    fn full_flow_uses_one_pinned_worktree_per_card_and_rejects_a_moved_base() {
        let root = std::env::temp_dir().join(format!(
            "clodagy-full-flow-{}",
            crate::chat::memory::new_key().unwrap()
        ));
        let project = root.join("project");
        let storage = root.join("profile");
        fs::create_dir_all(&project).unwrap();
        let git = |args: &[&str]| {
            let mut command = crate::git::command(&project);
            command
                .args([
                    "-c",
                    "user.name=Clodagy",
                    "-c",
                    "user.email=test@example.invalid",
                ])
                .args(args);
            let (status, out) = crate::git::capture(command, 4096).unwrap();
            assert!(status.success(), "{args:?}: {out:?}");
        };
        git(&["init", "--quiet"]);
        fs::write(project.join("code"), "base").unwrap();
        git(&["add", "code"]);
        git(&["commit", "--quiet", "-m", "base"]);
        fs::write(project.join("code"), "local changes").unwrap();
        let folder = Folder::resolve(&project).unwrap();
        let base = FullFlowBase::inspect(&folder).unwrap();
        assert!(base.dirty());
        let mut team = team(&[&[], &[0], &[0]]);
        for (i, step) in team.steps.iter_mut().enumerate() {
            step.role = format!("Etapa {i}");
            step.agent = "codex".into();
            step.instruction = "Trabalhe no cartão.".into();
        }
        team.name = "Equipe local".into();
        let first = base.create(&folder, &storage, &team).unwrap();
        let second = base.create(&folder, &storage, &team).unwrap();
        first.ready().unwrap();
        second.ready().unwrap();
        assert_eq!(
            first.tree(0).unwrap().base_commit.as_deref(),
            Some(base.commit())
        );
        assert_eq!(first.folder(0, &folder), first.folder(2, &folder));
        assert_ne!(first.folder(0, &folder), second.folder(0, &folder));
        assert_eq!(
            fs::read_to_string(first.folder(1, &folder).unwrap().path().join("code")).unwrap(),
            "base"
        );
        git(&["commit", "--quiet", "-am", "nova base"]);
        assert!(base.create(&folder, &storage, &team).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn inherits_through_a_diamond_and_blocks_only_conflicting_descendants() {
        let team = team(&[&[], &[], &[0], &[0, 2], &[1, 3], &[4], &[]]);
        let roots = BTreeSet::from([0, 1]);
        let routes = routes(&team, &roots).unwrap();
        assert_eq!(
            routes,
            [
                vec![0],
                vec![1],
                vec![0],
                vec![0],
                vec![0, 1],
                vec![0, 1],
                vec![],
            ]
        );
        let mut plan = Plan {
            mode: Mode::Worktrees,
            roots,
            routes,
            ..Plan::default()
        };
        let path = std::env::temp_dir().join(format!(
            "clodagy-team-isolation-{}",
            crate::chat::memory::new_key().unwrap()
        ));
        for label in ["main", "worktree-0", "worktree-1"] {
            fs::create_dir_all(path.join(label)).unwrap();
        }
        let main = Folder::resolve(&path.join("main")).unwrap();
        let isolated = [
            Folder::resolve(&path.join("worktree-0")).unwrap(),
            Folder::resolve(&path.join("worktree-1")).unwrap(),
        ];
        fs::remove_dir_all(&path).unwrap();
        assert_eq!(plan.owner(3), Some(0));
        assert_eq!(plan.folder(3, &main), Err(PREPARE.into()));
        assert_eq!(plan.folder(4, &main), Err(INTEGRATION.into()));
        assert_eq!(plan.folder(5, &main), Err(INTEGRATION.into()));
        assert_eq!(plan.folder(6, &main), Ok(&main));
        assert_eq!(Plan::for_sequence().folder(4, &main), Ok(&main));

        let prepared = |i: usize| {
            let head = "a".repeat(40);
            let folder = isolated[i].clone();
            let tree = Worktree {
                dir: path.join(format!("worktree-{i}")),
                branch: format!("clodagy/worktree-{i}"),
                base_commit: Some(head.clone()),
            };
            let stamp = Stamp {
                head,
                fingerprint: "v1:0000000000000000".into(),
            };
            (i, Attempt::Created(tree, Ok(Checkout { folder, stamp })))
        };
        plan.preparation = Preparation::Complete(Ok(vec![
            prepared(0),
            (1, Attempt::Failed("falha durante o checkout".into())),
        ]));
        assert!(plan.ready().is_err());
        assert!(plan.tree(0).is_some());
        assert!(plan.tree(1).is_none());

        plan.preparation = Preparation::Complete(Ok(vec![prepared(0), prepared(1)]));
        assert!(plan.ready().is_ok());
        assert!(plan.tree(0) == plan.tree(3));
        assert_eq!(plan.stamp(0), plan.stamp(3));
        assert_eq!(plan.folder(3, &main), Ok(&isolated[0]));
        assert_eq!(plan.folder(4, &main), Err(INTEGRATION.into()));
    }

    #[test]
    fn joins_only_the_requested_sources_and_reuses_the_same_dependency_set() {
        let team = team(&[&[], &[], &[], &[1, 0], &[3, 0], &[3, 2], &[5], &[]]);
        let roots = BTreeSet::from([0, 1, 2, 7]);
        let mut plan = Plan {
            mode: Mode::Worktrees,
            routes: routes(&team, &roots).unwrap(),
            roots,
            ..Default::default()
        };
        assert_eq!(plan.join(3), None);
        assert!(!plan.source(1));
        plan.integrate = true;
        assert_eq!(plan.join(3), Some(&[0, 1][..]));
        assert_eq!(plan.join(3), plan.join(4));
        assert_eq!(plan.join(5), Some(&[0, 1, 2][..]));
        assert_eq!(plan.join(5), plan.join(6));
        assert!(plan.source(0) && plan.source(1) && plan.source(2));
        assert!(!plan.source(3) && !plan.source(7));
        plan.mode = Mode::Shared;
        assert_eq!(plan.join(3), None);
        assert!(!plan.source(0));
    }

    #[test]
    fn rejects_a_second_isolated_root_downstream() {
        let team = team(&[&[], &[0], &[1], &[]]);
        assert!(routes(&team, &BTreeSet::from([0, 2])).is_none());
        assert!(routes(&team, &BTreeSet::from([0, 3])).is_some());
    }

    #[test]
    fn starts_without_git_in_shared_and_sequential_modes() {
        assert!(Plan::default().ready().is_ok());
        assert!(!Plan::default().sequential());
        assert!(Plan::for_sequence().ready().is_ok());
        assert!(Plan::for_sequence().sequential());
        let mut plan = Plan {
            mode: Mode::Worktrees,
            ..Plan::default()
        };
        assert_eq!(plan.ready(), Err(SELECT_ROOT.into()));
        plan.roots.insert(0);
        assert_eq!(plan.ready(), Err(PREPARE.into()));
    }
}
