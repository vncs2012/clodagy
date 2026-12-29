use super::App;
use eframe::egui;
use futures_lite::{StreamExt, future};
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};
use zbus::{Message, Proxy, connection, proxy::CacheProperties, zvariant::Value};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const ACTIONS: &[&str] = &["default", "Abrir conversa", "open", "Abrir conversa"];

#[derive(Clone, Copy)]
pub(super) enum Notice {
    Approval,
    Completed,
    Failed,
    TeamDecision,
    TeamFinished { complete: bool },
}

impl Notice {
    fn team(self) -> bool {
        matches!(self, Self::TeamDecision | Self::TeamFinished { .. })
    }

    fn card(self) -> (&'static str, &'static str) {
        match self {
            Self::TeamDecision => ("Equipe aguardando decisão", "dialog-question"),
            Self::TeamFinished { complete: true } => ("Rodada concluída", "dialog-information"),
            Self::TeamFinished { complete: false } => {
                ("Rodada encerrada com pendências", "dialog-warning")
            }
            Self::Approval => ("Aprovação necessária", "dialog-question"),
            Self::Completed => ("Turno concluído", "dialog-information"),
            Self::Failed => ("Falha no turno do agente", "dialog-warning"),
        }
    }
}

struct Click {
    task: u64,
    team: bool,
    token: String,
}

type Delivery = Result<Click, &'static str>;

struct Request {
    task: u64,
    body: String,
    kind: Notice,
}

pub(super) struct Notifications {
    tx: Sender<Delivery>,
    rx: Receiver<Delivery>,
    requests: Option<async_channel::Sender<Request>>,
    clicked: Option<Click>,
    reported: bool,
}

impl Default for Notifications {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            requests: None,
            clicked: None,
            reported: false,
        }
    }
}

impl Notifications {
    pub fn post(
        &mut self,
        ctx: &egui::Context,
        task: u64,
        name: &str,
        project: &str,
        kind: Notice,
        hide_names: bool,
    ) {
        if self
            .requests
            .as_ref()
            .is_none_or(|requests| requests.is_closed())
        {
            let (requests, queue) = async_channel::unbounded();
            let tx = self.tx.clone();
            let ctx = ctx.clone();
            self.requests = Some(requests);
            thread::spawn(move || {
                if async_io::block_on(desktop(queue, &tx, &ctx)).is_err() {
                    deliver(
                        &tx,
                        &ctx,
                        Err(
                            "Notificações indisponíveis. Confira o serviço de notificações do Linux.",
                        ),
                    );
                }
            });
        }
        let body = notification_body(name, project, hide_names);
        let _ = self
            .requests
            .as_ref()
            .unwrap()
            .try_send(Request { task, body, kind });
    }

    fn receive(&mut self) -> Option<&'static str> {
        let mut error = None;
        for delivery in self.rx.try_iter() {
            match delivery {
                Ok(click) => self.clicked = Some(click),
                Err(text) if !self.reported => {
                    self.reported = true;
                    error = Some(text);
                }
                _ => {}
            }
        }
        error
    }
}

impl App {
    pub(super) fn process_notifications(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if let Some(error) = self.notifications.receive() {
            self.notice.get_or_insert_with(|| error.to_owned());
        }
        if self.quit || self.creating_worktree() {
            return;
        }
        let Some(click) = self.notifications.clicked.take() else {
            return;
        };
        if !self.state.projects.iter().any(|p| {
            p.sessions
                .get(&click.task)
                .is_some_and(|meta| meta.chat.is_some())
        }) {
            return;
        }
        self.dialog = None;
        ctx.memory_mut(|m| m.close_popup());
        if click.team {
            self.open_team_notice(click.task);
        } else {
            self.open_inbox_task(click.task);
        }
        super::activation::show_window(ctx, frame, click.token);
    }
}

fn notification_body(name: &str, project: &str, hide_names: bool) -> String {
    if hide_names {
        return String::new();
    }
    format!("{}\n{}", plain_text(name), plain_text(project))
}

fn plain_text(text: &str) -> String {
    text.chars().take(120).filter(|c| !c.is_control()).collect()
}

fn deliver(tx: &Sender<Delivery>, ctx: &egui::Context, value: Delivery) {
    let _ = tx.send(value);
    ctx.request_repaint();
}

enum DesktopEvent {
    Request(Result<Request, async_channel::RecvError>),
    Signal(Option<Message>),
}

