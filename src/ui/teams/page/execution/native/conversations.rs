use super::*;
use crate::chat::{History, SubagentResult, activity::display_summary};
use timeline::{Author, Entry};

#[derive(Clone, Copy)]
enum Thread<'a> {
    Live(&'a Child),
    Saved(usize, &'a SubagentResult),
    Orchestrator,
}

impl<'a> Thread<'a> {
    fn key(self) -> egui::Id {
        match self {
            Self::Live(child) => egui::Id::new(("live", &child.id, child.started)),
            Self::Saved(i, result) => egui::Id::new(("saved", i, result.anchor, &result.name)),
            Self::Orchestrator => egui::Id::new("orchestrator"),
        }
    }

    fn title(self) -> String {
        match self {
            Self::Live(child) => {
                let (name, task) = child.display_labels();
                if task.is_empty() || name == task {
                    name.to_owned()
                } else {
                    format!("{name} · {task}")
                }
            }
            Self::Saved(_, result) => {
                let role = result
                    .details
                    .as_ref()
                    .and_then(|details| details.role.as_deref());
                role.map_or_else(
                    || result.name.clone(),
                    |role| format!("{role} · {}", result.name),
                )
            }
            Self::Orchestrator => "Orquestrador".into(),
        }
    }

    fn member(self) -> Option<&'a str> {
        match self {
            Self::Live(child) => Some(member_key(child)),
            Self::Saved(_, result) => Some(saved_member_key(result)),
            Self::Orchestrator => None,
        }
    }

    fn work(self) -> Option<Work> {
        match self {
            Self::Live(child) => live_work(child),
            Self::Saved(_, result) => saved_work(result),
            Self::Orchestrator => None,
        }
    }
}

