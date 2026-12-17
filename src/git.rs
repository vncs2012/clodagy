use crate::{
    chat::work_location::{Evidence, Location},
    process,
    pull_request::{Base, remote_matches_review},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    time::Duration,
};

pub(crate) fn command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .args([
            "--no-pager",
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
        ])
        .current_dir(dir)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

pub(crate) fn local_command(dir: &Path) -> Command {
    let mut command = command(dir);
    command
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_CONFIG")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "submodule.recurse=false",
        ]);
    command
}

pub(crate) fn worktree_filter_query(dir: &Path) -> Command {
    let mut command = local_command(dir);
    command.args([
        "config",
        "--null",
        "--name-only",
        "--get-regexp",
        r"^filter\..*\.(clean|process|required)$",
    ]);
    command
}

pub(crate) fn disable_worktree_filters(
    command: &mut Command,
    status: ExitStatus,
    output: &[u8],
) -> Result<(), String> {
    // Worktree diffs may execute clean/process filters even for --name-only.
    if status.code() == Some(1) && output.is_empty() {
        return Ok(());
    }
    if !status.success() {
        return Err("Não foi possível consultar os filtros do Git.".into());
    }
    let keys = output
        .split(|byte| *byte == 0)
        .filter(|key| !key.is_empty())
        .collect::<BTreeSet<_>>();
    command.env("GIT_CONFIG_COUNT", keys.len().to_string());
    for (index, key) in keys.into_iter().enumerate() {
        let value = if key.ends_with(b".required") {
            "false"
        } else {
            ""
        };
        command
            .env(format!("GIT_CONFIG_KEY_{index}"), OsStr::from_bytes(key))
            .env(format!("GIT_CONFIG_VALUE_{index}"), value);
    }
    Ok(())
}

pub(crate) fn capture(mut command: Command, limit: usize) -> Result<(ExitStatus, Vec<u8>), String> {
    command.env("GIT_NO_LAZY_FETCH", "1");
    let output =
        process::collect(command, limit, Duration::from_secs(5)).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => "Git ou pasta do projeto indisponível.".to_owned(),
            io::ErrorKind::TimedOut => {
                "O Git levou mais de 5 segundos. Tente novamente.".to_owned()
            }
            _ => format!("Falha na consulta ao Git ({e})."),
        })?;
    Ok((output.status, output.stdout))
}

pub(crate) fn current_branch(dir: &Path) -> Option<String> {
    let mut command = command(dir);
    command.args(["symbolic-ref", "--quiet", "--short", "HEAD"]);
    let (status, output) = capture(command, 4096).ok()?;
    status
        .success()
        .then(|| String::from_utf8_lossy(&output).trim_end().to_owned())
}

pub(crate) fn resolve_commit(dir: &Path, revision: &str) -> Option<String> {
    let mut command = command(dir);
    command.args([
        "rev-parse",
        "--verify",
        "--end-of-options",
        &format!("{revision}^{{commit}}"),
    ]);
    let (status, output) = capture(command, 1024).ok()?;
    status
        .success()
        .then(|| String::from_utf8_lossy(&output).trim_end().to_owned())
}

pub(crate) fn repository_root(dir: &Path) -> Result<PathBuf, String> {
    let mut command = command(dir);
    command.args(["rev-parse", "--show-toplevel"]);
    let (status, root) = capture(command, 16 * 1024)?;
    if !status.success() {
        return Err("A pasta precisa estar em um repositório Git acessível.".into());
    }
    Ok(PathBuf::from(OsStr::from_bytes(
        root.strip_suffix(b"\n").unwrap_or(&root),
    )))
}

pub(crate) fn review_directory(dir: &Path, task: &str) -> Result<PathBuf, String> {
    locate_review(dir, task, None).directory
}

pub(crate) struct Checkout {
    pub directory: PathBuf,
    pub branch: String,
    same_repository: bool,
}

pub(crate) struct ReviewLocation {
    pub directory: Result<PathBuf, String>,
    pub choices: Vec<Checkout>,
}

pub(crate) fn locate_review(dir: &Path, task: &str, review: Option<&Base>) -> ReviewLocation {
    locate_observed_review(dir, task, review, &[])
}

