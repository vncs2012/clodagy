use super::*;
use crate::{
    chat::{History, activity::State as ChildState},
    team::{Receipt, skill},
    ui::{conversation::Conversation, style::Icon},
};
use egui::{Color32, Sense, vec2};
use execution::native;

const GROUP_RAIL: f32 = 220.;
const ROUND_RAIL: f32 = 262.;
const SHORT_RAIL_HEIGHT: f32 = 820.;
const RAIL_ACTION_HEIGHT: f32 = 34.;
const RAIL_DIVIDER_HEIGHT: f32 = 6.;

fn pin_room_actions(screen_height: f32, compact: bool, has_room: bool) -> bool {
    has_room && !compact && screen_height < SHORT_RAIL_HEIGHT
}

// Keep the heading and its first item together at the initial scroll position.
// available_height is measured in content coordinates, independent of scrolling.
fn rail_section(ui: &mut Ui, pinned: bool, gap: f32, first_item_height: f32) {
    let remaining = ui.available_height();
    if pinned && remaining < first_item_height {
        ui.add_space(remaining);
    }
    ui.add_space(gap);
    ui.separator();
}

#[derive(Default)]
pub(in crate::ui::teams::page) struct Layout {
    pub(super) people: people::Panel,
    pub agent: Option<Member>,
    pub markdown: egui_commonmark::CommonMarkCache,
    pub(super) git_preview: Option<Box<crate::ui::history_git::Form>>,
    pub reply_task: Option<u64>,
    pub groups_open: bool,
    // Session-local only. Never persist a decision, a draft or a pending action here.
    room_tabs: BTreeMap<u64, Tab>,
    pub round_hidden: bool,
    pub round_expanded: bool,
    skill: Option<(PathBuf, Result<Vec<String>, String>)>,
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::ui::teams::page) enum Member {
    Coordinator,
    Role(usize),
    Native(String),
}

impl Layout {
    pub(in crate::ui::teams::page) fn last_tab(&self, room: Option<u64>) -> Tab {
        room.and_then(|id| self.room_tabs.get(&id).copied())
            .unwrap_or_default()
    }

    pub(super) fn remember_tab(&mut self, room: Option<u64>, tab: Tab) {
        if let Some(id) = room
            && self.agent.is_none()
            && self.last_tab(room) != tab
        {
            self.room_tabs.insert(id, tab);
        }
    }

    pub(in crate::ui::teams::page) fn reset_selection(&mut self) {
        self.people = Default::default();
        self.git_preview = None;
        self.agent = None;
        self.reply_task = None;
        self.groups_open = false;
        self.round_expanded = false;
    }
}