pub(super) enum Target<'a> {
    Flow(Option<(&'a Route, usize)>),
    Member(&'a str),
}

pub(super) fn show(
    ui: &mut Ui,
    id: u64,
    target: Target<'_>,
    current: Option<&Conversation>,
    history: Option<&History>,
    cache: &mut egui_commonmark::CommonMarkCache,
    actions: &mut Actions,
) {
    let (phase, member) = match target {
        Target::Flow(phase) => (phase, None),
        Target::Member(name) => (None, Some(name)),
    };
    let members = current.map_or(&[][..], Conversation::team_children);
    let threads: Vec<_> = members
        .iter()
        .rev()
        .map(Thread::Live)
        .chain(history.into_iter().flat_map(|h| {
            h.subagent_results
                .iter()
                .enumerate()
                .rev()
                .filter_map(|(i, result)| {
                    (!members
                        .iter()
                        .any(|child| result.represents_live_child(child)))
                    .then_some(Thread::Saved(i, result))
                })
        }))
        .collect();

    let frame = if member.is_some() {
        egui::Frame::new()
    } else {
        panel(ui).inner_margin(12)
    };
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        if member.is_none() {
            ui.horizontal(|ui| heading(ui, "Conversas", Icon::Subagents));
        }
        let key = ui.id().with((id, phase.map(|(route, step)| (&route.title, step))));
        let scope_id = key.with("scope");
        let mut all = phase.is_none() || ui.data(|data| data.get_temp::<bool>(scope_id)).unwrap_or(false);
        if phase.is_some() && member.is_none() {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut all, false, "Etapa selecionada");
                ui.selectable_value(&mut all, true, format!("Todos os agentes ({})", threads.len()));
            });
            ui.data_mut(|data| data.insert_temp(scope_id, all));
        }

        let matching: Vec<_> = threads.iter().copied().filter(|thread| {
            let same_member = member.is_none_or(|name| {
                thread.member().is_some_and(|key| key.eq_ignore_ascii_case(name))
            });
            let same_stage = all || phase.is_some_and(|(route, step)| {
                thread.work().and_then(|work| work.step(route)) == Some(step)
            });
            same_member && same_stage
        }).collect();
        let selection = key.with(("thread", all, member));
        let choice = ui.data(|data| data.get_temp::<egui::Id>(selection));
        let orchestrator = member.is_none().then_some(Thread::Orchestrator);
        let mut selected = matching.iter().copied().chain(orchestrator)
            .find(|thread| Some(thread.key()) == choice)
            .or_else(|| matching.first().copied());
        ui.horizontal_wrapped(|ui| {
            let label = selected.map_or_else(|| "Selecionar conversa".into(), Thread::title);
            let width = if matches!(selected, Some(Thread::Live(_))) && ui.available_width() < 700. {
                210.
            } else {
                300.
            };
            egui::ComboBox::from_id_salt(selection)
                .width(ui.available_width().min(width))
                .truncate()
                .selected_text(label.replace(['\r', '\n'], " "))
                .show_ui(ui, |ui| {
                    for thread in matching.iter().copied().chain(orchestrator) {
                        if ui.selectable_label(
                            selected.is_some_and(|selected| selected.key() == thread.key()),
                            thread.title(),
                        ).clicked() {
                            selected = Some(thread);
                            ui.data_mut(|data| data.insert_temp(selection, thread.key()));
                        }
                    }
                }).response.on_hover_text(label);
            if let Some(thread) = selected {
                match thread {
                    Thread::Live(child) => {
                        let tone = match child.state {
                            ChildState::Decision | ChildState::Failed => ui.visuals().warn_fg_color,
                            state if state.active() => style::accent(!ui.visuals().dark_mode),
                            _ => style::muted(!ui.visuals().dark_mode),
                        };
                        ui.colored_label(tone, child.state.label());
                    }
                    Thread::Saved(_, result) => {
                        let state = match result.outcome {
                            Outcome::Completed => State::Done,
                            Outcome::Failed => State::Failed,
                            Outcome::Interrupted => State::Interrupted,
                        };
                        ui.colored_label(state_color(ui, state), state.label());
                    }
                    Thread::Orchestrator => {}
                }
            }
            if let Some(Thread::Live(child)) = selected
                && ui.small_button("Abrir no inspetor").clicked()
            {
                actions.open_subagents = Some((id, Some(child.id.clone())));
            }
            if ui.small_button("Abrir orquestrador").on_hover_text("Abrir conversa do orquestrador").clicked() {
                actions.open = Some(id);
            }
            if current.is_none_or(|chat| !chat.busy)
                && history.is_some_and(|h| h.limited_family.is_some())
                && ui.small_button("Trocar perfil…").clicked()
            {
                actions.transfer_profile = Some(id);
            }
        });

        let Some(thread) = selected else {
            ui.weak(if member.is_some() {
                "A CLI ainda não registrou conversa para este agente nesta rodada."
            } else if all {
                "A CLI ainda não informou conversas de subagentes."
            } else {
                "Nenhuma conversa de subagente foi associada a esta etapa. Confira Todos os agentes."
            });
            return;
        };
        let (entries, follow) = match thread {
            Thread::Live(child) => (live(child), child.state.active()),
            Thread::Saved(_, result) => (saved(result), false),
            Thread::Orchestrator => (orchestrator_reply(current, history), current.is_some_and(|c| c.busy)),
        };
        ui.add_space(4.);
        let view = if follow { timeline::View::Conversation } else { timeline::View::Report };
        let height = if member.is_some() {
            ui.available_height().max(120.)
        } else {
            // The flow also has a stage map, controls and receipts below this preview.
            ui.available_height().clamp(200., 400.)
        };
        actions.timeline = ui.push_id((key, thread.key()), |ui| {
            timeline::show(ui, id, &entries, height, cache, view)
        }).inner;
    });
}

fn message(author: Author, name: &str, text: &str, time: Option<i64>) -> Entry {
    Entry {
        author,
        name: name.to_owned(),
        text: text.to_owned(),
        attachments: vec![],
        task: None,
        state: None,
        time,
    }
}

fn live(child: &Child) -> Vec<Entry> {
    let (name, task) = child.display_labels();
    let mut entries = Vec::new();
    if !task.is_empty() && task != name && !child.transcript.iter().any(|e| {
        matches!(e, ChildEntry::Message(msg) if msg.speaker == Speaker::Sender && msg.text.as_ref() == task)
    }) {
        entries.push(message(Author::Coordinator, "Tarefa delegada", task, None));
    }
    if !child.reported_activity.is_empty() {
        entries.push(message(
            Author::Notice,
            "Atividade recente",
            &child.reported_activity,
            None,
        ));
    } else if let Some(tool) = child.transcript.iter().rev().find_map(|entry| match entry {
        ChildEntry::Tool(tool) => Some(tool),
        _ => None,
    }) {
        entries.push(message(
            Author::Notice,
            "Atividade recente",
            &format!("{} · {}", activity::describe(tool), tool.state.label()),
            None,
        ));
    }
    let first_message = entries.len();
    let summary = child.summary().trim();
    let mut reported = false;
    for entry in &child.transcript {
        let ChildEntry::Message(msg) = entry else {
            continue;
        };
        let (author, speaker) = match msg.speaker {
            Speaker::Sender => (Author::Coordinator, "Orquestrador"),
            Speaker::Agent => (Author::Member, name),
            Speaker::Progress => (Author::Member, "Atualização"),
        };
        if msg.speaker == Speaker::Agent && msg.text.starts_with(summary) {
            reported = true;
        }
        entries.push(message(author, speaker, &msg.text, msg.sent_at));
    }
    if !child.preview.trim().is_empty() {
        entries.push(message(
            Author::Member,
            "Resposta em andamento",
            &child.preview,
            None,
        ));
    }
    if !reported && !summary.is_empty() && child.preview.trim() != summary {
        entries.push(message(
            Author::Member,
            "Resultado informado",
            display_summary(summary),
            None,
        ));
    }
    if entries.len() == first_message {
        entries.push(message(
            Author::Notice,
            name,
            "Aguardando mensagens do subagente.",
            None,
        ));
    }
    entries
}

