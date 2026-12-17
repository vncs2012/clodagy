use crate::{
    git::{capture, command as git, repository_root, resolve_commit},
    pull_request::Base,
    worktree::Worktree,
};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct File {
    pub path: PathBuf,
    pub previous: Option<PathBuf>,
    pub index: u8,
    pub worktree: u8,
    pub conflict: bool,
    committed: Option<CommittedFile>,
}

#[derive(Clone, PartialEq, Eq)]
struct CommittedFile {
    status: u8,
    previous: Option<PathBuf>,
}

impl File {
    pub fn untracked(&self) -> bool {
        self.worktree == b'?'
    }

    pub fn same_entry(&self, other: &Self) -> bool {
        self.path == other.path && self.untracked() == other.untracked()
    }

    pub fn previous(&self) -> Option<&Path> {
        self.previous
            .as_deref()
            .or_else(|| self.committed.as_ref()?.previous.as_deref())
    }

    pub fn status(&self) -> (&'static str, &'static str) {
        if self.conflict {
            return ("!", "Conflito");
        }
        if self.untracked() {
            return ("+", "Novo");
        }
        let index = if self.index == b'.' {
            self.committed.as_ref().map_or(b'.', |file| file.status)
        } else {
            self.index
        };
        match [self.worktree, index] {
            [b'.' | b'M', b'R'] | [b'R', _] => ("R", "Renomeado"),
            [b'.' | b'M', b'C'] | [b'C', _] => ("C", "Copiado"),
            [b'.' | b'M', b'A'] | [b'A', _] => ("+", "Adicionado"),
            [b'.', b'D'] | [b'D', _] => ("−", "Excluído"),
            [b'T', _] | [b'.', b'T'] => ("T", "Tipo alterado"),
            _ => ("M", "Modificado"),
        }
    }
}

pub(super) struct Inventory {
    pub root: PathBuf,
    pub branch: String,
    pub head: Option<String>,
    pub files: Vec<File>,
    pub comparison: Result<Option<Comparison>, String>,
}

#[derive(Clone)]
pub(super) struct Comparison {
    base: String,
    head: String,
    pub label: String,
}

pub(super) struct Section {
    pub title: &'static str,
    pub text: String,
    pub previous: Option<PathBuf>,
    pub fingerprint: u64,
}

pub(super) fn inventory(
    dir: &Path,
    worktree: Option<&Worktree>,
    pr: Option<&Base>,
) -> Result<Inventory, String> {
    let root = repository_root(dir)?;
    let mut command = git(&root);
    command.args([
        "status",
        "--porcelain=v2",
        "-z",
        "--branch",
        "--find-renames",
        "--untracked-files=all",
        "--ignore-submodules=none",
    ]);
    let (status, output) = capture(command, 2 * 1024 * 1024)?;
    if !status.success() {
        return Err("O Git não conseguiu listar as alterações do repositório.".into());
    }
    let mut branch = String::new();
    let mut head = None;
    let mut files = Vec::new();
    let mut records = output
        .strip_suffix(b"\0")
        .unwrap_or(&output)
        .split(|&byte| byte == 0);
    while let Some(record) = records.next() {
        if let Some(oid) = record.strip_prefix(b"# branch.oid ") {
            if matches!(oid.len(), 40 | 64) && oid.iter().all(u8::is_ascii_hexdigit) {
                head = Some(String::from_utf8_lossy(oid).into_owned());
            }
            continue;
        }
        if let Some(head) = record.strip_prefix(b"# branch.head ") {
            branch = if head == b"(detached)" {
                "HEAD destacado".to_owned()
            } else {
                String::from_utf8_lossy(head).into_owned()
            };
            continue;
        }
        if let Some(path) = record.strip_prefix(b"? ") {
            files.push(File {
                path: PathBuf::from(OsStr::from_bytes(path)),
                previous: None,
                index: b'.',
                worktree: b'?',
                conflict: false,
                committed: None,
            });
            continue;
        }
        let fields = match record.first() {
            Some(b'1') => 9,
            Some(b'2') => 10,
            Some(b'u') => 11,
            _ => continue,
        };
        let invalid = || "O Git retornou uma lista de arquivos incompleta.".to_owned();
        let mut parts = record.splitn(fields, |&byte| byte == b' ');
        let kind = parts.next().ok_or_else(invalid)?;
        let [index, worktree] = parts.next().ok_or_else(invalid)? else {
            return Err(invalid());
        };
        let path = parts.nth(fields - 3).ok_or_else(invalid)?;
        let previous = if kind == b"2" {
            let path = records.next().ok_or_else(invalid)?;
            Some(PathBuf::from(OsStr::from_bytes(path)))
        } else {
            None
        };
        files.push(File {
            path: PathBuf::from(OsStr::from_bytes(path)),
            previous,
            index: *index,
            worktree: *worktree,
            conflict: kind == b"u",
            committed: None,
        });
    }
    let comparison = comparison(&root, &branch, worktree, pr)
        .map(|comparison| {
            if comparison.base != comparison.head {
                add_committed(&root, &comparison, &mut files)?;
            }
            Ok(comparison)
        })
        .transpose();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Inventory {
        root,
        branch,
        head,
        files,
        comparison,
    })
}