fn member_label(key: &str) -> String {
    if !key.contains('-') || key.contains(char::is_whitespace) {
        return key.to_owned();
    }
    key.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut letters = part.chars();
            let first = letters.next().unwrap();
            match part {
                "qa" => "QA".to_owned(),
                "junior" => "Júnior".to_owned(),
                "senior" => "Sênior".to_owned(),
                _ => first.to_uppercase().chain(letters).collect(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn native_step(run: Option<&Run>) -> Option<(&Path, &Receipt)> {
    let run = run?;
    run.plan
        .iter()
        .zip(&run.steps)
        .find_map(|(step, receipt)| step.skill_entry.as_deref().map(|path| (path, receipt)))
}

// A project execution and a chat share a workspace. Borrow the original
// receipts directly, without moving a live run or creating a second controller.
#[derive(Clone, Copy)]
struct Roster<'a> {
    name: &'a str,
    steps: &'a [Step],
    coordinator: &'a str,
    run: Option<&'a Run>,
    room: Option<&'a Room>,
}

impl<'a> From<&'a Room> for Roster<'a> {
    fn from(room: &'a Room) -> Self {
        Self {
            name: &room.team.name,
            steps: &room.team.steps,
            coordinator: &room.coordinator,
            run: room.run.as_ref(),
            room: Some(room),
        }
    }
}

impl<'a> Roster<'a> {
    fn project(project: &'a crate::workspace::Project, id: u64, room: Option<u64>) -> Option<Self> {
        if let Some(room_id) = room {
            return project
                .sessions
                .get(&room_id)?
                .team_chat
                .as_ref()
                .map(Self::from);
        }
        let run = project.team_run.as_ref().filter(|r| r.parent == id)?;
        let coordinator = project
            .sessions
            .get(&id)
            .and_then(|m| m.chat.as_ref())
            .map_or("", |h| h.agent.as_str());
        Some(Self {
            name: &run.name,
            steps: &run.plan,
            coordinator,
            run: Some(run),
            room: None,
        })
    }
    fn native(self) -> bool {
        self.steps.iter().any(|s| s.skill_entry.is_some())
    }
}

fn role_receipt(room: Roster<'_>, index: usize) -> Option<(usize, &Receipt)> {
    let role = room.steps.get(index)?;
    let run = room.run?;
    if run.steps.iter().any(|s| s.room_member.is_some()) {
        return run
            .steps
            .iter()
            .enumerate()
            .find(|(_, s)| s.room_member == Some(index));
    }
    if run.plan.as_slice() == room.steps {
        return run.steps.get(index).map(|receipt| (index, receipt));
    }
    if room
        .steps
        .iter()
        .filter(|step| step.role == role.role)
        .count()
        != 1
    {
        return None;
    }
    let mut matching = run
        .steps
        .iter()
        .enumerate()
        .filter(|(_, s)| s.role == role.role);
    let matched = matching.next()?;
    matching.next().is_none().then_some(matched)
}

// The stage's live task follows the agent currently working so Stop and
// approvals reach it. The roster must keep each role's own transcript.
fn role_task(room: Roster<'_>, index: usize) -> Option<(u64, Option<State>)> {
    let role = &room.steps.get(index)?.role;
    if let Some((_, receipt)) = role_receipt(room, index)
        && let Some(task) = receipt.owner_task()
    {
        return Some((task, Some(receipt.state)));
    }
    helper_task(&room.run?.steps, role)
}

fn helper_task(steps: &[Receipt], role: &str) -> Option<(u64, Option<State>)> {
    steps.iter().rev().find_map(|step| {
        let link = step.consultations.iter().find(|link| link.role == role)?;
        let state = (step.task == Some(link.task)).then_some(step.state);
        Some((link.task, state))
    })
}

fn previous_role_task(steps: &[Receipt], index: usize, role: &str) -> Option<u64> {
    let mut roles = steps
        .iter()
        .filter(|s| s.room_member.map_or(s.role == role, |i| i == index));
    let Some(receipt) = roles.next() else {
        return helper_task(steps, role).map(|(id, _)| id);
    };
    roles
        .next()
        .is_none()
        .then(|| receipt.owner_task())
        .flatten()
}

fn frame(ui: &Ui) -> egui::Frame {
    let light = !ui.visuals().dark_mode;
    egui::Frame::new().fill(style::rail(light)).inner_margin(11)
}

fn rail_row(
    ui: &mut Ui,
    selected: bool,
    icon: Icon,
    title: &str,
    detail: Option<&str>,
    status: Option<(Color32, &str)>,
) -> egui::Response {
    let light = !ui.visuals().dark_mode;
    let text_color = ui.visuals().strong_text_color();
    let muted = style::muted(light);
    let accent = style::accent(light);
    let height = if detail.is_some() { 43. } else { 33. };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, title)
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let p = ui.painter();
    if selected || response.hovered() || response.has_focus() {
        let fill = if selected {
            style::surface(light).lerp_to_gamma(accent, if light { 0.12 } else { 0.19 })
        } else {
            style::surface(light)
        };
        p.rect_filled(rect, 7, fill);
    }
    if response.has_focus() {
        p.rect_stroke(rect, 7, (1., accent), egui::StrokeKind::Inside);
    }
    let at = egui::pos2(rect.left() + 16., rect.center().y);
    if selected {
        p.rect_filled(
            egui::Rect::from_center_size(egui::pos2(rect.left() + 1.5, at.y), vec2(3., 17.)),
            2,
            accent,
        );
    }
    let ink = if selected || response.hovered() {
        accent
    } else {
        muted
    };
    style::draw_icon(p, at, icon, ink);
    let left = rect.left() + 34.;
    let width = (rect.right() - left - if status.is_some() { 20. } else { 5. }).max(0.);
    let label = |value: &str, y: f32, font: egui::FontId, color| {
        let mut job = egui::text::LayoutJob::simple_singleline(value.to_owned(), font, color);
        job.wrap.max_width = width.max(1.);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = p.layout_job(job);
        p.galley(egui::pos2(left, y), galley, color);
    };
    let title_font = if selected {
        style::title_font(13.)
    } else {
        egui::FontId::proportional(13.)
    };
    let title_y = rect.center().y - if detail.is_some() { 15. } else { 9. };
    label(title, title_y, title_font, text_color);
    if let Some(info) = detail {
        label(info, title_y + 17., egui::FontId::proportional(11.), muted);
    }
    if let Some((color, _)) = status {
        p.circle_filled(egui::pos2(rect.right() - 10., at.y), 3., color);
    }
    if let Some((_, status)) = status {
        response.on_hover_text(format!("{title}\n{status}"))
    } else {
        response.on_hover_text(title)
    }
}

impl App {
    pub(in crate::ui::teams::page) fn group_rail(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        room: Option<u64>,
    ) {
        egui::SidePanel::left("team-group-rail")
            .exact_width(GROUP_RAIL)
            .resizable(false)
            .frame(frame(ui))
            .show_inside(ui, |ui| self.team_rail(ui, editor, room, false));
    }

