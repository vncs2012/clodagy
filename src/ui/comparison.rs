//! Two explicitly launched attempts against a single immutable Git commit.
mod page;
mod results;

use super::{App, Mode, TaskFocus, TaskLocation, conversation::InputSource};
use crate::{
    chat::{self, Adapter},
    comparison::{Attempt, Comparison, SIDES, Validation, checkout, evidence},
    recipe::{self, Kind, Recipe},
    session::{FRAME_DELAY, Launch, Session},
    workspace::{AgentRun, Meta},
    worktree::{Base, Worktree},
};
use checkout::Snapshot;
use eframe::egui;
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    thread,
};

type Key = (u64, usize);
type Job<T> = Receiver<Result<T, String>>;

fn job<T: Send + 'static>(
    ctx: &egui::Context,
    run: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Job<T> {
    let repaint = ctx.clone();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(run());
        repaint.request_repaint();
    });
    rx
}

fn receive<T>(rx: &Job<T>) -> Option<Result<T, String>> {
    match rx.try_recv() {
        Ok(result) => Some(result),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => {
            Some(Err("A operação em segundo plano foi interrompida.".into()))
        }
    }
}

#[derive(Default)]
pub(super) struct Controller {
    project: Option<PathBuf>,
    draft: Option<Draft>,
    selected: Option<u64>,
    side: usize,
    file: String,
    files: Vec<String>,
    confirm_b: Option<Key>,
    tree: Option<(Key, Job<Worktree>)>,
    snapshots: HashMap<Key, Result<Snapshot, String>>,
    reads: Vec<(Key, Job<Snapshot>)>,
    results: results::Results,
}

impl Controller {
    pub(super) fn creating_worktree(&self) -> bool {
        self.tree.is_some()
    }

    fn select(&mut self, id: Option<u64>) {
        if self.selected != id {
            self.snapshots.clear();
            self.files.clear();
            self.file.clear();
            self.side = 0;
            self.selected = id;
            self.results.select();
        }
        self.confirm_b = None;
    }

    fn remember_snapshot(&mut self, key: Key, result: Result<Snapshot, String>) {
        if self.selected != Some(key.0) {
            return;
        }
        self.snapshots.insert(key, result);
        // Only the displayed comparison needs previews. Build the selector once
        // per completed read so idle frames and keystrokes don't clone paths.
        self.files = self
            .snapshots
            .values()
            .filter_map(|s| s.as_ref().ok())
            .flat_map(|s| s.patches.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect();
    }
}

struct Draft {
    objective: String,
    profiles: [String; 2],
    recipe: Recipe,
    lookup: Option<Job<(Base, bool)>>,
    base: Option<Result<(Base, bool), String>>,
}

impl App {
    fn comparison_location(&self, id: u64) -> Option<(usize, usize)> {
        self.state
            .projects
            .iter()
            .enumerate()
            .find_map(|(p, project)| {
                project
                    .comparisons
                    .iter()
                    .position(|c| c.id == id)
                    .map(|c| (p, c))
            })
    }

    fn comparison_issue(&mut self, key: Key, error: String) {
        if let Some((p, c)) = self.comparison_location(key.0) {
            self.state.projects[p].comparisons[c].attempts[key.1].issue = Some(error);
            self.dirty = true;
        }
    }

    fn new_comparison_draft(&mut self, ctx: &egui::Context) {
        let Some(project) = self
            .state
            .projects
            .get(self.state.current)
            .filter(|p| !p.standalone)
        else {
            return;
        };
        let path = project.dir.clone();
        let candidates: Vec<_> = self
            .catalog
            .agents
            .iter()
            .filter(|a| Adapter::for_agent(a).is_some())
            .collect();
        let first = candidates
            .iter()
            .find(|a| a.id == self.state.selected_agent)
            .or(candidates.first());
        let second = candidates
            .iter()
            .find(|a| first.is_some_and(|f| f.family != a.family))
            .or_else(|| {
                candidates
                    .iter()
                    .find(|a| first.is_some_and(|f| f.id != a.id))
            });
        let profile =
            |a: Option<&&crate::agents::Agent>| a.map(|a| a.id.clone()).unwrap_or_default();
        self.comparison.draft = Some(Draft {
            objective: String::new(),
            profiles: [profile(first), profile(second)],
            recipe: project
                .recipes
                .iter()
                .find(|r| r.kind == Kind::Validation)
                .cloned()
                .unwrap_or_else(|| Recipe {
                    name: "Validação comum".into(),
                    ..Default::default()
                }),
            lookup: Some(job(ctx, move || Base::inspect(&path))),
            base: None,
        });
        self.comparison.confirm_b = None;
    }

