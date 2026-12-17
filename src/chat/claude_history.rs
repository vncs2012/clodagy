//! Recover reports behind completion notices saved by older versions of Clodagy.
use super::{
    History, MAX_SUBAGENT_REPORT_BYTES, Outcome, activity::handback_reference,
    claude::valid_session_id, subagent_excerpt,
};
use crate::workspace::Workspace;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io::{BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const MAX_LOG_TAIL: u64 = 16 * 1024 * 1024;

pub fn recover(state: &mut Workspace) {
    let home = env::var_os("HOME").map(PathBuf::from);
    let config = env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    for task in state
        .projects
        .iter_mut()
        .flat_map(|p| p.sessions.values_mut())
    {
        let Some(history) = &mut task.chat else {
            continue;
        };
        if history.machine.is_some() {
            continue;
        }
        let Some(session) = history
            .native_session
            .as_deref()
            .filter(|id| valid_session_id(id))
        else {
            continue;
        };
        if !history.subagent_results.iter().any(|result| {
            result.outcome == Outcome::Completed && handback_reference(&result.summary).is_some()
        }) {
            continue;
        }
        let roots = config_roots(&history.agent, home.as_deref(), config.as_deref());
        if let Some(file) = roots.iter().find_map(|root| session_log(root, session)) {
            restore_reports(history, file);
        }
    }
}

fn config_roots(agent: &str, home: Option<&Path>, config: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = home {
        let profile = agent
            .strip_prefix("profile:exec:claude:claude-")
            .or_else(|| agent.strip_prefix("profile:home:claude:"));
        if let Some(profile) = profile.filter(|name| {
            !name.is_empty()
                && name.len() <= 160
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        }) {
            roots.push(home.join(format!(".claude-{profile}")));
            roots.push(home.join(format!(".claude-{profile}-home/.claude")));
        }
    }
    roots.extend(config.map(Path::to_path_buf));
    roots.extend(home.map(|home| home.join(".claude")));
    roots
}

fn session_log(root: &Path, session: &str) -> Option<File> {
    let name = format!("{session}.jsonl");
    fs::read_dir(root.join("projects"))
        .ok()?
        .flatten()
        .find_map(|entry| {
            let path = entry.path().join(&name);
            path.is_file().then(|| File::open(path).ok()).flatten()
        })
}

fn restore_reports(history: &mut History, file: File) {
    let Some(session) = history.native_session.as_deref() else {
        return;
    };
    let mut reader = BufReader::new(file);
    let Ok(size) = reader.get_ref().metadata().map(|meta| meta.len()) else {
        return;
    };
    let offset = size.saturating_sub(MAX_LOG_TAIL);
    if offset > 0
        && (reader.seek(SeekFrom::Start(offset)).is_err() || reader.skip_until(b'\n').is_err())
    {
        return;
    }
    let mut reports = BTreeMap::<String, Option<String>>::new();
    for line in reader.lines().map_while(Result::ok) {
        if !line.contains("\"handbackReport\"") {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let result = &entry["toolUseResult"];
        if entry["sessionId"] != session
            || entry["type"] != "user"
            || entry["isSidechain"] == true
            || result["status"] != "completed"
        {
            continue;
        }
        let (Some(id), Some(text)) = (
            result["agentId"].as_str(),
            result["handbackReport"]["text"].as_str(),
        ) else {
            continue;
        };
        let text = text.trim();
        if text.is_empty()
            || !history
                .subagent_results
                .iter()
                .any(|result| handback_reference(&result.summary) == Some(id))
        {
            continue;
        }
        let report = subagent_excerpt(text, MAX_SUBAGENT_REPORT_BYTES);
        reports
            .entry(id.to_owned())
            .and_modify(|previous| {
                if previous.as_deref() != Some(&report) {
                    *previous = None;
                }
            })
            .or_insert(Some(report));
    }
    for result in &mut history.subagent_results {
        if result.outcome != Outcome::Completed {
            continue;
        }
        let Some(report) =
            handback_reference(&result.summary).and_then(|id| reports.get(id)?.as_ref())
        else {
            continue;
        };
        result.summary.clone_from(report);
        if let Some(time) = result.sent_at {
            result.anchor = history.discarded
                + history
                    .messages
                    .iter()
                    .position(|m| m.sent_at.is_some_and(|at| at > time))
                    .unwrap_or(history.messages.len());
        }
    }
    history
        .subagent_results
        .make_contiguous()
        .sort_by_key(|result| result.anchor);
}