    pub(in crate::ui::teams::page) fn team_rail(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        id: Option<u64>,
        compact: bool,
    ) {
        let mut choice = None;
        let mut execution = None;
        let mut preferences = false;
        let mut new_room = false;
        let mut manage_teams = false;
        let mut coordinator = false;
        let index = self.state.current;
        let room =
            id.and_then(|id| Roster::project(self.state.projects.get(index)?, id, editor.room));
        let pin_actions =
            pin_room_actions(ui.ctx().screen_rect().height(), compact, room.is_some());
        if pin_actions {
            // Leave a visible hint of the rooms and roles below the fold.
            let scroll = &mut ui.spacing_mut().scroll;
            scroll.floating_allocated_width = 5.;
            scroll.dormant_handle_opacity = 0.38;
        }
        egui::ScrollArea::vertical()
            .id_salt(("team-rail-scroll", id, compact))
            .auto_shrink([false, compact])
            .max_height(if compact {
                250.
            } else if pin_actions {
                // The gaps on both sides of the divider belong to the footer.
                ui.available_height()
                    - RAIL_ACTION_HEIGHT
                    - RAIL_DIVIDER_HEIGHT
                    - 2. * ui.spacing().item_spacing.y
            } else {
                f32::INFINITY
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                if let Some(room) = room {
                    style::settings_card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            egui::Label::new(RichText::new(room.name).font(style::title_font(15.)))
                                .truncate(),
                        );
                    });
                    ui.add_space(5.);
                    ui.strong("Sala");
                    for (tab, icon, title) in [
                        (Tab::Summary, Icon::Dashboard, "Resumo"),
                        (Tab::Chat, Icon::Chat, "Conversa"),
                        (Tab::Board, Icon::Workspace, "Quadro"),
                        (Tab::Flow, Icon::SplitRight, "Fluxo"),
                        (Tab::Activity, Icon::Clock, "Atividade"),
                        (Tab::History, Icon::Check, "Histórico"),
                        (Tab::People, Icon::Subagents, "Pessoas"),
                    ] {
                        let selected = editor.tab == tab && editor.workspace.agent.is_none();
                        if rail_row(ui, selected, icon, title, None, None).clicked() {
                            editor.tab = tab;
                            editor.workspace.agent = None;
                            editor.error = None;
                        }
                    }
                    if room.room.is_some() {
                        let unread = room.room.map_or(0, |room| room.mailbox.unread());
                        let caption = match unread {
                            0 => None,
                            1 => Some("1 mensagem nova".to_owned()),
                            _ => Some(format!("{unread} mensagens novas")),
                        };
                        if rail_row(
                            ui,
                            editor.tab == Tab::Messages && editor.workspace.agent.is_none(),
                            Icon::Chat,
                            "Mensagens",
                            caption.as_deref(),
                            (unread > 0).then_some((
                                style::accent(!ui.visuals().dark_mode),
                                "Novas mensagens",
                            )),
                        )
                        .clicked()
                        {
                            editor.tab = Tab::Messages;
                            editor.workspace.agent = None;
                            editor.error = None;
                        }
                    }
                    if rail_row(
                        ui,
                        editor.workspace.agent.is_some(),
                        Icon::Agents,
                        "Agentes",
                        (!pin_actions).then_some("Orquestrador e papéis"),
                        None,
                    )
                    .clicked()
                    {
                        editor.tab = Tab::Chat;
                        editor.workspace.agent = Some(Member::Coordinator);
                        editor.error = None;
                    }
                    if rail_row(
                        ui,
                        false,
                        Icon::Folder,
                        "Biblioteca",
                        (!pin_actions).then_some("Equipes salvas"),
                        None,
                    )
                    .clicked()
                    {
                        editor.room = None;
                        editor.show_run = false;
                        editor.library = true;
                        editor.tab = Tab::Chat;
                        editor.focus_step = None;
                        editor.workspace.reset_selection();
                    }
                    rail_section(ui, pin_actions, 6., 94.);
                    if !pin_actions {
                        new_room = rail_row(
                            ui,
                            false,
                            Icon::Plus,
                            "Nova conversa",
                            Some("Abrir uma sala de equipe"),
                            None,
                        )
                        .clicked();
                        manage_teams = rail_row(
                            ui,
                            false,
                            Icon::Settings,
                            "Gerenciar equipes",
                            Some("Editar e organizar a biblioteca"),
                            None,
                        )
                        .clicked();
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.;
                    ui.spacing_mut().button_padding.x = 6.;
                    ui.strong("Conversas");
                    editor.overview.button(ui);
                });
                for (project_index, project) in self.state.projects.iter().enumerate() {
                    let mut conversations = project
                        .sessions
                        .iter()
                        .rev()
                        .filter_map(|(&task, meta)| {
                            if meta.team_finished() {
                                return None;
                            }
                            meta.team_chat.as_ref().map(|room| (task, meta, room))
                        })
                        .peekable();
                    if conversations.peek().is_none() {
                        continue;
                    }
                    let project_name = if project.standalone {
                        "Sem projeto".into()
                    } else {
                        project.name()
                    };
                    ui.add(egui::Label::new(RichText::new(&project_name).weak()).truncate())
                        .on_hover_text(project_name);
                    for (task, meta, room) in conversations {
                        let state = room.run.as_ref().map(|r| self.conversation_status(r));
                        let unread = room.mailbox.unread();
                        let unread_label = match unread {
                            0 => None,
                            1 => Some("1 mensagem nova".to_owned()),
                            _ => Some(format!("{unread} mensagens novas")),
                        };
                        let selected = editor.room == Some(task)
                            && project_index == index
                            && editor.workspace.agent.is_none();
                        let row = rail_row(
                            ui,
                            selected,
                            Icon::Chat,
                            &meta.name,
                            unread_label.as_deref(),
                            state.map(|(status, s)| (state_color(ui, s), status)),
                        );
                        if let Some(label) = unread_label {
                            row.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::SelectableLabel,
                                    true,
                                    selected,
                                    format!("{} · {label}", meta.name),
                                )
                            });
                        }
                        if row.clicked() {
                            choice = Some((project_index, task));
                        }
                    }
                }
                // A flow stays available next to the rooms, even after completion.
                for (project_index, project) in self.state.projects.iter().enumerate() {
                    if let Some(run) = &project.team_run
                        && !project
                            .sessions
                            .get(&run.parent)
                            .is_some_and(|m| m.team_finished())
                    {
                        let (label, state) = self.conversation_status(run);
                        let selected = editor.show_run
                            && editor.room.is_none()
                            && id == Some(run.parent)
                            && index == project_index;
                        if rail_row(
                            ui,
                            selected && editor.workspace.agent.is_none(),
                            Icon::Subagents,
                            &run.name,
                            Some(&format!("{} · {label}", project.name())),
                            Some((state_color(ui, state), label)),
                        )
                        .clicked()
                        {
                            execution = Some((project_index, run.parent));
                        }
                    }
                }
                if id.is_none() && !editor.library {
                    ui.add_space(9.);
                    ui.separator();
                    ui.strong("Equipes salvas");
                    if self.state.teams.is_empty() {
                        ui.weak("Salve a primeira equipe na biblioteca.");
                    }
                    for (i, template) in self.state.teams.iter().enumerate() {
                        let count = template.steps.len();
                        let caption = if template.runs_skill() {
                            "Fluxo da skill".to_owned()
                        } else if count == 1 {
                            "1 papel".to_owned()
                        } else {
                            format!("{count} papéis")
                        };
                        if rail_row(
                            ui,
                            editor.selected == Some(i),
                            Icon::Agents,
                            &template.name,
                            Some(&caption),
                            None,
                        )
                        .clicked()
                        {
                            editor.load(Some(i), template.clone());
                            editor.focus_step = None;
                        }
                    }
                }
                if let Some(room) = room {
                    rail_section(ui, pin_actions, 9., 82.);
                    ui.strong("Agentes");
                    coordinator = self.team_roster(ui, editor, room);
                }
                if !editor.library {
                    rail_section(ui, pin_actions, 10., 74.);
                    ui.strong("Supervisão");
                    if id.is_some()
                        && rail_row(
                            ui,
                            editor.tab == Tab::Board && editor.workspace.agent.is_none(),
                            Icon::Subagents,
                            "Quadro e autonomia",
                            None,
                            None,
                        )
                        .clicked()
                    {
                        editor.workspace.reset_selection();
                        editor.tab = Tab::Board;
                    }
                    let permission = match &self.remote {
                        Some(server) if server.team_control.enabled() => "Decisões autorizadas",
                        Some(_) => "Somente acompanhamento",
                        None => "Acesso remoto desligado",
                    };
                    if rail_row(
                        ui,
                        false,
                        Icon::Chat,
                        "Pelo celular",
                        Some(permission),
                        None,
                    )
                    .clicked()
                    {
                        preferences = true;
                    }
                }
            });
        if pin_actions {
            ui.add(egui::Separator::default().spacing(RAIL_DIVIDER_HEIGHT));
            ui.horizontal(|ui| {
                let width = ui.available_width() - 32. - ui.spacing().item_spacing.x;
                new_room = ui
                    .add_sized(
                        [width, RAIL_ACTION_HEIGHT],
                        style::secondary("+ Nova conversa"),
                    )
                    .on_hover_text("Abrir uma sala de equipe")
                    .clicked();
                manage_teams =
                    style::icon_button(ui, Icon::Settings, "Gerenciar equipes", false).clicked();
            });
        }
        if coordinator && let Some(id) = editor.room {
            editor.workspace.reset_selection();
            editor.tab = Tab::Chat;
            editor.focus_chat = true;
            editor.error = None;
            if !self.state.projects[index].sessions[&id].team_finished()
                && let Some(room) = self.room_data_mut(index, id)
                && !coordinator_selected(room)
            {
                room.draft = address_draft(room, "");
                self.dirty = true;
            }
        }
        if preferences {
            self.page = crate::ui::Page::Preferences;
        }
        if manage_teams {
            editor.managing = true;
        }
        if let Some((index, id)) = choice {
            if index == self.state.current && editor.room == Some(id) {
                editor.workspace.reset_selection();
                editor.tab = Tab::Chat;
            } else {
                self.enter_room(editor, index, id, true);
            }
            ui.ctx().request_repaint();
        }
        if let Some((index, parent)) = execution {
            self.enter_room(editor, index, parent, false);
            editor.show_run = true;
            editor.tab = self.state.projects[index]
                .team_run
                .as_ref()
                .map_or(Tab::Chat, Tab::for_run);
            ui.ctx().request_repaint();
        }
        if new_room {
            self.setup_group(editor, editor.room);
            ui.ctx().request_repaint();
        }
    }

    // Return to the room composer when the orchestrator is selected.
    // Project executions keep their separate, read-only transcript.
    fn team_roster(&self, ui: &mut Ui, editor: &mut Editor, room: Roster<'_>) -> bool {
        let accent = style::accent(!ui.visuals().dark_mode);
        let native_room = room.native();
        let current = native_step(room.run).and_then(|(_, step)| step.task);
        let coordinator = room
            .steps
            .first()
            .filter(|_| native_room)
            .map_or(room.coordinator, |step| step.agent.as_str());
        let profile = self
            .catalog
            .agents
            .iter()
            .find(|agent| agent.id == coordinator)
            .map(Agent::caption);
        let selected = matches!(&editor.workspace.agent, Some(Member::Coordinator))
            || (editor.workspace.agent.is_none()
                && editor.tab == Tab::Chat
                && room.room.is_some_and(coordinator_selected));
        if rail_row(
            ui,
            selected,
            Icon::Subagents,
            "Orquestrador",
            profile.as_deref(),
            None,
        )
        .clicked()
        {
            if room.room.is_some() {
                return true;
            }
            select_member(editor, Member::Coordinator);
        }
        if !native_room {
            for (index, step) in room.steps.iter().enumerate() {
                let chosen = editor.workspace.agent == Some(Member::Role(index));
                let status = role_receipt(room, index)
                    .map(|(_, s)| s.state)
                    .or_else(|| role_task(room, index)?.1)
                    .map(|state| (state_color(ui, state), state.label()));
                let profile = self
                    .catalog
                    .agents
                    .iter()
                    .find(|agent| agent.id == step.agent)
                    .map(Agent::caption);
                if rail_row(
                    ui,
                    chosen,
                    Icon::Agents,
                    &step.role,
                    profile.as_deref(),
                    status,
                )
                .clicked()
                {
                    select_member(editor, Member::Role(index));
                }
            }
            return false;
        }

        let Some(entry) = room.steps.iter().find_map(|step| step.skill_entry.as_ref()) else {
            return false;
        };
        if editor
            .workspace
            .skill
            .as_ref()
            .is_none_or(|(path, _)| path != entry)
        {
            // Cache only the roster, so painting the sidebar does not keep Markdown bodies around.
            let roles = skill::read(entry).map(|skill| {
                let mut seen = std::collections::HashSet::new();
                skill
                    .roles
                    .into_iter()
                    .filter_map(|role| {
                        seen.insert(role.name.to_ascii_lowercase())
                            .then_some(role.name)
                    })
                    .collect()
            });
            editor.workspace.skill = Some((entry.clone(), roles));
        }
        let loaded = &editor.workspace.skill.as_ref().unwrap().1;
        let mut roster: Vec<_> = loaded
            .as_ref()
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        let live = current
            .and_then(|id| self.chats.get(&id))
            .map_or(&[][..], Conversation::team_children);
        let saved = current
            .and_then(|id| self.state.projects[self.state.current].sessions.get(&id))
            .and_then(|meta| meta.chat.as_ref())
            .into_iter()
            .flat_map(|h| h.subagent_results.iter());
        let mut recorded = std::collections::BTreeMap::new();
        for result in saved {
            let label = match result.outcome {
                Outcome::Completed => (state_color(ui, State::Done), "Concluído"),
                Outcome::Interrupted => (state_color(ui, State::Interrupted), "Interrompido"),
                Outcome::Failed => (state_color(ui, State::Failed), "Falhou"),
            };
            let key = native::saved_member_key(result);
            recorded.insert(key.to_ascii_lowercase(), (key, label));
        }
        for child in live {
            let key = native::member_key(child);
            let color = match child.state {
                ChildState::Decision => ui.visuals().warn_fg_color,
                ChildState::Failed => ui.visuals().error_fg_color,
                ChildState::Done => state_color(ui, State::Done),
                _ => accent,
            };
            let normalized = key.to_ascii_lowercase();
            if child.state.active()
                || child.state == ChildState::Decision
                || !recorded.contains_key(&normalized)
            {
                recorded.insert(normalized, (key, (color, child.state.label())));
            }
        }
        for (key, _) in recorded.values() {
            if !key.is_empty() && !roster.iter().any(|name| name.eq_ignore_ascii_case(key)) {
                roster.push(key);
            }
        }
        if let Err(error) = loaded {
            ui.weak("Papéis da skill indisponíveis")
                .on_hover_text(error);
        }
        let mut chosen = None;
        for key in roster {
            let selected = matches!(&editor.workspace.agent, Some(Member::Native(name)) if name.eq_ignore_ascii_case(key));
            let observed = recorded
                .get(&key.to_ascii_lowercase())
                .map(|(_, status)| *status);
            let detail = observed.map(|(_, label)| label).or(Some("Papel da skill"));
            if rail_row(
                ui,
                selected,
                Icon::Agents,
                &member_label(key),
                detail,
                observed,
            )
            .clicked()
            {
                chosen = Some(key.to_owned());
            }
        }
        if let Some(key) = chosen {
            select_member(editor, Member::Native(key));
        }
        false
    }

    pub(super) fn round_rail(&mut self, ui: &mut Ui, editor: &mut Editor, id: u64) {
        egui::SidePanel::right("team-round-rail")
            .exact_width(ROUND_RAIL)
            .resizable(false)
            .frame(frame(ui))
            .show_inside(ui, |ui| self.round_panel(ui, editor, id, false));
    }

    pub(super) fn round_panel(&mut self, ui: &mut Ui, editor: &mut Editor, id: u64, compact: bool) {
        let mut close = false;
        let mut go_flow = false;
        let mut open_task = None;
        let mut review_plan = false;
        let Some(room) = Roster::project(&self.state.projects[self.state.current], id, editor.room)
        else {
            return;
        };
        egui::ScrollArea::vertical()
            .id_salt(("team-round-scroll", id, compact))
            .auto_shrink([false, compact])
            .max_height(if compact { 350. } else { f32::INFINITY })
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Acompanhar rodada").font(style::title_font(16.)));
                    if !compact && ui.small_button("Recolher").clicked() {
                        close = true;
                    }
                });
                if matches!(self.teams.pending.get(&id), Some(Pending::Review(_))) {
                    ui.colored_label(ui.visuals().warn_fg_color, "Plano aguardando confirmação");
                    review_plan = ui.button("Revisar plano").clicked();
                    ui.add_space(6.);
                }
                let Some(run) = room.run else {
                    if review_plan {
                        return;
                    }
                    ui.weak(if room.room.is_some_and(|r| r.pending) {
                        "O próximo passo aparece após a revisão do plano."
                    } else {
                        "O andamento aparece aqui ao iniciar uma rodada."
                    });
                    return;
                };
                let (label, state) = self.conversation_status(run);
                ui.colored_label(state_color(ui, state), label);
                ui.add(egui::Label::new(excerpt(&run.goal, 220)).wrap())
                    .on_hover_text(&run.goal);
                let decision = run.steps.iter().enumerate().find(|(_, step)| {
                    step.state == State::AwaitingApproval
                        || (step.state == State::AwaitingVerdict && !acceptance::checking(step))
                });
                if let Some(task) = run.steps.iter().find_map(|step| {
                    let task = step.task?;
                    let chat = self.chats.get(&task)?;
                    chat.approval_description().map(|_| task)
                }) && ui.button("Revisar solicitação da CLI").clicked()
                {
                    open_task = Some(task);
                }
                if ui
                    .button(if decision.is_some() {
                        "Revisar decisão no fluxo"
                    } else {
                        "Ver fluxo"
                    })
                    .clicked()
                {
                    if let Some((i, _)) = decision {
                        editor.focus_step = Some(i);
                    }
                    go_flow = true;
                }
                ui.separator();
                let project = &self.state.projects[self.state.current];
                if let Some((entry, step)) = native_step(Some(run)) {
                    let history = step
                        .task
                        .and_then(|id| project.sessions.get(&id))
                        .and_then(|meta| meta.chat.as_ref());
                    let current = step.task.and_then(|id| self.chats.get(&id));
                    native::sidebar(ui, run.parent, step, entry, current, history);
                    return;
                }
                let total = run.steps.len();
                let done = run
                    .steps
                    .iter()
                    .filter(|step| step.state == State::Done)
                    .count();
                if total > 0 {
                    ui.add(
                        egui::ProgressBar::new(done as f32 / total as f32)
                            .text(format!("{done} de {total} concluídas")),
                    );
                }
                let previous = editor.focus_step;
                let mut selected = previous
                    .filter(|i| *i < total)
                    .or_else(|| {
                        run.steps
                            .iter()
                            .position(|s| s.state.pending() || s.state == State::Running)
                    })
                    .unwrap_or(0);
                let before = selected;
                for (i, step) in run.steps.iter().enumerate() {
                    native::phase_row(ui, &mut selected, i, step, None);
                }
                if selected != before {
                    editor.focus_step = Some(selected);
                }
                if let Some(step) = run.steps.get(selected) {
                    ui.separator();
                    ui.add(egui::Label::new(dependencies(&step.after)).wrap());
                    if let Some(helper) = step.active_helper() {
                        ui.label(format!("Apoio de {}", helper.role));
                    }
                    if let Some(task) = step.task
                        && ui.small_button("Ver agente").clicked()
                    {
                        if step.active_helper().is_some() {
                            open_task = Some(task);
                        } else if room.native() {
                            editor.workspace.agent = Some(Member::Coordinator);
                        } else {
                            editor.workspace.agent = (0..room.steps.len())
                                .find(|&i| {
                                    role_receipt(room, i).is_some_and(|(_, r)| r.task == Some(task))
                                })
                                .map(Member::Role);
                        }
                    }
                }
            });
        if close {
            editor.workspace.round_hidden = true;
        }
        if go_flow {
            editor.workspace.agent = None;
            editor.tab = Tab::Flow;
        }
        if review_plan {
            editor.workspace.agent = None;
            editor.tab = Tab::Chat;
        }
        if let Some(task) = open_task {
            self.open_inbox_task(task);
        }
    }

    pub(super) fn agent_page(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        id: u64,
        member: &Member,
    ) {
        let index = self.state.current;
        let Some(room) = Roster::project(&self.state.projects[index], id, editor.room) else {
            return;
        };
        let native = native_step(room.run).and_then(|(_, step)| step.task);
        let (name, task, status, role) = match member {
            Member::Native(name) => (member_label(name), native, None, None),
            Member::Role(i) => {
                let Some(step) = room.steps.get(*i) else {
                    return;
                };
                let current = role_task(room, *i);
                let task = current
                    .map(|(id, _)| id)
                    .or_else(|| {
                        room.room?
                            .agents
                            .iter()
                            .find(|s| s.member == *i)
                            .map(|s| s.task)
                    })
                    .or_else(|| {
                        room.room?
                            .history
                            .iter()
                            .rev()
                            .find_map(|run| previous_role_task(&run.steps, *i, &step.role))
                    });
                (
                    step.role.clone(),
                    task,
                    current
                        .and_then(|(_, state)| state)
                        .or_else(|| role_receipt(room, *i).map(|(_, s)| s.state)),
                    Some(*i),
                )
            }
            Member::Coordinator => ("Orquestrador".into(), native.or(Some(id)), None, None),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(name).font(style::title_font(20.)));
            if let Some(status) = status {
                ui.colored_label(state_color(ui, status), status.label());
            }
            if ui.button("Voltar ao grupo").clicked() {
                editor.workspace.agent = None;
            }
        });
        ui.separator();
        if let Member::Native(name) = member {
            if let Some(task) = task {
                native::member(self, ui, task, name, &mut editor.workspace.markdown);
            } else {
                ui.weak("As mensagens aparecem quando a CLI delegar trabalho a este papel.");
            }
            return;
        }
        let mut open = false;
        let mut compose = false;
        let saved = room
            .room
            .and_then(|r| r.agents.iter().find(|s| Some(s.member) == role));
        let mut forget = false;
        ui.horizontal_wrapped(|ui| {
            if task.is_some() {
                open = ui.button("Abrir conversa na CLI").clicked();
            }
            if role.is_some() && room.room.is_some() {
                compose = ui.button("Escrever para este papel").clicked();
            }
            if let Some(session) = saved {
                forget = ui.add_enabled(self.team_message_blocked(index, id).is_none(),
                        egui::Button::new("Desvincular conversa"))
                    .on_hover_text(format!("A próxima rodada começará uma conversa nova. As {} mensagens anteriores continuam no histórico.", session.messages))
                    .clicked();
            }
        });
        if forget {
            self.room_data_mut(index, id)
                .unwrap()
                .agents
                .retain(|s| Some(s.member) != role);
            self.dirty = true;
        }
        if let Some(role) = role.filter(|_| compose) {
            let room = self.room_data_mut(index, id).unwrap();
            room.draft = address_draft(room, &format!("@{} ", role + 1));
            self.dirty = true;
            editor.workspace.agent = None;
            editor.focus_chat = true;
        }
        if let Some(id) = task.filter(|_| open) {
            self.open_inbox_task(id);
            return;
        }
        let Some(task) = task else {
            ui.weak("A conversa aparece quando este papel participar de uma rodada.");
            return;
        };
        let history = self.state.projects[index]
            .sessions
            .get(&task)
            .and_then(|meta| meta.chat.as_ref());
        let author = if role.is_some() {
            timeline::Author::Member
        } else {
            timeline::Author::Coordinator
        };
        let action = ui
            .push_id(("agent-conversation", id, role), |ui| {
                agent_timeline(
                    ui,
                    task,
                    author,
                    history,
                    self.chats.get(&task),
                    &mut editor.workspace.markdown,
                )
            })
            .inner;
        if let Some(action) = action {
            action.apply(self, ui.ctx());
        }
    }
}

