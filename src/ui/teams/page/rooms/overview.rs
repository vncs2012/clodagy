//! Cross-project navigation and reversible team completion.
//! Approval, sending and execution stay in their respective screens.
use super::*;
use crate::workspace::Project;
use data::Row;

mod data;

#[derive(Default)]
pub(in crate::ui::teams::page) struct Overview {
    pub(in crate::ui::teams::page) open: bool,
    filter: Filter,
    project: Option<usize>,
    query: String,
    more: usize,
    confirm: Option<finish::Change>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Attention,
    Running,
    Unread,
    Board,
    Open,
    Closed,
}

const FILTERS: [(Filter, &str); 7] = [
    (Filter::All, "Todos"),
    (Filter::Attention, "Precisam de atenção"),
    (Filter::Running, "Em andamento"),
    (Filter::Unread, "Com mensagens novas"),
    (Filter::Board, "Com cartões"),
    (Filter::Open, "Em aberto"),
    (Filter::Closed, "Finalizadas"),
];

impl Filter {
    fn accepts(self, row: &Row) -> bool {
        match self {
            Self::All => true,
            Self::Closed => row.closed,
            Self::Open => !row.closed,
            _ if row.closed => false,
            Self::Attention => row.attention,
            Self::Running => row.running,
            Self::Unread => row.unread > 0,
            Self::Board => row.cards > 0,
        }
    }
}

impl Overview {
    pub(super) fn button(&mut self, ui: &mut Ui) {
        if ui
            .small_button("Visão geral")
            .on_hover_text("Ver salas, fluxos e pendências de todos os projetos")
            .clicked()
        {
            self.confirm = None;
            self.open = true;
            ui.ctx().request_repaint();
        }
    }

    fn controls(&mut self, ui: &mut Ui, projects: &[Project], rows: &mut Vec<Row>) -> bool {
        let old = (self.project, self.filter);
        let mut changed = false;
        if self.project.is_some_and(|index| index >= projects.len()) {
            self.project = None;
        }
        let width = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 30.;
            style::project_filter(
                ui,
                "team-overview-project",
                width.min(220.),
                projects,
                &mut self.project,
            );
            let search_width = if width < 560. {
                width - 80.
            } else {
                width - 315.
            };
            changed = ui
                .add_sized(
                    [search_width.clamp(130., 450.), 30.],
                    TextEdit::singleline(&mut self.query)
                        .margin(egui::Margin::symmetric(8, 6))
                        .hint_text("Buscar por nome, projeto ou #ID"),
                )
                .changed();
            if (self.project.is_some() || !self.query.is_empty() || self.filter != Filter::All)
                && ui.small_button("Limpar").clicked()
            {
                self.query.clear();
                self.project = None;
                self.filter = Filter::All;
                changed = true;
            }
        });
        let query = self.query.trim().to_lowercase();
        rows.retain(|row| matches_scope(row, self.project, &query));
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            for (filter, title) in FILTERS {
                let count = rows.iter().filter(|row| filter.accepts(row)).count();
                ui.selectable_value(&mut self.filter, filter, format!("{title}  {count}"));
            }
        });
        rows.retain(|row| self.filter.accepts(row));
        changed || old != (self.project, self.filter)
    }
}

