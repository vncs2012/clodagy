//! Discover named launchers without sourcing a shell or running the launchers.
use super::{Agent, ConfigHome, validate};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

fn suffix<'a>(filename: &'a str, base: &str) -> Option<&'a str> {
    let name = filename.strip_prefix(base)?.strip_prefix('-')?;
    if name.is_empty()
        || name.starts_with('-')
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
    {
        return None;
    }
    // Distribution helpers and desktop applications can also be on PATH.
    if matches!(
        name,
        "desktop"
            | "app"
            | "linux-sandbox"
            | "sandbox"
            | "code-mode-host"
            | "desktop-app"
            | "exec"
            | "exec-server"
            | "app-server"
            | "mcp-server"
            | "classic"
            | "backup"
            | "old"
            | "bak"
    ) {
        return None;
    }
    Some(name)
}

// The Linux desktop distribution installs /usr/bin/grok-bot through
// alternatives. A user's own launcher with the same name is still a profile.
fn is_desktop_app(command: &str, target: &Path) -> bool {
    command == "grok-bot" && target.ends_with("Grok Bot/grok-bot")
}

pub fn commands(base: &str, dirs: &[PathBuf]) -> BTreeMap<String, PathBuf> {
    let mut found = BTreeMap::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if suffix(&name, base).is_none() || found.contains_key(&name) {
                continue;
            }
            let path = entry.path();
            if validate(&path).is_ok_and(|target| !is_desktop_app(&name, &target)) {
                found.insert(name, path);
            }
        }
    }
    found
}

fn codex_names(root: &Path, help: &str) -> Vec<String> {
    if !help.split_whitespace().any(|word| word == "--profile") {
        return vec![];
    }
    let mut names = Vec::new();
    if help.contains("<name>.config.toml") || help.contains("CONFIG_PROFILE_V2") {
        if let Ok(entries) = fs::read_dir(root) {
            for e in entries.flatten() {
                let filename = e.file_name();
                if let Some(name) = filename
                    .to_str()
                    .and_then(|v| v.strip_suffix(".config.toml"))
                    && !name.is_empty()
                    && e.path().is_file()
                {
                    names.push(name.to_owned());
                }
            }
        }
    } else if let Ok(f) = fs::File::open(root.join("config.toml")) {
        let mut source = String::new();
        if f.take(2_097_153).read_to_string(&mut source).is_ok()
            && source.len() <= 2_097_152
            && let Ok(doc) = toml_edit::Document::parse(source)
            && let Some(table) = doc.get("profiles").and_then(|v| v.as_table_like())
        {
            names.extend(
                table
                    .iter()
                    .filter(|(_, v)| v.is_table_like())
                    .map(|(k, _)| k.to_owned()),
            );
        }
    }
    names.retain(|n| !n.is_empty() && !n.starts_with('-') && !n.chars().any(char::is_control));
    names.sort();
    names
}

pub fn discover(
    base: &Agent,
    command: &str,
    dirs: &[PathBuf],
    home: Option<&Path>,
    codex_home: Option<&Path>,
    help: &str,
) -> Vec<Agent> {
    let launchers = commands(command, dirs);
    let mut result = Vec::new();
    for (name, path) in &launchers {
        let mut a = base.clone();
        a.id = format!("profile:exec:{}:{name}", base.id);
        a.profile = Some(name.clone());
        a.exe = Some(path.clone());
        a.target = path.canonicalize().ok();
        a.args.clear();
        // A named Claude launcher is never invoked by discovery. On explicit use,
        // the chat checks its initialize response before sending user content.
        a.structured = base.structured
            && (matches!(base.id.as_str(), "claude" | "opencode") || base.target == a.target);
        a.resume = None;
        a.version = None;
        a.ready = true;
        a.diagnostic = "Comando de perfil encontrado no PATH.".into();
        result.push(a);
    }
    if !base.ready {
        return result;
    }
    if base.id == "codex"
        && let Some(root) = codex_home
    {
        for name in codex_names(root, help) {
            let mut a = base.clone();
            a.id = format!("profile:codex:{name}");
            a.profile = Some(name.clone());
            a.args = vec!["--profile".into(), name];
            a.diagnostic = "Perfil de configuração do Codex (--profile).".into();
            result.push(a);
        }
    }
    if matches!(base.id.as_str(), "codex" | "claude")
        && let Some(home) = home
        && let Ok(entries) = fs::read_dir(home)
    {
        let mut configs = Vec::new();
        for e in entries.flatten() {
            let file = e.file_name();
            let Some(name) = file.to_str().and_then(|v| v.strip_prefix('.')) else {
                continue;
            };
            let Some(label) = suffix(name, command) else {
                continue;
            };
            if launchers.contains_key(name) {
                continue;
            }
            let p = e.path();
            let marker = if base.id == "claude" {
                "settings.json"
            } else {
                "config.toml"
            };
            if !p.join(marker).is_file() {
                continue;
            }
            let mut a = base.clone();
            a.id = format!("profile:home:{}:{label}", base.id);
            a.profile = Some(label.into());
            let context = if base.id == "claude" {
                ConfigHome::Claude(p)
            } else {
                ConfigHome::Codex(p)
            };
            a.diagnostic = format!("{} = {}", context.variable(), context.path().display());
            a.config_home = Some(context);
            configs.push(a);
        }
        configs.sort_by(|a, b| a.id.cmp(&b.id));
        result.extend(configs);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    #[test]
    fn grok_desktop_is_not_a_terminal_profile_or_a_shadow_of_a_named_cli() {
        let root = std::env::temp_dir().join(format!("clodagy-grok-{}", std::process::id()));
        let desktop = root.join("Grok Bot");
        let system = root.join("bin");
        let local = root.join("local");
        for dir in [&desktop, &system, &local] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::copy("/bin/true", desktop.join("grok-bot")).unwrap();
        symlink(desktop.join("grok-bot"), system.join("grok-bot")).unwrap();
        assert!(commands("grok", std::slice::from_ref(&system)).is_empty());
        symlink("/bin/sh", local.join("grok-bot")).unwrap();
        assert_eq!(
            commands("grok", &[system, local.clone()])["grok-bot"],
            local.join("grok-bot")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn local_profiles_respect_path_order_and_exclude_helpers() {
        let root = std::env::temp_dir().join(format!("clodagy-profiles-{}", std::process::id()));
        let a = root.join("a");
        let b = root.join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        for dir in [&a, &b] {
            for name in [
                "codex-empresa",
                "codex-app",
                "codex-linux-sandbox",
                "codex-classic.wav",
                "codex-empresa.old",
            ] {
                symlink("/bin/sh", dir.join(name)).unwrap();
            }
        }
        let found = commands("codex", &[a.clone(), b]);
        assert_eq!(found.len(), 1);
        assert_eq!(found["codex-empresa"], a.join("codex-empresa"));
        fs::write(root.join("empresa.config.toml"), "").unwrap();
        fs::write(
            root.join("config.toml"),
            "[profiles.\"trabalho local\"]\nmodel='abc'\n",
        )
        .unwrap();
        assert_eq!(
            codex_names(&root, "--profile <CONFIG_PROFILE_V2>"),
            ["empresa"]
        );
        assert_eq!(
            codex_names(&root, "--profile <CONFIG_PROFILE>"),
            ["trabalho local"]
        );
        assert!(codex_names(&root, "--model MODEL").is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
