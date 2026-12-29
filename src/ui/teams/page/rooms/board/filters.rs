use super::{Card, Room, Template, TextEdit, Ui, egui, routing::normalize};

#[derive(Clone, Default, PartialEq)]
enum Owner {
    #[default]
    All,
    Unassigned,
    Member(usize),
}

#[derive(Clone, Default)]
pub(super) struct Filters {
    query: String,
    owner: Owner,
    pub compact: bool,
    pub expanded: bool,
}

impl Filters {
    pub fn clear(&mut self) {
        self.query.clear();
        self.owner = Owner::All;
    }

    pub fn active(&self) -> bool {
        !self.query.trim().is_empty() || self.owner != Owner::All
    }

    pub fn show(&mut self, ui: &mut Ui, team: &Template) {
        let width = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.query)
                    .hint_text("Buscar por texto, #ID ou etiqueta")
                    .desired_width((width * 0.36).clamp(210., 340.))
                    .char_limit(120),
            );
            let label = match self.owner {
                Owner::All => "Todos os responsáveis",
                Owner::Unassigned => "Sem responsável",
                Owner::Member(i) => team.steps.get(i).map_or("Papel indisponível", |step| &step.role),
            };
            egui::ComboBox::from_id_salt("board-filter-owner")
                .width(186.)
                .truncate()
                .selected_text(label)
                .show_ui(ui, |ui| {
                    ui.set_max_width(300.);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    ui.selectable_value(&mut self.owner, Owner::All, "Todos os responsáveis");
                    ui.selectable_value(&mut self.owner, Owner::Unassigned, "Sem responsável");
                    for (index, step) in team.steps.iter().enumerate() {
                        ui.selectable_value(&mut self.owner, Owner::Member(index), &step.role);
                    }
                });
            ui.checkbox(&mut self.compact, "Compacto")
                .on_hover_text("Oculte os detalhes e as etiquetas. Passe o mouse sobre o título para ler os detalhes.");
            if self.active() && ui.button("Limpar filtros").clicked() {
                self.clear();
            }
        });
    }

    pub fn visible<'a>(&self, room: &'a Room) -> Vec<&'a Card> {
        let query = normalize(&self.query);
        let id = query
            .strip_prefix('#')
            .and_then(|value| value.parse::<u64>().ok());
        let matches = |text: &str| normalize(text).contains(&query);
        room.board
            .cards
            .iter()
            .filter(|card| {
                let assigned = match self.owner {
                    Owner::All => true,
                    Owner::Unassigned => card.member.is_none(),
                    Owner::Member(index) => card.member == Some(index),
                };
                if !assigned {
                    return false;
                }
                if let Some(id) = id {
                    return card.id == id;
                }
                query.is_empty()
                    || matches(&card.title)
                    || matches(&card.details)
                    || card.source.as_ref().is_some_and(|source| {
                        source.labels.iter().any(|label| matches(label))
                            || source.link().is_some_and(|(label, _)| matches(&label))
                    })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{Step, board::Status};

    fn room() -> Room {
        let team = Template {
            steps: vec![Step {
                role: "Triagem".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut room = Room::new(team, "codex".into());
        room.board
            .create(&room.team, "Revisão", "Tela de ações", Some(0))
            .unwrap();
        room.board
            .create(&room.team, "Investigar #1", "Erro", None)
            .unwrap();
        room.board.cards[1].source = Some(
            serde_json::from_value(serde_json::json!({
                "url": "https://github.com/equipe/app/issues/10", "labels": ["Urgência"]
            }))
            .unwrap(),
        );
        room
    }

    #[test]
    fn search_uses_exact_local_ids_and_normalizes_text_and_labels() {
        let room = room();
        for (query, expected) in [
            ("#1", 1),
            ("revisao", 1),
            (" ACOES ", 1),
            ("urgencia", 2),
            ("equipe/app", 2),
        ] {
            let filters = Filters {
                query: query.into(),
                ..Default::default()
            };
            let results = filters.visible(&room);
            assert_eq!(results.len(), 1, "{query}");
            assert_eq!(results[0].id, expected);
        }
    }

    #[test]
    fn owner_and_query_intersect_without_changing_cards_or_compact_mode() {
        let mut room = room();
        room.board.set_status(1, Status::Blocked).unwrap();
        let mut filters = Filters {
            query: "tela".into(),
            owner: Owner::Unassigned,
            expanded: true,
            compact: true,
        };
        assert!(filters.visible(&room).is_empty());
        filters.owner = Owner::Member(0);
        assert_eq!(filters.visible(&room), [&room.board.cards[0]]);
        filters.clear();
        assert!(!filters.active() && filters.compact);
        assert_eq!(filters.visible(&room).len(), 2);
        assert_eq!(room.board.cards[0].status, Status::Blocked);
    }
}