    fn commit_comparison(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let draft = self
            .comparison
            .draft
            .as_ref()
            .ok_or("Formulário indisponível.")?;
        let base = draft
            .base
            .as_ref()
            .and_then(|s| s.as_ref().ok())
            .ok_or("Base indisponível.")?
            .0
            .commit()
            .to_owned();
        let objective = draft.objective.trim().to_owned();
        if objective.is_empty() || objective.len() > chat::MAX_PROMPT_BYTES {
            return Err("Informe um objetivo de até 64 kB.".into());
        }
        let p = self
            .state
            .projects
            .get(self.state.current)
            .filter(|p| !p.standalone)
            .ok_or("Projeto indisponível.")?;
        let recipe = draft.recipe.clone();
        if recipe.kind != Kind::Validation {
            return Err("Selecione uma receita de validação.".into());
        }
        recipe.directory(&p.dir)?;
        let make = |id: &String| {
            let a = self
                .catalog
                .agents
                .iter()
                .find(|a| a.id == *id && Adapter::for_agent(a).is_some())
                .ok_or("Perfil indisponível.")?;
            Ok::<_, String>(Attempt::new(id.clone(), a.caption()))
        };
        if draft.profiles[0] == draft.profiles[1] {
            return Err("Escolha dois perfis diferentes.".into());
        }
        let attempts = [make(&draft.profiles[0])?, make(&draft.profiles[1])?];
        let id = self.state.id();
        self.state.projects[self.state.current]
            .comparisons
            .push(Comparison {
                id,
                objective,
                base,
                recipe,
                attempts,
                selected: None,
            });
        self.comparison.select(Some(id));
        self.comparison.draft = None;
        self.dirty = true;
        self.start_attempt((id, 0), ctx)
    }

    fn start_attempt(&mut self, key: Key, ctx: &egui::Context) -> Result<(), String> {
        if self.comparison.creating_worktree() {
            return Err("Aguarde a criação da pasta em andamento.".into());
        }
        let (p, c) = self
            .comparison_location(key.0)
            .ok_or("Comparação indisponível.")?;
        let project = &self.state.projects[p];
        let record = &project.comparisons[c];
        let attempt = &record.attempts[key.1];
        if !self
            .catalog
            .agents
            .iter()
            .any(|a| a.id == attempt.profile && Adapter::for_agent(a).is_some())
        {
            return Err("Perfil indisponível. Confira Agentes locais e tente novamente.".into());
        }
        let title = format!(
            "{} · {}",
            SIDES[key.1],
            record
                .objective
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(56)
                .collect::<String>()
        );
        let Some(tree) = attempt.tree.clone() else {
            let dir = project.dir.clone();
            let oid = record.base.clone();
            let storage = self.store.root.clone();
            self.comparison.tree = Some((
                key,
                job(ctx, move || {
                    Base::pinned(&dir, &oid)?.create(&storage, &title)
                }),
            ));
            return Ok(());
        };
        let profile = attempt.profile.clone();
        let objective = record.objective.clone();
        if !tree.dir.is_dir() {
            return Err(format!(
                "A pasta da tentativa está indisponível. Restaure {} para continuar.",
                tree.dir.display()
            ));
        }
        let id = if let Some((id, meta)) = attempt
            .task
            .and_then(|id| project.sessions.get(&id).map(|meta| (id, meta)))
        {
            if meta.chat.as_ref().is_none_or(|h| h.agent != profile)
                || meta.directory(&project.dir) != tree.dir
            {
                return Err(
                    "A tarefa mudou de perfil ou pasta. Abra a conversa para revisar.".into(),
                );
            }
            id
        } else {
            let id = self.create_task(
                ctx,
                &profile,
                &title,
                Mode::Chat,
                TaskLocation::Project(p, Some(tree)),
                TaskFocus::PreserveDesktop,
            )?;
            self.state.projects[p].comparisons[c].attempts[key.1].task = Some(id);
            id
        };
        self.state.projects[p].comparisons[c].attempts[key.1].issue = None;
        self.dirty = true;
        self.send_message_in(p, id, &profile, Some(&objective), InputSource::Chat, ctx)
    }

