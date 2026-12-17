use super::{
    App, Page,
    style::{self, Icon},
    task_list::{self, Group, TaskStatus},
};
use crate::workspace::Project;
use eframe::egui::{self, RichText};

fn orchestration_task(project: &Project, parent: u64) -> Option<u64> {
    let meta = project.sessions.get(&parent)?;
    let run = project.team_view(meta.team_chat.as_ref().map(|_| parent))?;
    let [step] = run.steps.as_slice() else {
        return None;
    };
    let [plan] = run.plan.as_slice() else {
        return None;
    };
    let task = step.task?;
    (run.parent == parent
        && plan.skill_entry.is_some()
        && project.sessions.get(&task)?.parent_task == Some(parent))
    .then_some(task)
}

impl App {
    pub(super) fn open_search(&mut self, ctx: &egui::Context) {
        self.compact_nav = false;
        ctx.memory_mut(|m| m.close_popup());
        self.inbox.open_search(ctx, &self.state.projects);
    }

    // IDs are unique across the workspace. Select the exact task, without first
    // restoring an unrelated closed tab in its project.
    pub(super) fn open_inbox_task(&mut self, id: u64) {
        let Some(index) = self
            .state
            .projects
            .iter()
            .position(|p| p.sessions.contains_key(&id))
        else {
            return;
        };
        self.state.current = index;
        self.compact_nav = false;
        self.inbox.close_search();
        if self.state.projects[index].sessions[&id].chat.is_some() {
            self.visit_chat(id);
            self.chats.entry(id).or_default().reveal_from_notification();
            if let Some(task) = self.state.projects[index].sessions.get_mut(&id) {
                self.dirty |= task.set_review(false);
            }
        } else {
            self.close_preview(id);
            self.state.projects[index].select(id);
            self.focus = Some(id);
            self.page = Page::Work;
            self.dirty = true;
        }
    }

    pub(super) fn sidebar(&mut self, ctx: &egui::Context, counts: &[usize]) {
        if ctx.screen_rect().width() < 850. {
            if self.compact_nav {
                let modal = style::modal(ctx, "compact-projects").show(ctx, |ui| {
                    style::dialog_width(ui, 330.);
                    ui.set_height((ctx.screen_rect().height() - 100.).clamp(180., 590.));
                    self.project_navigation(ui, counts, true);
                });
                if modal.should_close() {
                    self.compact_nav = false;
                }
            }
        } else {
            self.compact_nav = false;
            if !self.sidebar_hidden {
                egui::SidePanel::left("project-navigation")
                    .default_width(248.)
                    .width_range(195.0..=330.0)
                    .frame(
                        egui::Frame::new()
                            .fill(style::rail(ctx.theme() == egui::Theme::Light))
                            .inner_margin(10),
                    )
                    .show(ctx, |ui| self.project_navigation(ui, counts, false));
            }
        }
    }

