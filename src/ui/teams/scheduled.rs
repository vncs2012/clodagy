//! A scheduled team gets its own room. It never replaces a project run and
//! does not ask a coordinator for an extra plan or summary.
use super::{App, Folder, Template};
use crate::team::room::{Room, Speaker};

impl App {
    pub(in crate::ui) fn launch_scheduled_team(
        &mut self,
        project: usize,
        parent: u64,
        team: &Template,
        goal: &str,
        expected: Option<&Folder>,
    ) -> Result<(), String> {
        let live = self.prepare_team_in(project, parent, team, goal, true)?;
        if expected.is_some_and(|folder| *folder != live.folder) || live.needs_folder_trust(self) {
            return Err("A pasta ou a autorização mudou. Revise o agendamento.".into());
        }
        self.check_profiles(&live)?;
        let run = live.receipt(parent, false)?;
        let mut room = Room::new(team.clone(), live.profiles[0].id.clone());
        room.add(Speaker::User, goal);
        room.add(Speaker::Notice, "Rodada iniciada pelo agendamento local.");
        room.run = Some(run);
        self.state.projects[project]
            .sessions
            .get_mut(&parent)
            .ok_or("Conversa agendada indisponível.")?
            .team_chat = Some(room);
        self.teams.live.insert(parent, live);
        Ok(())
    }
}
