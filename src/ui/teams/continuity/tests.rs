use super::*;
use crate::team::routing::{self, Target};

fn step(role: &str) -> Step {
    Step {
        role: role.into(),
        agent: "codex".into(),
        instruction: "Confira.".into(),
        ..Default::default()
    }
}

fn team() -> Template {
    Template {
        name: "Oficina".into(),
        steps: vec![step("Busca"), step("Busca")],
        ..Default::default()
    }
}

fn slot(member: usize) -> Slot {
    Slot {
        member,
        previous: Some(RoleSession {
            member,
            task: (member + 10) as u64,
            messages: 2,
            identity: 10,
        }),
        save: true,
        resume: true,
        baseline: Reading::default(),
    }
}

#[test]
fn phone_review_allows_one_local_card_but_never_reuse_or_autonomous_cards() {
    let mut board = crate::team::board::Board::default();
    board
        .create(&team(), "Pedido", "Conferir", Some(0))
        .unwrap();
    let card = board.cards.remove(0);
    let mut settings = Settings::default();
    assert!(settings.supports_machines());
    settings.card = Some(card.clone());
    assert!(settings.supports_mobile_plan());
    assert!(!settings.supports_machines());
    settings.enabled = true;
    assert!(!settings.supports_mobile_plan());
    settings.enabled = false;
    settings.shared = true;
    assert!(!settings.supports_mobile_plan());
    assert!(!Settings::isolated_card(card, 0).supports_mobile_plan());
}

#[test]
fn duplicate_roles_bind_by_original_number_and_gates_apply_in_both_templates() {
    let mut saved = team();
    saved.steps[0].requires_verdict = true;
    let target = routing::direct(&saved, Target::Member(1), "Teste").unwrap();
    assert_eq!(target.members, [1]);
    assert!(accepts_member(&saved, 1, &target.team.steps[0]));
    assert!(!accepts_member(&saved, 0, &target.team.steps[0]));
    let settings = Settings {
        board: "Dados".into(),
        shared: true,
        slots: BTreeMap::from([(0, slot(1))]),
        ..Default::default()
    };
    let mut selected = target.team.steps[0].clone();
    assert_eq!(settings.context(0, &selected), "Dados");
    assert!(settings.context(1, &selected).is_empty());
    selected.requires_verdict = true;
    assert!(settings.context(0, &selected).is_empty());
    assert!(
        settings
            .context(0, &step("Revisão independente"))
            .is_empty()
    );
}

#[test]
fn preview_is_inert_and_rechecks_card_before_sharing() {
    let mut room = Room::new(team(), "codex".into());
    let id = room
        .board
        .create(&room.team, "Conferir", "Protocolo", Some(1))
        .unwrap();
    let reviewed = room.board.get(id).unwrap().clone();
    let snapshot = board_snapshot(&room, Some(&reviewed)).unwrap();
    assert!(snapshot.contains("\"em_execucao\":true"));
    assert!(room.board.active.is_none());
    let options = Settings {
        board: snapshot,
        slots: BTreeMap::from([(0, slot(1))]),
        ..Default::default()
    };
    assert!(options.context(0, &step("Busca")).is_empty());
    room.board
        .update(&room.team, id, "Mudou", "", Some(0))
        .unwrap();
    assert!(board_snapshot(&room, Some(&reviewed)).is_err());
}

#[test]
fn clearing_a_role_preserves_other_members_and_disabling_resets_the_room() {
    let mut room = Room::new(team(), "codex".into());
    room.agents = vec![slot(0).previous.unwrap(), slot(1).previous.unwrap()];
    let mut settings = Settings {
        enabled: true,
        slots: BTreeMap::from([(0, slot(1))]),
        ..Default::default()
    };
    assert_eq!(settings.task(0), Some(11));
    settings.slots.get_mut(&0).unwrap().resume = false;
    assert_eq!(settings.task(0), None);
    settings.begin(&mut room).unwrap();
    assert!(room.persistent);
    assert_eq!(room.agents.len(), 1);
    assert_eq!(room.agents[0].task, 10);
    settings.enabled = false;
    settings.begin(&mut room).unwrap();
    assert!(room.agents.is_empty());
    assert!(!room.persistent);
}

fn skill_room() -> Room {
    let mut team = team();
    team.steps.truncate(1);
    team.steps[0].skill_entry = Some("/local/SKILL.md".into());
    let mut run = Run::new(44, &team, "Conferir", false).unwrap();
    run.info.location = "pasta".into();
    run.steps[0].task = Some(48);
    run.steps[0].room_member = Some(0);
    run.steps[0].state = State::Done;
    let mut room = Room::new(team, "codex".into());
    room.run = Some(run);
    room
}