fn select_member(editor: &mut Editor, member: Member) {
    editor.workspace.agent = Some(member);
    editor.workspace.groups_open = false;
    editor.tab = Tab::Chat;
    editor.error = None;
}

fn agent_timeline(
    ui: &mut Ui,
    task: u64,
    author: timeline::Author,
    history: Option<&History>,
    current: Option<&Conversation>,
    cache: &mut egui_commonmark::CommonMarkCache,
) -> Option<timeline::Action> {
    let mut entries = agent_entries(history, author);
    if let Some(current) = current {
        let preview = current.team_preview();
        if !preview.is_empty() {
            entries.push(timeline::Entry {
                attachments: vec![],
                author,
                name: "Resposta em andamento".into(),
                text: preview,
                task: None,
                state: Some(State::Running),
                time: None,
            });
        }
    }
    if entries.is_empty() {
        ui.weak("Nenhuma mensagem registrada nesta conversa.");
        return None;
    }
    timeline::show(
        ui,
        task,
        &entries,
        ui.available_height().max(160.),
        cache,
        timeline::View::Paginated,
    )
}

fn agent_entries(history: Option<&History>, author: timeline::Author) -> Vec<timeline::Entry> {
    use timeline::{Author, Entry};
    history
        .into_iter()
        .flat_map(|history| {
            history.messages.iter().filter_map(move |message| {
                let text = history.visible_message(message);
                if text.trim().is_empty() && message.attachments.is_empty() {
                    return None;
                }
                Some(Entry {
                    attachments: message.attachments.clone(),
                    author: if message.author == "Você" {
                        Author::User
                    } else {
                        author
                    },
                    name: message.author.clone(),
                    text: text.into_owned(),
                    task: None,
                    state: None,
                    time: message.sent_at,
                })
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_room_rail_pins_actions_without_changing_popup_or_tall_layouts() {
        for height in [690., 720., 740., 768.] {
            assert!(pin_room_actions(height, false, true));
        }
        assert!(!pin_room_actions(820., false, true));
        assert!(!pin_room_actions(939., false, true));
        assert!(!pin_room_actions(940., false, true));
        assert!(!pin_room_actions(740., true, true));
        assert!(!pin_room_actions(740., false, false));
    }

    #[test]
    fn agent_conversations_keep_older_messages_attachments_and_formatted_replies() {
        use crate::team::skill::workflow::{Progress, Route, Stage};
        use timeline::Author;

        let mut progress = Progress::default();
        progress.routes.push(Route {
            title: "Implementar".into(),
            references: vec![],
            finish: String::new(),
            ordered: true,
            stages: vec![Stage {
                title: "Validar".into(),
                detail: String::new(),
            }],
        });
        let mut history = History {
            caption: "Codex CLI".into(),
            skill_progress: Some(progress),
            ..History::default()
        };
        let attachment = crate::chat::attachment::Attachment {
            name: "evidencia.png".into(),
            path: PathBuf::from("/example/evidencia.png"),
        };
        history.append_user_with_files(String::new(), Some(1), vec![attachment.clone()]);
        history.append_reply("[[fluxo 1 1 iniciada]]".into(), None, None);
        let markdown = "| A | B |\n|---|---|\n".to_owned() + &"| ✓ | **Certo** |\n".repeat(55);
        history.append_reply(markdown.clone(), Some(2), None);
        for i in 0..70 {
            history.append_reply(format!("Resposta {i}"), None, None);
        }

        for speaker in [Author::Coordinator, Author::Member] {
            let entries = agent_entries(Some(&history), speaker);
            assert_eq!(entries.len(), 72);
            assert!(matches!(entries[0].author, Author::User));
            assert_eq!(entries[0].attachments, std::slice::from_ref(&attachment));
            assert_eq!(entries[1].text, markdown);
            assert_eq!(entries[1].time, Some(2));
            assert_eq!(entries[71].text, "Resposta 69");
        }
    }

    #[test]
    fn a_project_flow_uses_the_saved_plan_without_creating_a_room() {
        let mut project = crate::workspace::Project::new(PathBuf::from("/example"));
        let mut team = starter("codex");
        let mut run = Run::new(18, &team, "Validar o pedido", false).unwrap();
        run.steps[0].task = Some(27);
        run.steps[0].state = State::Done;
        project.team_run = Some(run);
        team.steps[0].role = "Versão alterada".into();
        let roster = Roster::project(&project, 18, None).unwrap();
        assert!(roster.room.is_none());
        assert_ne!(roster.steps[0].role, team.steps[0].role);
        assert_eq!(role_task(roster, 0), Some((27, Some(State::Done))));
        assert!(Roster::project(&project, 19, None).is_none());
        assert!(Roster::project(&project, 18, Some(18)).is_none());
        assert!(project.sessions.is_empty());
    }

    #[test]
    fn room_tabs_survive_navigation_without_changing_new_rooms_or_project_flows() {
        let mut layout = Layout::default();
        layout.remember_tab(Some(42), Tab::Board);
        layout.reset_selection();
        layout.remember_tab(Some(43), Tab::Decisions);
        layout.agent = Some(Member::Coordinator);
        layout.remember_tab(Some(42), Tab::Chat);
        layout.reset_selection();
        assert!(layout.last_tab(Some(42)) == Tab::Board);
        assert!(layout.last_tab(Some(43)) == Tab::Decisions);
        assert!(layout.last_tab(Some(44)) == Tab::Summary);
        assert!(layout.last_tab(None) == Tab::Summary);
        assert!(Layout::default().last_tab(Some(43)) == Tab::Summary);
    }

    #[test]
    fn saved_flows_open_the_summary_regardless_of_run_status() {
        let mut run = Run::new(18, &starter("codex"), "Validar o pedido", false).unwrap();
        for step in &mut run.steps {
            step.state = State::Done;
        }
        assert!(Tab::for_run(&run) == Tab::Summary);
        for state in [
            State::Running,
            State::Failed,
            State::AwaitingApproval,
            State::AwaitingVerdict,
            State::Interrupted,
            State::Blocked,
        ] {
            run.steps[0].state = state;
            assert!(Tab::for_run(&run) == Tab::Summary);
        }
    }

    #[test]
    fn consultation_keeps_each_roles_transcript_when_archived() {
        let team = starter("codex");
        let mut room = Room::new(team.clone(), "codex".into());
        let mut plan = team.clone();
        plan.steps.truncate(1);
        let mut run = Run::new(1, &plan, "Rever candidato", false).unwrap();
        let step = &mut run.steps[0];
        step.state = State::Running;
        step.task = Some(33);
        step.consultations
            .push(crate::team::consult::Participation {
                caller: 22,
                task: 33,
                role: team.steps[1].role.clone(),
                executor: "Codex".into(),
            });
        room.run = Some(run);
        assert_eq!(
            role_task((&room).into(), 0),
            Some((22, Some(State::Running)))
        );
        assert_eq!(
            role_task((&room).into(), 1),
            Some((33, Some(State::Running)))
        );
        let mut steps = room.run.take().unwrap().steps;
        steps[0].task = Some(22);
        steps[0].state = State::Done;
        assert_eq!(previous_role_task(&steps, 0, &team.steps[0].role), Some(22));
        assert_eq!(previous_role_task(&steps, 1, &team.steps[1].role), Some(33));
    }

    #[test]
    fn a_single_role_round_is_matched_by_role_instead_of_index() {
        let team = starter("codex");
        let mut room = Room::new(team.clone(), "codex".into());
        let mut only_review = team.clone();
        only_review.steps = vec![Step {
            after: vec![],
            ..team.steps[1].clone()
        }];
        room.run = Some(Run::new(1, &only_review, "Rever candidato", false).unwrap());
        room.run.as_mut().unwrap().steps[0].task = Some(42);
        assert!(role_receipt((&room).into(), 0).is_none());
        assert_eq!(
            role_receipt((&room).into(), 1).and_then(|(_, step)| step.task),
            Some(42)
        );
        room.team.steps[0].role = room.team.steps[1].role.clone();
        assert!(role_receipt((&room).into(), 1).is_none());
    }
}
