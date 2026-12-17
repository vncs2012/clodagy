use super::*;
use crate::{
    team::{Template, room::Room},
    workspace::{AgentRun, Meta},
};

fn project() -> Project {
    let mut project = Project::new("/tmp/projeto".into());
    for id in 1..=2 {
        let mut meta = Meta::new(
            "Nome igual".into(),
            AgentRun {
                agent: "codex".into(),
                tool: String::new(),
            },
        );
        meta.team_chat = Some(Room::new(Template::default(), "codex".into()));
        project.sessions.insert(id, meta);
    }
    project
}

fn bot() -> Bot {
    Bot {
        id: 15,
        username: "equipe_bot".into(),
    }
}

fn queue(
    controller: &mut Controller,
    project: &Project,
    room: u64,
    result: Result<Reply, String>,
) -> Id {
    let data = project.sessions[&room].team_chat.as_ref().unwrap();
    let key = data.discussion.id;
    let session = controller
        .sessions
        .entry(key)
        .or_insert_with(|| Session::new(room));
    let (tx, reply) = async_channel::bounded(1);
    assert!(tx.try_send(result).is_ok());
    session.job = Some(Job {
        reply,
        link: data.telegram.link.clone(),
    });
    key
}

#[test]
fn only_one_room_can_pair_a_bot_even_when_both_checks_finish_together() {
    let mut controller = Controller::default();
    let mut projects = [project()];
    for id in 1..=2 {
        queue(
            &mut controller,
            &projects[0],
            id,
            Ok(Reply::Connected(bot())),
        );
    }
    assert!(!controller.poll(&mut projects));
    assert_eq!(
        controller
            .sessions
            .values()
            .filter(|s| s.challenge.is_some())
            .count(),
        1
    );
    assert_eq!(
        controller
            .sessions
            .values()
            .filter(|s| s.notice.as_ref().is_some_and(Result::is_err))
            .count(),
        1
    );
}

#[test]
fn expired_challenge_never_persists_a_binding() {
    let mut panel = Session::new(1);
    let mut data = History::default();
    panel.apply(&mut data, Reply::Connected(bot())).unwrap();
    panel.challenge.as_mut().unwrap().until = Instant::now();
    assert!(
        panel
            .apply(
                &mut data,
                Reply::Paired(Pairing {
                    chat: Some(83),
                    next: Some(20)
                })
            )
            .is_err()
    );
    assert!(data.is_empty());
}

#[test]
fn a_saved_bot_cannot_be_reassigned_by_reconnecting_in_another_room() {
    let mut projects = [project()];
    let mut controller = Controller::default();
    projects[0]
        .sessions
        .get_mut(&1)
        .unwrap()
        .team_chat
        .as_mut()
        .unwrap()
        .telegram
        .link = Some(Link::new(15, "equipe_bot".into(), 83, Some(3)));
    let key = queue(
        &mut controller,
        &projects[0],
        2,
        Ok(Reply::Connected(bot())),
    );
    assert!(!controller.poll(&mut projects));
    assert!(controller.sessions[&key].bot.is_none());
    let first = queue(
        &mut controller,
        &projects[0],
        1,
        Ok(Reply::Connected(Bot {
            id: 17,
            username: "outro_bot".into(),
        })),
    );
    assert!(!controller.poll(&mut projects));
    assert!(controller.sessions[&first].bot.is_none());
    queue(
        &mut controller,
        &projects[0],
        1,
        Ok(Reply::Connected(bot())),
    );
    assert!(!controller.poll(&mut projects));
    assert!(controller.sessions[&first].bot.is_some());
}

#[test]
fn stale_or_failed_send_preserves_chat_and_never_targets_a_replacement_room() {
    let mut projects = [project()];
    let mut controller = Controller::default();
    let key = queue(&mut controller, &projects[0], 1, Err("falha".into()));
    controller.sessions.get_mut(&key).unwrap().draft = "conferir antes de repetir".into();
    assert!(!controller.poll(&mut projects));
    assert_eq!(controller.sessions[&key].draft, "conferir antes de repetir");
    assert!(controller.sessions[&key].job.is_none());
    queue(
        &mut controller,
        &projects[0],
        1,
        Ok(Reply::Sent(4, "texto".into())),
    );
    let replacement = projects[0].sessions.get_mut(&1).unwrap();
    replacement.team_chat = Some(Room::new(Template::default(), "codex".into()));
    assert!(!controller.poll(&mut projects));
    assert!(controller.sessions.is_empty());
    assert!(
        projects[0].sessions[&1]
            .team_chat
            .as_ref()
            .unwrap()
            .telegram
            .is_empty()
    );
}
