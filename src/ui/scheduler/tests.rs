use super::*;
use crate::schedule::{Recurrence, Target};

fn item() -> Schedule {
    Schedule {
        id: 1,
        name: "Revisão".into(),
        project: None,
        target: Target::Task {
            agent: "codex".into(),
            prompt: "Revise o relatório.".into(),
        },
        next_at: Some(3000),
        permission: Permission::Automatic,
        recurrence: Recurrence::Interval { minutes: 5 },
        history: vec![],
        paused: false,
    }
}

#[test]
fn a_late_tick_does_not_build_a_backlog() {
    let mut schedule = item();
    assert!(due(&schedule, 3000));
    consume(&mut schedule, 10000, PREPARING);
    assert_eq!(schedule.next_at, Some(10300));
    assert!(!due(&schedule, 10000));
    assert_eq!(schedule.history.len(), 1);
    assert_eq!(schedule.history[0].status, PREPARING);
    assert!(schedule.history[0].task.is_none());
}

#[test]
fn manual_preview_and_pause_do_not_consume_a_future_occurrence() {
    let mut schedule = item();
    consume(&mut schedule, 100, PREPARING);
    assert_eq!(schedule.next_at, Some(3000));
    schedule.paused = true;
    assert!(!due(&schedule, 3001));
    consume(&mut schedule, 3001, PREPARING);
    assert_eq!(schedule.next_at, Some(3000));
}

#[test]
fn one_shot_receipts_never_arm_a_recovered_workspace() {
    use crate::workspace::Workspace;
    let mut schedule = item();
    schedule.recurrence = Recurrence::Once { at: 3000 };
    consume(&mut schedule, 3000, PREPARING);
    let workspace = Workspace {
        schedules: vec![schedule],
        ..Default::default()
    };
    let json = serde_json::to_vec(&workspace).unwrap();
    let loaded: Workspace = serde_json::from_slice(&json).unwrap();
    assert!(loaded.schedules[0].permission == Permission::Automatic);
    assert!(loaded.schedules[0].next_at.is_none());
    assert!(!due(&loaded.schedules[0], 5000));
    assert!(!Runtime::default().needs_clock());
    assert!(!String::from_utf8(json).unwrap().contains("armed"));
}

#[test]
fn existing_workspaces_have_no_implicit_schedule() {
    let workspace: crate::workspace::Workspace = serde_json::from_str(r#"{"version":3}"#).unwrap();
    assert!(workspace.schedules.is_empty());
    assert!(
        serde_json::to_value(workspace)
            .unwrap()
            .get("schedules")
            .is_none()
    );
}
