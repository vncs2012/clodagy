//! Board policy is durable. Permission to dispatch a queued drag is session-local.
use super::*;
use crate::team::routing::normalize;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum Strategy {
    #[default]
    Smart,
    Sequential,
    Parallel,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct Schedule {
    pub strategy: Strategy,
    pub limit: u8,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            strategy: Strategy::Smart,
            limit: 3,
        }
    }
}

impl Schedule {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn capacity(self) -> usize {
        if self.strategy == Strategy::Sequential {
            1
        } else {
            usize::from(self.limit.clamp(1, 3))
        }
    }
    pub fn name(self) -> &'static str {
        match self.strategy {
            Strategy::Smart => "Inteligente",
            Strategy::Sequential => "Sequencial",
            Strategy::Parallel => "Paralelo",
        }
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct Rules {
    pub after: Vec<u64>,
    pub areas: String,
}

impl Rules {
    pub fn is_empty(&self) -> bool {
        self.after.is_empty() && self.areas.is_empty()
    }
    pub fn parse(board: &Board, id: Option<u64>, after: &str, areas: &str) -> Result<Self, String> {
        let mut ids = BTreeSet::new();
        for token in after
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
        {
            let item = token
                .strip_prefix('#')
                .unwrap_or(token)
                .parse::<u64>()
                .map_err(|_| "Indique números locais, como #1, #2.")?;
            ids.insert(item);
        }
        let mut pending = ids.iter().copied().collect::<Vec<_>>();
        let mut seen = BTreeSet::new();
        while let Some(next) = pending.pop() {
            if Some(next) == id {
                return Err("Esta dependência criaria um ciclo.".into());
            }
            if seen.insert(next) {
                let card = board
                    .get(next)
                    .ok_or_else(|| format!("Cartão #{next} inexistente."))?;
                pending.extend(&card.rules.after);
            }
        }
        Ok(Self {
            after: ids.into_iter().collect(),
            areas: areas.trim().to_owned(),
        })
    }
}

impl Card {
    // Match explicit scopes and literal references, never assume that two
    // natural-language descriptions prove disjoint file sets.
    fn scopes(&self) -> BTreeSet<String> {
        let mut keys = BTreeSet::from([format!("title:{}", normalize(&self.title))]);
        for area in self
            .rules
            .areas
            .split(',')
            .map(normalize)
            .filter(|s| !s.is_empty())
        {
            keys.insert(format!("area:{area}"));
        }
        for word in self.goal().split_whitespace() {
            let path = word
                .trim_matches(|c: char| ".,;:()[]<>`'\"".contains(c))
                .trim_start_matches("./")
                .to_lowercase();
            if path.contains("://") {
                if path.contains("/issues/") || path.contains("/pull/") {
                    keys.insert(format!("issue:{}", path.split(['?', '#']).next().unwrap()));
                }
            } else if path.contains('/')
                || path
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| !ext.is_empty() && ext.chars().all(char::is_alphabetic))
            {
                keys.insert(format!("file:{path}"));
            }
        }
        keys
    }
}

impl Board {
    pub fn waiting_reason(&self, card: &Card, active: &[u64]) -> Option<String> {
        if let Some(id) = card
            .rules
            .after
            .iter()
            .find(|&&id| self.get(id).is_none_or(|c| c.status != Status::Done))
        {
            return Some(format!("Aguarda conclusão de #{id}"));
        }
        if self.schedule.strategy == Strategy::Smart && !active.is_empty() {
            let keys = card.scopes();
            for &id in active {
                if let Some(other) = self.get(id)
                    && !keys.is_disjoint(&other.scopes())
                {
                    return Some(format!("Conflito com #{id}"));
                }
            }
        }
        (active.len() >= self.schedule.capacity()).then(|| "Aguarda vaga".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn smart_skips_conflicts_but_only_completion_releases_dependencies() {
        let mut board = Board::default();
        let team = Template::default();
        let a = board.create(&team, "Login", "src/login.rs", None).unwrap();
        let b = board
            .create(&team, "Teste", "Verifique `src/login.rs`.", None)
            .unwrap();
        let c = board.create(&team, "Relatório", "", None).unwrap();
        assert_eq!(board.schedule.capacity(), 3);
        assert!(board.waiting_reason(board.get(b).unwrap(), &[a]).is_some());
        assert!(board.waiting_reason(board.get(c).unwrap(), &[a]).is_none());
        board.cards[0].rules.areas = "Sessão, API".into();
        board.cards[2].rules.areas = "api".into();
        assert!(board.waiting_reason(&board.cards[2], &[a]).is_some());
        board.cards[1].rules = Rules::parse(&board, Some(b), "#1", "").unwrap();
        assert!(Rules::parse(&board, Some(a), "2", "").is_err());
        assert!(board.remove(a).is_err());
        board.cards[0].status = Status::Review;
        assert!(board.waiting_reason(&board.cards[1], &[]).is_some());
        board.cards[0].status = Status::Done;
        assert!(board.waiting_reason(&board.cards[1], &[]).is_none());
        board.schedule.limit = 1;
        assert!(board.waiting_reason(&board.cards[0], &[c]).is_some());
        board.schedule.limit = 255;
        assert_eq!(board.schedule.capacity(), 3);
    }
}