async fn desktop(
    requests: async_channel::Receiver<Request>,
    tx: &Sender<Delivery>,
    ctx: &egui::Context,
) -> zbus::Result<()> {
    let connection = connection::Builder::session()?
        .method_timeout(Duration::from_secs(5))
        .build()
        .await?;
    let proxy = zbus::proxy::Builder::<Proxy<'_>>::new(&connection)
        .destination(SERVICE)?
        .path(PATH)?
        .interface(SERVICE)?
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    // The method also starts the notification service on desktops with D-Bus activation.
    let caps: Vec<String> = proxy.call("GetCapabilities", &()).await?;
    let supports_actions = caps.iter().any(|cap| cap == "actions");
    let supports_markup = caps.iter().any(|cap| cap == "body-markup");
    if !supports_actions {
        deliver(
            tx,
            ctx,
            Err("O serviço de notificações do Linux não oferece ações de clique."),
        );
    }

    let mut signals = proxy.receive_all_signals().await?;
    let mut pending = HashMap::<(String, u32), Click>::new();
    loop {
        match future::race(
            async { DesktopEvent::Request(requests.recv().await) },
            async { DesktopEvent::Signal(signals.next().await) },
        )
        .await
        {
            DesktopEvent::Request(Ok(request)) => {
                let replaces = replacement(&pending, &request);
                let result = post_notice(
                    &proxy,
                    &request,
                    supports_actions,
                    supports_markup,
                    replaces,
                )
                .await;
                match result {
                    Ok((owner, id)) if supports_actions => {
                        pending.retain(|(sender, _), _| sender == &owner);
                        pending.insert(
                            (owner, id),
                            Click {
                                task: request.task,
                                team: request.kind.team(),
                                token: String::new(),
                            },
                        );
                    }
                    Ok(_) => {}
                    Err(_) => deliver(
                        tx,
                        ctx,
                        Err("O serviço de notificações do Linux não recebeu o aviso."),
                    ),
                }
            }
            DesktopEvent::Signal(Some(message)) => {
                if let Some(click) = handle_signal(&mut pending, message) {
                    deliver(tx, ctx, Ok(click));
                }
            }
            DesktopEvent::Request(Err(_)) => return Ok(()),
            DesktopEvent::Signal(None) => {
                return Err(zbus::Error::Failure(
                    "Conexão com o serviço de notificações encerrada".into(),
                ));
            }
        }
    }
}

// Coalesce notices for the same team while its desktop card is still open.
// A CLI permission prompt always has its own destination and notification ID.
fn replacement(pending: &HashMap<(String, u32), Click>, request: &Request) -> u32 {
    if request.kind.team() {
        for ((_, id), click) in pending {
            if click.team && click.task == request.task {
                return *id;
            }
        }
    }
    0
}

async fn post_notice(
    proxy: &Proxy<'_>,
    request: &Request,
    supports_actions: bool,
    supports_markup: bool,
    replaces: u32,
) -> zbus::Result<(String, u32)> {
    let (title, icon) = request.kind.card();
    let body = if supports_markup {
        request
            .body
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    } else {
        request.body.clone()
    };
    let actions = if !supports_actions {
        &[][..]
    } else if request.kind.team() {
        &["default", "Abrir equipe", "open", "Abrir equipe"]
    } else {
        ACTIONS
    };
    let hints = HashMap::from([("urgency", Value::U8(1))]);
    let reply = proxy
        .call_method(
            "Notify",
            &(
                "Clodagy",
                replaces,
                icon,
                title,
                body.as_str(),
                actions,
                hints,
                -1i32,
            ),
        )
        .await?;
    let owner = reply
        .header()
        .sender()
        .ok_or(zbus::Error::MissingField)?
        .to_string();
    Ok((owner, reply.body().deserialize()?))
}

fn handle_signal(pending: &mut HashMap<(String, u32), Click>, message: Message) -> Option<Click> {
    let header = message.header();
    let owner = header.sender()?.to_string();
    let body = message.body();
    match header.member()?.as_str() {
        "ActivationToken" => {
            let (id, token): (u32, String) = body.deserialize().ok()?;
            if let Some(click) = pending.get_mut(&(owner, id)) {
                click.token = token;
            }
        }
        "ActionInvoked" => {
            let (id, action): (u32, &str) = body.deserialize().ok()?;
            if matches!(action, "default" | "open") {
                return pending.remove(&(owner, id));
            }
        }
        "NotificationClosed" => {
            let (id, _): (u32, u32) = body.deserialize().ok()?;
            pending.remove(&(owner, id));
        }
        _ => {}
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_notice_privacy_preserves_legacy_profiles_and_saved_choices() {
        use crate::workspace::Workspace;
        let mut state = Workspace::default();
        assert!(state.hide_notification_names);
        let previous: Workspace = serde_json::from_str(r#"{"version":3}"#).unwrap();
        assert!(!previous.hide_notification_names);
        for hide in [false, true] {
            state.hide_notification_names = hide;
            let saved = serde_json::to_vec(&state).unwrap();
            let restored: Workspace = serde_json::from_slice(&saved).unwrap();
            assert_eq!(restored.hide_notification_names, hide);
        }
    }

    #[test]
    fn private_notices_omit_the_whole_label_and_project() {
        for label in [
            "Tarefa privada",
            "Equipe · Revisor",
            "Cartão #42 · Bloqueado",
        ] {
            assert!(notification_body(label, "Cliente", true).is_empty());
        }
        assert_eq!(
            notification_body("Revisar\t", "Oficina\n", false),
            "Revisar\nOficina"
        );
    }

    #[test]
    fn team_updates_replace_only_their_own_card_and_never_a_permission_request() {
        let mut pending = HashMap::new();
        for (id, task, team) in [(11, 20, true), (12, 21, true), (13, 20, false)] {
            pending.insert(
                ("owner".to_string(), id),
                Click {
                    task,
                    team,
                    token: String::new(),
                },
            );
        }
        let mut request = Request {
            task: 20,
            body: String::new(),
            kind: Notice::TeamDecision,
        };
        assert_eq!(replacement(&pending, &request), 11);
        request.kind = Notice::Approval;
        assert_eq!(replacement(&pending, &request), 0);
        request.kind = Notice::TeamFinished { complete: false };
        request.task = 21;
        assert_eq!(replacement(&pending, &request), 12);
        request.task = 22;
        assert_eq!(replacement(&pending, &request), 0);
    }
}
