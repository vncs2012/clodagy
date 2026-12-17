//! The process belongs to this step's first turn. Never ascribe a later
//! follow-up or a file from a shared working-tree diff to a member.
use super::*;
use crate::{chat::activity::Activity, ui::conversation::Conversation};

pub(super) fn describe(op: &Activity) -> String {
    match op.kind {
        "Leitura" | "Edição" | "Arquivos" if !op.detail.is_empty() => {
            format!("{} · {}", op.kind, op.detail)
        }
        _ => op.kind.to_owned(),
    }
}

fn duration(stage: &Stage<'_>, c: Option<&Conversation>) -> Option<String> {
    let secs = if stage.state() == State::Running {
        c?.team_elapsed()?
    } else {
        let history = stage.task?.chat.as_ref()?;
        if history.discarded > 0 {
            return None;
        }
        history.messages.get(1)?.reply_duration_ms? / 1000
    };
    Some(if secs == 0 {
        "< 1 s".into()
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    })
}

pub(super) fn latest(ui: &mut Ui, s: &Stage<'_>, current: Option<&Conversation>) {
    let recent = current
        .and_then(|c| c.team_operations().next_back())
        .map(describe);
    let latest = recent.unwrap_or_else(|| {
        if s.decision {
            "Aguardando sua decisão".into()
        } else if s.state() == State::Running {
            "Aguardando atividade da CLI".into()
        } else if s.state() == State::AwaitingApproval {
            "Liberar no painel da etapa".into()
        } else if s.state().pending() {
            dependencies(&s.item.after)
        } else {
            "Sem operações registradas nesta sessão".into()
        }
    });
    ui.horizontal(|ui| {
        ui.add_space(36.);
        if let Some(time) = duration(s, current) {
            ui.weak(time);
        }
        ui.add(egui::Label::new(RichText::new(&latest).small().weak()).truncate())
            .on_hover_text(&latest);
    });
    ui.add_space(8.);
}

pub(super) fn inspect(
    ui: &mut Ui,
    id: u64,
    s: &Stage<'_>,
    current: Option<&Conversation>,
    actions: &mut Actions,
) {
    let running = s.state() == State::Running;
    if running {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
    }
    if !running && !actions.activity {
        return;
    }
    ui.add_space(8.);
    ui.horizontal_wrapped(|ui| {
        style::eyebrow(ui, "ATIVIDADE DA CLI");
        if let Some(time) = duration(s, current) {
            ui.weak(time);
        }
    });
    let mut operations = current
        .into_iter()
        .flat_map(Conversation::team_operations)
        .rev()
        .take(if actions.activity { 8 } else { 3 })
        .peekable();
    if operations.peek().is_none() {
        ui.weak("Nenhuma operação informada nesta sessão.");
    }
    for op in operations {
        ui.horizontal_wrapped(|ui| {
            let label = if !running && op.state.active() {
                "Sem confirmação"
            } else {
                op.state.label()
            };
            ui.weak(label);
            ui.add(egui::Label::new(describe(op)).wrap().selectable(true));
        });
    }
    if let Some(c) = current.filter(|c| running && c.directory_in_use()) {
        let text = c.team_preview();
        if !text.is_empty() {
            ui.add_space(6.);
            style::eyebrow(ui, "RESPOSTA EM ANDAMENTO");
            ui.add(
                egui::Label::new(excerpt(&text, 520))
                    .wrap()
                    .selectable(true),
            );
        }
        let key = ui.id().with(("interrupt-stage", id));
        if ui.data(|d| d.get_temp::<bool>(key).unwrap_or(false)) {
            ui.horizontal_wrapped(|ui| {
                if style::destructive(ui, "Confirmar interrupção").clicked() {
                    actions.interrupt = Some(id);
                }
                if actions.interrupt.is_some() || ui.button("Voltar").clicked() {
                    ui.data_mut(|d| d.remove::<bool>(key));
                }
            });
        } else if ui.button("Interromper agente…").clicked() {
            ui.data_mut(|d| d.insert_temp(key, true));
        }
    }
    if actions.activity
        && let Some(history) = s.task.and_then(|m| m.chat.as_ref())
        && history.discarded == 0
        && let Some(request) = history.messages.first()
    {
        egui::CollapsingHeader::new("Pedido enviado ao agente")
            .id_salt(("stage-request", id))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(185.)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(&request.text).wrap().selectable(true));
                    });
            });
    }
}