fn comparison(
    dir: &Path,
    branch: &str,
    worktree: Option<&Worktree>,
    pr: Option<&Base>,
) -> Option<Comparison> {
    let head = resolve_commit(dir, "HEAD")?;
    let merge_base = |revision: &str, label: String| {
        let revision = resolve_commit(dir, revision)?;
        let mut command = git(dir);
        command.args(["merge-base", &revision, &head]);
        let (status, output) = capture(command, 1024).ok()?;
        status.success().then(|| Comparison {
            base: String::from_utf8_lossy(&output).trim_end().to_owned(),
            head: head.clone(),
            label,
        })
    };
    let worktree = worktree.filter(|tree| tree.branch == branch);
    let pr_base = pr.filter(|pr| pr.branch == branch).and_then(|pr| {
        let kind = pr.provider.short();
        merge_base(&pr.oid, format!("{} ({kind})", pr.name)).or_else(|| {
            [
                "refs/remotes/upstream/",
                "refs/remotes/origin/",
                "refs/heads/",
            ]
            .iter()
            .find_map(|prefix| {
                merge_base(
                    &format!("{prefix}{}", pr.name),
                    format!("{} (base local do {kind})", pr.name),
                )
            })
        })
    });
    if let Some(base) = &pr_base
        && (base.base != head || worktree.is_none())
    {
        return pr_base;
    }
    if let Some(tree) = worktree {
        let saved = tree
            .base_commit
            .clone()
            .or_else(|| creation_commit(dir, branch));
        if let Some(base) = saved.and_then(|oid| merge_base(&oid, "início da tarefa".into())) {
            return Some(base);
        }
    }
    pr_base.or_else(|| {
        let compare_ref = |revision: &str| {
            merge_base(
                revision,
                revision
                    .trim_start_matches("refs/remotes/")
                    .trim_start_matches("refs/heads/")
                    .into(),
            )
        };
        if let Some(base) = ["refs/remotes/upstream/HEAD", "refs/remotes/origin/HEAD"]
            .into_iter()
            .find_map(compare_ref)
        {
            return Some(base);
        }
        let mut command = git(dir);
        command.args(["for-each-ref", "--format=%(symref)", "refs/remotes"]);
        if let Ok((status, output)) = capture(command, 128 * 1024)
            && status.success()
            && let Some(base) = String::from_utf8_lossy(&output)
                .lines()
                .filter(|line| line.starts_with("refs/remotes/"))
                .find_map(compare_ref)
        {
            return Some(base);
        }
        [
            "refs/remotes/upstream/main",
            "refs/remotes/origin/main",
            "refs/remotes/upstream/master",
            "refs/remotes/origin/master",
            "refs/heads/main",
            "refs/heads/master",
        ]
        .into_iter()
        .filter(|revision| revision.strip_prefix("refs/heads/") != Some(branch))
        .find_map(compare_ref)
    })
}

