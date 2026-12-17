use std::{
    env,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

pub(crate) mod workflow;

const SKILL_FILE: &str = "SKILL.md";
const SKILL_ROOTS: [&str; 3] = [".agents", ".codex", ".claude"];
const MAX_DISCOVERY_ENTRIES: usize = 2_048;
const MAX_PROFILE_ENTRIES: usize = 512;
const MAX_PROFILES: usize = 128;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_BUNDLE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub path: PathBuf,
    pub body: String,
    pub roles: Vec<Role>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    pub name: String,
    pub family: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub instruction: String,
}

pub fn discover(project: &Path) -> Vec<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from);
    discover_at(project, home.as_deref())
}

fn discover_at(project: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for base in std::iter::once(project).chain(home) {
        let Ok(base) = base.canonicalize().and_then(|path| directory(&path)) else {
            continue;
        };
        for root in SKILL_ROOTS {
            let Ok(root) = directory(&fd_path(&base).join(root))
                .and_then(|root| directory(&fd_path(&root).join("skills")))
            else {
                continue;
            };
            let Ok(entries) = fs::read_dir(fd_path(&root)) else {
                continue;
            };
            for entry in entries.take(MAX_DISCOVERY_ENTRIES).flatten() {
                let Ok(skill_dir) = directory(&entry.path()) else {
                    continue;
                };
                if regular_entry(&fd_path(&skill_dir).join(SKILL_FILE))
                    .is_ok_and(|(_, size)| size <= MAX_FILE_BYTES)
                    && let Ok(path) = fs::read_link(fd_path(&skill_dir))
                {
                    paths.push(path.join(SKILL_FILE));
                }
            }
        }
    }
    paths.sort_by_cached_key(|path| {
        (
            path.parent()
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy().to_lowercase()),
            path.clone(),
        )
    });
    paths.dedup();
    paths
}

pub fn read(path: &Path) -> Result<Skill, String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("Não foi possível acessar o caminho da skill. {error}"))?;
    let root_path = if metadata.is_dir()
        || (metadata.is_symlink() && path.file_name() != Some(OsStr::new(SKILL_FILE)))
    {
        path
    } else if metadata.is_file() && path.file_name() == Some(OsStr::new(SKILL_FILE)) {
        path.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
    } else {
        return Err("Selecione uma pasta de skill ou um arquivo SKILL.md regular.".into());
    };
    let root = root_path
        .canonicalize()
        .and_then(|path| directory(&path))
        .map_err(|error| format!("Não foi possível abrir a pasta da skill. {error}"))?;
    let root_path = fs::read_link(fd_path(&root)).map_err(|error| {
        format!("Não foi possível localizar o caminho absoluto da skill. {error}")
    })?;
    if root_path
        .to_str()
        .is_none_or(|path| path.chars().any(char::is_control))
    {
        return Err(
            "O caminho da skill precisa estar em UTF-8 e sem caracteres de controle.".into(),
        );
    }
    let mut budget = MAX_BUNDLE_BYTES;
    let body = read_text(&fd_path(&root).join(SKILL_FILE), &mut budget)?;
    let name = skill_name(&body, &root_path);
    check_label("nome da skill", &name, 256)?;
    let roles = read_roles(&root, &mut budget)?;
    Ok(Skill {
        name,
        path: root_path.join(SKILL_FILE),
        body,
        roles,
    })
}

fn skill_name(body: &str, root: &Path) -> String {
    let (header, _) = split_markdown(body);
    scalar(header, "name").unwrap_or_else(|| {
        root.file_name().map_or_else(
            || "Skill".into(),
            |name| name.to_string_lossy().into_owned(),
        )
    })
}

/// The installed skill defines its own scripts and references.
pub(crate) fn check_entry(path: &Path) -> Result<(), String> {
    let dir = entry_root(path)?;
    if !regular_entry(&fd_path(&dir).join(SKILL_FILE))
        .is_ok_and(|(_, size)| size > 0 && size <= MAX_FILE_BYTES)
    {
        return Err(format!(
            "SKILL.md indisponível: {}. Confira a instalação e reimporte a skill.",
            path.display()
        ));
    }
    Ok(())
}

