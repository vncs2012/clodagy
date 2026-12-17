use super::*;

pub(super) fn show(
    ctx: &egui::Context,
    id: u64,
    h: &History,
    c: &mut Conversation,
    action: &mut Option<Action>,
) {
    let modal = style::modal(ctx, ("usage", id)).show(ctx, |ui| {
        style::dialog_width(ui, 410.);
        ui.horizontal(|ui| {
            style::dialog_title(ui, "Limites de uso", style::Icon::Clock);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if style::icon_button(ui, style::Icon::Close, "Fechar", false).clicked() {
                    c.usage.open = false;
                }
            });
        });
        ui.label(&h.caption);
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height(ctx.screen_rect().height() * 0.48)
            .show(ui, |ui| c.usage.details(ui));
        style::dialog_actions(ui, |ui| {
            if style::primary(ui, "Consultar novamente", !c.usage.reading()).clicked() {
                *action = Some(Action::Inspect(id, Query::Usage));
            }
        });
    });
    if modal.should_close() {
        c.usage.open = false;
    }
    if !c.usage.open {
        c.usage.stop(&mut c.retired);
    }
}