#[test]
fn only_an_unused_matching_room_can_become_its_own_orchestrator() {
    use crate::workspace::{AgentRun, Meta};
    let mut room = skill_room();
    room.run = None;
    let mut meta = Meta::new(
        "Equipe".into(),
        AgentRun {
            agent: "codex".into(),
            tool: "Codex".into(),
        },
    );
    let team = room.team.clone();
    meta.chat = Some(History {
        agent: "codex".into(),
        ..Default::default()
    });
    meta.team_chat = Some(room);
    meta.draft = "rascunho reservado".into();
    assert!(skill::unused(&meta, &team));
    for change in [
        |m: &mut Meta| m.parent_task = Some(8),
        |m: &mut Meta| m.finished = true,
        |m: &mut Meta| m.turn_pending = true,
        |m: &mut Meta| m.team_chat.as_mut().unwrap().coordinator = "outro".into(),
        |m: &mut Meta| m.chat.as_mut().unwrap().agent = "outro".into(),
        |m: &mut Meta| m.chat.as_mut().unwrap().native_session = Some("anterior".into()),
        |m: &mut Meta| m.chat.as_mut().unwrap().discarded = 1,
        |m: &mut Meta| {
            m.chat
                .as_mut()
                .unwrap()
                .append("Você".into(), "Anterior".into())
        },
    ] {
        let mut changed = meta.clone();
        change(&mut changed);
        assert!(!skill::unused(&changed, &team));
    }
    let mut different = team.clone();
    different.steps[0].skill_entry = Some("/outra/SKILL.md".into());
    assert!(!skill::owns_orchestrator(&meta, &different));
}

#[test]
fn first_orchestrator_dispatch_has_no_resume_prompt_or_past_usage() {
    let mut room = skill_room();
    let launch = Settings {
        first_orchestrator: Some(44),
        members: vec![0],
        ..Default::default()
    };
    assert_eq!(launch.dispatch_task(0), Some(44));
    assert_eq!(launch.dispatch_task(1), None);
    assert_eq!(launch.task(0), None);
    assert_eq!(launch.context(0, &room.team.steps[0]), "");
    room.run.as_mut().unwrap().steps[0].task = Some(44);
    assert_eq!(
        skill::previous_task(&room, 44, &room.team, "pasta", 7),
        Some(44)
    );
    assert_eq!(
        skill::previous_task(&room, 45, &room.team, "pasta", 7),
        None
    );
}

#[test]
fn full_skill_can_resume_a_legacy_receipt_only_in_its_own_room_and_folder() {
    let mut room = skill_room();
    let original = room.team.clone();
    let previous = |r: &Room| skill::previous_task(r, 44, &original, "pasta", 7);
    assert_eq!(previous(&room), Some(48));
    assert!(!consult::accepts_context(&original.steps[0]));
    assert_eq!(skill::previous_task(&room, 43, &original, "pasta", 7), None);
    assert_eq!(skill::previous_task(&room, 44, &original, "outra", 7), None);
    room.run.as_mut().unwrap().info.skill_profile = Some(7);
    assert_eq!(previous(&room), Some(48));
    assert_eq!(skill::previous_task(&room, 44, &original, "pasta", 8), None);
    room.team.steps[0].skill_entry = Some("/outra/SKILL.md".into());
    assert_eq!(previous(&room), None);
    assert_eq!(
        skill::previous_task(&room, 44, &room.team, "pasta", 7),
        None
    );
}

#[test]
fn skill_never_inherits_a_card_remote_or_unfinished_task_or_review() {
    for change in [
        |run: &mut Run| run.info.card_title = Some("Cartão".into()),
        |run: &mut Run| run.info.distributed = true,
        |run: &mut Run| run.info.kind = crate::team::history::Kind::Correction,
        |run: &mut Run| run.steps[0].room_member = Some(1),
        |run: &mut Run| run.steps[0].state = State::Interrupted,
        |run: &mut Run| run.steps[0].state = State::Running,
        |run: &mut Run| run.steps[0].requires_verdict = true,
        |run: &mut Run| run.steps[0].requires_approval = true,
        |run: &mut Run| run.steps[0].task = None,
    ] {
        let mut room = skill_room();
        change(room.run.as_mut().unwrap());
        assert_eq!(
            skill::previous_task(&room, 44, &room.team, "pasta", 7),
            None
        );
    }
}

#[test]
fn skill_prior_excerpts_require_separate_opt_in_and_never_follow_a_new_conversation() {
    let mut room = skill_room();
    let mut session = slot(0);
    session.save = false;
    let mut settings = Settings {
        enabled: true,
        slots: BTreeMap::from([(0, session)]),
        legacy: "Trechos".into(),
        ..Default::default()
    };
    settings.begin(&mut room).unwrap();
    assert!(!room.persistent && room.agents.is_empty());
    let step = &room.team.steps[0];
    assert_eq!(settings.context(0, step), skill::CONTINUATION);
    assert!(!settings.supports_mobile_plan() && !settings.supports_machines());
    settings.include_legacy = true;
    assert_eq!(settings.context(0, step), "Trechos");
    assert!(settings.context(1, step).is_empty());
    settings.enabled = false;
    assert_eq!(settings.task(0), None);
    assert!(settings.context(0, step).is_empty());
}
