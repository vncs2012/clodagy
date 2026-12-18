use super::*;
use crate::{
    chat::meter::{Tokens, Total},
    team::{Step, board::Status as Column, room::RoleSession},
};

fn agent(family: &str) -> Agent {
    Agent {
        family: family.into(),
        profile: None,
        config_home: None,
        id: family.into(),
        name: family.into(),
        exe: None,
        target: None,
        args: Vec::new(),
        resume: None,
        version: None,
        diagnostic: String::new(),
        ready: true,
        structured: true,
        claude_subagent_text: false,
        claude_streaming_text: false,
    }
}

fn sample() -> (Room, Queue) {
    let team = Template {
        name: "Oficina".into(),
        steps: vec![Step {
            role: "Pesquisa".into(),
            agent: "codex".into(),
            instruction: "Confira.".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut room = Room::new(team.clone(), "codex".into());
    for title in ["A", "B", "C"] {
        room.board.create(&team, title, "", None).unwrap();
    }
    let location = Folder::resolve(std::path::Path::new(".")).unwrap();
    let plan = Preview {
        flow: false,
        base_commit: None,
        base_dirty: false,
        validation_recipes: Vec::new(),
        base: None,
        id: 42,
        items: autonomy::suggest_available(&team, &room.board, |_| true),
        team,
        folder: location.display(),
        location,
        agents: vec![Some(agent("codex"))],
        profiles: vec!["Codex".into()],
        max_cards: 3,
        token_limit: 200,
        trusted: false,
    };
    (
        room,
        Queue {
            plan,
            completed: 0,
            tokens: 0,
            partial: false,
            limit: 200,
            stopping: false,
            validation: None,
            preparing: None,
        },
    )
}

fn receipt(queue: &Queue, input: Option<u64>) -> Run {
    let mut run = Run::new(queue.plan.id, &queue.plan.team, "Confira", false).unwrap();
    let step = &mut run.steps[0];
    step.state = State::Done;
    step.task = Some(73);
    step.room_member = Some(0);
    step.usage = Some(Total {
        tokens: input.map(|input| Tokens {
            input,
            ..Default::default()
        }),
        partial: true, // Missing price, not necessarily missing tokens.
        ..Default::default()
    });
    run
}

#[test]
fn full_flow_checks_all_receipts_and_counts_every_worker() {
    let (_, mut queue) = sample();
    queue.plan.flow = true;
    queue.plan.team.steps.push(Step {
        role: "Revisão".into(),
        agent: "codex".into(),
        instruction: "Revise".into(),
        after: vec![0],
        ..Default::default()
    });
    let mut run = Run::new(queue.plan.id, &queue.plan.team, "Confira", false).unwrap();
    for (i, step) in run.steps.iter_mut().enumerate() {
        step.room_member = Some(i);
        step.state = State::Done;
        step.task = Some(100 + i as u64);
        step.usage = Some(Total {
            tokens: Some(Tokens {
                input: 30 + i as u64,
                ..Default::default()
            }),
            ..Default::default()
        });
    }
    queue.record(&run, Some(1)).unwrap();
    assert_eq!(queue.tokens, 61);
    assert_eq!(queue.completed, 1);
    run.steps[1].state = State::Failed;
    assert!(queue.record(&run, Some(2)).is_err());
    assert_eq!(queue.completed, 1);
}

#[test]
fn batch_only_authorizes_the_reviewed_room_order_and_visible_cards() {
    let (_, mut queue) = sample();
    let plan = &mut queue.plan;
    let [a, b, c] = plan.items.as_slice() else {
        panic!()
    };
    assert!(plan.authorize(42, &[a.clone(), c.clone()], 200).is_ok());
    assert!(plan.authorize(43, &plan.items, 0).is_err());
    assert!(plan.authorize(42, &[], 0).is_err());
    assert!(plan.authorize(42, &[b.clone(), a.clone()], 0).is_err());
    assert!(plan.authorize(42, &[b.clone(), b.clone()], 0).is_err());
    let mut changed = b.clone();
    changed.card.details.push_str("outra instrução");
    assert!(plan.authorize(42, &[changed], 0).is_err());
    assert!(plan.authorize(42, &plan.items, 201).is_err());
    plan.max_cards = 2;
    assert!(plan.authorize(42, &plan.items, 0).is_err());
    plan.agents[0] = None;
    assert!(plan.authorize(42, &plan.items[..1], 0).is_err());
}

#[test]
fn folder_confirmation_follows_only_selected_agents() {
    let (_, mut queue) = sample();
    let plan = &mut queue.plan;
    plan.agents.push(Some(agent("claude")));
    plan.items[1].member = 1;
    assert!(!plan.needs_trust(&plan.items[..1]));
    assert!(plan.needs_trust(&plan.items));
    plan.trusted = true;
    assert!(!plan.needs_trust(&plan.items));
}

#[test]
fn capacity_wait_and_failed_dispatch_preserve_assignment_draft_and_bookmarks() {
    let (mut room, mut queue) = sample();
    room.persistent = true;
    room.draft = "anotação".into();
    room.agents.push(RoleSession {
        member: 0,
        task: 66,
        messages: 2,
        identity: 11,
    });
    let settings = continuity::Settings::isolated_card(queue.item().card.clone(), 0);
    let original = serde_json::to_value(&room).unwrap();
    settings.begin(&mut room).unwrap();
    assert!(settings.task(0).is_none() && settings.context(0, &room.team.steps[0]).is_empty());
    let staged = queue.stage(&room, &settings, Limits::default()).unwrap();
    assert_eq!(staged.active, Some(1));
    assert_eq!(staged.cards[0].member, Some(0));
    assert_eq!(staged.cards[0].status, Column::Doing);
    assert_eq!(staged.cards[1], room.board.cards[1]);
    assert_eq!(serde_json::to_value(&room).unwrap(), original);
    queue.stopping = true;
    assert!(queue.stage(&room, &settings, Limits::default()).is_err());
    queue.stopping = false;
    room.board.cards[0].details.push('x');
    assert!(queue.stage(&room, &settings, Limits::default()).is_err());
}

#[test]
fn token_and_round_limits_can_be_tightened_between_dispatches() {
    let (room, mut queue) = sample();
    let limits = Limits::default();
    assert_eq!(card_limit(limits), 8);
    assert_eq!(
        card_limit(Limits {
            rounds: 2,
            ..limits
        }),
        2
    );
    assert_eq!(stricter(0, 150), 150);
    assert_eq!(stricter(200, 0), 200);
    assert_eq!(stricter(200, 500), 200);
    queue.record(&receipt(&queue, Some(100)), Some(1)).unwrap();
    assert!(!queue.partial);
    let settings = continuity::Settings::isolated_card(queue.item().card.clone(), 0);
    assert!(
        queue
            .stage(
                &room,
                &settings,
                Limits {
                    rounds: 1,
                    ..limits
                }
            )
            .is_err()
    );
    assert!(
        queue
            .stage(
                &room,
                &settings,
                Limits {
                    tokens: 90,
                    ..limits
                }
            )
            .is_err()
    );
    assert!(queue.stage(&room, &settings, limits).is_ok());
    queue.record(&receipt(&queue, Some(100)), Some(2)).unwrap();
    assert_eq!(queue.tokens, 200);
    assert!(queue.check_limits(limits).is_err());
}

#[test]
fn missing_tokens_and_stop_request_end_the_remaining_authorization() {
    let (_, mut queue) = sample();
    queue.record(&receipt(&queue, None), Some(1)).unwrap();
    assert!(queue.partial && queue.check_limits(Limits::default()).is_err());
    queue.limit = 0;
    assert!(queue.check_limits(Limits::default()).is_ok());
    assert_eq!(queue.status(None).next.len(), 1);
    queue.stopping = true;
    assert!(queue.status(None).next.is_empty());
    assert!(queue.record(&receipt(&queue, Some(40)), Some(2)).is_err());
    assert_eq!(queue.completed, 2);
    let finished = queue.status(Some("Parada solicitada".into()));
    assert!(finished.current.is_none() && finished.next.is_empty() && !finished.stopping);
}

#[test]
fn wrong_receipt_or_failed_card_does_not_unlock_the_next_one() {
    let (_, mut queue) = sample();
    let mut run = receipt(&queue, Some(20));
    assert!(queue.record(&run, Some(2)).is_err());
    run.steps[0].room_member = Some(1);
    assert!(queue.record(&run, Some(1)).is_err());
    assert_eq!(queue.tokens, 0);
    run.steps[0].room_member = Some(0);
    run.steps[0].state = State::Failed;
    assert!(queue.record(&run, Some(1)).is_err());
    assert_eq!(queue.completed, 0);
    assert_eq!(queue.tokens, 20);
}
