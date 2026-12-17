//! Locations reported by CLI operations. Tool commands and file contents stay out of saved history.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Evidence {
    Edit,
    Command,
    Reported,
    Session,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub directory: PathBuf,
    pub evidence: Evidence,
}

impl Location {
    pub fn new(directory: &Path, evidence: Evidence) -> Option<Self> {
        let text = directory.to_str()?;
        (directory.is_absolute() && text.len() <= 4096 && !text.chars().any(char::is_control)).then(
            || Self {
                directory: directory.to_owned(),
                evidence,
            },
        )
    }

    pub(super) fn file(path: &str, cwd: Option<&Path>) -> Option<Self> {
        if path.is_empty() {
            return None;
        }
        let path = Path::new(path);
        if path.is_absolute() {
            Self::new(path.parent()?, Evidence::Edit)
        } else {
            Self::new(cwd?.join(path).parent()?, Evidence::Edit)
        }
    }
}

pub(crate) fn from_history(history: &super::History) -> Option<Location> {
    for message in history
        .messages
        .iter()
        .rev()
        .filter(|message| message.author != "Você")
        .take(12)
    {
        let mut paths = message.text.split_whitespace().filter_map(|word| {
            let path =
                Path::new(word.trim_matches(['`', '(', ')', '[', ']', '\'', '"', ',', '.', ':']));
            let anchor = path.ancestors().find(|parent| {
                parent
                    .parent()
                    .and_then(Path::file_name)
                    .is_some_and(|name| name == "worktrees" || name == "sources")
            })?;
            Location::new(anchor, Evidence::Reported)
        });
        if let Some(first) = paths.next()
            && paths.all(|other| other == first)
        {
            return Some(first);
        }
    }
    None
}

pub(super) fn codex_item<'a>(
    item: &'a Value,
    cwd: Option<&'a Path>,
    launch_dir: &'a Path,
) -> impl Iterator<Item = Location> + 'a {
    let kind = item["type"].as_str();
    let files = item["changes"]
        .as_array()
        .into_iter()
        .flatten()
        .take(48)
        .filter_map(move |change| {
            (kind == Some("fileChange"))
                .then(|| Location::file(change["path"].as_str()?, cwd))
                .flatten()
        });
    let command = (kind == Some("commandExecution"))
        .then(|| {
            let directory = item["cwd"].as_str().map(Path::new)?;
            item["command"]
                .as_str()
                .and_then(|command| shell_directory(command, Some(directory)))
                .or_else(|| {
                    Location::new(
                        directory,
                        if directory == launch_dir {
                            Evidence::Session
                        } else {
                            Evidence::Command
                        },
                    )
                })
        })
        .flatten();
    files.chain(command)
}

pub(super) fn claude_tool(tool: &Value, cwd: Option<&Path>) -> Option<Location> {
    let input = &tool["input"];
    match tool["name"].as_str()? {
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => Location::file(
            input["file_path"]
                .as_str()
                .or_else(|| input["notebook_path"].as_str())?,
            cwd,
        ),
        "Bash" => shell_directory(input["command"].as_str()?, cwd),
        _ => None,
    }
}

fn shell_directory(command: &str, cwd: Option<&Path>) -> Option<Location> {
    let words = shlex::split(command)?;
    let mut directory = cwd.map(Path::to_owned);
    let mut found = None;
    // Interpret explicit directories only. Never evaluate a command or expand shell variables.
    for words in words.split(|word| matches!(word.as_str(), "&&" | ";" | "||" | "|")) {
        let Some((program, args)) = words.split_first() else {
            continue;
        };
        let program = Path::new(program)
            .file_name()
            .and_then(|name| name.to_str());
        let path = match program {
            Some("cd") => args.iter().find(|arg| !arg.starts_with('-')),
            Some("git") => args
                .windows(2)
                .find(|pair| pair[0] == "-C")
                .map(|pair| &pair[1]),
            _ => None,
        };
        if let Some(path) =
            path.filter(|path| !path.contains(['$', '`', '*', '?']) && !path.starts_with('~'))
        {
            let path = Path::new(path.trim_end_matches(';'));
            let next = if path.is_absolute() {
                Some(path.to_owned())
            } else {
                directory.as_ref().map(|dir| dir.join(path))
            };
            if let Some(next) = next {
                found = Location::new(&next, Evidence::Command);
                if program == Some("cd") {
                    directory = Some(next);
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_explicit_shell_locations_without_treating_quoted_echo_as_a_command() {
        let work =
            shell_directory("cd '/opt/sources/worktree com espaço' && git status", None).unwrap();
        assert_eq!(
            work.directory,
            Path::new("/opt/sources/worktree com espaço")
        );
        let work = shell_directory(
            "git -C ../worktrees/ajuste status",
            Some(Path::new("/project/main")),
        )
        .unwrap();
        assert_eq!(
            work.directory,
            Path::new("/project/main/../worktrees/ajuste")
        );
        assert!(shell_directory("echo 'cd /opt/sources/outra'", None).is_none());
    }
}