fn saved(result: &SubagentResult) -> Vec<Entry> {
    let mut entries = Vec::new();
    if let Some(instruction) = result
        .details
        .as_ref()
        .and_then(|details| details.instruction.as_deref())
        .filter(|text| !text.trim().is_empty())
    {
        entries.push(message(
            Author::Coordinator,
            "Tarefa delegada",
            instruction,
            None,
        ));
    }
    let (author, text) = if result.summary.trim().is_empty() {
        (
            Author::Notice,
            "A CLI não registrou uma resposta para este agente.",
        )
    } else {
        (Author::Member, display_summary(&result.summary))
    };
    entries.push(message(author, &result.name, text, result.sent_at));
    entries
}

fn orchestrator_reply(current: Option<&Conversation>, history: Option<&History>) -> Vec<Entry> {
    let preview = current.map(Conversation::team_preview).unwrap_or_default();
    if !preview.is_empty() {
        return vec![message(
            Author::Coordinator,
            "Resposta em andamento",
            &preview,
            None,
        )];
    }
    if let Some((text, time)) = history.and_then(|h| {
        h.messages
            .iter()
            .rev()
            .filter(|msg| msg.author == h.caption)
            .map(|msg| (h.visible_message(msg), msg.sent_at))
            .find(|(text, _)| !text.trim().is_empty())
    }) {
        vec![message(Author::Coordinator, "Orquestrador", &text, time)]
    } else {
        vec![message(
            Author::Notice,
            "Orquestrador",
            "Aguardando a primeira resposta do orquestrador.",
            None,
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::activity::Children;
    use serde_json::json;

    #[test]
    fn live_timeline_keeps_earlier_messages_and_does_not_repeat_the_last_answer() {
        let mut children = Children::default();
        children.codex(
            "main",
            "thread/started",
            &json!({"thread":{
                "id":"qa", "agentNickname":"QA", "source":{"subAgent":{
                    "thread_spawn":{"parent_thread_id":"main"}
                }}, "status":{"type":"active"}
            }}),
        );
        children.codex("main", "item/completed", &json!({"threadId":"qa", "item":{
            "type":"userMessage", "id":"request", "content":[{"type":"text","text":"Confira a tela"}]
        }}));
        for i in 0..15 {
            children.codex(
                "main",
                "item/completed",
                &json!({"threadId":"qa","item":{
                    "id":i.to_string(),"type":"agentMessage","text":format!("**Evidência {i}**")
                }}),
            );
        }
        let entries = live(children.get("qa").unwrap());
        assert_eq!(entries.len(), 16);
        assert!(matches!(entries[0].author, Author::Coordinator));
        assert_eq!(entries[0].text, "Confira a tela");
        for (i, entry) in entries[1..].iter().enumerate() {
            assert!(matches!(entry.author, Author::Member));
            assert_eq!(entry.text, format!("**Evidência {i}**"));
        }
    }

    #[test]
    fn saved_timeline_keeps_the_whole_report_and_its_timestamp() {
        let report = "| ID | Evidência |\n|---|---|\n".to_owned()
            + &"| C12 | **Verificado** |\n".repeat(750);
        let result: SubagentResult = serde_json::from_value(json!({
            "name":"QA","anchor":1,"summary":report,"sent_at":1234,"outcome":"Completed",
            "details":{"source":"claude","role":"qa","instruction":"Confira a tabela"}
        }))
        .unwrap();
        let entries = saved(&result);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].text, "Confira a tabela");
        assert!(matches!(entries[1].author, Author::Member));
        assert_eq!(entries[1].text, report);
        assert_eq!(entries[1].time, Some(1234));
    }
}