fn matches_scope(row: &Row, project: Option<usize>, query: &str) -> bool {
    if project.is_some_and(|p| row.project != p) {
        return false;
    }
    if let Some(id) = query.strip_prefix('#').and_then(|s| s.parse::<u64>().ok()) {
        return row.id == id;
    }
    query.is_empty()
        || [&row.project_name, &row.title, &row.subtitle]
            .iter()
            .any(|text| text.to_lowercase().contains(query))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Destination {
    Chat,
    Flow,
    Board,
    Messages,
    Approval(u64),
    ToggleFinish,
}

impl App {
    pub(in crate::ui::teams::page) fn teams_overview(&mut self, ui: &mut Ui, e: &mut Editor) {
        let mut rows = data::collect(self);
        let empty = rows.is_empty();
        let panel = &mut e.overview;
        let mut action = None;
        style::page_column(ui, 1080., |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("‹ Voltar")
                    .on_hover_text("Voltar à tela anterior (Esc)")
                    .clicked()
                {
                    panel.open = false;
                }
                ui.label(RichText::new("Visão geral das equipes").font(style::title_font(23.)));
            });
            ui.add_space(10.);
            if empty {
                ui.label("Ainda não há salas ou fluxos. Volte a Equipes para criar uma conversa ou executar um fluxo.");
                return;
            }
            let reset = panel.controls(ui, &self.state.projects, &mut rows);
            ui.add_space(6.);
            if reset {
                panel.more = 0;
            }
            if rows.is_empty() {
                ui.weak("Nenhuma sala ou fluxo corresponde aos filtros.");
                return;
            }
            let mut scroll = egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .id_salt("team-overview-results");
            if reset {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            scroll.show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 7.;
                let limit = 40 + panel.more;
                for (index, row) in rows.iter().take(limit).enumerate() {
                    let key = (row.project, row.room, row.id);
                    let change = self.team_change(row.project, row.id, row.room);
                    if let Some(target) = ui
                        .push_id(key, |ui| {
                            result(
                                ui,
                                row,
                                &self.state.projects[row.project],
                                change.as_ref().err().copied(),
                            )
                        })
                        .inner
                    {
                        action = Some((index, target));
                    }
                }
                if rows.len() > limit
                    && ui
                        .button(format!("Mostrar mais · {} restantes", rows.len() - limit))
                        .clicked()
                {
                    panel.more += 40;
                }
            });
        });
        if panel
            .confirm
            .as_ref()
            .is_some_and(|pending| pending.confirm(self, ui.ctx()))
        {
            panel.confirm = None;
        }
        if let Some((index, target)) = action {
            let row = &rows[index];
            if target == Destination::ToggleFinish {
                match self.team_change(row.project, row.id, row.room) {
                    Ok(change) if row.closed => self.apply_team_change(change),
                    Ok(change) => panel.confirm = Some(change),
                    Err(reason) => self.notice = Some(reason.into()),
                }
                return;
            }
            panel.open = false;
            if let Destination::Approval(task) = target {
                self.open_inbox_task(task);
                return;
            }
            self.enter_room(e, row.project, row.id, row.room);
            e.before_import = None;
            e.show_run = !row.room;
            e.focus_chat = false;
            e.tab = match target {
                Destination::Chat => Tab::Chat,
                Destination::Flow => {
                    e.focus_step = row.step;
                    Tab::Flow
                }
                Destination::Messages => {
                    e.messages.show_inbox(row.id);
                    Tab::Messages
                }
                Destination::Board => Tab::Board,
                Destination::Approval(_) | Destination::ToggleFinish => unreachable!(),
            };
        }
    }
}