    fn project_navigation(&mut self, ui: &mut egui::Ui, counts: &[usize], compact: bool) {
        let light = !ui.visuals().dark_mode;
        ui.horizontal(|ui| {
            let width = ui.available_width() - if compact { 40. } else { 0. };
            if ui
                .add_sized(
                    [width, 36.],
                    egui::Button::new(RichText::new("+   Nova tarefa").strong().color(if light {
                        egui::Color32::WHITE
                    } else {
                        egui::Color32::from_gray(18)
                    }))
                    .corner_radius(7)
                    .fill(style::accent(light)),
                )
                .clicked()
            {
                self.open_new_task();
            }
            if compact && style::icon_button(ui, Icon::Close, "Recolher navegação", false).clicked()
            {
                self.compact_nav = false;
            }
        });
        ui.add_space(6.);
        ui.horizontal(|ui| {
            style::eyebrow(ui, "PROJETOS");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if style::icon_button(ui, Icon::Plus, "Abrir pasta de projeto", false).clicked() {
                    self.compact_nav = false;
                    self.pick_project(ui.ctx());
                }
                if self
                    .state
                    .projects
                    .get(self.state.current)
                    .is_some_and(|p| !p.standalone)
                    && ui
                        .small_button("Receitas")
                        .on_hover_text("Comandos salvos deste projeto")
                        .clicked()
                {
                    self.open_recipes(None);
                }
            });
        });
        let mut selected_project = None;
        egui::ScrollArea::vertical()
            .id_salt("projects")
            .max_height((ui.available_height() * 0.36).max(60.))
            .min_scrolled_height(32.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                let current_id = ui.id().with("last-project");
                let changed = ui.data_mut(|d| {
                    let last = d.get_temp::<usize>(current_id);
                    d.insert_temp(current_id, self.state.current);
                    last != Some(self.state.current)
                });
                for (i, p) in self.state.projects.iter().enumerate() {
                    let icon = if p.standalone {
                        Icon::Chat
                    } else {
                        Icon::Folder
                    };
                    let count = counts.get(i).copied().unwrap_or_default();
                    let row = style::counted_row(
                        ui,
                        &p.name(),
                        Some(icon),
                        i == self.state.current,
                        count,
                    );
                    if changed && i == self.state.current {
                        row.scroll_to_me(None);
                    }
                    if row.on_hover_text(p.dir.display().to_string()).clicked() {
                        selected_project = Some(i);
                    }
                }
                if self.state.projects.iter().all(|p| p.standalone)
                    && style::list_row(ui, "Abrir pasta…", Some(Icon::Folder), false).clicked()
                {
                    self.compact_nav = false;
                    self.pick_project(ui.ctx());
                }
            });
        if let Some(i) = selected_project {
            self.state.select_project(i);
            self.dirty = true;
            if compact && self.state.projects[i].sessions.is_empty() {
                self.compact_nav = false;
            }
        }
        let Some(project) = self.state.projects.get(self.state.current) else {
            return;
        };
        ui.add_space(7.);
        ui.separator();
        ui.add_space(4.);
        if project.sessions.is_empty() {
            ui.weak("Nenhuma tarefa aberta");
            return;
        }
        let active = project.active();
        let open_tabs = project
            .dock
            .iter_all_tabs()
            .map(|(_, &id)| id)
            .collect::<std::collections::HashSet<_>>();
        let mut groups = std::collections::BTreeMap::new();
        let mut active_group = None;
        for (&id, meta) in project.sessions.iter().rev() {
            if meta
                .parent_task
                .is_some_and(|parent| orchestration_task(project, parent) == Some(id))
            {
                continue;
            }
            let worker = orchestration_task(project, id);
            let observe = |task, meta| {
                TaskStatus::observe(
                    task,
                    meta,
                    self.chats.get(&task),
                    &self.sessions,
                    &self.persistence,
                )
            };
            let status = observe(id, meta);
            let (display, display_status) = worker
                .map(|task| (task, observe(task, &project.sessions[&task])))
                .filter(|(_, worker_status)| {
                    worker_status.group < status.group
                        && matches!(worker_status.group, Group::Decision | Group::Running)
                })
                .unwrap_or((id, status));
            let selected = active == Some(id) || worker.is_some_and(|task| active == Some(task));
            if selected {
                active_group = Some(display_status.group);
            }
            groups
                .entry(display_status.group)
                .or_insert_with(Vec::new)
                .push((id, worker, display, display_status, selected));
        }
        let mut next = None;
        let mut open_worker = None;
        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt(("project-task-list", &project.dir))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                let last_key = ui.id().with("last-selection");
                let reveal = ui.data_mut(|d| {
                    let current = active.zip(active_group);
                    let old = d.get_temp::<Option<(u64, Group)>>(last_key);
                    d.insert_temp(last_key, current);
                    old != Some(current)
                });
                ui.push_id(&project.dir, |ui| {
                    for group in Group::ORDER {
                        let Some(rows) = groups.get(&group) else {
                            continue;
                        };
                        if task_list::header(
                            ui,
                            group,
                            rows.len(),
                            reveal && active_group == Some(group),
                        ) {
                            for &(id, worker, display, status, selected) in rows {
                                let meta = &project.sessions[&id];
                                let source = &project.sessions[&display];
                                ui.push_id(id, |ui| {
                                    let row = task_list::row(
                                        ui,
                                        &meta.name,
                                        status.profile(display, source),
                                        status,
                                        selected,
                                        !open_tabs.contains(&id)
                                            && worker.is_none_or(|task| !open_tabs.contains(&task)),
                                        source.needs_review,
                                    );
                                    if reveal && selected {
                                        row.scroll_to_me(None);
                                    }
                                    row.context_menu(|ui| {
                                        if let Some(task) = worker
                                            && ui.button("Abrir conversa da etapa").clicked()
                                        {
                                            ui.close_menu();
                                            open_worker = Some(task);
                                        }
                                        if let Some(a) = status.menu(ui, id) {
                                            action = Some(a);
                                        }
                                    });
                                    if row.clicked() {
                                        if display != id && status.group == Group::Decision {
                                            open_worker = Some(display);
                                        } else {
                                            next = Some((id, worker.is_some()));
                                        }
                                    }
                                });
                            }
                        }
                        ui.add_space(5.);
                    }
                });
            });
        if let Some(task) = open_worker {
            self.open_inbox_task(task);
        } else if let Some((id, true)) = next {
            self.open_team_notice(id);
        } else if let Some((id, false)) = next {
            self.state.projects[self.state.current].select(id);
            self.focus = Some(id);
            self.compact_nav = false;
            self.dirty = true;
        }
        if let Some(a) = action {
            self.act(a, ui.ctx());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        team::{Run, Step, Template, room::Room},
        workspace::{AgentRun, Meta},
    };

    #[test]
    fn groups_only_the_linked_orchestration_task_in_a_project_or_room() {
        let mut project = Project::new("/tmp".into());
        for id in 1..=3 {
            project.sessions.insert(
                id,
                Meta::new(
                    format!("Tarefa {id}"),
                    AgentRun {
                        agent: "claude".into(),
                        tool: "Claude".into(),
                    },
                ),
            );
        }
        let team = Template {
            name: "Equipe".into(),
            steps: vec![Step {
                role: "Orquestração".into(),
                instruction: "Coordene a equipe.".into(),
                agent: "claude".into(),
                skill_entry: Some("/tmp/seu-bugnaldo/SKILL.md".into()),
                ..Step::default()
            }],
            ..Template::default()
        };
        let mut run = Run::new(1, &team, "Revise o pedido.", false).unwrap();
        run.steps[0].task = Some(2);
        project.team_run = Some(run);
        assert_eq!(orchestration_task(&project, 1), None);
        for id in [2, 3] {
            project.sessions.get_mut(&id).unwrap().parent_task = Some(1);
        }
        assert_eq!(orchestration_task(&project, 1), Some(2));

        let mut room = Room::new(team, "claude".into());
        room.run = project.team_run.take();
        project.sessions.get_mut(&1).unwrap().team_chat = Some(room);
        assert_eq!(orchestration_task(&project, 1), Some(2));

        project.team_view_mut(Some(1)).unwrap().plan[0].skill_entry = None;
        assert_eq!(orchestration_task(&project, 1), None);
    }
}
