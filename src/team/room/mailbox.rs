//! Local messages between team rooms. Delivery updates both mailboxes in the same workspace.
use crate::{
    chat::now_timestamp,
    workspace::{Meta, Project},
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub(crate) const MAX_CHARS: usize = 2_000;
const MAX_ENTRIES: usize = 120;
const MAX_BYTES: usize = 96 * 1024;
const MAX_NAME_BYTES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub from: u64,
    pub from_name: String,
    pub to: u64,
    pub to_name: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unread: bool,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.text.len() + self.from_name.len() + self.to_name.len()
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub(crate) struct Mailbox {
    entries: VecDeque<Entry>,
}

impl Mailbox {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &Entry> {
        self.entries.iter()
    }

    pub fn unread(&self) -> usize {
        self.entries.iter().filter(|entry| entry.unread).count()
    }

    pub fn mark_read(&mut self) -> bool {
        let mut changed = false;
        for entry in &mut self.entries {
            changed |= std::mem::take(&mut entry.unread);
        }
        changed
    }

    fn push(&mut self, entry: Entry) {
        let mut bytes = entry.bytes() + self.entries.iter().map(Entry::bytes).sum::<usize>();
        self.entries.push_back(entry);
        while self.entries.len() > MAX_ENTRIES || bytes > MAX_BYTES {
            bytes -= self.entries.pop_front().unwrap().bytes();
        }
    }
}

fn active_room(meta: &Meta) -> bool {
    !meta.finished && meta.team_chat.is_some()
}

pub(crate) fn destinations(project: &Project, from: u64) -> impl Iterator<Item = (u64, &Meta)> {
    project
        .sessions
        .iter()
        .rev()
        .filter(move |&(id, meta)| !project.standalone && *id != from && active_room(meta))
        .map(|(&id, meta)| (id, meta))
}

pub(crate) fn send(
    project: &mut Project,
    from: u64,
    to: u64,
    text: &str,
) -> Result<(), &'static str> {
    if project.standalone {
        return Err("Vincule esta sala a um projeto para enviar mensagens.");
    }
    let source = project
        .sessions
        .get(&from)
        .filter(|m| active_room(m))
        .ok_or("A sala de origem está indisponível ou finalizada.")?;
    let destination = project
        .sessions
        .get(&to)
        .filter(|m| from != to && active_room(m))
        .ok_or("Escolha outra sala ativa deste projeto.")?;
    if text.trim().is_empty() || text.chars().take(MAX_CHARS + 1).count() > MAX_CHARS {
        return Err("Escreva uma mensagem de até 2.000 caracteres.");
    }
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err("A mensagem contém caracteres de controle. Remova-os e tente novamente.");
    }

    let name = |text: &str| text[..text.floor_char_boundary(MAX_NAME_BYTES)].to_owned();
    let mut entry = Entry {
        from,
        from_name: name(&source.name),
        to,
        to_name: name(&destination.name),
        text: text.to_owned(),
        time: now_timestamp(),
        unread: false,
    };
    project
        .sessions
        .get_mut(&from)
        .unwrap()
        .team_chat
        .as_mut()
        .unwrap()
        .mailbox
        .push(entry.clone());
    entry.unread = true;
    project
        .sessions
        .get_mut(&to)
        .unwrap()
        .team_chat
        .as_mut()
        .unwrap()
        .mailbox
        .push(entry);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        team::{
            Template,
            room::{Room, Speaker},
        },
        workspace::AgentRun,
    };

    fn project() -> Project {
        let mut project = Project::new("/projeto".into());
        for (id, name) in [
            (1, "Origem"),
            (2, "Destino"),
            (3, "Tarefa comum"),
            (4, "Finalizada"),
        ] {
            let mut meta = Meta::new(
                name.into(),
                AgentRun {
                    agent: "codex".into(),
                    tool: "codex".into(),
                },
            );
            if id != 3 {
                meta.team_chat = Some(Room::new(Template::default(), "codex".into()));
            }
            meta.finished = id == 4;
            project.sessions.insert(id, meta);
        }
        project
    }

    fn room(project: &Project, id: u64) -> &Room {
        project.sessions[&id].team_chat.as_ref().unwrap()
    }

    #[test]
    fn sends_to_both_mailboxes_and_restores_unread_without_touching_room_chat() {
        let mut project = project();
        let source = project
            .sessions
            .get_mut(&1)
            .unwrap()
            .team_chat
            .as_mut()
            .unwrap();
        source.draft = "rascunho da rodada".into();
        source.add(Speaker::User, "publicação da conversa");
        let text = "@todos atualização literal\ncom quebra de linha";
        send(&mut project, 1, 2, text).unwrap();
        let mut restored: Project =
            serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
        let source = room(&restored, 1);
        let destination = room(&restored, 2);
        let sent = source.mailbox.entries().next().unwrap();
        let received = destination.mailbox.entries().next().unwrap();
        assert_eq!(
            (
                sent.from,
                sent.from_name.as_str(),
                sent.to,
                sent.to_name.as_str()
            ),
            (1, "Origem", 2, "Destino")
        );
        assert_eq!(sent.text, text);
        assert!(sent.time.is_some());
        assert_eq!(
            received,
            &Entry {
                unread: true,
                ..sent.clone()
            }
        );
        assert_eq!(source.mailbox.unread(), 0);
        assert_eq!(destination.mailbox.unread(), 1);
        assert_eq!(source.draft, "rascunho da rodada");
        assert_eq!(source.posts.len(), 1);
        assert!(destination.posts.is_empty());
        assert!(source.run.is_none() && destination.run.is_none());
        assert!(source.discussion.is_empty() && destination.discussion.is_empty());
        let destination = restored
            .sessions
            .get_mut(&2)
            .unwrap()
            .team_chat
            .as_mut()
            .unwrap();
        assert!(destination.mailbox.mark_read());
        assert!(!destination.mailbox.mark_read());
        let restored: Project =
            serde_json::from_slice(&serde_json::to_vec(&restored).unwrap()).unwrap();
        assert_eq!(room(&restored, 2).mailbox.unread(), 0);
        assert_eq!(room(&restored, 2).mailbox.entries().count(), 1);
    }

    #[test]
    fn only_sends_to_distinct_active_rooms_in_the_same_project() {
        let mut project = project();
        assert_eq!(
            destinations(&project, 1)
                .map(|(id, _)| id)
                .collect::<Vec<_>>(),
            vec![2]
        );
        for (from, to) in [(1, 1), (1, 3), (1, 4), (1, 9), (4, 2), (9, 2)] {
            assert!(send(&mut project, from, to, "texto").is_err());
        }
        for text in [" \n", "caractere\0inválido", &"á".repeat(MAX_CHARS + 1)] {
            assert!(send(&mut project, 1, 2, text).is_err());
        }
        project.standalone = true;
        assert!(destinations(&project, 1).next().is_none());
        assert!(send(&mut project, 1, 2, "texto").is_err());
        assert!(room(&project, 1).mailbox.is_empty());
        assert!(room(&project, 2).mailbox.is_empty());
    }

    #[test]
    fn limits_count_and_unicode_bytes_but_keeps_the_newest_messages() {
        let mut project = project();
        for i in 0..MAX_ENTRIES + 1 {
            send(&mut project, 1, 2, &i.to_string()).unwrap();
        }
        let entries = &room(&project, 2).mailbox.entries;
        assert_eq!(entries.len(), MAX_ENTRIES);
        assert_eq!(entries.front().unwrap().text, "1");
        let text = "🖊".repeat(MAX_CHARS);
        for _ in 0..MAX_ENTRIES {
            send(&mut project, 2, 1, &text).unwrap();
        }
        for id in [1, 2] {
            let entries = &room(&project, id).mailbox.entries;
            assert!(entries.len() < MAX_ENTRIES);
            assert!(entries.iter().map(Entry::bytes).sum::<usize>() <= MAX_BYTES);
            assert_eq!(entries.back().unwrap().text, text);
        }
    }
}
