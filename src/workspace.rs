use crate::{agents::Manual, worktree::Worktree};
use egui_dock::{DockState, Node, NodeIndex, Split, SurfaceIndex, TabIndex};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct AgentRun {
    pub agent: String,
    pub tool: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueTarget {
    pub agent: String,
    pub project: PathBuf,
    pub directory: PathBuf,
    pub folder_identity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_identity: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedMessage {
    pub text: String,
    pub target: QueueTarget,
    // Written before sending. After a restart this message requires an explicit decision.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unconfirmed: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_chat: Option<crate::team::room::Room>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub persistent: BTreeMap<u64, crate::persistent::Key>,
    #[serde(default)]
    pub finished: bool,
    /// Set only on the parent by "Finalizar equipe". Remember which tasks
    /// were open so reopening the team preserves individually closed tasks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) finished_team: Option<Vec<u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_task: Option<u64>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<crate::chat::History>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_pending: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub draft: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub message_queue: Vec<QueuedMessage>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub conversation_aside: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_review: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Worktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
    // Legacy workspaces store the original runner inline; its process ID key is the tab ID.
    #[serde(flatten)]
    pub original: AgentRun,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    additional: BTreeMap<u64, AgentRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    current: Option<u64>,
}
impl Meta {
    pub fn new(name: String, original: AgentRun) -> Self {
        Self {
            team_chat: None,
            name,
            persistent: BTreeMap::new(),
            parent_task: None,
            finished: false,
            finished_team: None,
            chat: None,
            turn_pending: false,
            draft: String::new(),
            message_queue: Vec::new(),
            conversation_aside: false,
            needs_review: false,
            worktree: None,
            local_dir: None,
            previous_dir: None,
            review_dir: None,
            pull_request_url: None,
            preview_url: None,
            original,
            additional: BTreeMap::new(),
            current: None,
        }
    }
    pub(crate) fn team_finished(&self) -> bool {
        self.finished && self.finished_team.is_some()
    }
    pub(crate) fn mark_finished(&mut self, finished: bool) {
        self.finished = finished;
        self.finished_team = None;
        if finished {
            self.set_review(false);
        }
    }
    pub fn set_review(&mut self, needed: bool) -> bool {
        std::mem::replace(&mut self.needs_review, needed) != needed
    }
    pub fn directory<'a>(&'a self, project: &'a Path) -> &'a Path {
        self.worktree
            .as_ref()
            .map(|worktree| worktree.dir.as_path())
            .or(self.local_dir.as_deref())
            .unwrap_or(project)
    }
    pub fn runs(&self, task: u64) -> impl Iterator<Item = (u64, &AgentRun)> {
        std::iter::once((task, &self.original))
            .chain(self.additional.iter().map(|(&id, r)| (id, r)))
    }
    pub fn active_run(&self, task: u64) -> (u64, &AgentRun) {
        self.current
            .and_then(|id| self.additional.get(&id).map(|r| (id, r)))
            .unwrap_or((task, &self.original))
    }
    pub fn select_run(&mut self, task: u64, run: u64) {
        if run == task {
            self.current = None;
        } else if self.additional.contains_key(&run) {
            self.current = Some(run);
        }
    }
    pub fn add_run(&mut self, id: u64, run: AgentRun) {
        self.finished = false;
        self.additional.insert(id, run);
        self.current = Some(id);
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Project {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) machines: Vec<crate::machine::Machine>,
    pub dir: PathBuf,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recipes: Vec<crate::recipe::Recipe>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lessons: Vec<crate::team::knowledge::Lesson>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comparisons: Vec<crate::comparison::Comparison>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_run: Option<crate::team::Run>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub team_history: Vec<crate::team::history::Entry>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub standalone: bool,
    pub sessions: BTreeMap<u64, Meta>,
    #[serde(with = "layout")]
    pub dock: DockState<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_closed_chat: Option<u64>,
}
impl Project {
    pub fn team_view(&self, room: Option<u64>) -> Option<&crate::team::Run> {
        match room {
            None => self.team_run.as_ref(),
            Some(id) => self.sessions.get(&id)?.team_chat.as_ref()?.run.as_ref(),
        }
    }
    pub fn team_view_mut(&mut self, room: Option<u64>) -> Option<&mut crate::team::Run> {
        match room {
            None => self.team_run.as_mut(),
            Some(id) => self.sessions.get_mut(&id)?.team_chat.as_mut()?.run.as_mut(),
        }
    }

    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            standalone: false,
            machines: Vec::new(),
            recipes: Vec::new(),
            lessons: Vec::new(),
            comparisons: Vec::new(),
            team_run: None,
            team_history: Vec::new(),
            sessions: Default::default(),
            dock: DockState::new(vec![]),
            last_closed_chat: None,
        }
    }
    pub fn name(&self) -> String {
        if self.standalone {
            return "Conversas sem projeto".into();
        }
        self.dir
            .file_name()
            .unwrap_or(self.dir.as_os_str())
            .to_string_lossy()
            .into()
    }
    pub fn select(&mut self, id: u64) {
        if self.dock.find_tab(&id).is_none() && self.sessions.contains_key(&id) {
            self.dock.push_to_focused_leaf(id);
        }
        if let Some((s, n, t)) = self.dock.find_tab(&id) {
            self.dock.set_active_tab((s, n, t));
            self.dock.set_focused_node_and_surface((s, n));
        }
    }
    pub fn close_tab(&mut self, id: u64) {
        if let Some(loc) = self.dock.find_tab(&id) {
            self.dock.remove_tab(loc);
            if self
                .sessions
                .get(&id)
                .is_some_and(|task| task.chat.is_some())
            {
                self.last_closed_chat = Some(id);
            }
        }
    }
    fn restore_chat(&mut self) {
        if self.dock.iter_all_tabs().next().is_some() {
            return;
        }
        let last = self
            .last_closed_chat
            .filter(|id| {
                self.sessions
                    .get(id)
                    .is_some_and(|task| task.chat.is_some())
            })
            .or_else(|| {
                self.sessions
                    .iter()
                    .rev()
                    .find_map(|(&id, task)| task.chat.is_some().then_some(id))
            });
        if let Some(id) = last {
            self.select(id);
        }
    }
    pub fn active(&self) -> Option<u64> {
        let (s, n) = self
            .dock
            .focused_leaf()
            .unwrap_or((SurfaceIndex::main(), NodeIndex::root()));
        active_tab(&self.dock, s, n)
    }
    pub fn visible_tasks(&self) -> impl Iterator<Item = u64> + '_ {
        self.dock
            .iter_all_nodes()
            .filter_map(|(_, node)| match node {
                Node::Leaf { tabs, active, .. } => tabs.get(active.0).copied(),
                _ => None,
            })
    }
    pub fn divide(&mut self, id: u64, split: Split) {
        if let Some((s, n, t)) = self.dock.find_tab(&id) {
            self.dock
                .move_tab((s, n, t), (s, n, egui_dock::TabInsert::Split(split)));
            self.select(id);
        }
    }
}

