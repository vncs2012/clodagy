use super::*;
use crate::{
    chat::{
        activity::{ChildEntry, Speaker, display_summary},
        excerpt,
    },
    remote::{Job, Request},
    ui::{
        TaskFocus,
        claude_trust::{self, Folder},
        new_task::{Mode, TaskLocation},
        task_list::{Group, Pending, TaskStatus},
        teams::DecisionKind,
    },
    workspace::{Meta, Project},
};
use serde_json::{Value, json};

enum RemoteInput<'a> {
    Ready(&'a str),
    Blocked(&'static str),
    TrustClaude { folder: Folder, agent: &'a str },
}

impl App {
    pub(in crate::ui) fn handle_remote_job(&mut self, job: Job, ctx: &egui::Context) {
        if job.reply.is_closed() || job.deadline <= Instant::now() {
            return;
        }
        if matches!(
            &job.request,
            Request::Snapshot { .. } | Request::TeamDecide { .. }
        ) {
            self.refresh_team_decisions(ctx);
        }
        let result = match job.request {
            Request::Guest { grant, action } => self.guest_request(grant, action, ctx),
            Request::Snapshot {
                task,
                child,
                team,
                teams,
                ..
            } => Ok(self.remote_snapshot(task, child.as_deref(), team.as_deref(), teams)),
            Request::TeamDecide {
                team,
                version,
                choice,
                evidence,
                review_version,
            } => self
                .remote_team_decide(&team, &version, choice, evidence.as_deref(), review_version)
                .map(|()| {
                    ctx.request_repaint();
                    json!({"ok":true})
                }),
            Request::TeamCreate {
                template,
                version,
                project,
                project_version,
                agent,
                name,
            } => self
                .remote_team_create(
                    crate::ui::teams::RemoteTeamCreation {
                        template,
                        version: &version,
                        project,
                        project_version: project_version.as_deref(),
                        agent: &agent,
                        name: &name,
                    },
                    ctx,
                )
                .map(|id| json!({"id":id})),
            Request::TeamSend { team, text } => self
                .remote_team_send(&team, &text, ctx)
                .map(|()| json!({"ok": true})),
            Request::Create {
                project,
                agent,
                name,
            } => self
                .remote_create(project, &agent, &name, ctx)
                .map(|id| json!({"id":id})),
            Request::Send { task, text } => self
                .remote_send(task, text, ctx)
                .map(|()| json!({"ok":true})),
            Request::TrustClaude { task, confirmation } => self
                .remote_trust_claude(task, &confirmation)
                .map(|()| json!({"ok":true})),
            Request::Decide {
                task,
                approval,
                choice,
            } => self
                .remote_decide(task, approval, choice)
                .map(|()| json!({"ok":true})),
            Request::SetFinished { task, finished } => self
                .remote_set_finished(task, finished)
                .map(|()| json!({"ok":true}))
                .map_err(str::to_owned),
        };
        let _ = job.reply.try_send(result);
    }

    fn remote_create(
        &mut self,
        project: Option<usize>,
        agent: &str,
        name: &str,
        ctx: &egui::Context,
    ) -> Result<u64, String> {
        if self.quit || self.dialog.is_some() {
            return Err(
                "Conclua a operação aberta no computador antes de criar uma conversa.".into(),
            );
        }
        let location = project.map_or(TaskLocation::Standalone, |index| {
            TaskLocation::Project(index, None)
        });
        self.create_task(
            ctx,
            agent,
            name,
            Mode::Chat,
            location,
            TaskFocus::PreserveDesktop,
        )
    }

    fn remote_task(&self, id: u64) -> Option<(usize, &Project, &Meta)> {
        self.state
            .projects
            .iter()
            .enumerate()
            .find_map(|(index, project)| Some((index, project, project.sessions.get(&id)?)))
    }

    fn remote_set_finished(&mut self, task: u64, finished: bool) -> Result<(), &'static str> {
        if self.quit {
            return Err("Tarefa indisponível.");
        }
        let (project, _, _) = self.remote_task(task).ok_or("Tarefa indisponível.")?;
        self.set_task_finished(project, task, finished)
    }

    fn remote_send(&mut self, task: u64, text: String, ctx: &egui::Context) -> Result<(), String> {
        if self.quit || self.dialog.is_some() {
            return Err("Conclua a operação aberta no computador antes de enviar.".into());
        }
        let (project, p, meta) = self.remote_task(task).ok_or("Tarefa indisponível.")?;
        let agent = match self.remote_input(task, p, meta) {
            RemoteInput::Ready(agent) => agent.to_owned(),
            RemoteInput::Blocked(reason) => return Err(reason.into()),
            RemoteInput::TrustClaude { .. } => return Err(claude_trust::REQUIRED.into()),
        };
        if let Some(chat) = self.chats.get_mut(&task)
            && chat.busy
        {
            return chat
                .queue_follow_up(text.trim().to_owned(), false, None, false)
                .map_err(|error| error.to_string());
        }
        self.send_message_in(project, task, &agent, Some(&text), InputSource::Remote, ctx)
    }

    fn remote_trust_claude(&mut self, task: u64, confirmation: &str) -> Result<(), String> {
        let (_, project, meta) = self.remote_task(task).ok_or("Tarefa indisponível.")?;
        if !self.quit
            && let RemoteInput::TrustClaude { folder, agent } =
                self.remote_input(task, project, meta)
            && folder.confirmation(task, agent) == confirmation
        {
            self.claude_trusted.insert(folder);
            Ok(())
        } else {
            Err(claude_trust::CHANGED.into())
        }
    }

    fn remote_decide(&mut self, task: u64, approval: u64, choice: String) -> Result<(), String> {
        if self.quit || self.remote_task(task).is_none() {
            return Err("Tarefa indisponível.".into());
        }
        let chat = self.chats.get_mut(&task).ok_or("Conversa indisponível.")?;
        chat.decide(approval, choice)
            .map_err(|error| error.to_string())
    }

    fn remote_input(&self, id: u64, project: &Project, meta: &Meta) -> RemoteInput<'_> {
        if self.teams.waiting_for_consultation(id) {
            return RemoteInput::Blocked(
                "Aguarde o retorno do apoio antes de enviar outra mensagem.",
            );
        }
        if meta.team_chat.is_some() {
            return RemoteInput::Blocked("Envie pelo chat de equipe.");
        }
        let Some(history) = &meta.chat else {
            return RemoteInput::Blocked("Esta tarefa usa o terminal do computador.");
        };
        let chat = self.chats.get(&id);
        if chat.is_some_and(|chat| !chat.approvals.is_empty()) {
            return RemoteInput::Blocked("Responda à aprovação pendente para continuar.");
        }
        if chat.is_some_and(|chat| (chat.busy && !chat.can_follow_up()) || chat.follow_up.is_some())
        {
            return RemoteInput::Blocked("Aguarde a resposta atual.");
        }
        let agent = self
            .catalog
            .agents
            .iter()
            .find(|agent| agent.id == history.agent && Adapter::for_agent(agent).is_some());
        let Some(agent) = agent else {
            return RemoteInput::Blocked(
                "O perfil desta conversa está indisponível no computador.",
            );
        };
        if agent.family == "claude" {
            let Ok(folder) = Folder::resolve(meta.directory(&project.dir)) else {
                return RemoteInput::Blocked("A pasta de trabalho do Claude está indisponível.");
            };
            if !self.claude_trusted.contains(&folder) {
                return RemoteInput::TrustClaude {
                    folder,
                    agent: &agent.id,
                };
            }
        }
        RemoteInput::Ready(&agent.id)
    }

    fn remote_snapshot(
        &self,
        task: Option<u64>,
        child: Option<&str>,
        team: Option<&str>,
        teams: bool,
    ) -> Value {
        let project_names: Vec<_> = self.state.projects.iter().map(Project::name).collect();
        let mut tasks: Vec<_> = self
            .state
            .projects
            .iter()
            .zip(&project_names)
            .flat_map(|(project, name)| {
                project.sessions.iter().map(move |(&id, meta)| {
                    let chat = self.chats.get(&id);
                    let status =
                        TaskStatus::observe(id, meta, chat, &self.sessions, &self.persistence);
                    (
                        status.group,
                        std::cmp::Reverse(id),
                        name,
                        meta,
                        chat,
                        status,
                    )
                })
            })
            .collect();
        tasks.sort_unstable_by_key(|(group, id, ..)| (*group, *id));
        let tasks: Vec<_> = tasks
            .into_iter()
            .map(|(group, id, project, meta, chat, status)| {
                json!({
                    "id":id.0, "name":meta.name, "project":project,
                    "status":status.label, "group":group.title(),
                    "attention":group == Group::Decision, "running":group == Group::Running,
                    "finishAction":status.finish_action(),
                    "pending":match status.pending(meta.needs_review) {
                        Some(Pending::Decision) => Some("decision"),
                        Some(Pending::Failure) => Some("failure"),
                        Some(Pending::Review) => Some("review"),
                        None => None,
                    },
                    "completed": status.turn_done(),
                    "lastMessage":meta.chat.as_ref().map(|h| h.count()),
                    "approvalId":chat.and_then(|c| c.approvals.front()).map(|a| a.remote_id),
                    "profile":status.profile(id.0, meta),
                    "room":meta.team_chat.is_some(),
                })
            })
            .collect();
        let detail = task.and_then(|id| {
            let (_, project, meta) = self.remote_task(id)?;
            Some(self.remote_detail(id, project, meta, child))
        });
        let projects: Vec<_> = self
            .state
            .projects
            .iter()
            .zip(&project_names)
            .enumerate()
            .filter(|(_, (project, _))| !project.standalone)
            .map(|(id, (_, name))| json!({"id": id, "name": name}))
            .collect();
        let agents: Vec<_> = self
            .catalog
            .agents
            .iter()
            .filter_map(|agent| {
                Adapter::for_agent(agent)?;
                Some(json!({"id": agent.id, "name": agent.caption()}))
            })
            .collect();
        let decisions: Vec<_> = self.team_decisions_ref().iter().map(|d| {
            let (kind, step) = match d.kind {
                DecisionKind::Plan => ("Plano da rodada", None),
                DecisionKind::Release(i) => ("Liberação de etapa", Some(i)),
                DecisionKind::Verdict(i) => ("Parecer da etapa", Some(i)),
            };
            json!({
                "team":d.room.map_or_else(||format!("run:{}",d.parent), |room|format!("room:{room}")),
                "kind":kind, "step":step, "role":d.role, "name":d.name,
                "actionable": self.mobile_decision_available(d),
                "project":project_names.get(d.project),
            })
        }).collect();
        let mut data = json!({
            "teamControl":self.remote.as_ref().is_some_and(|server|server.team_control.enabled()),
            "activeAgents":self.chats.values().filter(|c| c.busy).count(),
            "activeChildren":self.chats.values().flat_map(|c| &c.children).filter(|c| c.state.active()).count(),
            "creation": {
                "defaultAgent": self.state.selected_agent, "scanning": self.scan.is_some(),
            },
        });
        // Inserting an already projected Value into json! serializes and copies it.
        data["tasks"] = Value::Array(tasks);
        data["detail"] = detail.unwrap_or(Value::Null);
        data["decisions"] = Value::Array(decisions);
        data["creation"]["projects"] = Value::Array(projects);
        data["creation"]["agents"] = Value::Array(agents);
        if teams {
            data["teams"] = Value::Array(self.remote_team_summaries());
            data["teamCreation"] = self.remote_team_creation_options();
        }
        if let Some(id) = team {
            data["team"] = self.remote_team_detail(id).unwrap_or(Value::Null);
        }
        data
    }

    fn remote_detail(
        &self,
        id: u64,
        project: &Project,
        meta: &Meta,
        child_id: Option<&str>,
    ) -> Value {
        let chat = self.chats.get(&id);
        let status = TaskStatus::observe(id, meta, chat, &self.sessions, &self.persistence);
        let messages: Vec<_> = meta
            .chat
            .iter()
            .flat_map(|h| {
                h.messages
                    .iter()
                    .skip(h.messages.len().saturating_sub(60))
                    .map(|message| {
                        let mut data = json!({
                            "author":message.author, "user":message.author == "Você",
                            "time":message.sent_at, "attachments":message.attachments.len(),
                        });
                        data["text"] = Value::String(excerpt(&h.visible_message(message), 16000));
                        data
                    })
            })
            .collect();
        let streaming = chat.map_or(Value::Null, |c| {
            Value::String(excerpt(&displayed_text(&c.text, &c.preview_text), 20000))
        });
        let approval = chat
            .and_then(|chat| chat.approvals.front())
            .map(|approval| {
                json!({
                    "id":approval.remote_id, "description":approval.description,
                    "detail":approval.detail, "choices":approval.choices,
                })
            });
        let native = chat.map_or(&[][..], |chat| chat.children.as_slice());
        let mut children: Vec<_> = native
            .iter()
            .map(|child| {
                let (name, summary) = child.display_labels();
                json!({
                    "id":child.id, "name":name, "task":summary,
                    "status":child.state.label(), "activity":child.reported_activity,
                })
            })
            .collect();
        children.extend(
            project
                .sessions
                .iter()
                .filter(|(_, task)| task.parent_task == Some(id))
                .map(|(&child, meta)| {
                    let status = TaskStatus::observe(
                        child,
                        meta,
                        self.chats.get(&child),
                        &self.sessions,
                        &self.persistence,
                    );
                    let name = meta
                        .chat
                        .as_ref()
                        .and_then(|history| {
                            self.catalog
                                .agents
                                .iter()
                                .find(|agent| agent.id == history.agent)?
                                .profile
                                .as_deref()
                        })
                        .unwrap_or_else(|| status.profile(child, meta));
                    json!({"taskId":child,"name":name,"task":meta.name,"status":status.label})
                }),
        );
        let child = child_id
            .and_then(|id| native.iter().find(|child| child.id == id))
            .map(child_detail);
        let activities: Vec<_> = chat
            .into_iter()
            .flat_map(|c| {
                c.activity
                    .iter()
                    .skip(c.activity.len().saturating_sub(8))
                    .map(|entry| activity(&entry.item))
            })
            .collect();
        let (input_blocked, folder_trust) = match self.remote_input(id, project, meta) {
            RemoteInput::Ready(_) => (None, None),
            RemoteInput::Blocked(reason) => (Some(reason), None),
            RemoteInput::TrustClaude { folder, agent } => (
                Some(claude_trust::REQUIRED),
                Some(json!({
                    "description": claude_trust::DESCRIPTION,
                    "path": folder.display(),
                    "confirmation": folder.confirmation(id, agent),
                })),
            ),
        };
        let mut data = json!({
            "id":id, "name":meta.name, "status":status.label, "project":project.name(),
            "finishAction":status.finish_action(),
            "profile":status.profile(id, meta), "inputBlocked":input_blocked,
        });
        data["messages"] = Value::Array(messages);
        data["stream"] = streaming;
        data["approval"] = approval.unwrap_or(Value::Null);
        data["children"] = Value::Array(children);
        data["child"] = child.unwrap_or(Value::Null);
        data["activities"] = Value::Array(activities);
        data["folderTrust"] = folder_trust.unwrap_or(Value::Null);
        data
    }
}

fn activity(item: &Activity) -> Value {
    json!({"kind":item.kind,"text":item.detail,"status":item.state.label()})
}

fn child_detail(child: &Child) -> Value {
    let (name, summary) = child.display_labels();
    let entries: Vec<_> = child
        .transcript
        .iter()
        .skip(child.transcript.len().saturating_sub(40))
        .map(|entry| match entry {
            ChildEntry::Message(message) => json!({
                "kind":match message.speaker {
                    Speaker::Sender => "Instrução",
                    Speaker::Agent => "Resposta",
                    Speaker::Progress => "Atualização",
                },
                "text":excerpt(&message.text, 8000),"time":message.sent_at,
            }),
            ChildEntry::Tool(tool) => activity(tool),
        })
        .collect();
    let mut data = json!({
        "id":child.id,"name":name,"status":child.state.label(),"task":summary,
        "preview":excerpt(&child.preview,8000),
        "result":excerpt(display_summary(child.summary()),8000),
    });
    data["entries"] = Value::Array(entries);
    data
}
