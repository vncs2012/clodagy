//! Per-person capability links. Tokens never enter a job, a snapshot or the workspace.
use super::*;
use crate::team::collaboration::Id;
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

pub(super) fn routes() -> Router<Arc<Access>> {
    Router::new()
        .route(
            "/sala",
            get(|| async {
                asset(
                    "text/html; charset=utf-8",
                    include_str!("../../assets/remote/sala.html"),
                )
            }),
        )
        .route(
            "/sala.css",
            get(|| async {
                asset(
                    "text/css; charset=utf-8",
                    include_str!("../../assets/remote/sala.css"),
                )
            }),
        )
        .route(
            "/sala.js",
            get(|| async {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("../../assets/remote/sala.js"),
                )
            }),
        )
        .route("/sala/api", post(api))
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Action {
    Read {},
    Comment { text: String },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Scope {
    pub discussion: Id,
    pub task: u64,
    pub room: bool,
}

#[derive(Clone)]
pub(crate) struct Guest {
    pub id: u64,
    pub scope: Scope,
    pub name: String,
    pub can_comment: bool,
    until: Instant,
    wall_until: SystemTime,
    seen: Option<Instant>,
}

impl Guest {
    pub fn seconds_left(&self) -> u64 {
        self.until
            .saturating_duration_since(Instant::now())
            .min(
                self.wall_until
                    .duration_since(SystemTime::now())
                    .unwrap_or_default(),
            )
            .as_secs()
    }

    pub fn online(&self) -> bool {
        self.seen
            .is_some_and(|t| t.elapsed() < Duration::from_secs(12))
    }
}

struct Invite {
    key: String,
    guest: Guest,
    last_post: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Registry(Vec<Invite>);

impl Registry {
    fn prune(&mut self) {
        self.0.retain(|entry| entry.guest.seconds_left() > 0);
    }

    fn create(
        &mut self,
        scope: Scope,
        name: &str,
        can_comment: bool,
        minutes: u16,
    ) -> Result<u64, &'static str> {
        self.prune();
        let name = name.trim();
        if name.is_empty()
            || name.chars().count() > 40
            || name.chars().any(char::is_control)
            || matches!(name.to_lowercase().as_str(), "responsável" | "você")
        {
            return Err("Escolha um nome de até 40 caracteres para o convidado.");
        }
        if self
            .0
            .iter()
            .any(|i| i.guest.scope == scope && i.guest.name.to_lowercase() == name.to_lowercase())
        {
            return Err("Já existe um convite com esse nome nesta sala.");
        }
        if self.0.len() >= 32 {
            return Err("Limite de 32 convites ativos. Revogue um para continuar.");
        }
        if !matches!(minutes, 15 | 60 | 480) {
            return Err("Validade inválida.");
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let ttl = Duration::from_secs(u64::from(minutes) * 60);
        self.0.push(Invite {
            key: crate::chat::memory::new_key().map_err(|_| "Falha ao criar o link.")?,
            guest: Guest {
                id,
                scope,
                name: name.to_owned(),
                can_comment,
                until: Instant::now() + ttl,
                wall_until: SystemTime::now() + ttl,
                seen: None,
            },
            last_post: None,
        });
        Ok(id)
    }

    fn authenticate(&self, key: &str) -> Option<u64> {
        self.0
            .iter()
            .find(|i| {
                bool::from(i.key.as_bytes().ct_eq(key.as_bytes())) && i.guest.seconds_left() > 0
            })
            .map(|i| i.guest.id)
    }

    fn get(&mut self, id: u64) -> Option<&mut Invite> {
        self.prune();
        self.0.iter_mut().find(|i| i.guest.id == id)
    }

    // Revalidate on the desktop, including changes made while the job waited.
    fn accept(&mut self, id: u64, action: &Action) -> Result<Guest, &'static str> {
        let invite = self.get(id).ok_or("Convite encerrado.")?;
        if matches!(action, Action::Comment { .. }) {
            if !invite.guest.can_comment {
                return Err("Seu acesso é somente leitura.");
            }
            if invite
                .last_post
                .is_some_and(|t| t.elapsed() < Duration::from_millis(750))
            {
                return Err("Aguarde um instante antes de comentar novamente.");
            }
            invite.last_post = Some(Instant::now());
        }
        invite.guest.seen = Some(Instant::now());
        Ok(invite.guest.clone())
    }

    fn revoke(&mut self, id: u64) {
        self.0.retain(|i| i.guest.id != id);
    }
}

impl Server {
    fn guests(&self) -> std::sync::MutexGuard<'_, Registry> {
        self.access.guests.lock().unwrap()
    }

    pub(crate) fn invite(
        &self,
        scope: Scope,
        name: &str,
        can_comment: bool,
        minutes: u16,
    ) -> Result<u64, &'static str> {
        self.guests().create(scope, name, can_comment, minutes)
    }

    pub(crate) fn retain_guests(&self, mut active: impl FnMut(Scope) -> bool) {
        self.guests().0.retain(|i| active(i.guest.scope));
    }

    pub(crate) fn has_private_link(&self) -> bool {
        self.access.private.read().unwrap().is_some()
    }

    pub(crate) fn guest_link(&self, id: u64) -> Option<String> {
        let base = self.access.private.read().unwrap().as_ref().map_or_else(
            || format!("http://{}", self.access.local),
            |host| format!("https://{host}"),
        );
        Some(format!("{base}/sala#{}", self.guests().get(id)?.key))
    }

    pub(crate) fn participants(&self, scope: Scope) -> Vec<Guest> {
        let mut guests = self.guests();
        guests.prune();
        guests
            .0
            .iter()
            .filter(|i| i.guest.scope == scope)
            .map(|i| i.guest.clone())
            .collect()
    }

    pub(crate) fn set_comment(&self, id: u64, allow: bool) {
        if let Some(i) = self.guests().get(id) {
            i.guest.can_comment = allow;
        }
    }

    pub(crate) fn revoke_guest(&self, id: u64) {
        self.guests().revoke(id);
    }

    pub(crate) fn accept_guest(&self, id: u64, action: &Action) -> Result<Guest, &'static str> {
        self.guests().accept(id, action)
    }
}

