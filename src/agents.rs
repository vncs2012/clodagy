mod profiles;
use crate::process;
use serde::{Deserialize, Serialize};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read},
    os::{fd::AsRawFd, unix::fs::PermissionsExt},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const KNOWN: &[(&str, &str)] = &[
    ("claude", "Claude Code"),
    ("codex", "Codex CLI"),
    ("agy", "Antigravity CLI"),
    ("opencode", "OpenCode"),
    ("grok", "Grok Build"),
];

#[derive(Clone, Serialize, Deserialize)]
pub struct Manual {
    pub id: String,
    pub name: String,
    pub exe: PathBuf,
    pub args: Vec<String>,
}
#[derive(Clone, PartialEq, Eq)]
pub enum ConfigHome {
    Claude(PathBuf),
    Codex(PathBuf),
}
impl ConfigHome {
    pub fn variable(&self) -> &'static str {
        match self {
            Self::Claude(_) => "CLAUDE_CONFIG_DIR",
            Self::Codex(_) => "CODEX_HOME",
        }
    }
    pub fn path(&self) -> &Path {
        match self {
            Self::Claude(p) | Self::Codex(p) => p,
        }
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct Agent {
    pub family: String,
    pub profile: Option<String>,
    pub config_home: Option<ConfigHome>,
    pub id: String,
    pub name: String,
    pub exe: Option<PathBuf>,
    pub target: Option<PathBuf>,
    pub args: Vec<String>,
    pub resume: Option<String>,
    pub version: Option<String>,
    pub diagnostic: String,
    pub ready: bool,
    pub structured: bool,
    pub claude_subagent_text: bool,
    pub claude_streaming_text: bool,
}
#[derive(Clone, Default)]
pub struct Catalog {
    pub agents: Vec<Agent>,
    pub path: OsString,
}

impl Agent {
    pub fn interactive_only(&self) -> bool {
        matches!(self.family.as_str(), "opencode" | "grok")
    }
    pub fn profile_label(&self) -> &str {
        self.profile.as_deref().unwrap_or("Principal")
    }
    pub fn caption(&self) -> String {
        self.profile
            .as_ref()
            .map_or_else(|| self.name.clone(), |p| format!("{} · {p}", self.name))
    }
}
impl Catalog {
    pub fn groups(&self) -> Vec<&Agent> {
        let mut seen = std::collections::HashSet::new();
        self.agents
            .iter()
            .filter(|a| a.ready && seen.insert(&a.family))
            .collect()
    }
    pub fn profiles<'a>(&'a self, family: &'a str) -> impl Iterator<Item = &'a Agent> {
        self.agents
            .iter()
            .filter(move |a| a.family == family && a.ready)
    }
}

pub fn expanded(path: &Path) -> PathBuf {
    if let Ok(rest) = path.strip_prefix("~")
        && let Some(home) = env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    path.to_owned()
}
fn paths() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    let home = env::var_os("HOME").map(PathBuf::from);
    if let Some(h) = home {
        for suffix in [
            ".local/bin",
            "bin",
            ".opencode/bin",
            ".grok/bin",
            ".bun/bin",
            ".volta/bin",
            ".asdf/shims",
            ".local/share/mise/shims",
            ".cargo/bin",
            ".npm-global/bin",
            ".local/share/pnpm",
        ] {
            dirs.push(h.join(suffix));
        }
        for var in [
            "PNPM_HOME",
            "FNM_MULTISHELL_PATH",
            "NVM_BIN",
            "VOLTA_HOME",
            "ASDF_DATA_DIR",
            "MISE_DATA_DIR",
            "BUN_INSTALL",
            "NPM_CONFIG_PREFIX",
        ] {
            if let Some(v) = env::var_os(var) {
                let p = PathBuf::from(v);
                dirs.push(match var {
                    "VOLTA_HOME" | "BUN_INSTALL" | "FNM_MULTISHELL_PATH" | "NPM_CONFIG_PREFIX" => {
                        p.join("bin")
                    }
                    "ASDF_DATA_DIR" | "MISE_DATA_DIR" => p.join("shims"),
                    _ => p,
                });
            }
        }
        for (base, sub, end) in [
            (
                env::var_os("NVM_DIR")
                    .map(PathBuf::from)
                    .unwrap_or(h.join(".nvm")),
                "versions/node",
                "bin",
            ),
            (
                env::var_os("FNM_DIR")
                    .map(PathBuf::from)
                    .unwrap_or(h.join(".local/share/fnm")),
                "node-versions",
                "installation/bin",
            ),
        ] {
            if let Ok(entries) = fs::read_dir(base.join(sub)) {
                let mut installed: Vec<_> = entries.flatten().map(|e| e.path()).collect();
                installed.sort_by_cached_key(|p| {
                    p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .trim_start_matches('v')
                        .split('.')
                        .map(|s| s.parse::<u32>().unwrap_or(0))
                        .collect::<Vec<_>>()
                });
                dirs.extend(installed.into_iter().rev().map(|p| p.join(end)));
            }
        }
    }
    dirs.extend(["/usr/local/bin", "/usr/bin", "/bin", "/snap/bin"].map(PathBuf::from));
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|p| p.is_absolute() && seen.insert(p.clone()));
    dirs
}
pub fn validate(exe: &Path) -> io::Result<PathBuf> {
    if !exe.is_absolute() {
        return Err(io::Error::other(
            "Informe um caminho absoluto para o executável.",
        ));
    }
    let target = exe
        .canonicalize()
        .map_err(|e| io::Error::other(format!("Caminho ou destino do link indisponível ({e}).")))?;
    let meta = target.metadata()?;
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return Err(io::Error::other(
            "O caminho precisa apontar para um arquivo executável.",
        ));
    }
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(exe.as_os_str().as_bytes()).map_err(io::Error::other)?;
    if unsafe { libc::faccessat(libc::AT_FDCWD, name.as_ptr(), libc::X_OK, libc::AT_EACCESS) } < 0 {
        return Err(io::Error::other(format!(
            "Sem permissão efetiva de execução ({})",
            io::Error::last_os_error()
        )));
    }
    for p in [exe, target.as_path()] {
        if matches!(
            p.file_name().and_then(OsStr::to_str),
            Some(
                "npx"
                    | "npx-cli.js"
                    | "npm"
                    | "npm-cli.js"
                    | "uvx"
                    | "bunx"
                    | "pnpx"
                    | "docker"
                    | "podman"
            )
        ) {
            return Err(io::Error::other(
                "Cadastre o executável instalado da CLI diretamente.",
            ));
        }
    }
    Ok(target)
}
pub(crate) fn inspect(exe: &Path, path: &OsStr, flag: &str, limit: usize) -> io::Result<String> {
    inspect_args(exe, path, &[flag.to_owned()], limit)
}
fn inspect_args(exe: &Path, path: &OsStr, args: &[String], limit: usize) -> io::Result<String> {
    let query = process::Query::start()?;
    let mut p = process::capture(exe, args, path)?;
    let fd = p.master.as_raw_fd();
    unsafe {
        process::checked(libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK))?;
    }
    let until = Instant::now() + Duration::from_secs(3);
    let mut text = Vec::new();
    let mut buf = [0; 1024];
    let wait = |fds: &mut [libc::pollfd]| {
        query.wait(fds, until).map_err(|error| {
            if error.kind() == io::ErrorKind::TimedOut {
                io::Error::other("A verificação excedeu 3 segundos.")
            } else {
                error
            }
        })
    };
    loop {
        let mut watch = [process::poll_fd(fd, libc::POLLIN)];
        wait(&mut watch)?;
        match p.master.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if text.len() + n > limit {
                    return Err(io::Error::other("A saída excedeu o limite de diagnóstico."));
                }
                text.extend_from_slice(&buf[..n]);
            }
            Err(e) if e.raw_os_error() == Some(libc::EIO) => break,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
    let helper = process::pidfd(p.helper.id())?;
    let mut watch = [process::poll_fd(helper.as_raw_fd(), libc::POLLIN)];
    wait(&mut watch)?;
    let status = p.helper.wait()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "A CLI recusou {args:?} ({status}). Verifique a instalação e as permissões."
        )));
    }
    Ok(String::from_utf8_lossy(&text).into_owned())
}
fn version(output: &str) -> String {
    output
        .lines()
        .rev()
        .find(|l| {
            l.split([' ', '-', '/']).any(|s| {
                s.trim_start_matches('v')
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_digit)
                    && s.contains('.')
            })
        })
        .map(|s| s.chars().filter(|c| !c.is_control()).take(120).collect())
        .unwrap_or_default()
}
fn has_command(help: &str, command: &str) -> bool {
    help.lines()
        .any(|line| line.split_whitespace().next() == Some(command))
}
// yargs includes the executable name in OpenCode's command table.
fn has_opencode_acp(help: &str) -> bool {
    help.lines().any(|line| {
        let mut words = line.split_whitespace();
        matches!(
            (words.next(), words.next()),
            (Some("opencode"), Some("acp"))
        )
    })
}
pub fn scan(manual: &[Manual]) -> Catalog {
    let dirs = paths();
    let path = env::join_paths(&dirs).unwrap_or_else(|_| env::var_os("PATH").unwrap_or_default());
    let mut agents = Vec::new();
    for (id, name, exe, args, probe) in KNOWN
        .iter()
        .map(|&(id, n)| {
            let mut candidates = dirs
                .iter()
                .map(|p| p.join(id))
                .filter(|p| p.symlink_metadata().is_ok());
            let first = candidates.next();
            let exe = first
                .clone()
                .filter(|p| validate(p).is_ok())
                .or_else(|| candidates.find(|p| validate(p).is_ok()))
                .or(first);
            (id, n, exe, vec![], true)
        })
        .chain(manual.iter().map(|m| {
            (
                m.id.as_str(),
                m.name.as_str(),
                Some(expanded(&m.exe)),
                m.args.clone(),
                false,
            )
        }))
    {
        let mut a = Agent {
            family: id.into(),
            profile: None,
            config_home: None,
            id: id.into(),
            name: name.into(),
            exe: exe.clone(),
            args,
            resume: None,
            version: None,
            target: None,
            ready: false,
            structured: false,
            claude_subagent_text: false,
            claude_streaming_text: false,
            diagnostic: String::new(),
        };
        a.diagnostic = match exe {
            None => "Não encontrada no ambiente pesquisado.".into(),
            Some(p) => match validate(&p) {
                Err(e) => e.to_string(),
                Ok(target) => {
                    a.target = Some(target);
                    if probe {
                        match inspect(&p, &path, "--version", 8192) {
                            Ok(v) => {
                                a.ready = true;
                                a.version = Some(version(&v)).filter(|s| !s.is_empty());
                                "Verificação concluída.".into()
                            }
                            Err(e) => e.to_string(),
                        }
                    } else {
                        a.ready = true;
                        "Executável local cadastrado. Versão não consultada.".into()
                    }
                }
            },
        };
        let mut profile_help = String::new();
        if probe
            && a.ready
            && matches!(id, "codex" | "claude" | "agy" | "opencode" | "grok")
            && let Ok(help) = inspect(a.exe.as_deref().unwrap(), &path, "--help", 131072)
        {
            if id == "codex"
                && help
                    .lines()
                    .any(|l| l.split_whitespace().next() == Some("resume"))
            {
                a.resume = Some("resume".into());
            }
            if id == "claude"
                && help.lines().any(|l| {
                    l.trim_start().starts_with("-r, --resume [")
                        || l.trim_start().starts_with("--resume [")
                })
            {
                a.resume = Some("--resume".into());
            }
            let protocol = match id {
                "codex" => Some("app-server"),
                "agy" => Some("acp"),
                _ => None,
            };
            a.structured = (id == "grok"
                && a.version.is_some()
                && help.contains("Grok Build")
                && has_command(&help, "agent")
                && inspect_args(
                    a.exe.as_deref().unwrap(),
                    &path,
                    &["agent".into(), "--help".into()],
                    131072,
                )
                .is_ok_and(|sub| has_command(&sub, "stdio")))
                || (id == "opencode" && a.version.is_some() && has_opencode_acp(&help))
                || (id == "claude"
                    && [
                        "--input-format",
                        "--output-format",
                        "stream-json",
                        "--permission-prompts",
                    ]
                    .iter()
                    .all(|f| help.contains(f)))
                || protocol.is_some_and(|name| {
                    help.lines()
                        .any(|line| line.split_whitespace().next() == Some(name))
                });
            a.claude_subagent_text = id == "claude" && help.contains("--forward-subagent-text");
            a.claude_streaming_text = id == "claude" && help.contains("--include-partial-messages");
            profile_help = help;
        }
        // A manual registration of a standard binary can itself be a named profile.
        if !probe
            && let Some((family, tool)) = KNOWN.iter().find(|(cmd, _)| {
                a.exe
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(OsStr::to_str)
                    == Some(*cmd)
            })
        {
            a.family = (*family).into();
            a.profile = Some(a.name.clone());
            a.name = (*tool).into();
        }
        let mut variants = vec![];
        if a.profile.is_none() {
            let command = if probe {
                Some(id)
            } else {
                a.exe
                    .as_deref()
                    .and_then(Path::file_name)
                    .and_then(OsStr::to_str)
            };
            if let Some(command) = command {
                let home = env::var_os("HOME").map(PathBuf::from);
                let codex = env::var_os("CODEX_HOME")
                    .map(PathBuf::from)
                    .or_else(|| home.as_ref().map(|p| p.join(".codex")));
                variants = profiles::discover(
                    &a,
                    command,
                    &dirs,
                    home.as_deref(),
                    codex.as_deref(),
                    &profile_help,
                );
            }
        }
        agents.push(a);
        agents.extend(variants);
    }
    Catalog { agents, path }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn executable_validation_keeps_invocation_path_separate_from_target() {
        assert_eq!(
            validate(Path::new("/bin/sh")).unwrap(),
            Path::new("/bin/sh").canonicalize().unwrap()
        );
        for p in ["sh", "/tmp", "/no-such-clodagy-cli", "/etc/passwd"] {
            assert!(validate(Path::new(p)).is_err());
        }
    }
    #[test]
    fn opencode_requires_a_command_row() {
        assert!(has_opencode_acp(
            "Commands:\n  opencode acp     start ACP server\n"
        ));
        assert!(!has_opencode_acp("Use the opencode acp protocol"));
        assert!(!has_opencode_acp("  opencode acp-helper"));
    }
    #[test]
    fn extracts_version_without_startup_warning() {
        assert_eq!(
            version("warning about project\ncodex-cli 0.172.0\n"),
            "codex-cli 0.172.0"
        );
        assert!(version("unexpected output").is_empty());
    }
}
