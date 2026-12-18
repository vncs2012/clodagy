use super::*;
use crate::ui::{preview, style::Icon};
use egui_dock::Split;

pub(super) fn show(
    ui: &mut egui::Ui,
    h: &History,
    c: &mut Conversation,
    panel: &Panel<'_>,
    action: &mut Option<Action>,
) {
    let id = panel.id;
    let popup = ui.make_persistent_id(("task-actions", id));
    let open = ui.memory(|m| m.is_popup_open(popup));
    let trigger = style::icon_button(ui, Icon::More, "Opções da tarefa", open);
    if trigger.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    let max_height = (ui.ctx().screen_rect().bottom() - trigger.rect.bottom() - 24.).max(118.);
    const WIDTH: f32 = 245.;
    let mut anchor = trigger.clone();
    let left = (trigger.rect.right() - WIDTH - 14.).max(ui.ctx().screen_rect().left() + 8.);
    anchor.rect = anchor
        .rect
        .translate(egui::vec2(left - trigger.rect.left(), 5.));
    let requested = egui::popup::popup_below_widget(
        ui,
        popup,
        &anchor,
        egui::popup::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_width(WIDTH);
            ui.spacing_mut().item_spacing.y = 2.;
            ui.label(RichText::new(panel.name).font(style::title_font(15.)));
            let directory = panel.dir.display().to_string();
            ui.add(egui::Label::new(RichText::new(&directory).small().weak()).truncate())
                .on_hover_text(&directory);
            if let Some(worktree) = panel.worktree {
                ui.add(
                    egui::Label::new(RichText::new(&worktree.branch).small().monospace())
                        .truncate(),
                )
                .on_hover_text(format!("Branch criada para a tarefa: {}", worktree.branch));
            }
            if let Some(pid) = c.pid {
                ui.small(format!("CLI conectada · PID {pid}"));
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height((max_height - 78.).max(90.))
                .auto_shrink([false, true])
                .show(ui, |ui| menu_items(ui, h, c, panel))
                .inner
        },
    )
    .flatten();
    if let Some(choice) = requested {
        ui.memory_mut(|m| m.close_popup());
        trigger.request_focus();
        match choice {
            Choice::Action(selected) => *action = Some(selected),
            Choice::Inspector => {
                c.inspected_member = None;
                c.review = Some(Tab::Team);
            }
            Choice::PullRequest => c.pull_request.edit(panel.pull_request_url),
        }
    }
}

enum Choice {
    Action(Action),
    Inspector,
    PullRequest,
}

fn menu_items(
    ui: &mut egui::Ui,
    h: &History,
    c: &Conversation,
    panel: &Panel<'_>,
) -> Option<Choice> {
    let id = panel.id;
    let memory_available = panel.memory.is_some_and(|memory| memory.binary.is_some());
    let mut selected = None;
    if style::list_row(ui, "Inspetor da execução", Some(Icon::Subagents), false).clicked() {
        selected = Some(Choice::Inspector);
    }
    if panel.allows_aside()
        && style::list_row(ui, "Conversa lateral…", Some(Icon::Chat), false).clicked()
    {
        selected = Some(Choice::Action(Action::OpenAside(id, None)));
    }
    if let Some(choice) = panel.task_status.menu(ui, id) {
        selected = Some(Choice::Action(choice));
    }
    if panel.standalone
        && style::list_row(ui, "Vincular a projeto", Some(Icon::Folder), false).clicked()
    {
        selected = Some(Choice::Action(Action::LinkProject(id)));
    }
    if let Some(directory) = panel.previous_dir
        && style::list_row(
            ui,
            "Copiar caminho da pasta anterior",
            Some(Icon::Folder),
            false,
        )
        .on_hover_text(directory.display().to_string())
        .clicked()
    {
        selected = Some(Choice::Action(Action::CopyPreviousDirectory(id)));
    }
    for (label, icon, action) in [
        ("Renomear tarefa", Icon::Edit, Action::Rename(id)),
        (
            "Abrir terminal separado",
            Icon::Agents,
            Action::ChatTerminal(id),
        ),
        (
            "Dividir à direita",
            Icon::SplitRight,
            Action::Split(id, Split::Right),
        ),
        (
            "Dividir abaixo",
            Icon::SplitBelow,
            Action::Split(id, Split::Below),
        ),
    ] {
        if style::list_row(ui, label, Some(icon), false).clicked() {
            selected = Some(Choice::Action(action));
        }
    }
    let active = h.memory_id().is_some();
    ui.add_space(3.);
    ui.collapsing(
        if active {
            "Memória ativa"
        } else {
            "Memória da tarefa"
        },
        |ui| {
            if let Some(s) = &h.memory_read {
                ui.small(s);
            }
            if let Some(s) = &c.memory_status {
                ui.small(s);
            }
            ui.small(
                "O ai-memory guarda o início e as mensagens recentes para continuar esta tarefa.",
            );
            if !memory_available {
                ui.small("Configure CLODAGY_AI_MEMORY e reabra o Clodagy.");
            }
            let label = if active {
                "Pausar memória"
            } else {
                "Ativar nesta tarefa"
            };
            if ui
                .add_enabled(
                    !c.busy && (memory_available || active),
                    egui::Button::new(label),
                )
                .clicked()
            {
                selected = Some(Choice::Action(Action::Memory(id)));
            }
        },
    );
    ui.separator();
    if style::list_row(
        ui,
        c.pull_request.title(panel.pull_request_url),
        None,
        false,
    )
    .clicked()
    {
        selected = Some(Choice::PullRequest);
    }
    if style::list_row(
        ui,
        preview::edit_label(panel.preview_url),
        Some(Icon::Preview),
        false,
    )
    .clicked()
    {
        selected = Some(Choice::Action(Action::EditPreview(id)));
    }
    if style::list_row(ui, "Histórico Git e checkpoints", Some(Icon::Clock), false).clicked() {
        selected = Some(Choice::Action(Action::HistoryGit(id)));
    }
    if style::list_row(ui, "Fechar aba", Some(Icon::Close), false).clicked() {
        selected = Some(Choice::Action(Action::Close(id)));
    }
    selected
}