fn entry_root(path: &Path) -> Result<File, String> {
    let root = path
        .parent()
        .filter(|root| root.is_absolute() && path.file_name() == Some(OsStr::new(SKILL_FILE)))
        .ok_or("Selecione o SKILL.md instalado da seu-bugnaldo.")?;
    directory(root).map_err(|_| {
        "A instalação da seu-bugnaldo não está disponível. Reimporte a pasta atual.".into()
    })
}

fn check_label(field: &str, value: &str, limit: usize) -> Result<(), String> {
    if value.chars().count() > limit || value.chars().any(char::is_control) {
        return Err(format!(
            "O {field} deve ter até {limit} caracteres, sem caracteres de controle."
        ));
    }
    Ok(())
}

fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn directory(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

fn regular_entry(path: &Path) -> io::Result<(File, u64)> {
    // Pin the entry before inspecting its type. O_PATH does not open devices for I/O.
    let entry = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
        .open(path)?;
    let metadata = entry.metadata()?;
    if !metadata.is_file() || metadata.nlink() > 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "esperava um arquivo regular sem links simbólicos ou físicos",
        ));
    }
    Ok((entry, metadata.len()))
}

fn read_text(path: &Path, budget: &mut u64) -> Result<String, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let (entry, size) =
        regular_entry(path).map_err(|error| format!("Não foi possível acessar {name}. {error}"))?;
    read_text_file(&entry, size, &name, budget)
}

fn read_text_file(entry: &File, size: u64, name: &str, budget: &mut u64) -> Result<String, String> {
    let limit = MAX_FILE_BYTES.min(*budget);
    let too_large = || format!("{name} excede o limite de leitura da skill.");
    if size > limit {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    File::open(fd_path(entry))
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|error| format!("Não foi possível ler {name}. {error}"))?;
    if bytes.len() as u64 > limit {
        return Err(too_large());
    }
    *budget -= bytes.len() as u64;
    if bytes.contains(&0) {
        return Err(format!("{name} contém dados binários."));
    }
    String::from_utf8(bytes).map_err(|_| format!("{name} precisa estar em UTF-8."))
}

fn optional_directory(path: &Path) -> Result<Option<File>, String> {
    match directory(path) {
        Ok(dir) => Ok(Some(dir)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            Err(format!("Não foi possível abrir a pasta {name}. {error}"))
        }
    }
}