async fn api(State(access): State<Arc<Access>>, req: HttpRequest) -> Response {
    let headers = req.headers();
    let grant = if same_origin(&access, headers) {
        bearer(headers).and_then(|key| access.guests.lock().unwrap().authenticate(key))
    } else {
        None
    };
    let Some(grant) = grant else {
        return error(StatusCode::UNAUTHORIZED, "Convite inválido ou encerrado.");
    };
    let body = match json_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Ok(action) = serde_json::from_slice::<Action>(&body) else {
        return error(StatusCode::BAD_REQUEST, "Solicitação inválida.");
    };
    dispatch(&access, Request::Guest { grant, action }, false).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_client_supplied_scope_identity_or_control() {
        for req in [
            json!({"op":"comment","text":"ok","name":"X"}),
            json!({"op":"read","task":1}),
            json!({"op":"team_decide"}),
            json!({"op":"snapshot"}),
            json!({"op":"send","text":"abc"}),
        ] {
            assert!(serde_json::from_value::<Action>(req).is_err());
        }
        assert!(
            serde_json::from_value::<Request>(
                json!({"op":"guest","grant":1,"action":{"op":"read"}})
            )
            .is_err()
        );
    }

    #[test]
    fn permissions_are_individual_and_rechecked_at_delivery() {
        let mut r = Registry::default();
        let scope = Scope {
            task: 7,
            discussion: Id::default(),
            room: false,
        };
        let a = r.create(scope, "Ana", true, 15).unwrap();
        let b = r.create(scope, "Bia", false, 60).unwrap();
        assert!(r.create(scope, " ana ", false, 60).is_err());
        assert!(r.create(scope, "Você", true, 60).is_err());
        let action = Action::Comment { text: "ok".into() };
        let key = r.get(a).unwrap().key.clone();
        assert_eq!(r.authenticate(&key), Some(a));
        assert!(r.accept(b, &action).is_err());
        r.get(a).unwrap().guest.can_comment = false;
        assert!(r.accept(a, &action).is_err());
        r.get(b).unwrap().guest.can_comment = true;
        assert!(r.accept(b, &action).is_ok());
        r.revoke(a);
        assert!(r.authenticate(&key).is_none());
        assert!(r.accept(a, &Action::Read {}).is_err());
        let key = r.get(b).unwrap().key.clone();
        r.get(b).unwrap().guest.wall_until = SystemTime::now();
        assert!(r.authenticate(&key).is_none());
        assert!(r.accept(b, &Action::Read {}).is_err());
    }
}
