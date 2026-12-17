//! Human comments are separate from posts, instructions and agent transcripts.
use crate::chat::now_timestamp;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    sync::atomic::{AtomicU64, Ordering},
};

pub(crate) const MAX_CHARS: usize = 2000;
const MAX_COMMENTS: usize = 100;
const MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Comment {
    pub author: String,
    pub owner: bool,
    pub time: Option<i64>,
    pub text: String,
}

// A replacement run may reuse its predecessor's parent task. Give each
// discussion its own process-local identity, never restored from the workspace.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Id(u64);

impl Default for Id {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Discussion {
    #[serde(skip)]
    pub id: Id,
    pub comments: VecDeque<Comment>,
}

impl Discussion {
    pub fn is_empty(&self) -> bool {
        self.comments.is_empty()
    }

    pub fn add(&mut self, guest: Option<&str>, text: &str) -> Result<(), &'static str> {
        let text = text.trim();
        if text.is_empty()
            || text.chars().count() > MAX_CHARS
            || text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
        {
            return Err("Escreva um comentário de até 2.000 caracteres.");
        }
        self.comments.push_back(Comment {
            author: guest.unwrap_or("Responsável").to_owned(),
            owner: guest.is_none(),
            time: now_timestamp(),
            text: text.into(),
        });
        let mut bytes = self.comments.iter().map(|m| m.text.len()).sum::<usize>();
        while self.comments.len() > MAX_COMMENTS || bytes > MAX_BYTES {
            bytes -= self.comments.pop_front().unwrap().text.len();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_discussion_without_splitting_unicode_and_rekeys_after_restore() {
        let mut d = Discussion::default();
        assert!(d.add(None, "  ").is_err());
        assert!(d.add(None, &"é".repeat(MAX_CHARS + 1)).is_err());
        for _ in 0..110 {
            d.add(None, "ok").unwrap();
        }
        assert_eq!(d.comments.len(), 100);
        for _ in 0..20 {
            d.add(Some("Maria"), &"é".repeat(MAX_CHARS)).unwrap();
        }
        assert_eq!(d.comments.len(), 16);
        let restored: Discussion =
            serde_json::from_value(serde_json::to_value(&d).unwrap()).unwrap();
        assert!(restored.id != d.id);
        assert!(!restored.comments[0].owner);
        assert_eq!(restored.comments[0].text.chars().count(), MAX_CHARS);
    }
}