fn read_roles(root: &File, budget: &mut u64) -> Result<Vec<Role>, String> {
    let mut roles = Vec::new();
    let Some(assets) = optional_directory(&fd_path(root).join("assets"))? else {
        return Ok(roles);
    };
    for (family, folder) in [
        ("codex", "codex-agents"),
        ("claude", "claude-agents"),
        ("agy", "antigravity-agents"),
    ] {
        let Some(profiles) = optional_directory(&fd_path(&assets).join(folder))? else {
            continue;
        };
        let mut names = fs::read_dir(fd_path(&profiles))
            .and_then(|entries| {
                entries
                    .take(MAX_PROFILE_ENTRIES + 1)
                    .map(|entry| entry.map(|entry| entry.file_name()))
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(|error| format!("Não foi possível listar a pasta {folder}. {error}"))?;
        if names.len() > MAX_PROFILE_ENTRIES {
            return Err(format!("A pasta {folder} tem arquivos demais."));
        }
        names.sort();
        for name in names {
            let entry = fd_path(&profiles).join(&name);
            let profile_dir;
            let (path, fallback) = match family {
                "codex" if entry.extension() == Some(OsStr::new("toml")) => {
                    (entry.clone(), entry.file_stem().unwrap_or_default())
                }
                "claude" if entry.extension() == Some(OsStr::new("md")) => {
                    (entry.clone(), entry.file_stem().unwrap_or_default())
                }
                "agy" => {
                    let kind = fs::symlink_metadata(&entry)
                        .map_err(|error| format!("Não foi possível acessar o perfil. {error}"))?
                        .file_type();
                    if !kind.is_dir() && !kind.is_symlink() {
                        continue;
                    }
                    let Some(dir) = optional_directory(&entry)? else {
                        continue;
                    };
                    profile_dir = dir;
                    let path = fd_path(&profile_dir).join("agent.md");
                    match fs::symlink_metadata(&path) {
                        Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                        _ => (path, name.as_os_str()),
                    }
                }
                _ => continue,
            };
            if roles.len() == MAX_PROFILES {
                return Err("A skill contém perfis de agente demais.".into());
            }
            let source = read_text(&path, budget)?;
            let fallback = fallback.to_string_lossy();
            let role = if family == "codex" {
                codex_role(&source, &fallback)?
            } else {
                markdown_role(&source, family, &fallback)
            };
            if role.instruction.trim().is_empty() {
                return Err(format!("O perfil {fallback} não tem instruções."));
            }
            check_label("nome do papel", &role.name, 256)?;
            if let Some(model) = &role.model {
                check_label("modelo", model, 256)?;
            }
            if let Some(effort) = &role.effort {
                check_label("esforço", effort, 48)?;
            }
            roles.push(role);
        }
    }
    Ok(roles)
}

fn codex_role(source: &str, fallback: &str) -> Result<Role, String> {
    let document = toml_edit::Document::parse(source)
        .map_err(|_| format!("O perfil Codex {fallback} tem TOML inválido."))?;
    let get = |key: &str| document.get(key).and_then(toml_edit::Item::as_str);
    Ok(Role {
        name: get("name")
            .and_then(nonempty)
            .unwrap_or_else(|| fallback.to_owned()),
        family: "codex".into(),
        model: get("model").and_then(nonempty),
        effort: get("model_reasoning_effort").and_then(nonempty),
        instruction: get("developer_instructions").unwrap_or_default().into(),
    })
}

fn markdown_role(source: &str, family: &str, fallback: &str) -> Role {
    let (header, instruction) = split_markdown(source);
    Role {
        name: scalar(header, "name").unwrap_or_else(|| fallback.to_owned()),
        family: family.into(),
        model: scalar(header, "model"),
        effort: scalar(header, "effort")
            .or_else(|| scalar(header, "reasoning_effort"))
            .or_else(|| scalar(header, "model_reasoning_effort")),
        instruction: instruction.into(),
    }
}

fn split_markdown(source: &str) -> (&str, &str) {
    let text = source.strip_prefix('\u{feff}').unwrap_or(source);
    let Some((opening, tail)) = text.split_once('\n') else {
        return ("", source);
    };
    if opening.trim_end() == "---" {
        let mut offset = 0;
        for line in tail.split_inclusive('\n') {
            if matches!(line.trim_end(), "---" | "...") {
                return (&tail[..offset], &tail[offset + line.len()..]);
            }
            offset += line.len();
        }
    }
    ("", source)
}

fn scalar(header: &str, key: &str) -> Option<String> {
    let value = header
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find_map(|(name, value)| (name.trim_end() == key).then_some(value.trim()))?;
    let unquoted = match value.chars().next()? {
        '"' => {
            // Reuse the existing parser for escaped characters in double-quoted values.
            let doc = toml_edit::Document::parse(format!("value = {value}")).ok()?;
            return doc.get("value")?.as_str().and_then(nonempty);
        }
        '\'' => {
            let value = value.strip_prefix('\'')?;
            let mut decoded = String::new();
            let mut chars = value.chars().peekable();
            while let Some(character) = chars.next() {
                if character == '\'' && chars.next_if_eq(&'\'').is_none() {
                    return nonempty(&decoded);
                }
                decoded.push(character);
            }
            return None;
        }
        _ => value.split_once(" #").map_or(value, |(plain, _)| plain),
    };
    nonempty(unquoted)
}

fn nonempty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    struct Fixture(PathBuf);

    #[test]
    fn rejects_invalid_metadata_before_display_or_persistence() {
        let fixture = Fixture::new();
        let skill = fixture.write("SKILL.md", "Exemplo");
        let profile = "assets/codex-agents/revisar.toml";
        fixture.write(
            profile,
            "model = \"linha\\nextra\"\ndeveloper_instructions = 'Leia'",
        );
        assert!(read(&skill).unwrap_err().contains("modelo"));
        fixture.write(
            profile,
            &format!(
                "model_reasoning_effort = '{}'\ndeveloper_instructions = 'Leia'",
                "x".repeat(49)
            ),
        );
        assert!(read(&skill).unwrap_err().contains("esforço"));
        let dir = fixture.0.join(OsStr::new("nome\ninválido"));
        fs::create_dir(&dir).unwrap();
        assert!(read(&dir).unwrap_err().contains("caminho"));
    }

    impl Fixture {
        fn new() -> Self {
            let root = env::temp_dir();
            for count in 0..100 {
                let path = root.join(format!("clodagy-skill-{}-{count}", std::process::id()));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("{error}"),
                }
            }
            panic!("Não foi possível criar a pasta de teste");
        }

        fn path(&self, relative: &str) -> PathBuf {
            self.0.join(relative)
        }

        fn write(&self, relative: &str, text: &str) -> PathBuf {
            let path = self.path(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn native_skill_survives_round_routing_and_uses_the_installed_entry() {
        use crate::team::{
            Run, Template,
            plan::{self, Mode, Options},
            routing,
        };

        let fixture = Fixture::new();
        let path = fixture.write("SKILL.md", "---\nname: seu-bugnaldo\n---\n# Seu Bugnaldo");
        let skill = read(&path).unwrap();
        let options = Options {
            mode: Mode::Native,
            ..Options::default()
        };
        let generate_native = || plan::generate(&skill, "claude", "claude-empresa", &options);
        let template = generate_native().unwrap();
        assert_eq!(template.steps.len(), 1);
        let stored: Template =
            serde_json::from_value(serde_json::to_value(&template).unwrap()).unwrap();
        let request = "Verifique as tarefas com erro e retorne para eu validar.";
        let (target, objective) = routing::address(&stored, request).unwrap();
        assert_eq!(target, routing::Target::Coordinator);
        let round = routing::direct(&stored, target, &objective).unwrap();
        let run = Run::new(1, &round.team, &objective, false).unwrap();
        let entry = run.plan[0].skill_entry.as_deref().unwrap();
        assert_eq!(entry, skill.path);
        let prompt = run.step_prompt(
            0,
            &run.plan[0].instruction,
            &[String::new()],
            &plan::native_context(entry),
        );
        for part in [
            request,
            entry.to_str().unwrap(),
            "os agentes que recebem cada parte",
            "os scripts",
        ] {
            assert!(prompt.contains(part), "Faltou no pedido: {part}");
        }
        assert!(!prompt.contains("scripts/bugnaldo.py"));
        std::fs::remove_file(entry).unwrap();
        assert!(
            check_entry(entry)
                .unwrap_err()
                .contains("SKILL.md indisponível")
        );
    }

    #[test]
    fn discovers_local_and_global_skills_in_display_order_without_repeats() {
        let fixture = Fixture::new();
        let beta = fixture.write("project/.agents/skills/beta/SKILL.md", "# Beta");
        let alpha = fixture.write("home/.codex/skills/Alpha/SKILL.md", "# Alpha");
        let zeta = fixture.write("home/.claude/skills/zeta/SKILL.md", "# Zeta");
        fixture.write("home/.agents/skills/nested/deep/SKILL.md", "# Too deep");
        fixture.write("project/.claude/skills/ignored/other.md", "# Not a skill");
        symlink(
            beta.parent().unwrap(),
            fixture.path("project/.agents/skills/linked"),
        )
        .unwrap();

        let project = fixture.path("project");
        let home = fixture.path("home");
        assert_eq!(
            discover_at(&project, Some(&home)),
            vec![alpha, beta.clone(), zeta]
        );
        assert_eq!(discover_at(&project, Some(&project)), vec![beta]);
    }

    #[test]
    fn accepts_markdown_without_frontmatter_and_selected_directory_aliases() {
        let fixture = Fixture::new();
        let path = fixture.write("plain/SKILL.md", "# Runbook\n\nConsulte os arquivos.\n");
        let alias = fixture.path("alias");
        symlink(path.parent().unwrap(), &alias).unwrap();

        let skill = read(&alias).unwrap();
        assert_eq!(skill.name, "plain");
        assert_eq!(skill.path, path.canonicalize().unwrap());
        assert_eq!(skill.body, "# Runbook\n\nConsulte os arquivos.\n");
        assert!(skill.roles.is_empty());
        assert_eq!(read(&alias.join(SKILL_FILE)).unwrap(), skill);
    }

    #[test]
    fn reads_full_profiles_in_all_three_families() {
        let fixture = Fixture::new();
        let markdown = "\u{feff}---\r\nname: 'Equipe d''Água' # nome\r\n---\r\n# Skill\r\n";
        let path = fixture.write("bundle/SKILL.md", markdown);
        let instructions = "Validação de QA.\n".repeat(2_000);
        fixture.write(
            "bundle/assets/codex-agents/qa.toml",
            &format!(
                "name = \"qa\"\nmodel = \"sol\"\nmodel_reasoning_effort = \"high\"\ndeveloper_instructions = '''\n{instructions}'''\n"
            ),
        );
        fixture.write(
            "bundle/assets/claude-agents/qa.md",
            &format!("---\nname: qa\nmodel: \"sonnet\" # modelo\neffort: high\nhooks:\n  model: interno\n---\n{instructions}"),
        );
        fixture.write(
            "bundle/assets/antigravity-agents/qa/agent.md",
            &format!("---\nmodel: pro\nmodel_reasoning_effort: medium\n...\n{instructions}"),
        );
        fixture.write(
            "bundle/assets/antigravity-agents/qa/installer.sh",
            "não leia",
        );
        fixture.write("bundle/assets/codex-agents/readme.md", "não leia");
        fixture.write("bundle/assets/local.json", "não leia");

        let skill = read(&path).unwrap();
        assert_eq!(skill.name, "Equipe d'Água");
        assert_eq!(skill.path, path.canonicalize().unwrap());
        assert_eq!(skill.body, markdown);
        assert_eq!(
            skill.roles,
            [
                ("codex", "sol", "high"),
                ("claude", "sonnet", "high"),
                ("agy", "pro", "medium")
            ]
            .map(|(family, model, effort)| Role {
                name: "qa".into(),
                family: family.into(),
                model: Some(model.into()),
                effort: Some(effort.into()),
                instruction: instructions.clone(),
            })
        );
    }

    #[test]
    fn rejects_non_skill_input_and_files_linked_outside_the_bundle() {
        let fixture = Fixture::new();
        let outside = fixture.write("outside.txt", "dados externos");
        let path = fixture.write("bundle/SKILL.md", "# Skill");
        assert!(read(&outside).is_err());

        let linked = fixture.path("linked/SKILL.md");
        fs::create_dir(linked.parent().unwrap()).unwrap();
        symlink(&outside, &linked).unwrap();
        assert!(read(linked.parent().unwrap()).is_err());
        assert!(read(&linked).is_err());
        fs::remove_file(&linked).unwrap();
        fs::hard_link(&outside, &linked).unwrap();
        assert!(read(&linked).is_err());

        let profile = fixture.path("bundle/assets/claude-agents/qa.md");
        fs::create_dir_all(profile.parent().unwrap()).unwrap();
        symlink(&outside, &profile).unwrap();
        assert!(read(&path).is_err());
        fs::remove_file(&profile).unwrap();
        fs::remove_dir(profile.parent().unwrap()).unwrap();
        symlink(outside.parent().unwrap(), profile.parent().unwrap()).unwrap();
        assert!(read(&path).is_err());
    }

    #[test]
    fn rejects_invalid_text_and_oversized_files() {
        let fixture = Fixture::new();
        let file = fixture.write("bundle/SKILL.md", "# Skill");
        fs::write(&file, [0xff]).unwrap();
        assert!(read(&file).unwrap_err().contains("UTF-8"));
        fs::write(&file, [0]).unwrap();
        assert!(read(&file).unwrap_err().contains("binários"));
        File::create(&file)
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        assert!(read(&file).unwrap_err().contains("limite"));
    }
}