fn result(ui: &mut Ui, row: &Row, project: &Project, blocked: Option<&str>) -> Option<Destination> {
    let mut action = None;
    let light = !ui.visuals().dark_mode;
    let tone = if row.finished {
        style::muted(light)
    } else {
        row.state.map_or_else(
            || {
                if row.attention {
                    ui.visuals().warn_fg_color
                } else {
                    style::muted(light)
                }
            },
            |state| state_color(ui, state),
        )
    };
    let details = |ui: &mut Ui| {
        ui.horizontal_wrapped(|ui| {
            let kind = if row.room { "Sala" } else { "Fluxo" };
            ui.colored_label(style::accent(light), &row.project_name)
                .on_hover_text(project.dir.display().to_string());
            ui.weak(format!("{kind} #{}", row.id));
            ui.colored_label(tone, &row.status);
        });
        ui.add(egui::Label::new(RichText::new(&row.title).font(style::title_font(18.))).wrap());
        if !row.subtitle.is_empty() && row.subtitle != row.title {
            ui.add(egui::Label::new(RichText::new(&row.subtitle).weak()).truncate())
                .on_hover_text(&row.subtitle);
        }
    };
    let mut actions = |ui: &mut Ui| {
        ui.horizontal_wrapped(|ui| {
            if let Some(task) = row.approval
                && ui.button("Revisar solicitação da CLI").clicked()
            {
                action = Some(Destination::Approval(task));
            }
            if ui
                .button(if row.plan {
                    "Revisar plano"
                } else {
                    "Conversa"
                })
                .clicked()
            {
                action = Some(Destination::Chat);
            }
            if ui
                .button(
                    if row.attention && row.step.is_some() && row.approval.is_none() && !row.plan {
                        "Revisar etapa"
                    } else {
                        "Fluxo"
                    },
                )
                .clicked()
            {
                action = Some(Destination::Flow);
            }
            if row.room {
                let name = if row.cards > 0 {
                    format!("Quadro ({})", row.cards)
                } else {
                    "Quadro".to_owned()
                };
                if ui.button(name).clicked() {
                    action = Some(Destination::Board);
                }
                let label = if row.unread > 0 {
                    RichText::new(format!("Mensagens ({})", row.unread))
                        .strong()
                        .color(style::accent(light))
                } else {
                    RichText::new("Mensagens")
                };
                if ui
                    .button(label)
                    .on_hover_text("Abrir mensagens entre salas e marcar as recebidas como lidas")
                    .clicked()
                {
                    action = Some(Destination::Messages);
                }
            }
            let remaining = ui.available_size_before_wrap().x;
            if remaining > 132. {
                ui.add_space(remaining - 132.);
            }
            let label = if row.closed {
                "Reabrir equipe"
            } else {
                "Finalizar equipe"
            };
            if ui
                .add_enabled(blocked.is_none(), egui::Button::new(label))
                .on_disabled_hover_text(blocked.unwrap_or_default())
                .on_hover_text(if row.closed {
                    "Voltar às conversas sem iniciar uma execução."
                } else {
                    "Ver quais tarefas serão finalizadas e guardar o histórico."
                })
                .clicked()
            {
                action = Some(Destination::ToggleFinish);
            }
        });
    };
    style::settings_card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.;
        if ui.available_width() >= 790. && row.approval.is_none() {
            ui.horizontal(|ui| {
                let width = ui.available_width() - 535.;
                let label = ui.allocate_ui_with_layout(
                    egui::vec2(width, 0.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width);
                        details(ui);
                    },
                );
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    let gap = (label.response.rect.height() - ui.spacing().interact_size.y) / 2.;
                    ui.add_space(gap.max(0.));
                    actions(ui);
                });
            });
        } else {
            details(ui);
            ui.add_space(3.);
            actions(ui);
        }
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_disambiguates_names_by_project_and_exact_id() {
        let row = Row {
            project: 1,
            project_name: "Portal".into(),
            id: 117,
            title: "Atendimento #117".into(),
            subtitle: "Equipe São Luís".into(),
            ..Row::default()
        };
        assert!(matches_scope(&row, Some(1), "atend"));
        assert!(matches_scope(&row, None, "portal"));
        assert!(matches_scope(&row, Some(1), "são luís"));
        assert!(matches_scope(&row, None, "#117"));
        assert!(!matches_scope(&row, Some(0), "atend"));
        assert!(!matches_scope(&row, None, "#11"));
        assert!(!matches_scope(&row, None, "#22"));
    }

    #[test]
    fn an_active_room_can_have_both_an_approval_and_unread_mail() {
        let row = Row {
            attention: true,
            running: true,
            unread: 3,
            ..Row::default()
        };
        assert!(Filter::All.accepts(&row));
        assert!(Filter::Attention.accepts(&row));
        assert!(Filter::Running.accepts(&row));
        assert!(Filter::Unread.accepts(&row));
        assert!(!Filter::Board.accepts(&row));
    }
}