pub(crate) fn locate_observed_review(
    dir: &Path,
    task: &str,
    review: Option<&Base>,
    work: &[Location],
) -> ReviewLocation {
    let root = repository_root(dir).ok();
    if review.is_none()
        && work.is_empty()
        && let Some(root) = &root
    {
        return ReviewLocation {
            directory: Ok(root.clone()),
            choices: Vec::new(),
        };
    }

    let roots = root.clone().map_or_else(
        || {
            fs::read_dir(dir)
                .into_iter()
                .flatten()
                .take(512)
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.join(".git").exists())
                .take(24)
                .filter_map(|path| repository_root(&path).ok())
                .collect::<Vec<_>>()
        },
        |root| vec![root],
    );
    let mut checkouts = BTreeMap::new();
    for root in roots {
        if !checkouts.contains_key(&root) {
            collect_checkouts(&mut checkouts, root, review);
        }
    }
    let choices = checkouts.into_values().collect::<Vec<_>>();
    let mut observed = [Evidence::Edit, Evidence::Command]
        .into_iter()
        .flat_map(|kind| {
            work.iter()
                .rev()
                .filter(move |location| location.evidence == kind)
        });
    if let Some(directory) =
        observed.find_map(|location| worktree_for_location(dir, &choices, location))
    {
        return ReviewLocation {
            directory: Ok(directory),
            choices,
        };
    }
    if review.is_none() {
        let reported = work
            .iter()
            .rev()
            .filter(|location| location.evidence == Evidence::Reported)
            .find_map(|location| worktree_for_location(dir, &choices, location));
        if let Some(directory) = reported.or(root) {
            return ReviewLocation {
                directory: Ok(directory),
                choices,
            };
        }
    }
    let ticket = task_ticket(dir, task);
    let mut matches = choices.iter().filter(|checkout| {
        if let Some(pr) = review {
            checkout.same_repository && checkout.branch == pr.branch
        } else if let Some(ticket) = &ticket {
            checkout
                .branch
                .rsplit('/')
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case(ticket))
                || checkout
                    .directory
                    .file_name()
                    .and_then(OsStr::to_str)
                    .is_some_and(|name| name.eq_ignore_ascii_case(ticket))
        } else {
            false
        }
    });
    let first = matches.next();
    let directory = if let Some(checkout) = first
        && matches.next().is_none()
    {
        Ok(checkout.directory.clone())
    } else if let Some(pr) = review {
        Err(if first.is_some() {
            format!(
                "Há várias worktrees da branch {} para este {}. Aguardando a atividade do agente para identificar a correta.",
                pr.branch,
                pr.provider.short()
            )
        } else {
            format!(
                "A branch {} do {} vinculado precisa estar em uma worktree acessível.",
                pr.branch,
                pr.provider.short()
            )
        })
    } else if let Some(directory) = work
        .iter()
        .rev()
        .filter(|location| location.evidence == Evidence::Session)
        .find_map(|location| worktree_for_location(dir, &choices, location))
    {
        Ok(directory)
    } else if choices.len() == 1 {
        Ok(choices[0].directory.clone())
    } else if choices.is_empty() {
        Err(
            "A worktree ainda não foi identificada. O painel será atualizado quando a CLI informar a pasta de trabalho."
                .into(),
        )
    } else {
        Err("Aguardando uma operação do agente que identifique a worktree desta tarefa.".into())
    };
    ReviewLocation { directory, choices }
}

fn worktree_for_location(
    project: &Path,
    choices: &[Checkout],
    location: &Location,
) -> Option<PathBuf> {
    if let Ok(path) = location.directory.canonicalize() {
        // A project may contain another Git repository inside an existing checkout.
        if let Ok(project) = project.canonicalize()
            && path.starts_with(&project)
            && let Ok(root) = repository_root(&path)
            && root.starts_with(project)
        {
            return Some(root);
        }
        return choices
            .iter()
            .filter(|checkout| path.starts_with(&checkout.directory))
            .max_by_key(|checkout| checkout.directory.components().count())
            .map(|checkout| checkout.directory.clone());
    }

    // Remote CLIs may report a mounted path such as /opt/sources/<worktree>/src.
    // Map it only to a unique registered checkout with the same directory name.
    if !location
        .directory
        .components()
        .any(|part| matches!(part.as_os_str().to_str(), Some("worktrees" | "sources")))
    {
        return None;
    }
    for ancestor in location.directory.ancestors() {
        let Some(name) = ancestor.file_name() else {
            continue;
        };
        let mut matching = choices
            .iter()
            .filter(|checkout| checkout.directory.file_name() == Some(name));
        if let Some(first) = matching.next() {
            return matching.next().is_none().then(|| first.directory.clone());
        }
    }
    None
}

fn collect_checkouts(
    checkouts: &mut BTreeMap<PathBuf, Checkout>,
    root: PathBuf,
    review: Option<&Base>,
) {
    let same_repository = review.is_some_and(|review| {
        let mut config = command(&root);
        config.args(["config", "--null", "--get-regexp", r"^remote\..*\.url$"]);
        capture(config, 64 * 1024).is_ok_and(|(status, output)| {
            status.success()
                && String::from_utf8_lossy(&output).split('\0').any(|row| {
                    row.split_once('\n')
                        .is_some_and(|(_, remote)| remote_matches_review(remote, &review.url))
                })
        })
    });
    let mut trees = command(&root);
    trees.args(["worktree", "list", "--porcelain", "-z"]);
    if let Ok((status, output)) = capture(trees, 512 * 1024)
        && status.success()
    {
        let mut current = None;
        for line in output.split(|&byte| byte == 0) {
            if let Some(path) = line.strip_prefix(b"worktree ") {
                let path = PathBuf::from(OsStr::from_bytes(path));
                current = (path.is_absolute() && path.join(".git").exists()).then_some(path);
                if let Some(path) = &current {
                    checkouts.entry(path.clone()).or_insert_with(|| Checkout {
                        directory: path.clone(),
                        branch: String::new(),
                        same_repository,
                    });
                }
            } else if let Some(branch) = line.strip_prefix(b"branch refs/heads/")
                && let Some(checkout) = current.as_ref().and_then(|path| checkouts.get_mut(path))
            {
                checkout.branch = String::from_utf8_lossy(branch).into_owned();
            }
        }
    }
    checkouts.entry(root.clone()).or_insert(Checkout {
        directory: root,
        branch: String::new(),
        same_repository,
    });
}

fn task_ticket(project: &Path, task: &str) -> Option<String> {
    let words = task.split(|c: char| !c.is_ascii_alphanumeric() && c != '-');
    let digits = |word: &str| !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit());
    if let Some(ticket) = words.clone().find(|word| {
        word.split_once('-').is_some_and(|(prefix, number)| {
            prefix.bytes().any(|b| b.is_ascii_alphabetic()) && digits(number)
        })
    }) {
        return Some(ticket.to_owned());
    }

    let project = project.file_name()?.to_str()?;
    let mut words = words.filter(|word| !word.is_empty());
    words.find(|word| word.eq_ignore_ascii_case("item"))?;
    let number = words.next().filter(|word| digits(word))?;
    Some(format!("{project}-{number}"))
}
