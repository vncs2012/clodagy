mod fixed;
mod monitor;
pub(crate) mod sharing;
mod tailscale;

use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    extract::{Request as HttpRequest, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use eframe::egui;
use image::ImageEncoder;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io,
    net::TcpListener,
    sync::{Arc, Mutex, RwLock},
    thread,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

pub use fixed::FixedLink;

const MAX_BODY: usize = 6 * crate::chat::MAX_PROMPT_BYTES + 4096;
const WAIT: Duration = Duration::from_secs(3);

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    #[serde(skip)]
    Guest {
        grant: u64,
        action: sharing::Action,
    },
    Snapshot {
        task: Option<u64>,
        child: Option<String>,
        team: Option<String>,
        #[serde(default)]
        teams: bool,
        #[serde(default)]
        monitor: bool,
    },
    TeamCreate {
        template: usize,
        version: String,
        project: Option<usize>,
        #[serde(rename = "projectVersion")]
        project_version: Option<String>,
        agent: String,
        name: String,
    },
    TeamSend {
        team: String,
        text: String,
    },
    TeamDecide {
        team: String,
        version: String,
        choice: TeamChoice,
        evidence: Option<String>,
        #[serde(rename = "reviewVersion")]
        review_version: Option<u8>,
    },
    Create {
        project: Option<usize>,
        agent: String,
        name: String,
    },
    Send {
        task: u64,
        text: String,
    },
    TrustClaude {
        task: u64,
        confirmation: String,
    },
    Decide {
        task: u64,
        approval: u64,
        choice: String,
    },
    SetFinished {
        task: u64,
        finished: bool,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TeamChoice {
    Start,
    Discard,
    Release,
    Deny,
    Approve,
    Reject,
    Stop,
}

impl TeamChoice {
    fn valid(self, version: &str, evidence: Option<&str>) -> bool {
        if version.len() != 32 || !version.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        match self {
            Self::Approve | Self::Reject => evidence.is_some_and(|s| {
                s.len() <= 4 * crate::team::MAX_TEXT
                    && crate::team::verdict::manual(self == Self::Approve, s).is_ok()
            }),
            _ => evidence.is_none(),
        }
    }
}

/// Only the current server instance can grant team controls. A saved link
/// reconnects with controls off. Each re-enable invalidates previous reviews.
#[derive(Default)]
pub struct TeamControl(Option<[std::hash::RandomState; 2]>);

impl TeamControl {
    pub fn enabled(&self) -> bool {
        self.0.is_some()
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled != self.enabled() {
            self.0 = enabled.then(Default::default);
        }
    }

    pub fn version(&self, scope: impl std::hash::Hash) -> Option<String> {
        use std::hash::BuildHasher;
        let [a, b] = self.0.as_ref()?;
        Some(format!(
            "{:016x}{:016x}",
            a.hash_one(&scope),
            b.hash_one(&scope)
        ))
    }
}

pub struct Job {
    pub request: Request,
    pub reply: async_channel::Sender<Result<Value, String>>,
    pub deadline: Instant,
}

struct Access {
    guests: Mutex<sharing::Registry>,
    local: String,
    port: u16,
    private: Arc<RwLock<Option<String>>>,
    key: String,
    queue: async_channel::Sender<Job>,
    now: Mutex<Option<Instant>>,
    monitor: Mutex<monitor::Sampler>,
}

pub struct Server {
    access: Arc<Access>,
    pub team_control: TeamControl,
    pub jobs: async_channel::Receiver<Job>,
    stop: async_channel::Sender<()>,
    worker: Option<thread::JoinHandle<()>>,
    tunnel: tailscale::Tunnel,
}

impl Server {
    pub fn start(ctx: &egui::Context, fixed: Option<&FixedLink>) -> io::Result<Self> {
        let port = fixed.map_or(0, |link| link.port);
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        listener.set_nonblocking(true)?;
        let local = listener.local_addr()?;
        let key = match fixed {
            Some(link) => link.key.clone(),
            None => crate::chat::memory::new_key()?,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (queue, jobs) = async_channel::bounded(8);
        let (stop, stopped) = async_channel::bounded(1);
        let access = Arc::new(Access {
            local: local.to_string(),
            port: local.port(),
            private: Default::default(),
            key,
            queue,
            now: Mutex::new(None),
            monitor: Mutex::default(),
            guests: Mutex::default(),
        });
        let tunnel = tailscale::Tunnel::start(
            local,
            access.private.clone(),
            fixed.map(|link| link.authority.clone()),
            ctx.clone(),
        )?;
        let state = access.clone();
        let worker = thread::Builder::new()
            .name("clodagy-http".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
                        return;
                    };
                    let icon = panel_icon(128).ok();
                    let small = panel_icon(192).ok();
                    let large = panel_icon(512).ok();
                    let router = sharing::routes()
                        .route(
                            "/",
                            get(|| async {
                                asset(
                                    "text/html; charset=utf-8",
                                    include_str!("../assets/remote/index.html"),
                                )
                            }),
                        )
                        .route(
                            "/clodagy.png",
                            get(move || async move { icon_response(icon) }),
                        )
                        .route(
                            "/icon-192.png",
                            get(move || async move { icon_response(small) }),
                        )
                        .route(
                            "/icon-512.png",
                            get(move || async move { icon_response(large) }),
                        )
                        .route(
                            "/manifest.webmanifest",
                            get(|| async {
                                asset(
                                    "application/manifest+json",
                                    include_str!("../assets/remote/manifest.webmanifest"),
                                )
                            }),
                        )
                        .route(
                            "/sw.js",
                            get(|| async {
                                asset(
                                    "text/javascript; charset=utf-8",
                                    include_str!("../assets/remote/sw.js"),
                                )
                            }),
                        )
                        .route(
                            "/mobile.js",
                            get(|| async {
                                asset(
                                    "text/javascript; charset=utf-8",
                                    include_str!("../assets/remote/mobile.js"),
                                )
                            }),
                        )
                        .route(
                            "/painel.css",
                            get(|| async {
                                asset(
                                    "text/css; charset=utf-8",
                                    include_str!("../assets/remote/painel.css"),
                                )
                            }),
                        )
                        .route(
                            "/painel.js",
                            get(|| async {
                                asset(
                                    "text/javascript; charset=utf-8",
                                    include_str!("../assets/remote/painel.js"),
                                )
                            }),
                        )
                        .route("/api", post(api))
                        .layer(middleware::from_fn_with_state(state.clone(), protect))
                        .with_state(state);
                    // Dropping the current-thread runtime closes connections as well as the listener.
                    futures_lite::future::race(
                        async {
                            let _ = axum::serve(listener, router).await;
                        },
                        async {
                            let _ = stopped.recv().await;
                        },
                    )
                    .await;
                });
            })?;
        Ok(Self {
            access,
            team_control: TeamControl::default(),
            jobs,
            stop,
            worker: Some(worker),
            tunnel,
        })
    }

    pub fn private_link(&self) -> Option<String> {
        self.access
            .private
            .read()
            .unwrap()
            .as_ref()
            .map(|host| format!("https://{host}/#{}", self.access.key))
    }

    pub fn local_link(&self) -> String {
        format!("http://{}/#{}", self.access.local, self.access.key)
    }

    pub fn fixed_link(&self) -> Option<FixedLink> {
        let authority = self.access.private.read().unwrap().clone()?;
        Some(FixedLink {
            authority,
            port: self.access.port,
            key: self.access.key.clone(),
        })
    }

    pub fn tunnel_status(&self) -> &'static str {
        self.tunnel.status()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.jobs.close();
        self.stop.close();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn asset(content_type: &'static str, content: &'static str) -> Response {
    ([(header::CONTENT_TYPE, content_type)], content).into_response()
}