fn active_tab(dock: &DockState<u64>, surface: SurfaceIndex, node: NodeIndex) -> Option<u64> {
    match dock.get_surface(surface)?.iter_nodes().nth(node.0)? {
        Node::Leaf { tabs, active, .. } => tabs.get(active.0).copied(),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MosaicLayout {
    #[default]
    Two,
    Four,
}

impl MosaicLayout {
    fn count(self) -> usize {
        match self {
            Self::Two => 2,
            Self::Four => 4,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DashboardMosaic {
    pub layout: MosaicLayout,
    slots: [Option<u64>; 4],
}

impl DashboardMosaic {
    fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn visible(&self) -> &[Option<u64>] {
        &self.slots[..self.layout.count()]
    }

    pub fn place(&mut self, slot: usize, task: Option<u64>) -> bool {
        if self
            .visible()
            .get(slot)
            .is_none_or(|current| *current == task)
        {
            return false;
        }
        // A task fits in a single card. Selecting an existing pin moves it
        // and gives its spot to the task it replaced, even across layouts.
        if task.is_some()
            && let Some(previous) = self.slots.iter().position(|&pin| pin == task)
        {
            self.slots.swap(previous, slot);
        } else {
            self.slots[slot] = task;
        }
        true
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub version: u32,
    pub projects: Vec<Project>,
    pub current: usize,
    pub next: u64,
    pub manual: Vec<Manual>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub teams: Vec<crate::team::Template>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub schedules: Vec<crate::schedule::Schedule>,
    pub selected_agent: String,
    pub font: f32,
    pub history: usize,
    pub light: bool,
    pub follow_system_theme: bool,
    // Older workspaces displayed task and project names in notifications.
    #[serde(default)]
    pub hide_notification_names: bool,
    pub shortcuts: bool,
    #[serde(skip_serializing_if = "DashboardMosaic::is_default")]
    pub dashboard_mosaic: DashboardMosaic,
    #[serde(skip_serializing_if = "crate::team::limits::Limits::is_default")]
    pub team_limits: crate::team::limits::Limits,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            version: 3,
            projects: vec![],
            current: 0,
            next: 1,
            manual: vec![],
            teams: vec![],
            schedules: vec![],
            selected_agent: String::new(),
            font: 15.,
            history: 2000,
            light: false,
            follow_system_theme: false,
            hide_notification_names: true,
            shortcuts: true,
            dashboard_mosaic: DashboardMosaic::default(),
            team_limits: Default::default(),
        }
    }
}
impl Workspace {
    pub fn interrupt_on_restore(&mut self) -> usize {
        use crate::chat::Outcome;

        let mut interrupted = 0;
        for project in &mut self.projects {
            if let Some(run) = &mut project.team_run {
                run.interrupt_on_restore();
            }
            for task in project.sessions.values_mut() {
                if let Some(room) = &mut task.team_chat {
                    room.interrupt();
                }
                let pending = std::mem::take(&mut task.turn_pending);
                if let Some(history) = &mut task.chat
                    && history.outcome.is_none()
                    && (pending
                        || history.status.as_deref()
                            == Some(
                                "Turno iniciado. Uma nova abertura da janela requer envio manual.",
                            ))
                {
                    history.outcome = Some(Outcome::Interrupted);
                    history.status = Some(
                        "O Clodagy encerrou durante o turno. Confira o estado da pasta antes de continuar.".into(),
                    );
                    interrupted += 1;
                }
            }
        }
        interrupted
    }

    pub fn open(&mut self, path: &Path) -> std::io::Result<()> {
        let dir = path.canonicalize()?;
        if !dir.is_dir() {
            return Err(std::io::Error::other("Escolha uma pasta de projeto."));
        }
        self.select_directory(dir);
        Ok(())
    }
    pub fn select_directory(&mut self, dir: PathBuf) {
        let index = self
            .projects
            .iter()
            .position(|p| !p.standalone && p.dir == dir)
            .unwrap_or_else(|| {
                self.projects.push(Project::new(dir));
                self.projects.len() - 1
            });
        self.select_project(index);
    }
    pub fn select_standalone(&mut self, dir: PathBuf) {
        let index = self.standalone_project(dir);
        self.select_project(index);
    }

    pub fn standalone_project(&mut self, dir: PathBuf) -> usize {
        self.projects
            .iter()
            .position(|p| p.standalone)
            .unwrap_or_else(|| {
                let mut group = Project::new(dir);
                group.standalone = true;
                self.projects.push(group);
                self.projects.len() - 1
            })
    }

    pub fn standalone_family(&self, id: u64) -> Option<BTreeSet<u64>> {
        let source = self.projects.get(self.current).filter(|p| p.standalone)?;
        source.sessions.get(&id)?.chat.as_ref()?;
        let mut children: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        for (&child, task) in &source.sessions {
            if let Some(parent) = task.parent_task {
                children.entry(parent).or_default().push(child);
            }
        }
        let mut family = BTreeSet::new();
        let mut pending = vec![id];
        while let Some(id) = pending.pop() {
            if let Some(task) = source.sessions.get(&id)
                && family.insert(id)
            {
                pending.extend(task.parent_task);
                pending.extend(children.get(&id).into_iter().flatten().copied());
            }
        }
        Some(family)
    }

    pub fn link_conversation(
        &mut self,
        id: u64,
        directory: PathBuf,
    ) -> Result<BTreeSet<u64>, &'static str> {
        let family = self
            .standalone_family(id)
            .ok_or("Esta conversa não está mais em Conversas sem projeto.")?;
        let source = &self.projects[self.current];
        if family.iter().any(|id| {
            source.sessions[id].team_chat.as_ref().is_some_and(|room| {
                room.pending || room.run.as_ref().is_some_and(crate::team::Run::active)
            })
        }) || source
            .team_run
            .as_ref()
            .is_some_and(|run| family.contains(&run.parent) && run.active())
        {
            return Err("Conclua ou cancele a rodada da equipe antes de vincular a conversa.");
        }
        let destination = self
            .projects
            .iter()
            .position(|p| !p.standalone && p.dir == directory);
        if let Some(index) = destination
            && family
                .iter()
                .any(|id| self.projects[index].sessions.contains_key(id))
        {
            return Err("O projeto já contém uma das conversas selecionadas.");
        }
        let source = &mut self.projects[self.current];
        // A chat's history is part of the session. Classic flows live on the
        // project, so transfer only this family's receipts, never dispatch rights.
        let mut receipts: Vec<_> = source
            .team_history
            .extract_if(.., |entry| family.contains(&entry.parent))
            .collect();
        if let Some(run) = source.team_run.take_if(|run| family.contains(&run.parent)) {
            crate::team::history::archive(&mut receipts, run);
        }
        let mut moved = Vec::with_capacity(family.len());
        for &id in &family {
            source.close_tab(id);
            let mut task = source
                .sessions
                .remove(&id)
                .expect("conversa presente na origem");
            task.previous_dir = task.local_dir.take();
            task.worktree = None;
            task.review_dir = None;
            if let Some(history) = &mut task.chat {
                history.native_session = None;
                history.memory_read = None;
                history.work_locations.clear();
            }
            moved.push((id, task));
        }
        if source
            .last_closed_chat
            .is_some_and(|id| family.contains(&id))
        {
            source.last_closed_chat = None;
        }
        let index = destination.unwrap_or_else(|| {
            self.projects.push(Project::new(directory));
            self.projects.len() - 1
        });
        let dest = &mut self.projects[index];
        dest.sessions.extend(moved);
        if !receipts.is_empty() {
            dest.team_history.extend(receipts);
            dest.team_history.sort_by_key(|r| r.started_at);
            dest.team_history.drain(
                ..dest
                    .team_history
                    .len()
                    .saturating_sub(crate::team::history::LIMIT),
            );
        }
        self.select_project(index);
        self.projects[index].select(id);
        Ok(family)
    }

    pub fn select_project(&mut self, index: usize) {
        self.current = index.min(self.projects.len().saturating_sub(1));
        if let Some(project) = self.projects.get_mut(self.current) {
            project.restore_chat();
        }
    }
    pub fn id(&mut self) -> u64 {
        let id = self.next;
        self.next += 1;
        id
    }
}

// The dock can change focus, tabs and dividers without an explicit UI action.
// Compare only the fields we persist, never transient egui pixels or chat data.
#[derive(Debug, PartialEq)]
pub(crate) struct WorkLayout {
    project: usize,
    dock: (layout::Pane, Option<u64>),
}

impl Workspace {
    pub(crate) fn work_layout(&self) -> Option<WorkLayout> {
        let project = self.projects.get(self.current)?;
        Some(WorkLayout {
            project: self.current,
            dock: layout::snapshot(&project.dock),
        })
    }
}

mod layout {
    use super::*;
    // Persist only semantic geometry. Pixel rects from egui may contain infinities.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    pub(super) enum Pane {
        Tabs {
            ids: Vec<u64>,
            selected: usize,
        },
        Split {
            right: bool,
            fraction: f32,
            a: Box<Pane>,
            b: Box<Pane>,
        },
    }
    fn read(tree: &egui_dock::Tree<u64>, i: NodeIndex) -> Pane {
        match &tree[i] {
            Node::Leaf { tabs, active, .. } => Pane::Tabs {
                ids: tabs.clone(),
                selected: active.0,
            },
            Node::Horizontal { fraction, .. } | Node::Vertical { fraction, .. } => Pane::Split {
                right: matches!(tree[i], Node::Horizontal { .. }),
                fraction: *fraction,
                a: Box::new(read(tree, i.left())),
                b: Box::new(read(tree, i.right())),
            },
            Node::Empty => Pane::Tabs {
                ids: vec![],
                selected: 0,
            },
        }
    }
    fn apply(
        tree: &mut egui_dock::Tree<u64>,
        i: NodeIndex,
        p: Pane,
        depth: u32,
    ) -> Result<(), &'static str> {
        match p {
            Pane::Tabs { ids, selected } => {
                let active = selected.min(ids.len().saturating_sub(1));
                tree[i] = Node::leaf_with(ids);
                tree.set_active_tab(i, TabIndex(active));
            }
            Pane::Split {
                right,
                fraction,
                a,
                b,
            } => {
                if depth >= 16 || !fraction.is_finite() {
                    return Err("Divisão inválida no arquivo de organização.");
                }
                let mut leaf = &*b;
                while let Pane::Split { a, .. } = leaf {
                    leaf = a;
                }
                let Pane::Tabs { ids, .. } = leaf else {
                    unreachable!()
                };
                let seed = *ids.first().ok_or("Painel dividido sem abas.")?;
                let [old, new] = tree.split(
                    i,
                    if right { Split::Right } else { Split::Below },
                    fraction.clamp(0.02, 0.98),
                    Node::leaf(seed),
                );
                apply(tree, old, *a, depth + 1)?;
                apply(tree, new, *b, depth + 1)?;
            }
        }
        Ok(())
    }
    pub(super) fn snapshot(dock: &DockState<u64>) -> (Pane, Option<u64>) {
        let tree = dock.main_surface();
        let pane = if tree.is_empty() {
            Pane::Tabs {
                ids: vec![],
                selected: 0,
            }
        } else {
            read(tree, NodeIndex::root())
        };
        let focus = dock
            .focused_leaf()
            .and_then(|(s, n)| active_tab(dock, s, n));
        (pane, focus)
    }
    pub fn serialize<S: serde::Serializer>(dock: &DockState<u64>, s: S) -> Result<S::Ok, S::Error> {
        snapshot(dock).serialize(s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<DockState<u64>, D::Error> {
        let (pane, focus) = <(Pane, Option<u64>)>::deserialize(d)?;
        let mut dock = DockState::new(vec![]);
        apply(dock.main_surface_mut(), NodeIndex::root(), pane, 0)
            .map_err(serde::de::Error::custom)?;
        if let Some((s, n, _)) = focus.and_then(|id| dock.find_tab(&id)) {
            dock.set_focused_node_and_surface((s, n));
        }
        Ok(dock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashboard_mosaic_defaults_for_legacy_workspaces_and_round_trips_all_slots() {
        let mut workspace: Workspace = serde_json::from_str(r#"{"version":3,"next":17}"#).unwrap();
        assert_eq!(workspace.dashboard_mosaic.visible(), [None, None]);
        assert!(
            !serde_json::to_value(&workspace)
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("dashboard_mosaic")
        );

        let mosaic = &mut workspace.dashboard_mosaic;
        mosaic.layout = MosaicLayout::Four;
        assert!(mosaic.place(0, Some(7)));
        assert!(mosaic.place(3, Some(12)));
        let restored: Workspace =
            serde_json::from_value(serde_json::to_value(&workspace).unwrap()).unwrap();
        assert_eq!(restored.dashboard_mosaic, workspace.dashboard_mosaic);
        assert_eq!(
            restored.dashboard_mosaic.visible(),
            [Some(7), None, None, Some(12)]
        );
    }

    #[test]
    fn dashboard_mosaic_keeps_hidden_pins_and_moves_an_already_pinned_task() {
        let mut mosaic = DashboardMosaic {
            layout: MosaicLayout::Four,
            ..Default::default()
        };
        assert!(mosaic.place(0, Some(5)));
        assert!(mosaic.place(3, Some(8)));
        mosaic.layout = MosaicLayout::Two;
        assert_eq!(mosaic.visible(), [Some(5), None]);
        assert!(!mosaic.place(3, None));
        assert!(mosaic.place(0, Some(8)));
        assert!(!mosaic.place(0, Some(8)));
        assert!(mosaic.place(0, None));
        mosaic.layout = MosaicLayout::Four;
        assert_eq!(mosaic.visible(), [None, None, None, Some(5)]);
    }

    #[test]
    fn draft_and_review_round_trip_for_closed_tasks_with_legacy_defaults() {
        let mut project = Project::new("/tmp".into());
        let mut task: Meta = serde_json::from_str(
            r#"{"agent":"codex","tool":"Codex CLI","name":"Revisão","chat":{"agent":"codex","caption":"Codex CLI","outcome":"Completed","messages":[]}}"#,
        )
        .unwrap();
        assert!(task.draft.is_empty() && !task.needs_review);
        task.draft = "  Planejamento particular\n".into();
        assert!(task.set_review(true));
        assert!(!task.set_review(true));
        project.sessions.insert(4, task);
        project.select(4);
        project.close_tab(4);

        let mut restored: Project =
            serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
        assert!(restored.dock.find_tab(&4).is_none());
        let task = restored.sessions.get_mut(&4).unwrap();
        assert_eq!(task.draft, "  Planejamento particular\n");
        assert!(task.needs_review);
        assert!(task.chat.as_ref().unwrap().messages.is_empty());
        assert!(task.set_review(false));
        assert!(!task.finished);
        task.draft.clear();
        let serialized = serde_json::to_value(&*task).unwrap();
        assert!(serialized.get("draft").is_none());
        assert!(serialized.get("needs_review").is_none());
    }

    #[test]
    fn old_task_keeps_tab_and_all_runs_after_switch_and_restore() {
        let mut p = Project::new("/tmp".into());
        let mut task: Meta = serde_json::from_str(
            r#"{"agent":"claude-work","tool":"Claude · work","name":"Revisão"}"#,
        )
        .unwrap();
        assert!(task.preview_url.is_none());
        task.preview_url = Some("http://localhost:4173/revisao".into());
        assert_eq!(task.active_run(7).0, 7);
        task.add_run(
            11,
            AgentRun {
                agent: "codex".into(),
                tool: "Codex".into(),
            },
        );
        p.sessions.insert(7, task);
        p.dock.push_to_focused_leaf(7);
        let restored: Project = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        let mut m = restored.sessions[&7].clone();
        assert_eq!(
            m.preview_url.as_deref(),
            Some("http://localhost:4173/revisao")
        );
        assert_eq!(m.active_run(7).1.agent, "codex");
        m.select_run(7, 7);
        assert_eq!(m.active_run(7).1.agent, "claude-work");
        assert_eq!(m.runs(7).count(), 2);
        assert_eq!(m.name, "Revisão");
        assert!(restored.dock.find_tab(&7).is_some());
        assert!(restored.dock.find_tab(&11).is_none());
    }
    #[test]
    fn work_layout_tracks_selection_focus_dividers_and_project_without_chat_data() {
        let mut state = Workspace::default();
        assert!(state.work_layout().is_none());
        let mut project = Project::new("/tmp/a".into());
        for id in 1..=3 {
            project.dock.push_to_focused_leaf(id);
        }
        project.select(1);
        state.projects.push(project);
        let first = state.work_layout();
        state.projects[0].select(1);
        assert_eq!(state.work_layout(), first);
        state.projects[0].select(2);
        let second = state.work_layout();
        assert_ne!(second, first);
        state.projects[0].divide(3, Split::Right);
        state.projects[0].select(2);
        let left = state.work_layout();
        assert_ne!(left, second);
        state.projects[0].select(3);
        let right = state.work_layout();
        assert_ne!(right, left);
        let root = &mut state.projects[0].dock.main_surface_mut()[NodeIndex::root()];
        let Node::Horizontal { fraction, .. } = root else {
            panic!("expected a horizontal split");
        };
        *fraction = 0.35;
        let resized = state.work_layout();
        assert_ne!(resized, right);
        let restored: Workspace =
            serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        assert_eq!(restored.work_layout(), resized);
        state.projects.push(state.projects[0].clone());
        state.current = 1;
        assert_ne!(state.work_layout(), resized);
    }

    #[test]
    fn layout_round_trip_preserves_panes_tabs_and_focus() {
        let mut p = Project::new("/tmp".into());
        for id in 1..=4 {
            p.dock.push_to_focused_leaf(id);
        }
        p.divide(3, Split::Right);
        p.select(2);
        p.divide(2, Split::Below);
        let bytes = serde_json::to_vec(&p).unwrap();
        let restored: Project = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(restored.active(), Some(2));
        let visible = restored.visible_tasks().collect::<Vec<_>>();
        assert_eq!(visible.len(), 3);
        assert!(visible.contains(&2) && visible.contains(&3));
        for id in 1..=4 {
            assert_eq!(p.dock.find_tab(&id), restored.dock.find_tab(&id));
        }
        assert_eq!(bytes, serde_json::to_vec(&restored).unwrap());
    }
    #[test]
    fn removing_last_tab_round_trips_and_accepts_new_tab() {
        let mut p = Project::new("/tmp".into());
        p.dock.push_to_focused_leaf(5);
        p.dock.remove_tab(p.dock.find_tab(&5).unwrap());
        let mut restored: Project =
            serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
        assert_eq!(restored.active(), None);
        restored.dock.push_to_focused_leaf(6);
        restored.select(6);
        assert_eq!(restored.active(), Some(6));
    }

    #[test]
    fn standalone_chats_keep_their_own_directories_and_reopen_separately_from_projects() {
        let mut workspace = Workspace::default();
        let project = PathBuf::from("/repo");
        let standalone = PathBuf::from("/config/conversas");
        workspace.select_directory(project.clone());
        workspace.select_standalone(standalone.clone());
        let group = &mut workspace.projects[workspace.current];
        for (id, folder) in [(1, "primeira"), (2, "segunda")] {
            let runner = AgentRun {
                agent: "codex".into(),
                tool: "Codex CLI".into(),
            };
            let mut task = Meta::new(folder.into(), runner);
            task.local_dir = Some(standalone.join(folder));
            task.chat = Some(crate::chat::History::default());
            group.sessions.insert(id, task);
            group.select(id);
        }

        let mut restored: Workspace =
            serde_json::from_value(serde_json::to_value(workspace).unwrap()).unwrap();
        restored.select_directory(project);
        assert!(!restored.projects[restored.current].standalone);
        assert!(restored.projects[restored.current].sessions.is_empty());
        restored.select_standalone(standalone.clone());
        assert_eq!(restored.projects.len(), 2);
        let group = &restored.projects[restored.current];
        assert_eq!(group.active(), Some(2));
        assert_eq!(
            group.sessions[&1].directory(&group.dir),
            standalone.join("primeira")
        );
        assert_eq!(
            group.sessions[&2].directory(&group.dir),
            standalone.join("segunda")
        );
    }

    #[test]
    fn team_chats_are_isolated_and_only_an_idle_family_can_move() {
        use crate::team::{Run, State, Step, Template, room::Room};
        let team = Template {
            name: "Oficina".into(),
            steps: vec![Step {
                role: "QA".into(),
                agent: "codex".into(),
                instruction: "Validar".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut workspace = Workspace::default();
        let destination = PathBuf::from("/destino");
        workspace.select_directory(destination.clone());
        workspace.select_standalone("/conversas".into());
        let source = &mut workspace.projects[1];
        for id in 1..=4 {
            let mut task = Meta::new(
                format!("Chat {id}"),
                AgentRun {
                    agent: "codex".into(),
                    tool: "Codex CLI".into(),
                },
            );
            task.chat = Some(Default::default());
            if id < 3 {
                let mut room = Room::new(team.clone(), "codex".into());
                room.run = Some(Run::new(id, &team, "Mensagem", false).unwrap());
                room.draft = format!("rascunho {id}");
                task.team_chat = Some(room);
            } else if id == 3 {
                task.parent_task = Some(1);
            }
            source.sessions.insert(id, task);
        }
        source.team_run = Some(Run::new(4, &team, "Fluxo", false).unwrap());
        source.team_view_mut(Some(1)).unwrap().steps[0].task = Some(3);
        assert!(workspace.link_conversation(3, destination.clone()).is_err());
        let source = &mut workspace.projects[1];
        source.team_view_mut(Some(1)).unwrap().steps[0].state = State::Done;
        assert!(source.team_view(Some(2)).unwrap().active());
        assert!(source.team_view(None).unwrap().active());
        let room = source
            .sessions
            .get_mut(&1)
            .unwrap()
            .team_chat
            .as_mut()
            .unwrap();
        room.pending = true;
        assert!(workspace.link_conversation(1, destination.clone()).is_err());
        workspace.projects[1]
            .sessions
            .get_mut(&1)
            .unwrap()
            .team_chat
            .as_mut()
            .unwrap()
            .pending = false;
        assert_eq!(
            workspace.link_conversation(3, destination).unwrap(),
            BTreeSet::from([1, 3])
        );
        let mut saved: Workspace =
            serde_json::from_slice(&serde_json::to_vec(&workspace).unwrap()).unwrap();
        saved.interrupt_on_restore();
        let dest = &saved.projects[0];
        let source = &saved.projects[1];
        let moved = dest.team_view(Some(1)).unwrap();
        assert_eq!(moved.steps[0].state, State::Done);
        assert_eq!(moved.steps[0].task, Some(3));
        assert_eq!(
            dest.sessions[&1].team_chat.as_ref().unwrap().draft,
            "rascunho 1"
        );
        assert!(source.team_view(Some(1)).is_none());
        assert_eq!(
            source.team_view(Some(2)).unwrap().steps[0].state,
            State::Interrupted
        );
        assert_eq!(
            source.team_view(None).unwrap().steps[0].state,
            State::Interrupted
        );
    }

    #[test]
    fn linking_a_classic_flow_keeps_receipts_without_overwriting_the_destination_run() {
        use crate::team::{Run, State, Step, Template, history};
        let template = Template {
            name: "Oficina".into(),
            steps: vec![Step {
                role: "QA".into(),
                agent: "codex".into(),
                instruction: "Verificar".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut workspace = Workspace::default();
        let dest = PathBuf::from("/projeto");
        workspace.select_directory(dest.clone());
        workspace.projects[0].team_run =
            Some(Run::new(9, &template, "Em execução", false).unwrap());
        workspace.select_standalone("/avulsas".into());
        let source = &mut workspace.projects[1];
        for id in [1, 2] {
            let mut meta = Meta::new(
                format!("Chat {id}"),
                AgentRun {
                    agent: "codex".into(),
                    tool: "Codex CLI".into(),
                },
            );
            meta.chat = Some(Default::default());
            source.sessions.insert(id, meta);
        }
        for parent in [1, 2, 1] {
            let mut run = Run::new(parent, &template, "Exemplo", false).unwrap();
            run.steps[0].state = State::Done;
            history::replace(&mut source.team_run, &mut source.team_history, run);
        }
        workspace.link_conversation(1, dest).unwrap();
        let source = &workspace.projects[1];
        assert!(source.team_run.is_none());
        assert_eq!(source.team_history.len(), 1);
        assert_eq!(source.team_history[0].parent, 2);
        let dest = &workspace.projects[0];
        assert_eq!(dest.team_history.len(), 2);
        assert!(dest.team_history.iter().all(|r| r.parent == 1));
        assert_eq!(dest.team_run.as_ref().unwrap().parent, 9);
    }

    #[test]
    fn linking_moves_the_conversation_and_its_delegations_with_history() {
        let mut workspace = Workspace::default();
        let destination = PathBuf::from("/projects/destino");
        let origin = PathBuf::from("/config/conversas");
        workspace.select_directory(destination.clone());
        workspace.select_standalone(origin.clone());
        let group = &mut workspace.projects[1];
        for (id, parent) in [(1, None), (2, Some(1)), (3, None)] {
            let mut task = Meta::new(
                format!("Conversa {id}"),
                AgentRun {
                    agent: "codex".into(),
                    tool: "Codex CLI".into(),
                },
            );
            let mut history = crate::chat::History {
                native_session: Some(format!("sessão-antiga-{id}")),
                memory_key: Some(format!("memória-{id}")),
                ..Default::default()
            };
            history.append_user(format!("Mensagem {id}"), Some(100));
            task.parent_task = parent;
            task.local_dir = Some(origin.join(id.to_string()));
            task.chat = Some(history);
            group.sessions.insert(id, task);
            group.select(id);
        }
        assert_eq!(
            workspace.link_conversation(2, destination.clone()).unwrap(),
            BTreeSet::from([1, 2])
        );
        let restored: Workspace =
            serde_json::from_value(serde_json::to_value(workspace).unwrap()).unwrap();
        assert_eq!(restored.current, 0);
        let project = &restored.projects[0];
        assert_eq!(project.active(), Some(2));
        assert_eq!(project.sessions[&2].parent_task, Some(1));
        for id in [1, 2] {
            let task = &project.sessions[&id];
            let history = task.chat.as_ref().unwrap();
            assert_eq!(task.directory(&project.dir), destination);
            assert_eq!(task.previous_dir, Some(origin.join(id.to_string())));
            assert_eq!(history.messages[0].text, format!("Mensagem {id}"));
            assert_eq!(history.messages[0].sent_at, Some(100));
            assert_eq!(history.memory_key, Some(format!("memória-{id}")));
            assert!(history.native_session.is_none());
        }
        let source = &restored.projects[1];
        assert_eq!(source.sessions.keys().copied().collect::<Vec<_>>(), [3]);
        assert_eq!(source.dock.iter_all_tabs().count(), 1);
    }

    #[test]
    fn reopening_a_folder_restores_its_last_closed_chat_and_keeps_other_chats_selectable() {
        let mut workspace = Workspace::default();
        workspace.open(Path::new("/tmp")).unwrap();
        let project = &mut workspace.projects[0];
        for (id, name) in [(1, "Primeira conversa"), (2, "Segunda conversa")] {
            let runner = AgentRun {
                agent: "codex".into(),
                tool: "Codex CLI".into(),
            };
            let mut history = crate::chat::History {
                agent: runner.agent.clone(),
                caption: runner.tool.clone(),
                ..Default::default()
            };
            history.append("Você".into(), name.into());
            let mut task = Meta::new(name.into(), runner);
            task.chat = Some(history);
            project.sessions.insert(id, task);
            project.select(id);
        }
        project.sessions.get_mut(&1).unwrap().finished = true;
        project.close_tab(2);
        project.close_tab(1);
        assert_eq!(project.active(), None);
        workspace.open(Path::new("/")).unwrap();
        assert!(workspace.projects[workspace.current].sessions.is_empty());

        let mut restored: Workspace =
            serde_json::from_value(serde_json::to_value(&workspace).unwrap()).unwrap();
        restored.open(Path::new("/tmp/.")).unwrap();
        let project = &mut restored.projects[restored.current];
        assert_eq!(project.active(), Some(1));
        assert!(project.sessions[&1].finished);
        assert_eq!(project.dock.iter_all_tabs().count(), 1);
        assert_eq!(
            project.sessions[&1].chat.as_ref().unwrap().messages[0].text,
            "Primeira conversa"
        );
        project.select(2);
        project.select(2);
        assert_eq!(project.active(), Some(2));
        assert_eq!(project.dock.iter_all_tabs().count(), 2);
        assert_eq!(
            project.sessions[&2].chat.as_ref().unwrap().messages[0].text,
            "Segunda conversa"
        );
    }
}