fn creation_commit(dir: &Path, branch: &str) -> Option<String> {
    let mut command = git(dir);
    command.args([
        "reflog",
        "show",
        "-n",
        "1",
        "--format=%H",
        "--grep-reflog=^branch: Created from ",
        &format!("refs/heads/{branch}"),
        "--",
    ]);
    let (status, output) = capture(command, 1024).ok()?;
    let oid = String::from_utf8_lossy(&output).trim_end().to_owned();
    (status.success() && !oid.is_empty()).then_some(oid)
}

fn add_committed(dir: &Path, comparison: &Comparison, files: &mut Vec<File>) -> Result<(), String> {
    let mut command = git(dir);
    command.args([
        "diff",
        "--name-status",
        "-z",
        "--find-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--no-relative",
        "--ignore-submodules=none",
        &comparison.base,
        &comparison.head,
        "--",
    ]);
    let (status, output) = capture(command, 2 * 1024 * 1024)?;
    let invalid = || "O Git não conseguiu listar os arquivos dos commits da branch.".to_owned();
    if !status.success() {
        return Err(invalid());
    }
    let mut committed = BTreeMap::new();
    let path = |bytes: &[u8]| PathBuf::from(OsStr::from_bytes(bytes));
    let mut records = output
        .strip_suffix(b"\0")
        .unwrap_or(&output)
        .split(|&byte| byte == 0);
    while let Some(code) = records.next().and_then(|field| field.first()).copied() {
        let first = path(records.next().ok_or_else(invalid)?);
        let (previous, destination) = if matches!(code, b'R' | b'C') {
            (Some(first), path(records.next().ok_or_else(invalid)?))
        } else {
            (None, first)
        };
        committed.insert(
            destination,
            CommittedFile {
                status: code,
                previous,
            },
        );
    }
    for file in files.iter_mut().filter(|file| !file.untracked()) {
        file.committed = committed.remove(&file.path);
    }
    files.extend(committed.into_iter().map(|(path, change)| File {
        path,
        previous: None,
        index: b'.',
        worktree: b'.',
        conflict: false,
        committed: Some(change),
    }));
    Ok(())
}

