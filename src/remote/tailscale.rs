use eframe::egui::Context;
use serde_json::Value;
use std::{
    io,
    net::SocketAddr,
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, RwLock, mpsc},
    thread,
    time::Duration,
};

type Authority = Arc<RwLock<Option<String>>>;

pub(super) struct Tunnel {
    stop: Option<mpsc::Sender<()>>,
    status: Arc<Mutex<&'static str>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Tunnel {
    pub(super) fn start(
        local: SocketAddr,
        authority: Authority,
        fixed: Option<String>,
        ctx: Context,
    ) -> io::Result<Self> {
        let (stop, stopped) = mpsc::channel();
        let status = Arc::new(Mutex::new("Verificando o Tailscale…"));
        let notify_status = status.clone();
        let worker = thread::Builder::new()
            .name("clodagy-tailscale".into())
            .spawn(move || {
                let notify = |message| {
                    *notify_status.lock().unwrap() = message;
                    ctx.request_repaint();
                };
                while let Err(message) =
                    publish(local, &authority, fixed.as_deref(), &stopped, &notify)
                {
                    *authority.write().unwrap() = None;
                    notify(message);
                    if fixed.is_none()
                        || stopped.recv_timeout(Duration::from_secs(10))
                            == Err(mpsc::RecvTimeoutError::Disconnected)
                    {
                        break;
                    }
                }
            })?;
        Ok(Self {
            stop: Some(stop),
            status,
            worker: Some(worker),
        })
    }

    pub(super) fn status(&self) -> &'static str {
        *self.status.lock().unwrap()
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn call(args: &[&str]) -> io::Result<Value> {
    let mut command = Command::new("tailscale");
    command.args(args).stdin(Stdio::null());
    let output = crate::process::collect(command, 1024 * 1024, Duration::from_secs(3))?;
    if !output.status.success() {
        return Err(io::Error::other("O Tailscale recusou a consulta."));
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn serve_config() -> io::Result<Value> {
    call(&["serve", "status", "--json"])
}

fn publish(
    local: SocketAddr,
    authority: &Authority,
    fixed: Option<&str>,
    stopped: &mpsc::Receiver<()>,
    notify: &impl Fn(&'static str),
) -> Result<(), &'static str> {
    let status = call(&["status", "--json"]).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            "Tailscale ausente no computador."
        } else {
            "Tailscale indisponível. Confira se está conectado."
        }
    })?;
    if status["BackendState"] != "Running" {
        return Err("Conecte o Tailscale no computador para gerar o link privado.");
    }
    let dns = status["Self"]["DNSName"]
        .as_str()
        .unwrap_or("")
        .trim_end_matches('.');
    if !valid_dns(dns) {
        return Err("Ative o MagicDNS no Tailscale para gerar o link privado.");
    }
    let port = local.port().to_string();
    let host = format!("{dns}:{port}");
    if fixed.is_some_and(|saved| saved != host) {
        return Err(
            "O endereço deste PC no Tailscale mudou. Revogue o link fixo para criar outro.",
        );
    }
    let target = format!("http://{local}");
    let config = serve_config().map_err(|_| "O Tailscale não disponibilizou o estado do Serve.")?;
    if !config.is_null() && !config.is_object() {
        return Err("O Tailscale retornou uma configuração de Serve desconhecida.");
    }
    if port_configured(&config, &port) {
        return Err("A porta está em uso no Tailscale. Desative e gere outro link.");
    }
    if stopped
        .try_recv()
        .is_err_and(|e| e == mpsc::TryRecvError::Disconnected)
    {
        return Ok(());
    }
    notify("Criando link HTTPS privado…");
    let flag = format!("--https={port}");
    let mut command = Command::new("tailscale");
    command
        .args(["serve", "--yes", &flag, &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let owner = std::process::id() as libc::pid_t;
    // The foreground Serve registration is tied to this child connection.
    unsafe {
        command.pre_exec(move || {
            crate::process::checked(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM))?;
            if libc::getppid() != owner {
                return Err(io::Error::from_raw_os_error(libc::EPIPE));
            }
            Ok(())
        });
    }
    let mut child = Foreground(
        command
            .spawn()
            .map_err(|_| "Não foi possível iniciar o Tailscale Serve.")?,
    );
    for _ in 0..5 {
        if stopped
            .recv_timeout(Duration::from_millis(350))
            .is_err_and(|e| e == mpsc::RecvTimeoutError::Disconnected)
        {
            return Ok(());
        }
        ensure_alive(&mut child.0)?;
        if serve_config().is_ok_and(|value| published(&value, &host, &target)) {
            *authority.write().unwrap() = Some(host);
            notify("Link privado disponível no Tailscale.");
            while stopped.recv_timeout(Duration::from_secs(1))
                != Err(mpsc::RecvTimeoutError::Disconnected)
            {
                ensure_alive(&mut child.0)?;
            }
            return Ok(());
        }
    }
    Err("O Tailscale não confirmou o link. Confira o HTTPS e a permissão para usar o Serve.")
}

fn ensure_alive(child: &mut Child) -> Result<(), &'static str> {
    if matches!(child.try_wait(), Ok(None)) {
        Ok(())
    } else {
        Err("O Tailscale encerrou o Serve. Confira o HTTPS e as permissões do perfil.")
    }
}

struct Foreground(Child);

impl Drop for Foreground {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) fn valid_dns(dns: &str) -> bool {
    dns.len() <= 253
        && dns.ends_with(".ts.net")
        && dns.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn port_configured(config: &Value, port: &str) -> bool {
    config.as_object().is_some_and(|entries| {
        entries.iter().any(|(key, child)| {
            key == port
                || key.rsplit_once(':').is_some_and(|(_, value)| value == port)
                || port_configured(child, port)
        })
    })
}

fn published(config: &Value, host: &str, target: &str) -> bool {
    if config["AllowFunnel"][host] == true {
        return false;
    }
    let Some((_, port)) = host.rsplit_once(':') else {
        return false;
    };
    config["Foreground"].as_object().is_some_and(|entries| {
        entries
            .values()
            .all(|foreground| foreground["AllowFunnel"][host] != true)
            && entries.values().any(|foreground| {
                foreground["TCP"][port]["HTTPS"] == true
                    && foreground["Web"][host]["Handlers"]["/"]["Proxy"] == target
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn private_link_requires_our_foreground_route_without_funnel() {
        let host = "desktop.example.ts.net:39452";
        let target = "http://127.0.0.1:39452";
        let mut config = json!({"Foreground":{"watch-session":{
            "TCP":{"39452":{"HTTPS":true}},
            "Web":{(host):{"Handlers":{"/":{"Proxy":target}}}}
        }}});
        assert!(port_configured(&config, "39452"));
        assert!(!port_configured(&config, "443"));
        assert!(published(&config, host, target));
        assert!(!published(&config, host, "http://127.0.0.1:3000"));

        config["AllowFunnel"][host] = json!(true);
        assert!(!published(&config, host, target));
        config["AllowFunnel"][host] = json!(false);
        config["Foreground"]["other-session"] = json!({"AllowFunnel":{(host):true}});
        assert!(!published(&config, host, target));
        config["Foreground"]["other-session"] = Value::Null;
        config["Foreground"]["watch-session"]["TCP"]["39452"]["HTTPS"] = json!(false);
        assert!(!published(&config, host, target));
        assert!(!published(
            &json!({"Web":{(host):{"Handlers":{"/":{"Proxy":target}}}}}),
            host,
            target
        ));
    }
}