fn icon_response(icon: Option<Bytes>) -> Response {
    icon.map_or_else(
        || StatusCode::NOT_FOUND.into_response(),
        |icon| ([(header::CONTENT_TYPE, "image/png")], icon).into_response(),
    )
}

fn panel_icon(size: u32) -> image::ImageResult<Bytes> {
    let icon = crate::app_icon_at(size)?;
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes).write_image(
        icon.as_raw(),
        icon.width(),
        icon.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(Bytes::from(bytes))
}

fn host(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::HOST)?.to_str().ok()
}

fn local_request(access: &Access, headers: &HeaderMap) -> bool {
    host(headers) == Some(access.local.as_str())
}

fn private_request(access: &Access, headers: &HeaderMap) -> bool {
    let authority = access.private.read().unwrap();
    authority
        .as_deref()
        .is_some_and(|authority| host(headers) == Some(authority))
        && headers
            .get("tailscale-user-login")
            .is_some_and(|login| !login.is_empty())
}

async fn protect(State(access): State<Arc<Access>>, req: HttpRequest, next: Next) -> Response {
    let headers = req.headers();
    let mut response = if local_request(&access, headers) || private_request(&access, headers) {
        next.run(req).await
    } else {
        error(
            StatusCode::FORBIDDEN,
            "Este painel requer uma conexão privada.",
        )
    };
    for (name, value) in [
        ("cache-control", "no-store"),
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        (
            "content-security-policy",
            "default-src 'none'; script-src 'self'; style-src 'self'; manifest-src 'self'; worker-src 'self'; connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    response
}

fn same_origin(access: &Access, headers: &HeaderMap) -> bool {
    let expected = if private_request(access, headers) {
        host(headers).map(|authority| format!("https://{authority}"))
    } else if local_request(access, headers) {
        Some(format!("http://{}", access.local))
    } else {
        None
    };
    headers
        .get(header::ORIGIN)
        .and_then(|o| o.to_str().ok())
        .is_some_and(|origin| Some(origin) == expected.as_deref())
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
}

fn authorized(access: &Access, headers: &HeaderMap) -> bool {
    same_origin(access, headers)
        && bearer(headers)
            .is_some_and(|key| bool::from(key.as_bytes().ct_eq(access.key.as_bytes())))
}

async fn api(State(access): State<Arc<Access>>, req: HttpRequest) -> Response {
    if !authorized(&access, req.headers()) {
        return error(
            StatusCode::UNAUTHORIZED,
            "Abra o link atual em Preferências do Clodagy.",
        );
    }
    let body = match json_body(req, MAX_BODY).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    owner_request(&access, &body).await
}

async fn json_body(req: HttpRequest, limit: usize) -> Result<Bytes, Response> {
    if req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        != Some("application/json")
    {
        return Err(error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Formato inválido.",
        ));
    }
    match tokio::time::timeout(WAIT, to_bytes(req.into_body(), limit)).await {
        Ok(Ok(body)) => Ok(body),
        _ => Err(error(
            StatusCode::BAD_REQUEST,
            "A solicitação é grande demais ou demorou para chegar.",
        )),
    }
}

async fn owner_request(access: &Access, body: &[u8]) -> Response {
    let Ok(request) = serde_json::from_slice::<Request>(body) else {
        return error(StatusCode::BAD_REQUEST, "Solicitação inválida.");
    };
    let monitor = matches!(request, Request::Snapshot { monitor: true, .. });
    match &request {
        Request::Snapshot {
            team: Some(team), ..
        }
        | Request::TeamSend { team, .. }
        | Request::TeamDecide { team, .. }
            if team.is_empty() || team.len() > 64 =>
        {
            return error(StatusCode::BAD_REQUEST, "Equipe inválida.");
        }
        Request::Snapshot {
            child: Some(child), ..
        } if child.len() > 256 => {
            return error(StatusCode::BAD_REQUEST, "Subagente inválido.");
        }
        Request::TeamCreate { version, .. } if version.len() > 128 || version.is_empty() => {
            return error(StatusCode::BAD_REQUEST, "Equipe inválida.");
        }
        Request::Create { name, .. } | Request::TeamCreate { name, .. }
            if name.chars().count() > 120 || name.chars().any(char::is_control) =>
        {
            return error(
                StatusCode::BAD_REQUEST,
                "Informe um nome de até 120 caracteres.",
            );
        }
        Request::Create { agent, .. } | Request::TeamCreate { agent, .. }
            if agent.is_empty() || agent.len() > 512 =>
        {
            return error(StatusCode::BAD_REQUEST, "Escolha um perfil disponível.");
        }
        Request::Send { text, .. } | Request::TeamSend { text, .. }
            if text.trim().is_empty() || text.len() > crate::chat::MAX_PROMPT_BYTES =>
        {
            return error(
                StatusCode::BAD_REQUEST,
                "Informe uma mensagem de até 64 kB.",
            );
        }
        Request::TeamDecide {
            version,
            choice,
            evidence,
            ..
        } if !choice.valid(version, evidence.as_deref()) => {
            return error(
                StatusCode::BAD_REQUEST,
                "Decisão, versão ou evidência inválida.",
            );
        }
        Request::Decide { choice, .. } if choice.len() > 256 => {
            return error(StatusCode::BAD_REQUEST, "Escolha inválida.");
        }
        _ => {}
    }
    if !matches!(request, Request::Snapshot { .. }) {
        let mut last = access.now.lock().unwrap();
        let now = Instant::now();
        if last.is_some_and(|time| now.duration_since(time) < Duration::from_millis(250)) {
            return error(
                StatusCode::TOO_MANY_REQUESTS,
                "Aguarde um instante e tente novamente.",
            );
        }
        *last = Some(now);
    }
    dispatch(access, request, monitor).await
}

async fn dispatch(access: &Access, request: Request, monitor: bool) -> Response {
    let (reply, response) = async_channel::bounded(1);
    if access
        .queue
        .try_send(Job {
            request,
            reply,
            deadline: Instant::now() + WAIT,
        })
        .is_err()
    {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Clodagy está ocupado. Tente novamente.",
        );
    }
    match tokio::time::timeout(WAIT, response.recv()).await {
        Ok(Ok(Ok(mut data))) => {
            if monitor {
                data["system"] = access.monitor.lock().unwrap().read();
            }
            json_response(StatusCode::OK, data)
        }
        Ok(Ok(Err(message))) => error(StatusCode::CONFLICT, &message),
        _ => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "A resposta não chegou. Confira a conversa antes de tentar novamente.",
        ),
    }
}

