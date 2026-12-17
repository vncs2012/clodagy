//! One dedicated bot per room. All network operations require an explicit click.
mod panel;
#[cfg(test)]
mod tests;

use super::App;
use crate::{
    team::{
        collaboration::Id,
        telegram::{History, Link},
    },
    telegram::{self, Batch, Bot, Pairing},
    workspace::Project,
};
use eframe::egui;
use std::{
    collections::HashMap,
    io::Read,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Controller {
    sessions: HashMap<Id, Session>,
}

struct Session {
    room: u64,
    token: String,
    bot: Option<Bot>,
    challenge: Option<Challenge>,
    draft: String,
    confirm: Option<Confirm>,
    job: Option<Job>,
    notice: Option<Result<String, String>>,
}

struct Challenge {
    code: String,
    until: Instant,
    offset: Option<i64>,
}

impl Challenge {
    fn new() -> Result<Self, String> {
        let mut bytes = [0u8; 16];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut file| file.read_exact(&mut bytes))
            .map_err(|_| "Não foi possível gerar o link de vínculo.".to_string())?;
        Ok(Self {
            code: format!("{:032x}", u128::from_be_bytes(bytes)),
            until: Instant::now() + Duration::from_secs(300),
            offset: None,
        })
    }
}

enum Confirm {
    Send(Link, String),
    Unlink,
}

enum Reply {
    Connected(Bot),
    Paired(Pairing),
    Sent(i64, String),
    Received(Batch),
}

struct Job {
    link: Option<Link>,
    reply: async_channel::Receiver<Result<Reply, String>>,
}

impl Session {
    fn new(room: u64) -> Self {
        Self {
            room,
            token: String::new(),
            bot: None,
            challenge: None,
            draft: String::new(),
            confirm: None,
            job: None,
            notice: None,
        }
    }

    fn submit(
        &mut self,
        ctx: &egui::Context,
        history: &History,
        request: impl FnOnce(&str) -> Result<Reply, String> + Send + 'static,
    ) {
        if self.job.is_some() {
            return;
        }
        let (tx, reply) = async_channel::bounded(1);
        let token = self.token.clone();
        let ctx = ctx.clone();
        self.confirm = None;
        self.notice = None;
        if std::thread::Builder::new()
            .name("clodagy-telegram".into())
            .spawn(move || {
                let _ = tx.send_blocking(request(&token));
                ctx.request_repaint();
            })
            .is_err()
        {
            self.notice = Some(Err("Não foi possível iniciar a comunicação.".into()));
            return;
        }
        self.job = Some(Job {
            reply,
            link: history.link.clone(),
        });
    }

    fn apply(&mut self, history: &mut History, reply: Reply) -> Result<(String, bool), String> {
        match reply {
            Reply::Connected(bot) => {
                let mut changed = false;
                let notice = if let Some(link) = &mut history.link {
                    if bot.id != link.bot {
                        return Err(
                            "Este token é de outro bot. Use o bot já vinculado a esta sala.".into(),
                        );
                    }
                    if bot.username != link.username {
                        link.username.clone_from(&bot.username);
                        changed = true;
                    }
                    "Conexão retomada. Use Buscar mensagens para consultar o Telegram."
                } else {
                    self.challenge = Some(Challenge::new()?);
                    "Bot verificado. Agora vincule sua conversa privada."
                };
                self.bot = Some(bot);
                Ok((notice.into(), changed))
            }
            Reply::Paired(pair) => {
                let bot = self.bot.as_ref().ok_or("Verifique o bot novamente.")?;
                let challenge = self
                    .challenge
                    .as_mut()
                    .filter(|c| c.until > Instant::now())
                    .ok_or("O link expirou. Gere um novo link.")?;
                let Some(chat) = pair.chat else {
                    challenge.offset = pair.next;
                    return Ok(("Vínculo ainda não encontrado. Abra o link, toque em Iniciar e verifique novamente.".into(),false));
                };
                history.link = Some(Link::new(bot.id, bot.username.clone(), chat, pair.next));
                self.challenge = None;
                Ok((
                    "Conversa privada vinculada. Nenhuma mensagem da sala foi enviada.".into(),
                    true,
                ))
            }
            Reply::Sent(id, text) => {
                history.record(id, true, text, crate::chat::now_timestamp());
                self.draft.clear();
                Ok(("Mensagem enviada ao Telegram.".into(), true))
            }
            Reply::Received(batch) => {
                let skipped = batch.skipped;
                let (added, changed) = history.receive(batch);
                let mut note = match added {
                    0 => "Nenhuma mensagem nova.".into(),
                    1 => "Uma mensagem recebida.".into(),
                    _ => format!("{added} mensagens recebidas."),
                };
                if skipped > 0 {
                    note.push_str(&format!(
                        " Atualizações de outros chats ou sem texto aceito: {skipped}."
                    ));
                }
                Ok((note, changed))
            }
        }
    }
}

