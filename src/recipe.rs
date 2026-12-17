//! Named, explicitly launched local commands. Deserialization never starts a process.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashSet},
    fs, io,
    net::{Ipv4Addr, Ipv6Addr, TcpListener},
    path::{Path, PathBuf},
};

pub const AGENT: &str = "clodagy:recipe";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Validation,
    Server,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipe {
    pub name: String,
    pub folder: String,
    pub command: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

impl Recipe {
    pub fn directory(&self, project: &Path) -> Result<PathBuf, String> {
        if self.name.trim().is_empty() || self.name.chars().any(char::is_control) {
            return Err("Informe um nome para a receita.".into());
        }
        if self.command.trim().is_empty() || self.command.contains('\0') {
            return Err("Informe o comando a executar.".into());
        }
        let folder = Path::new(self.folder.trim());
        if folder.is_absolute() {
            return Err("Escolha uma pasta relativa ao projeto.".into());
        }
        let root = project
            .canonicalize()
            .map_err(|_| "Projeto indisponível.")?;
        let cwd = root
            .join(folder)
            .canonicalize()
            .map_err(|_| "Pasta indisponível.")?;
        if !cwd.is_dir() || !cwd.starts_with(root) {
            return Err("A pasta precisa estar dentro do projeto.".into());
        }
        Ok(cwd)
    }

    pub fn args(&self) -> Vec<String> {
        let mut args = vec![];
        if self.kind == Kind::Validation {
            args.push(crate::validation_queue::RECIPE.to_string());
        }
        args.extend(["-c".into(), self.command.clone()]);
        args
    }
}

// This is an advisory check only. The server owns its actual bind operation.
pub fn occupied(port: u16) -> bool {
    [
        TcpListener::bind((Ipv4Addr::LOCALHOST, port)),
        TcpListener::bind((Ipv6Addr::LOCALHOST, port)),
    ]
    .iter()
    .any(|test| matches!(test, Err(e) if e.kind() == io::ErrorKind::AddrInUse))
}

fn listener_url(line: &str, sockets: &HashSet<u64>) -> Option<String> {
    let mut columns = line.split_whitespace();
    let addr = columns.nth(1)?;
    if columns.nth(1)? != "0A" || !sockets.contains(&columns.nth(5)?.parse().ok()?) {
        return None;
    }
    let (ip, port) = addr.split_once(':')?;
    let host = match ip {
        "00000000" | "0100007F" => "127.0.0.1",
        "00000000000000000000000000000000" | "00000000000000000000000001000000" => "[::1]",
        _ => return None,
    };
    Some(format!(
        "http://{host}:{}/",
        u16::from_str_radix(port, 16).ok()?
    ))
}

// Inspect socket ownership only for the PTY process and its descendants. Do
// not probe network endpoints or associate another project's listening port.
pub fn preview_urls(pid: u32) -> io::Result<Vec<String>> {
    let mut pending = vec![pid];
    let mut seen = HashSet::new();
    let mut sockets = HashSet::new();
    while let Some(child) = pending.pop() {
        if !seen.insert(child) {
            continue;
        }
        let root = PathBuf::from(format!("/proc/{child}"));
        let Ok(fds) = fs::read_dir(root.join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(path) = fs::read_link(fd.path()) else {
                continue;
            };
            if let Some(inode) = path
                .to_str()
                .and_then(|s| s.strip_prefix("socket:["))
                .and_then(|s| s.strip_suffix(']'))
                .and_then(|s| s.parse::<u64>().ok())
            {
                sockets.insert(inode);
            }
        }
        if let Ok(threads) = fs::read_dir(root.join("task")) {
            for thread in threads.flatten() {
                if let Ok(children) = fs::read_to_string(thread.path().join("children")) {
                    pending.extend(
                        children
                            .split_whitespace()
                            .filter_map(|s| s.parse::<u32>().ok()),
                    );
                }
            }
        }
    }
    let mut urls = BTreeSet::new();
    for family in ["tcp", "tcp6"] {
        let file = format!("/proc/{pid}/net/{family}");
        let rows = match fs::read_to_string(file) {
            Err(e) if family == "tcp6" && e.kind() == io::ErrorKind::NotFound => continue,
            result => result?,
        };
        urls.extend(rows.lines().filter_map(|line| listener_url(line, &sockets)));
    }
    Ok(urls.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_stay_local_and_require_a_project_folder() {
        let mut recipe = Recipe {
            name: "Testes".into(),
            folder: "src".into(),
            command: "printf 'a b'".into(),
            ..Default::default()
        };
        let here = std::env::current_dir().unwrap();
        assert_eq!(recipe.directory(&here).unwrap(), here.join("src"));
        assert_eq!(
            recipe.args(),
            [crate::validation_queue::RECIPE, "-c", "printf 'a b'"]
        );
        recipe.kind = Kind::Server;
        assert_eq!(recipe.args(), ["-c", "printf 'a b'"]);
        for invalid in ["/tmp", "..", "Cargo.toml"] {
            recipe.folder = invalid.into();
            assert!(recipe.directory(&here).is_err());
        }
    }

    #[test]
    fn only_owned_local_listeners_can_be_suggested() {
        let owned = HashSet::from([742]);
        let decode = |addr: &str, state: &str, inode: u64| {
            listener_url(
                &format!("0: {addr}:1F90 00000000:0000 {state} 0:0 00:0 0 1000 0 {inode}"),
                &owned,
            )
        };
        assert_eq!(
            decode("0100007F", "0A", 742).as_deref(),
            Some("http://127.0.0.1:8080/")
        );
        assert_eq!(
            decode("00000000000000000000000001000000", "0A", 742).as_deref(),
            Some("http://[::1]:8080/")
        );
        assert!(decode("00000000", "01", 742).is_none());
        assert!(decode("00000000", "0A", 4).is_none());
        assert!(decode("0100000A", "0A", 742).is_none());
    }
}
