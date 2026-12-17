//! Project-scoped SSH destinations. The desktop owns the run and the CLI protocol.
//! Only the program and protocol arguments go on the remote command line.
pub(crate) mod sync;
use serde::{Deserialize, Serialize};
use std::{io, path::PathBuf, process::Command, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Machine {
    pub host: String,
    pub directory: String,
    pub family: String,
    #[serde(default)]
    pub executable: String,
    #[serde(default)]
    pub skill: String,
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            host: String::new(),
            directory: String::new(),
            family: "codex".into(),
            executable: String::new(),
            skill: String::new(),
        }
    }
}

fn absolute(s: &str) -> bool {
    s.starts_with('/') && s.len() <= 1024 && !s.chars().any(char::is_control)
}

// OpenSSH passes a single command string to the account's shell.
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub(crate) fn ssh() -> io::Result<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .map(|p| p.join("ssh"))
        .find(|p| crate::agents::validate(p).is_ok())
        .ok_or_else(|| io::Error::other("Instale o cliente OpenSSH no computador do Clodagy."))
}

impl Machine {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.host.len() > 128
            || !self.host.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !self
                .host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err("Informe um nome ou alias SSH, sem usuário, porta ou opções.");
        }
        if !absolute(&self.directory) {
            return Err("Informe a pasta absoluta do projeto na máquina remota.");
        }
        if !matches!(self.family.as_str(), "codex" | "claude") {
            return Err("Escolha Codex ou Claude Code.");
        }
        if !self.executable.is_empty() && !absolute(&self.executable) {
            return Err("Use o caminho absoluto da CLI ou deixe em branco.");
        }
        if !self.skill.is_empty() && (!absolute(&self.skill) || !self.skill.ends_with("/SKILL.md"))
        {
            return Err("Use o caminho absoluto do SKILL.md remoto ou deixe em branco.");
        }
        Ok(())
    }

    pub fn label(&self) -> String {
        format!(
            "{} · {}",
            self.host,
            if self.family == "claude" {
                "Claude Code"
            } else {
                "Codex"
            }
        )
    }

    pub fn program(&self) -> &str {
        if self.executable.is_empty() {
            &self.family
        } else {
            &self.executable
        }
    }

    // None means a user-requested connection test. No CLI is started by a probe.
    pub fn command(&self, args: Option<&[String]>, skill: bool) -> io::Result<Vec<String>> {
        self.validate().map_err(io::Error::other)?;
        let mut script = format!("cd {} && ", quoted(&self.directory));
        if skill {
            if self.skill.is_empty() {
                return Err(io::Error::other("Falta o SKILL.md remoto."));
            }
            let file = quoted(&self.skill);
            script.push_str(&format!("test -f {file} && test -r {file} && "));
        }
        let program = quoted(self.program());
        if let Some(args) = args {
            script.push_str(&format!("exec {program}"));
            for arg in args {
                script.push(' ');
                script.push_str(&quoted(arg));
            }
        } else {
            if self.executable.is_empty() {
                script.push_str(&format!("command -v {program} >/dev/null && "));
            } else {
                script.push_str(&format!("test -f {program} && test -x {program} && "));
            }
            script.push_str("printf clodagy-ready");
        }
        self.shell(script)
    }

    fn shell(&self, script: String) -> io::Result<Vec<String>> {
        self.validate().map_err(io::Error::other)?;
        let mut ssh_args = [
            "-T",
            "-x",
            "-S",
            "none",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "UpdateHostKeys=no",
            "-o",
            "PermitLocalCommand=no",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
            "--",
        ]
        .map(str::to_owned)
        .to_vec();
        ssh_args.extend([self.host.clone(), script]);
        Ok(ssh_args)
    }

    pub fn probe(&self) -> Result<(), String> {
        let mut cmd = Command::new(ssh().map_err(|e| e.to_string())?);
        cmd.args(
            self.command(None, !self.skill.is_empty())
                .map_err(|e| e.to_string())?,
        );
        let result = crate::process::collect(cmd, 4096, Duration::from_secs(16))
            .map_err(|e| format!("Falha ao testar SSH ({e})."))?;
        match result.status.code() {
            Some(0) if result.stdout == b"clodagy-ready" => Ok(()),
            Some(0) => Err(
                "O shell remoto imprimiu texto extra. Use um shell silencioso para a CLI.".into(),
            ),
            Some(255) | None => {
                Err("Falha no SSH. Confira o alias, a chave e o host conhecido no terminal.".into())
            }
            _ => Err("Confira a pasta, a CLI e o caminho da skill na máquina remota.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Machine {
        Machine {
            host: "dev-01".into(),
            directory: "/home/user/repo".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_remote_chat_keeps_its_destination_without_local_memory() {
        let history = crate::chat::History {
            machine: Some(sample()),
            memory_key: Some("local-memory".into()),
            ..Default::default()
        };
        let saved = serde_json::to_string(&history).unwrap();
        let loaded: crate::chat::History = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded.machine.as_ref(), Some(&sample()));
        assert_eq!(loaded.memory_id(), None);
        let old = serde_json::to_value(crate::chat::History::default()).unwrap();
        assert!(old.get("machine").is_none());
        assert!(
            serde_json::from_value::<crate::chat::History>(old)
                .unwrap()
                .machine
                .is_none()
        );
    }

    #[test]
    fn validate_destination_before_ssh() {
        for host in ["", "-v", "dev -t", "name@dev", "dev:22", "dev\n"] {
            assert!(
                Machine {
                    host: host.into(),
                    ..sample()
                }
                .command(None, false)
                .is_err()
            );
        }
        for directory in ["", "repo", "~/repo", "/a\nb"] {
            assert!(
                Machine {
                    directory: directory.into(),
                    ..sample()
                }
                .validate()
                .is_err()
            );
        }
        assert!(
            Machine {
                family: "other".into(),
                ..sample()
            }
            .validate()
            .is_err()
        );
        assert!(
            Machine {
                executable: "codex --help".into(),
                ..sample()
            }
            .validate()
            .is_err()
        );
        assert!(sample().command(Some(&[]), true).is_err());
    }

    #[test]
    fn ssh_uses_fixed_options_and_quotes_remote_paths_and_arguments() {
        let m = Machine {
            directory: "/dev/user's repo".into(),
            executable: "/apps/cli $work".into(),
            ..sample()
        };
        let args = m
            .command(Some(&["app-server".into(), "a'b".into()]), false)
            .unwrap();
        for flag in [
            "StrictHostKeyChecking=yes",
            "BatchMode=yes",
            "ForwardAgent=no",
            "ClearAllForwardings=yes",
        ] {
            assert!(args.iter().any(|a| a == flag));
        }
        assert_eq!(
            &args[args.len() - 3..],
            [
                "--",
                "dev-01",
                "cd '/dev/user'\\''s repo' && exec '/apps/cli $work' 'app-server' 'a'\\''b'"
            ]
        );
    }

    #[test]
    fn probe_checks_remote_files_without_starting_agent() {
        let m = Machine {
            skill: "/other/SKILL.md".into(),
            ..sample()
        };
        let args = m.command(None, true).unwrap();
        let script = args.last().unwrap();
        assert!(script.contains("test -r '/other/SKILL.md'"));
        assert!(!script.contains("exec "));
        assert!(script.contains("command -v 'codex'"));
    }
}