fn json_response(status: StatusCode, data: Value) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        Body::from(data.to_string()),
    )
        .into_response()
}

fn error(status: StatusCode, message: &str) -> Response {
    json_response(status, json!({"error": message}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_opt_in_to_teams_and_monitoring_and_accept_older_clients() {
        for body in [
            json!({"op":"snapshot"}),
            json!({"op":"snapshot","task":7,"child":null}),
        ] {
            assert!(matches!(
                serde_json::from_value::<Request>(body),
                Ok(Request::Snapshot {
                    team: None,
                    teams: false,
                    monitor: false,
                    ..
                })
            ));
        }
        let request = json!({"op":"snapshot","team":"room:10","monitor":true});
        assert!(matches!(serde_json::from_value::<Request>(request),
            Ok(Request::Snapshot {team:Some(id), teams:false, monitor:true, ..}) if id=="room:10"));
    }

    #[test]
    fn mobile_approval_accepts_a_numeric_review_version_but_no_settings() {
        let mut request = json!({"op":"team_decide","team":"room:1","version":"a".repeat(32),"choice":"start","reviewVersion":1});
        assert!(matches!(
            serde_json::from_value::<Request>(request.clone()),
            Ok(Request::TeamDecide {
                review_version: Some(1),
                ..
            })
        ));
        for key in [
            "skill",
            "model",
            "share",
            "advanced",
            "card",
            "review_version",
        ] {
            let mut extra = request.clone();
            extra[key] = json!(true);
            assert!(serde_json::from_value::<Request>(extra).is_err());
        }
        for invalid in [json!("1"), json!(true), json!(-1), json!(256)] {
            request["reviewVersion"] = invalid;
            assert!(serde_json::from_value::<Request>(request.clone()).is_err());
        }
    }

    #[test]
    fn mobile_clients_cannot_send_new_team_definitions_or_unversioned_approvals() {
        for body in [
            json!({"op":"team_decide","team":"room:1","choice":"start"}),
            json!({"op":"team_decide","team":"room:1","version":"a","choice":"edit"}),
            json!({"op":"team_decide","team":"room:1","version":"a","choice":"start","grant":true}),
            json!({"op":"team_decide","team":"room:1","version":"a","choice":"release","step":3}),
            json!({"op":"team_create","template":0,"agent":"codex","name":"Sala"}),
            json!({"op":"team_create","template":0,"version":"a","agent":"codex","name":"","steps":[]}),
            json!({"op":"team_send","team":"room:1","text":"Revisar","approve":true}),
            json!({"op":"team_approve","team":"room:1"}),
        ] {
            assert!(serde_json::from_value::<Request>(body).is_err());
        }
    }

    #[test]
    fn mobile_verdict_requires_bounded_evidence_and_other_actions_have_no_payload() {
        let version = "a".repeat(32);
        for choice in [TeamChoice::Approve, TeamChoice::Reject] {
            assert!(!choice.valid(&version, None));
            assert!(!choice.valid(&version, Some(" \n ")));
            assert!(choice.valid(&version, Some(&"🧪".repeat(4000))));
            assert!(!choice.valid(&version, Some(&"x".repeat(4001))));
        }
        for choice in [
            TeamChoice::Start,
            TeamChoice::Discard,
            TeamChoice::Release,
            TeamChoice::Deny,
            TeamChoice::Stop,
        ] {
            assert!(choice.valid(&version, None));
            assert!(!choice.valid("abc", None));
            assert!(!choice.valid(&"z".repeat(32), None));
            assert!(!choice.valid(&version, Some("instrução extra")));
        }
    }

    #[test]
    fn mobile_control_starts_off_and_is_bound_to_the_session_and_reviewed_scope() {
        let mut control = TeamControl::default();
        let scope = (4, 7, 1, "release");
        assert!(control.version(scope).is_none());
        control.set_enabled(true);
        let initial = control.version(scope).unwrap();
        assert!(TeamChoice::Release.valid(&initial, None));
        control.set_enabled(true);
        assert_eq!(control.version(scope).unwrap(), initial);
        for other in [
            (5, 7, 1, "release"),
            (4, 8, 1, "release"),
            (4, 7, 2, "release"),
            (4, 7, 1, "verdict"),
        ] {
            assert_ne!(control.version(other).unwrap(), initial);
        }
        control.set_enabled(false);
        assert!(control.version(scope).is_none());
        control.set_enabled(true);
        assert_ne!(control.version(scope).unwrap(), initial);
        let mut restarted = TeamControl::default();
        restarted.set_enabled(true);
        assert_ne!(control.version(scope), restarted.version(scope));
    }

    fn fixture() -> Access {
        let (queue, _) = async_channel::bounded(1);
        Access {
            local: "127.0.0.1:3000".into(),
            port: 3000,
            private: Arc::new(RwLock::new(Some("desktop.example.ts.net:3000".into()))),
            key: "fixture-key".into(),
            queue,
            now: Mutex::new(None),
            monitor: Mutex::default(),
            guests: Mutex::default(),
        }
    }

    #[test]
    fn remote_api_requires_the_private_proxy_origin_and_link_key() {
        let access = fixture();
        let mut headers = HeaderMap::new();
        headers.insert(
            header::HOST,
            HeaderValue::from_static("desktop.example.ts.net:3000"),
        );
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://desktop.example.ts.net:3000"),
        );
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer fixture-key"),
        );
        assert!(!private_request(&access, &headers));
        assert!(!authorized(&access, &headers));

        headers.insert(
            "tailscale-user-login",
            HeaderValue::from_static("qa@example.test"),
        );
        assert!(private_request(&access, &headers));
        assert!(authorized(&access, &headers));

        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://other.example.test"),
        );
        assert!(!authorized(&access, &headers));
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://desktop.example.ts.net:3000"),
        );
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer wrong"),
        );
        assert!(!authorized(&access, &headers));
    }

    #[test]
    fn local_preview_rejects_other_origins_and_query_tokens() {
        let access = fixture();
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static("127.0.0.1:3000"));
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://127.0.0.1:3000"),
        );
        assert!(local_request(&access, &headers));
        assert!(!authorized(&access, &headers));

        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer fixture-key"),
        );
        assert!(authorized(&access, &headers));
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://127.0.0.1:3001"),
        );
        assert!(!authorized(&access, &headers));
        headers.insert(
            header::HOST,
            HeaderValue::from_static("localhost.example.test:3000"),
        );
        assert!(!local_request(&access, &headers));
    }
}
