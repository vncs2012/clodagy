//! Local, private transcript. Neither tokens nor pairing challenges are serializable.
use crate::telegram::Batch;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const MAX_MESSAGES: usize = 100;
const MAX_BYTES: usize = 256 * 1024;
const WEEK: i64 = 7 * 24 * 60 * 60;

#[derive(Default, Clone, Serialize, Deserialize)]
pub(crate) struct History {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    pub messages: VecDeque<Message>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Link {
    pub bot: i64,
    pub username: String,
    pub chat: i64,
    next: Option<i64>,
    updated: Option<i64>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Message {
    bot: i64,
    pub username: String,
    pub chat: i64,
    id: i64,
    pub outgoing: bool,
    pub time: Option<i64>,
    pub text: String,
}

impl Link {
    pub fn new(bot: i64, username: String, chat: i64, next: Option<i64>) -> Self {
        Self {
            bot,
            username,
            chat,
            next,
            updated: crate::chat::now_timestamp(),
        }
    }

    pub fn offset(&self, now: Option<i64>) -> Option<i64> {
        // Telegram may randomize the next update_id after a week without updates.
        let age = now?.saturating_sub(self.updated?);
        (0..WEEK).contains(&age).then_some(self.next).flatten()
    }
}

impl History {
    pub fn is_empty(&self) -> bool {
        self.link.is_none() && self.messages.is_empty()
    }

    pub fn record(&mut self, id: i64, outgoing: bool, text: String, time: Option<i64>) -> bool {
        let Some(link) = self.link.as_ref() else {
            return false;
        };
        if self
            .messages
            .iter()
            .any(|m| m.id == id && m.chat == link.chat && m.bot == link.bot)
        {
            return false;
        }
        self.messages.push_back(Message {
            id,
            outgoing,
            time,
            text,
            bot: link.bot,
            chat: link.chat,
            username: link.username.clone(),
        });
        let mut size = self.messages.iter().map(|m| m.text.len()).sum::<usize>();
        while self.messages.len() > MAX_MESSAGES || size > MAX_BYTES {
            size -= self.messages.pop_front().unwrap().text.len();
        }
        true
    }

    pub fn receive(&mut self, batch: Batch) -> (usize, bool) {
        let mut added = 0;
        for m in batch.messages {
            if self.record(m.id, false, m.text, Some(m.time)) {
                added += 1;
            }
        }
        let mut changed = added > 0;
        if let Some(link) = &mut self.link
            && batch.next.is_some()
            && batch.next != link.next
        {
            link.next = batch.next;
            link.updated = crate::chat::now_timestamp();
            changed = true;
        }
        (added, changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telegram::Incoming;

    fn link(chat: i64) -> Link {
        Link::new(17, "teste_bot".into(), chat, Some(8))
    }

    #[test]
    fn restores_only_messages_and_binding_without_replaying_an_update() {
        let mut history = History {
            link: Some(link(22)),
            ..Default::default()
        };
        let batch = || Batch {
            messages: vec![Incoming {
                id: 7,
                text: "@todos exemplo".into(),
                time: 1000,
            }],
            next: Some(9),
            skipped: 0,
        };
        assert_eq!(history.receive(batch()), (1, true));
        let data = serde_json::to_string(&history).unwrap();
        let mut restored: History = serde_json::from_str(&data).unwrap();
        assert_eq!(restored.receive(batch()), (0, false));
        assert_eq!(restored.link.as_ref().unwrap().next, Some(9));
        assert_eq!(restored.messages.len(), 1);
        restored.link = None;
        assert!(!restored.is_empty());
        assert!(!restored.record(8, true, "sem vínculo".into(), None));
        restored.link = Some(link(23));
        assert!(restored.record(7, true, "outra conversa".into(), None));
        assert_eq!(restored.messages[0].chat, 22);
        assert_eq!(restored.messages[1].chat, 23);
    }

    #[test]
    fn limits_local_history_and_drops_old_poll_offsets() {
        let mut link = link(22);
        link.updated = Some(1);
        assert_eq!(link.offset(Some(WEEK)), Some(8));
        assert_eq!(link.offset(Some(WEEK + 1)), None);
        let mut history = History {
            link: Some(link),
            ..Default::default()
        };
        for id in 1..=120 {
            history.record(id, true, "ok".into(), None);
        }
        assert_eq!(history.messages.len(), MAX_MESSAGES);
        for id in 121..=151 {
            history.record(id, false, "🟦".repeat(4000), None);
        }
        assert_eq!(history.messages.len(), 16);
        assert_eq!(history.messages[0].id, 136);
        assert_eq!(history.messages[0].text.chars().count(), 4000);
    }
}