fn linked_elsewhere(projects: &[Project], scope: Id, bot: i64) -> bool {
    projects
        .iter()
        .flat_map(|p| p.sessions.values())
        .filter_map(|m| m.team_chat.as_ref())
        .any(|r| r.discussion.id != scope && r.telegram.link.as_ref().is_some_and(|l| l.bot == bot))
}

impl Controller {
    pub(super) fn poll(&mut self, projects: &mut [Project]) -> bool {
        let mut dirty = false;
        let mut ready = Vec::new();
        self.sessions.retain(|scope, session| {
            let Some(index) = projects.iter().position(|p| {
                p.sessions.get(&session.room).is_some_and(|m| {
                    !m.finished
                        && m.team_chat
                            .as_ref()
                            .is_some_and(|r| r.discussion.id == *scope)
                })
            }) else {
                return false;
            };
            if let Some(job) = &session.job {
                let result = match job.reply.try_recv() {
                    Ok(reply) => reply,
                    Err(async_channel::TryRecvError::Empty) => return true,
                    Err(async_channel::TryRecvError::Closed) => Err(
                        "A comunicação foi interrompida. Confira o Telegram antes de repetir."
                            .into(),
                    ),
                };
                ready.push((*scope, index, result));
            }
            true
        });
        for (scope, index, result) in ready {
            // A pending pairing reserves the bot too, so two rooms cannot consume
            // each other's getUpdates queue, even if both checks finish together.
            let taken = if let Ok(Reply::Connected(bot)) = &result {
                linked_elsewhere(projects, scope, bot.id)
                    || self
                        .sessions
                        .iter()
                        .any(|(k, s)| *k != scope && s.bot.as_ref().is_some_and(|b| b.id == bot.id))
            } else {
                false
            };
            let session = self.sessions.get_mut(&scope).unwrap();
            let job = session.job.take().unwrap();
            let room = projects[index]
                .sessions
                .get_mut(&session.room)
                .unwrap()
                .team_chat
                .as_mut()
                .unwrap();
            let history = &mut room.telegram;
            if history.link != job.link {
                *session = Session::new(session.room);
                session.notice = Some(Err(
                    "O vínculo mudou. Verifique a sala antes de continuar.".into()
                ));
                continue;
            }
            let applied = if taken {
                Err("Este bot já está em outra sala. Use um bot exclusivo ou desfaça o vínculo anterior.".into())
            } else {
                result.and_then(|reply| session.apply(history, reply))
            };
            session.notice = Some(applied.map(|(message, changed)| {
                dirty |= changed;
                message
            }));
        }
        dirty
    }
}

impl App {
    pub(super) fn room_telegram(&mut self, ui: &mut egui::Ui, id: u64) {
        let Some(meta) = self.state.projects[self.state.current]
            .sessions
            .get_mut(&id)
        else {
            return;
        };
        let Some(room) = &mut meta.team_chat else {
            return;
        };
        if meta.finished {
            ui.weak("Esta sala foi finalizada.");
            return;
        }
        let key = room.discussion.id;
        let session = self
            .teams
            .telegram
            .sessions
            .entry(key)
            .or_insert_with(|| Session::new(id));
        ui.push_id(("bot", key), |ui| {
            self.dirty |= session.show(ui, &mut room.telegram);
        });
    }
}
