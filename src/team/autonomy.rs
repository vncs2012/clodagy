//! Suggest and revalidate a supervised selection of team room cards.

use super::{
    Template,
    board::{Board, Card, MAX_DETAILS, MAX_TITLE, Status},
    consult,
};
use std::{cmp::Reverse, collections::HashSet};

pub(crate) const MAX_CARDS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub card: Card,
    pub member: usize,
}

pub(crate) fn eligible(team: &Template, member: usize) -> bool {
    team.steps.get(member).is_some_and(consult::eligible)
}

/// A full-flow batch runs every configured step for each selected card.
/// The card's optional owner remains its original assignment.
pub(crate) fn suggest_full_flow(team: &Template, board: &Board) -> Vec<Item> {
    if !valid_ids(board) || team.steps.is_empty() || team.runs_skill() {
        return Vec::new();
    }
    let fallback = team.steps.len() - 1;
    board
        .cards
        .iter()
        .filter(|card| ready(card) && board.active != Some(card.id))
        .filter_map(|card| {
            let member = card.member.unwrap_or(fallback);
            (member < team.steps.len()).then(|| Item {
                card: card.clone(),
                member,
            })
        })
        .collect()
}

pub(crate) fn validate_full_flow(
    team: &Template,
    board: &Board,
    items: &[Item],
) -> Result<(), String> {
    team.validate()?;
    if team.runs_skill() {
        return Err("O fluxo completo em lote exige uma equipe de papéis.".into());
    }
    if !(1..=MAX_CARDS).contains(&items.len()) {
        return Err(format!("Selecione de 1 a {MAX_CARDS} cartões."));
    }
    if board.active.is_some() || !valid_ids(board) {
        return Err("O quadro está ocupado ou contém identificadores inválidos.".into());
    }
    let mut selected = HashSet::new();
    for item in items {
        if !selected.insert(item.card.id)
            || board.get(item.card.id) != Some(&item.card)
            || !ready(&item.card)
        {
            return Err("A seleção mudou. Confira os cartões em A fazer.".into());
        }
        if item.member >= team.steps.len()
            || item.card.member.is_some_and(|member| member != item.member)
        {
            return Err("O responsável do cartão mudou. Confira o quadro.".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod full_flow_tests {
    use super::*;
    use crate::team::Step;

    #[test]
    fn full_flow_accepts_dependencies_without_relaxing_legacy_batches() {
        let team = Template {
            name: "Equipe".into(),
            steps: vec![
                Step {
                    role: "Implementação".into(),
                    agent: "codex".into(),
                    instruction: "Implemente".into(),
                    ..Default::default()
                },
                Step {
                    role: "Revisão".into(),
                    agent: "codex".into(),
                    instruction: "Revise".into(),
                    after: vec![0],
                    requires_verdict: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut board = Board::default();
        let first = board.create(&team, "Conferir", "", Some(1)).unwrap();
        let second = board.create(&team, "Outro", "", None).unwrap();
        let items = suggest_full_flow(&team, &board);
        assert_eq!(items.len(), 2);
        assert!(validate_full_flow(&team, &board, &items).is_ok());
        assert!(validate(&team, &board, &items).is_err());
        board.set_status(first, Status::Blocked).unwrap();
        assert!(validate_full_flow(&team, &board, &items).is_err());
        assert_eq!(suggest_full_flow(&team, &board)[0].card.id, second);
    }
}

pub(crate) fn suggest_available(
    team: &Template,
    board: &Board,
    available: impl Fn(usize) -> bool,
) -> Vec<Item> {
    if !valid_ids(board) {
        return Vec::new();
    }
    let roles: Vec<_> = team
        .steps
        .iter()
        .enumerate()
        .filter(|&(index, _)| eligible(team, index) && available(index))
        .map(|(index, step)| (index, words(&step.role)))
        .collect();
    let mut load = vec![0; team.steps.len()];
    for card in board
        .cards
        .iter()
        .filter(|card| card.status != Status::Done)
    {
        if let Some(member) = card.member.and_then(|member| load.get_mut(member)) {
            *member += 1;
        }
    }

    let mut items = Vec::new();
    for card in board.cards.iter().filter(|card| ready(card)) {
        if board.active == Some(card.id) {
            continue;
        }
        let member = if let Some(member) = card.member {
            if !roles.iter().any(|&(index, _)| index == member) {
                continue;
            }
            member
        } else {
            let mut text = words(&card.title);
            text.extend(words(&card.details));
            let Some(&(member, _)) = roles.iter().min_by_key(|(index, role)| {
                let matches = role.intersection(&text).count();
                (Reverse(matches), load[*index], *index)
            }) else {
                continue;
            };
            load[member] += 1;
            member
        };
        items.push(Item {
            card: card.clone(),
            member,
        });
    }
    items
}

pub(crate) fn validate(team: &Template, board: &Board, items: &[Item]) -> Result<(), String> {
    team.validate()?;
    if !(1..=MAX_CARDS).contains(&items.len()) {
        return Err(format!("Selecione de 1 a {MAX_CARDS} cartões."));
    }
    if board.active.is_some() {
        return Err("Já há um cartão em execução nesta sala.".into());
    }
    if !valid_ids(board) {
        return Err("O quadro contém identificadores de cartão inválidos ou repetidos.".into());
    }

    let mut selected = HashSet::new();
    for item in items {
        let id = item.card.id;
        if !selected.insert(id) {
            return Err("Cada cartão pode ser selecionado apenas uma vez.".into());
        }
        if board.get(id) != Some(&item.card) || !ready(&item.card) {
            return Err("Um cartão selecionado mudou ou deixou de estar em A fazer.".into());
        }
        if !eligible(team, item.member) {
            return Err("O papel selecionado não pode participar deste lote.".into());
        }
        if item.card.member.is_some_and(|member| member != item.member) {
            return Err("Mantenha o responsável definido no quadro para o cartão.".into());
        }
    }
    Ok(())
}

pub(crate) fn stop_reason(tokens: u64, partial: bool, limit: u64) -> Option<String> {
    if limit == 0 {
        None
    } else if tokens >= limit {
        let unit = if limit == 1 { "token" } else { "tokens" };
        Some(format!(
            "O consumo do lote atingiu o limite de {limit} {unit}."
        ))
    } else if partial {
        Some("A medição parcial de tokens impede avançar com o limite ativo.".into())
    } else {
        None
    }
}

fn ready(card: &Card) -> bool {
    card.status == Status::Todo
        && !card.title.trim().is_empty()
        && card.title.chars().count() <= MAX_TITLE
        && card.details.chars().count() <= MAX_DETAILS
}

fn valid_ids(board: &Board) -> bool {
    let mut ids = HashSet::new();
    board
        .cards
        .iter()
        .all(|card| card.id > 0 && ids.insert(card.id))
}

fn words(text: &str) -> HashSet<String> {
    const STOP_WORDS: &[&str] = &[
        "a", "o", "as", "os", "e", "de", "da", "do", "das", "dos", "em", "para", "com",
    ];
    super::routing::normalize(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty() && !STOP_WORDS.contains(word))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::Step;

    fn team(roles: &[&str]) -> Template {
        Template {
            name: "Oficina".into(),
            steps: roles
                .iter()
                .map(|&role| Step {
                    role: role.into(),
                    agent: "codex".into(),
                    instruction: "Confira o cartão.".into(),
                    ..Step::default()
                })
                .collect(),
            ..Template::default()
        }
    }

    fn suggest(team: &Template, board: &Board) -> Vec<Item> {
        suggest_available(team, board, |_| true)
    }

    #[test]
    fn suggestions_preserve_board_order_and_original_assignments_beyond_the_limit() {
        let team = team(&["Pesquisa", "Protótipo", "QA independente"]);
        let mut board = Board::default();
        let open = board.create(&team, "Pesquisar", "", Some(0)).unwrap();
        let skipped = board.create(&team, "Testar", "", Some(2)).unwrap();
        let blocked = board.create(&team, "Escrever", "", None).unwrap();
        board.set_status(blocked, Status::Blocked).unwrap();
        for _ in 0..MAX_CARDS {
            board
                .create(&team, "protótipo", "pesquisa prototipo", None)
                .unwrap();
        }
        let suggestions = suggest(&team, &board);

        assert_eq!(suggestions.len(), MAX_CARDS + 1);
        assert_eq!(suggestions[0].card.id, open);
        assert_eq!(suggestions[0].member, 0);
        let expected = board
            .cards
            .iter()
            .filter(|card| ![skipped, blocked].contains(&card.id));
        assert!(suggestions.iter().map(|item| &item.card).eq(expected));
        assert!(validate(&team, &board, &suggestions).is_err());
        assert!(validate(&team, &board, &suggestions[..MAX_CARDS]).is_ok());
    }

    #[test]
    fn lexical_matches_use_titles_details_and_whole_normalized_words() {
        let team = team(&["QA", "Pesquisa", "Desenho técnico"]);
        let mut board = Board::default();
        board
            .create(
                &team,
                "DESENHO",
                "Informar o aspecto te\u{0301}cnico, com QA.",
                None,
            )
            .unwrap();
        board
            .create(&team, "Pesquisa", "Equipe de pesquisa.", None)
            .unwrap();
        board
            .create(&team, "Pauta", "O texto tem paradesenho.", None)
            .unwrap();
        let members: Vec<_> = suggest(&team, &board)
            .into_iter()
            .map(|item| item.member)
            .collect();
        assert_eq!(members, [2, 1, 0]);
    }

    #[test]
    fn duplicate_names_are_balanced_as_separate_members() {
        let team = team(&["Pesquisa", "Pesquisa"]);
        let mut board = Board::default();
        let blocked = board.create(&team, "Falta acesso", "", Some(0)).unwrap();
        board.set_status(blocked, Status::Blocked).unwrap();
        let done = board.create(&team, "Já entregue", "", Some(1)).unwrap();
        board.set_status(done, Status::Done).unwrap();
        board.create(&team, "Encaminhar", "", None).unwrap();
        board.create(&team, "Pesquisa", "", None).unwrap();
        board.create(&team, "Pesquisa", "", None).unwrap();

        let members: Vec<_> = suggest(&team, &board)
            .into_iter()
            .map(|item| item.member)
            .collect();
        assert_eq!(members, [1, 0, 1]);
    }

    #[test]
    fn unavailable_and_ineligible_owners_are_never_replaced() {
        let mut room_team = team(&["Pesquisa", "QA", "Revisão", "Entrega"]);
        room_team.steps[3].after.push(0);
        let mut board = Board::default();
        for index in 0..room_team.steps.len() {
            board
                .create(&room_team, "Pesquisa", "", Some(index))
                .unwrap();
        }
        let unowned = board.create(&room_team, "Pesquisa", "", None).unwrap();
        let suggestions = suggest_available(&room_team, &board, |member| member != 0);

        assert_eq!(suggestions.len(), 2);
        assert_eq!(suggestions[0].member, 1);
        assert_eq!(suggestions[0].card.member, Some(1));
        assert_eq!(suggestions[1].member, 1);
        assert_eq!(suggestions[1].card.id, unowned);
        assert_eq!(suggestions[1].card.member, None);
        assert!(suggest_available(&room_team, &board, |_| false).is_empty());
        assert!(!eligible(&room_team, room_team.steps.len()));
        let mut skill = team(&["Fluxo"]);
        skill.steps[0].skill_entry = Some("SKILL.md".into());
        assert!(!eligible(&skill, 0));
    }

    #[test]
    fn validation_keeps_original_owners_and_accepts_an_unowned_card_with_another_role() {
        let mut team = team(&["Pesquisa", "QA"]);
        let mut board = Board::default();
        board.create(&team, "Pesquisa", "", None).unwrap();
        board.create(&team, "Pesquisa", "", Some(0)).unwrap();
        let mut items = suggest(&team, &board);
        assert_eq!(items[0].member, 0);
        items[0].member = 1;
        assert!(validate(&team, &board, &items).is_ok());
        items[1].member = 1;
        assert!(validate(&team, &board, &items).is_err());
        items.truncate(1);
        team.steps[1].requires_approval = true;
        assert!(validate(&team, &board, &items).is_err());
        team.steps[1].requires_approval = false;
        team.name.clear();
        assert!(validate(&team, &board, &items).is_err());
    }

    #[test]
    fn validation_rejects_active_stale_invalid_and_repeated_cards() {
        let team = team(&["Pesquisa"]);
        let mut board = Board::default();
        let first = board.create(&team, "Pesquisar", "", Some(0)).unwrap();
        let second = board.create(&team, "Conferir", "", Some(0)).unwrap();
        let items = suggest(&team, &board);
        assert!(validate(&team, &board, &[]).is_err());
        assert!(validate(&team, &board, &[items[0].clone(), items[0].clone()]).is_err());

        board.begin(second).unwrap();
        assert!(validate(&team, &board, &items[..1]).is_err());
        board.finish(false, Some(42));
        assert!(validate(&team, &board, &items[..1]).is_ok());
        assert!(validate(&team, &board, &items[1..]).is_err());
        board.set_status(second, Status::Todo).unwrap();
        assert!(validate(&team, &board, &items[1..]).is_err());

        board.cards[1].id = first;
        assert!(validate(&team, &board, &items[..1]).is_err());
        assert!(suggest(&team, &board).is_empty());
        board.cards[1].id = 0;
        assert!(validate(&team, &board, &items[..1]).is_err());
    }

    #[test]
    fn a_token_limit_stops_the_next_card_at_the_boundary_or_with_partial_usage() {
        assert_eq!(stop_reason(u64::MAX, true, 0), None);
        assert_eq!(stop_reason(99, false, 100), None);
        assert!(stop_reason(100, false, 100).is_some());
        assert!(stop_reason(101, false, 100).is_some());
        assert!(stop_reason(0, true, 100).is_some());
    }
}