    fn compare_snapshot(&mut self, key: Key, ctx: &egui::Context) -> Result<(), String> {
        if self.comparison.reads.iter().any(|(k, _)| *k == key) {
            return Err("Aguarde a operação desta tentativa.".into());
        }
        let (p, c) = self
            .comparison_location(key.0)
            .ok_or("Comparação indisponível.")?;
        let record = &self.state.projects[p].comparisons[c];
        let attempt = &record.attempts[key.1];
        let tree = attempt
            .tree
            .as_ref()
            .ok_or("A pasta ainda não foi criada.")?;
        let dir = tree.dir.clone();
        let oid = record.base.clone();
        self.comparison
            .reads
            .push((key, job(ctx, move || checkout::snapshot(&dir, &oid))));
        Ok(())
    }

    fn run_comparison_check(&mut self, key: Key, ctx: &egui::Context) -> Result<(), String> {
        let (p, c) = self
            .comparison_location(key.0)
            .ok_or("Comparação indisponível.")?;
        let id = self.state.id();
        let record = &self.state.projects[p].comparisons[c];
        if !self.can_validate(record, key.1) {
            return Err("Aguarde a operação desta tentativa antes de validar.".into());
        }
        let tree = record.attempts[key.1]
            .tree
            .as_ref()
            .ok_or("Pasta indisponível.")?;
        let recipe = &record.recipe;
        if recipe.kind != Kind::Validation {
            return Err("Receita inválida para a fila.".into());
        }
        let cwd = recipe.directory(&tree.dir)?;
        let name = format!("Validação {} · {}", SIDES[key.1], recipe.name);
        let ticket = chat::memory::new_key().map_err(|error| error.to_string())?;
        let args = evidence::args(
            &recipe.command,
            key.0,
            key.1,
            id,
            &ticket,
            &tree.dir,
            &record.base,
        )?;
        let repaint = ctx.clone();
        let session = Session::new(
            Launch {
                exe: "/bin/sh".into(),
                args,
                cwd: cwd.clone(),
                path: self.catalog.path.clone(),
                history: self.state.history,
                config_home: None,
                validation_lock: Some(self.store.root.join(crate::validation_queue::LOCK_FILE)),
            },
            move || repaint.request_repaint_after(FRAME_DELAY),
        )
        .map_err(|e| e.to_string())?;
        let mut meta = Meta::new(
            name.clone(),
            AgentRun {
                agent: recipe::AGENT.into(),
                tool: name,
            },
        );
        meta.local_dir = Some(cwd);
        self.state.projects[p].sessions.insert(id, meta);
        self.sessions.insert(id, session);
        let attempt = &mut self.state.projects[p].comparisons[c].attempts[key.1];
        attempt.issue = None;
        attempt.validation = Some(Validation {
            task: id,
            ticket: Some(ticket),
            head: String::new(),
            fingerprint: String::new(),
            started_at: 0,
            elapsed_ms: None,
            code: None,
            error: None,
        });
        self.comparison.results.started(key, id);
        self.dirty = true;
        Ok(())
    }

    pub(super) fn poll_comparison(&mut self, ctx: &egui::Context) {
        // A Claude launch may need a folder decision. Keep the user's open
        // dialog intact, then resume the authorized launch in its own project.
        if self.dialog.is_none()
            && let Some((key, result)) = self
                .comparison
                .tree
                .as_ref()
                .and_then(|(key, rx)| receive(rx).map(|r| (*key, r)))
        {
            self.comparison.tree = None;
            match result {
                Err(error) => self.comparison_issue(key, error),
                Ok(tree) => {
                    if let Some((p, c)) = self.comparison_location(key.0) {
                        self.state.projects[p].comparisons[c].attempts[key.1].tree = Some(tree);
                        self.dirty = true;
                        if let Err(error) = self.start_attempt(key, ctx) {
                            self.comparison_issue(key, error);
                        }
                    }
                }
            }
        }
        let mut reads = std::mem::take(&mut self.comparison.reads);
        for (key, rx) in reads.drain(..) {
            let Some(result) = receive(&rx) else {
                self.comparison.reads.push((key, rx));
                continue;
            };
            self.comparison.remember_snapshot(key, result);
        }
        self.poll_comparison_results(ctx);
    }
}