pub(super) fn patch(
    root: &Path,
    file: &File,
    comparison: Option<&Comparison>,
) -> Result<Vec<Section>, String> {
    let render = |title, options: &[&str], previous: Option<&Path>| -> Result<Section, String> {
        let mut command = git(root);
        command.args([
            "diff",
            "--patch",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-relative",
            "--unified=3",
            "--submodule=short",
            "--ignore-submodules=none",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ]);
        command.args(options).arg("--");
        if file.untracked() {
            // Prefix the path so an untracked file called "-" is a file even in --no-index mode.
            command
                .arg("/dev/null")
                .arg(Path::new(".").join(&file.path));
        } else {
            command.arg(&file.path);
            if let Some(path) = previous {
                command.arg(path);
            }
        }
        let (status, output) = capture(command, 1024 * 1024)?;
        if !(status.success() || file.untracked() && status.code() == Some(1)) {
            return Err("O Git não conseguiu abrir o diff deste arquivo. Tente atualizar.".into());
        }
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        output.hash(&mut hash);
        Ok(Section {
            title,
            previous: previous.map(Path::to_owned),
            fingerprint: hash.finish(),
            text: String::from_utf8_lossy(&output).into_owned(),
        })
    };
    if file.untracked() {
        if file.path.as_os_str().as_bytes().ends_with(b"/") {
            return Err(
                "Abra o repositório aninhado como projeto para revisar as alterações dele.".into(),
            );
        }
        return Ok(vec![render("Arquivo novo", &["--no-index"], None)?]);
    }
    let mut sections = Vec::new();
    if let (Some(change), Some(comparison)) = (&file.committed, comparison) {
        sections.push(render(
            "Commits da branch",
            &["--find-renames", &comparison.base, &comparison.head],
            change.previous.as_deref(),
        )?);
    }
    if file.conflict {
        sections.push(render("Conflito", &["--cc"], None)?);
        return Ok(sections);
    }
    if file.index != b'.' {
        sections.push(render(
            "Preparado para commit",
            &["--cached", "--find-renames"],
            file.previous.as_deref(),
        )?);
    }
    if file.worktree != b'.' {
        sections.push(render(
            "Pasta de trabalho",
            &["--find-renames"],
            file.previous
                .as_deref()
                .filter(|_| matches!(file.worktree, b'R' | b'C')),
        )?);
    }
    Ok(sections)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::git::review_directory;
    use std::{fs, os::unix::ffi::OsStringExt, process::Stdio, time::SystemTime};

    pub(crate) struct TestRepo(pub PathBuf);
    impl Drop for TestRepo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    impl TestRepo {
        fn directory() -> Self {
            let unique = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir()
                .join(format!("clodagy-review-{}-{unique}", std::process::id()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }

        pub fn new(branch: &str) -> Self {
            let repo = Self::directory();
            repo.run(&["init", "-b", branch]);
            repo
        }

        pub fn run(&self, args: &[&str]) {
            let status = git(&self.0)
                .args([
                    "-c",
                    "core.hooksPath=/dev/null",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "user.name=Clodagy",
                    "-c",
                    "user.email=fixture@example.com",
                ])
                .args(args)
                .stdout(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "{args:?} ({status})");
        }
    }

    #[test]
    fn reads_staged_renamed_and_untracked_files_from_a_subdirectory() {
        let fixture = TestRepo::new("revisao");
        let root = &fixture.0;
        let run = |args: &[&str]| fixture.run(args);
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("src/alterado.txt"), "inicial\n").unwrap();
        fs::write(root.join("antigo.txt"), "mesmo conteúdo\n").unwrap();
        run(&["add", "."]);
        let initial = inventory(root, None, None).unwrap();
        assert_eq!(initial.branch, "revisao");
        assert!(
            patch(&initial.root, &initial.files[0], None).unwrap()[0]
                .text
                .contains("+mesmo conteúdo")
        );
        run(&["commit", "-m", "Base"]);
        fs::write(root.join("src/alterado.txt"), "preparado\n").unwrap();
        run(&["add", "src/alterado.txt"]);
        fs::write(root.join("src/alterado.txt"), "local\n").unwrap();
        run(&["mv", "antigo.txt", "renomeado com espaço.txt"]);
        let unusual = std::ffi::OsString::from_vec(b"novo\n\xff.txt".to_vec());
        fs::write(root.join(&unusual), "novo\n").unwrap();
        let repo = inventory(&root.join("src"), None, None).unwrap();
        assert_eq!(&repo.root, root);
        assert_eq!(repo.files.len(), 3);
        let find = |path: &Path| repo.files.iter().find(|file| file.path == path).unwrap();
        let staged = patch(&repo.root, find(Path::new("src/alterado.txt")), None).unwrap();
        assert_eq!(staged.len(), 2);
        assert!(staged[0].text.contains("-inicial\n+preparado"));
        assert!(staged[1].text.contains("-preparado\n+local"));
        let renamed = find(Path::new("renomeado com espaço.txt"));
        assert_eq!(renamed.previous.as_deref(), Some(Path::new("antigo.txt")));
        assert!(
            patch(&repo.root, renamed, None).unwrap()[0]
                .text
                .contains("rename from antigo.txt")
        );
        let untracked = find(Path::new(&unusual));
        assert!(untracked.untracked());
        assert!(
            patch(&repo.root, untracked, None).unwrap()[0]
                .text
                .contains("+novo\n")
        );
    }

    #[test]
    fn finds_the_ticket_worktree_when_the_project_contains_several_git_checkouts() {
        let fixture = TestRepo::directory();
        let umbrella = fixture.0.join("gales");
        let repository = umbrella.join("gales_web");
        let worktrees = umbrella.join("worktrees");
        let task = worktrees.join("GALES-22206");
        fs::create_dir_all(&repository).unwrap();
        let repo = repository.to_str().unwrap();
        fixture.run(&["-C", repo, "init", "-b", "master"]);
        fixture.run(&[
            "-C",
            repo,
            "remote",
            "add",
            "origin",
            "git@gitlab.example.test:gales/gales.git",
        ]);
        fs::write(repository.join("app.txt"), "base\n").unwrap();
        fixture.run(&["-C", repo, "add", "app.txt"]);
        fixture.run(&["-C", repo, "commit", "-m", "Base"]);
        fs::create_dir_all(&worktrees).unwrap();
        fixture.run(&[
            "-C",
            repo,
            "worktree",
            "add",
            "-b",
            "GALES-22206",
            task.to_str().unwrap(),
        ]);

        assert_eq!(
            review_directory(&umbrella, "Gales · item 22206").unwrap(),
            task
        );
        assert_eq!(
            review_directory(&umbrella, "Revisar GALES-22206").unwrap(),
            task
        );
        assert_eq!(
            review_directory(&repository, "GALES-22206").unwrap(),
            repository
        );
        assert!(review_directory(&umbrella, "Revisar cadastro").is_err());

        let other = umbrella.join("outro");
        fs::create_dir(&other).unwrap();
        let other = other.to_str().unwrap();
        fixture.run(&["-C", other, "init", "-b", "GALES-22206"]);
        fixture.run(&[
            "-C",
            other,
            "commit",
            "--allow-empty",
            "-m",
            "Outro projeto",
        ]);
        fixture.run(&[
            "-C",
            other,
            "remote",
            "add",
            "origin",
            "git@gitlab.example.test:outro/gales.git",
        ]);
        let review = Base {
            provider: crate::pull_request::Provider::GitLab,
            branch: "GALES-22206".into(),
            name: "master".into(),
            oid: resolve_commit(&repository, "HEAD").unwrap(),
            url: "https://gitlab.example.test/gales/gales/-/merge_requests/34".into(),
        };
        let selection = crate::git::locate_review(&umbrella, "Tarefa 7", Some(&review));
        assert_eq!(selection.directory.unwrap(), task);
        assert_eq!(selection.choices.len(), 3);
        assert_eq!(
            crate::git::locate_review(&repository, "Tarefa 7", Some(&review))
                .directory
                .unwrap(),
            task
        );

        fs::write(task.join("app.txt"), "commitado\n").unwrap();
        let dir = task.to_str().unwrap();
        fixture.run(&["-C", dir, "commit", "-am", "Alteração da branch"]);
        fs::write(task.join("app.txt"), "alteração local\n").unwrap();
        let repo = inventory(&task, None, Some(&review)).unwrap();
        let compare = repo.comparison.as_ref().unwrap().as_ref().unwrap();
        let sections = patch(&repo.root, &repo.files[0], Some(compare)).unwrap();
        assert!(
            sections
                .iter()
                .any(|patch| patch.text.contains("+commitado"))
        );
        assert!(
            sections
                .iter()
                .any(|patch| patch.text.contains("+alteração local"))
        );

        fixture.run(&[
            "-C",
            other,
            "remote",
            "set-url",
            "origin",
            "https://gitlab.example.test/gales/gales.git",
        ]);
        let ambiguous = crate::git::locate_review(&umbrella, "Tarefa 7", Some(&review));
        assert!(ambiguous.directory.is_err());
        assert_eq!(ambiguous.choices.len(), 3);

        use crate::chat::work_location::{Evidence, Location};
        let edit =
            Location::new(Path::new("/opt/sources/GALES-22206/src"), Evidence::Edit).unwrap();
        let checks = Location::new(Path::new(other), Evidence::Command).unwrap();
        let actual = crate::git::locate_observed_review(
            &umbrella,
            "Tarefa genérica",
            None,
            &[edit.clone(), checks],
        );
        assert_eq!(actual.directory.unwrap(), task);
        let wrong_mr = Base {
            branch: "master".into(),
            ..review
        };
        let actual =
            crate::git::locate_observed_review(&umbrella, "Outra tarefa", Some(&wrong_mr), &[edit]);
        assert_eq!(actual.directory.unwrap(), task);
    }

    #[test]
    fn combines_commits_and_pending_changes_and_uses_the_pr_base() {
        let fixture = TestRepo::new("main");
        let root = &fixture.0;
        fs::write(root.join("app.txt"), "base\n").unwrap();
        fs::write(
            root.join("original.txt"),
            "renomeado com o mesmo conteúdo\n",
        )
        .unwrap();
        fixture.run(&["add", "."]);
        fixture.run(&["commit", "-m", "Base do PR"]);
        let pr_oid = resolve_commit(root, "HEAD").unwrap();
        fs::write(root.join("apenas-no-pr.txt"), "Antes da tarefa\n").unwrap();
        fixture.run(&["add", "."]);
        fixture.run(&["commit", "-m", "Início da tarefa"]);
        let base = resolve_commit(root, "HEAD").unwrap();
        fixture.run(&["switch", "-c", "clodagy/revisar"]);
        fs::write(root.join("app.txt"), "commitado\n").unwrap();
        fixture.run(&["mv", "original.txt", "novo nome.txt"]);
        fixture.run(&["add", "app.txt"]);
        fixture.run(&["commit", "-m", "Implementação"]);
        fs::write(root.join("app.txt"), "preparado\n").unwrap();
        fixture.run(&["add", "app.txt"]);
        fs::write(root.join("app.txt"), "local\n").unwrap();
        let mut tree = Worktree {
            dir: root.clone(),
            branch: "clodagy/revisar".into(),
            base_commit: Some(base.clone()),
        };
        let result = inventory(root, Some(&tree), None).unwrap();
        let compare = result.comparison.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(compare.base, base);
        let file = |name: &str| {
            result
                .files
                .iter()
                .find(|f| f.path == Path::new(name))
                .unwrap()
        };
        let patches = patch(root, file("app.txt"), Some(compare)).unwrap();
        assert_eq!(patches.len(), 3);
        for (section, expected) in patches.iter().zip(["+commitado", "+preparado", "+local"]) {
            assert!(section.text.contains(expected));
        }
        let renamed = file("novo nome.txt");
        assert_eq!(renamed.previous(), Some(Path::new("original.txt")));
        assert!(
            patch(root, renamed, Some(compare)).unwrap()[0]
                .text
                .contains("rename from original.txt")
        );
        assert_eq!(result.files.len(), 2);

        tree.base_commit = None;
        let legacy = inventory(root, Some(&tree), None).unwrap();
        assert_eq!(legacy.comparison.unwrap().unwrap().base, base);
        let pr = Base {
            provider: crate::pull_request::Provider::GitHub,
            branch: tree.branch.clone(),
            name: "main".into(),
            oid: pr_oid.clone(),
            url: "https://github.com/org/project/pull/1".into(),
        };
        let result = inventory(root, Some(&tree), Some(&pr)).unwrap();
        assert_eq!(result.comparison.unwrap().unwrap().base, pr_oid);
        assert!(
            result
                .files
                .iter()
                .any(|file| file.path == Path::new("apenas-no-pr.txt"))
        );
    }
}
