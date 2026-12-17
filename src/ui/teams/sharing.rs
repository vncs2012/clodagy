//! A guest sees just the named room, current progress and human discussion.
//! Resolve the grant against saved state, never the desktop's current selection.
use super::{App, egui, remote::team_text};
use crate::{
    remote::sharing::{Action, Scope},
    team::{collaboration::Discussion, history},
    workspace::Project,
};
use serde_json::{Value, json};

impl Scope {
    pub(super) fn project(self, projects: &[Project]) -> Option<usize> {
        projects.iter().position(|p| {
            if self.room {
                p.sessions
                    .get(&self.task)
                    .and_then(|m| m.team_chat.as_ref())
                    .is_some_and(|r| r.discussion.id == self.discussion)
            } else {
                p.team_run.as_ref().is_some_and(|r| {
                    r.parent == self.task && r.info.discussion.id == self.discussion
                })
            }
        })
    }
}

pub(super) fn discussion(project: &mut Project, task: u64, room: bool) -> Option<&mut Discussion> {
    if room {
        Some(
            &mut project
                .sessions
                .get_mut(&task)?
                .team_chat
                .as_mut()?
                .discussion,
        )
    } else {
        Some(
            &mut project
                .team_run
                .as_mut()
                .filter(|run| run.parent == task)?
                .info
                .discussion,
        )
    }
}

fn snapshot(project: &Project, scope: Scope, comments: Value) -> Value {
    let parent = project.sessions.get(&scope.task);
    let clean = |name: &str| team_text(project, parent, None, name, 192);
    let run = project.team_view(scope.room.then_some(scope.task));
    let title = if scope.room {
        parent.map(|meta| clean(&meta.name))
    } else {
        run.map(|run| clean(&run.name))
    };
    let status = run.map_or("Sem rodada", |run| history::status(&run.steps).0);
    let steps: Vec<_> = if let Some(run) = run {
        run.steps
            .iter()
            .map(|s| json!({"role":clean(&s.role), "status":s.state.label()}))
            .collect()
    } else {
        parent
            .and_then(|meta| meta.team_chat.as_ref())
            .into_iter()
            .flat_map(|room| &room.team.steps)
            .map(|s| json!({"role":clean(&s.role), "status":"Aguardando início"}))
            .collect()
    };
    json!({"title":title, "status":status, "steps":steps, "comments":comments})
}

impl App {
    pub(in crate::ui) fn guest_request(
        &mut self,
        grant: u64,
        action: Action,
        ctx: &egui::Context,
    ) -> Result<Value, String> {
        let server = self.remote.as_ref().ok_or("Convite encerrado.")?;
        let guest = server.accept_guest(grant, &action)?;
        let scope = guest.scope;
        let Some(index) = scope.project(&self.state.projects) else {
            server.revoke_guest(grant);
            return Err("Convite encerrado.".into());
        };
        let project = &mut self.state.projects[index];
        let messages = discussion(project, scope.task, scope.room).ok_or("Convite encerrado.")?;
        if let Action::Comment { text } = action {
            messages.add(Some(&guest.name), &text)?;
            self.dirty = true;
            ctx.request_repaint();
        }
        let comments = json!(messages);
        let mut data = snapshot(project, scope, comments);
        data["guest"] =
            json!({"name":guest.name, "comment":guest.can_comment, "seconds":guest.seconds_left()});
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        team::{Run, Step, Template, history, room::Room},
        workspace::{AgentRun, Meta},
    };

    #[test]
    fn scope_follows_the_room_but_never_a_replacement_run_or_reused_task() {
        let mut p = Project::new("/example".into());
        let team = Template {
            name: "Entrega".into(),
            steps: vec![Step {
                role: "Revisão".into(),
                agent: "codex".into(),
                instruction: "Verificar".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut meta = Meta::new(
            "Sala".into(),
            AgentRun {
                agent: "codex".into(),
                tool: "CLI".into(),
            },
        );
        let mut room = Room::new(team.clone(), "codex".into());
        let scope = Scope {
            task: 3,
            room: true,
            discussion: room.discussion.id,
        };
        room.run = Some(Run::new(3, &team, "nova rodada", false).unwrap());
        meta.team_chat = Some(room);
        p.sessions.insert(3, meta);
        let run = Run::new(1, &team, "pedido", false).unwrap();
        let flow = Scope {
            task: 1,
            room: false,
            discussion: run.info.discussion.id,
        };
        p.team_run = Some(run);
        let mut projects = [Project::new("/other".into()), p];
        assert_eq!(scope.project(&projects), Some(1));
        assert_eq!(flow.project(&projects), Some(1));
        let p = &mut projects[1];
        history::replace(
            &mut p.team_run,
            &mut p.team_history,
            Run::new(1, &team, "outro", false).unwrap(),
        );
        assert_eq!(flow.project(&projects), None);
        assert_eq!(scope.project(&projects), Some(1));
        projects[1].sessions.get_mut(&3).unwrap().team_chat = Some(Room::new(team, "codex".into()));
        assert_eq!(scope.project(&projects), None);
    }
}
