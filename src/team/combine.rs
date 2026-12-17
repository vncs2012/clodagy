//! Prepare a local combination without checking out or updating the sources.
use crate::{
    comparison::evidence::Stamp,
    git,
    team::candidate,
    worktree::{Base, Worktree},
};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs::{self, DirBuilder, OpenOptions},
    io,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

const LIMIT: usize = 8 * 1024 * 1024;
const CHANGED: &str =
    "Uma das pastas mudou durante a combinação. Confira as versões e tente novamente.";

pub(crate) fn prepare(
    project: &Path,
    storage: &Path,
    inputs: &[(Worktree, Stamp)],
) -> Result<(Worktree, Stamp), String> {
    if inputs.len() < 2 {
        return Err("Escolha pelo menos duas worktrees para combinar.".into());
    }
    let base = inputs[0]
        .0
        .base_commit
        .as_deref()
        .ok_or("A worktree não tem um commit base registrado.")?;
    if inputs
        .iter()
        .any(|(worktree, _)| worktree.base_commit.as_deref() != Some(base))
    {
        return Err("As worktrees precisam ter o mesmo commit base registrado.".into());
    }
    let pinned = Base::pinned(project, base)?;
    let destination = Checkout::locate(project)?;
    check_config(&destination.root)?;

    let mut roots = BTreeSet::new();
    let mut branches = BTreeSet::new();
    let mut sources = Vec::with_capacity(inputs.len());
    for (worktree, stamp) in inputs {
        let source = Checkout::locate(&worktree.dir)?;
        if source.common != destination.common
            || source.prefix != destination.prefix
            || source.root == destination.root
            || source.branch == destination.branch
            || !source.root.join(".git").is_file()
        {
            return Err(
                "Escolha worktrees separadas do mesmo repositório e da mesma subpasta do projeto."
                    .into(),
            );
        }
        if !roots.insert(source.root.clone()) || !branches.insert(source.branch.clone()) {
            return Err("Cada worktree precisa aparecer uma única vez na combinação.".into());
        }
        if source.branch != worktree.branch || source.head != stamp.head {
            return Err(CHANGED.into());
        }
        if !is_ancestor(&source.root, pinned.commit(), &source.head)? {
            return Err(format!(
                "A branch {} não descende do commit base registrado.",
                source.branch
            ));
        }
        source.verify(worktree, stamp)?;
        sources.push(source);
    }

    let storage_parent = resolved_parent(&storage.join("worktrees"))?;
    if std::iter::once(&destination)
        .chain(&sources)
        .any(|checkout| storage_parent.starts_with(&checkout.root))
    {
        return Err("A pasta de armazenamento das worktrees precisa ficar fora das pastas que participam da combinação.".into());
    }
    let scratch = Scratch::new()?;
    let mut combined = pinned.commit().to_owned();
    for source in &sources {
        let tip = source.snapshot(&scratch.0.join("index"))?;
        combined = merge(&destination.root, &combined, &tip, &source.branch)?;
    }
    for (source, (worktree, stamp)) in sources.iter().zip(inputs) {
        source.verify(worktree, stamp)?;
    }
    if Checkout::locate(project)? != destination {
        return Err(CHANGED.into());
    }
    if combined == pinned.commit() {
        return Err("As worktrees selecionadas ainda estão no commit base e não têm alterações para combinar.".into());
    }

    // Pin the finished commit before creating the third worktree. Preserve the
    // common starting point in the task metadata.
    let mut result = Base::pinned(project, &combined)?.create_combined(storage)?;
    result.base_commit = Some(pinned.commit().to_owned());
    let confirm = || -> Result<Stamp, String> {
        let checkout = Checkout::locate(&result.dir)?;
        if checkout.common != destination.common
            || checkout.prefix != destination.prefix
            || checkout.branch != result.branch
            || checkout.head != combined
        {
            return Err(CHANGED.into());
        }
        for (source, (worktree, stamp)) in sources.iter().zip(inputs) {
            source.verify(worktree, stamp)?;
        }
        if Checkout::locate(project)? != destination {
            return Err(CHANGED.into());
        }
        check_config(&checkout.root)?;
        let mut status = command(&checkout.root);
        let (code, filters) = run(git::worktree_filter_query(&checkout.root))?;
        git::disable_worktree_filters(&mut status, code, &filters)?;
        status.args(["status", "--porcelain=v1", "--ignore-submodules=all", "-z"]);
        if !successful(run(status)?)?.is_empty() {
            return Err("A pasta criada precisa estar limpa para seguir para validação.".into());
        }
        let stamp = capture(&result.dir)?;
        if stamp.head != combined {
            return Err(CHANGED.into());
        }
        Ok(stamp)
    };
    let stamp = confirm().map_err(|error| {
        format!(
            "{error} A pasta criada foi preservada em {}.",
            result.dir.display()
        )
    })?;
    Ok((result, stamp))
}

#[derive(PartialEq, Eq)]
struct Checkout {
    root: PathBuf,
    common: PathBuf,
    root_identity: (u64, u64),
    git_identity: (u64, u64),
    prefix: PathBuf,
    branch: String,
    head: String,
}

impl Checkout {
    fn locate(dir: &Path) -> Result<Self, String> {
        let dir = dir
            .canonicalize()
            .map_err(|error| format!("A pasta {} está indisponível ({error}).", dir.display()))?;
        let root = git_path(&dir, &["rev-parse", "--show-toplevel"])?
            .canonicalize()
            .map_err(|_| "A raiz do repositório está indisponível.")?;
        let prefix = dir
            .strip_prefix(&root)
            .map_err(|_| "A subpasta do projeto está fora da raiz deste repositório.")?
            .to_owned();
        let common = git_path(
            &root,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?
        .canonicalize()
        .map_err(|_| "Não foi possível identificar o repositório Git.")?;
        let git_dir = git_path(&root, &["rev-parse", "--absolute-git-dir"])?;
        let identity = |path: &Path| -> Result<(u64, u64), String> {
            let meta = fs::metadata(path)
                .map_err(|_| "Não foi possível confirmar a identidade da pasta Git.")?;
            Ok((meta.dev(), meta.ino()))
        };
        let name = git_text(&root, &["symbolic-ref", "--quiet", "--no-recurse", "HEAD"])
            .map_err(|_| "Cada pasta precisa estar em uma branch local.")?;
        let branch = name
            .strip_prefix("refs/heads/")
            .filter(|branch| !branch.is_empty())
            .ok_or("Cada pasta precisa estar em uma branch local.")?
            .to_owned();
        let head = oid(&git_text(
            &root,
            &["rev-parse", "--verify", "HEAD^{commit}"],
        )?)?;
        Ok(Self {
            root_identity: identity(&root)?,
            git_identity: identity(&git_dir)?,
            root,
            common,
            prefix,
            branch,
            head,
        })
    }

    fn verify(&self, worktree: &Worktree, expected: &Stamp) -> Result<(), String> {
        if &Self::locate(&worktree.dir)? != self || capture(&worktree.dir)? != *expected {
            return Err(format!("{} Branch alterada: {}.", CHANGED, self.branch));
        }
        check_config(&self.root)?;
        for name in [
            "MERGE_HEAD",
            "REBASE_HEAD",
            "rebase-apply",
            "rebase-merge",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "sequencer",
            "index.lock",
        ] {
            let path = git_path(
                &self.root,
                &["rev-parse", "--path-format=absolute", "--git-path", name],
            )?;
            if path.try_exists().unwrap_or(true) {
                return Err(format!(
                    "Conclua a operação Git em andamento na branch {}.",
                    self.branch
                ));
            }
        }
        let files = git_read(
            &self.root,
            &["ls-files", "--others", "--exclude-standard", "-z"],
        )?;
        if !files.is_empty() {
            return Err(format!(
                "Há arquivos não rastreados na branch {}. Revise-os e use git add na origem para incluir os desejados antes de combinar: {}.",
                self.branch,
                display_paths(&files),
            ));
        }
        Ok(())
    }

    fn snapshot(&self, index: &Path) -> Result<String, String> {
        let listing = git_read(&self.root, &["ls-files", "-v", "--stage", "-z"])?;
        for entry in entries(&listing) {
            let header = entry
                .split(|byte| *byte == b'\t')
                .next()
                .unwrap_or_default();
            if !header.starts_with(b"H ") || !header.ends_with(b" 0") {
                return Err(format!(
                    "A branch {} tem conflitos ou arquivos fora do índice normal. Resolva o estado do índice antes de combinar.",
                    self.branch,
                ));
            }
            // The parent index cannot represent uncommitted changes inside a
            // submodule. Avoid reporting a partial candidate as complete.
            if header.starts_with(b"H 160000 ") {
                return Err(format!(
                    "A branch {} contém submódulos. Combine esta alteração pelo Git no terminal.",
                    self.branch,
                ));
            }
        }
        let original = git_path(
            &self.root,
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        )?;
        copy_index(&original, index).map_err(|error| {
            format!(
                "Não foi possível copiar o índice da branch {} ({error}).",
                self.branch
            )
        })?;
        let index_command = || {
            let mut cmd = command(&self.root);
            cmd.env("GIT_INDEX_FILE", index).args([
                "-c",
                "core.splitIndex=false",
                "-c",
                "core.sparseCheckout=false",
                "-c",
                "index.sparse=false",
                "-c",
                "core.filemode=true",
                "-c",
                "core.trustctime=true",
                "-c",
                "core.checkStat=default",
                "-c",
                "core.ignoreStat=false",
            ]);
            cmd
        };
        let mut write = index_command();
        write.arg("write-tree");
        let staged = oid(&result_text(run(write)?)?)?;
        let mut add = index_command();
        let (status, filters) = run(git::worktree_filter_query(&self.root))?;
        git::disable_worktree_filters(&mut add, status, &filters)?;
        add.args(["add", "--update", "--", "."]);
        successful(run(add)?)?;
        let mut write = index_command();
        write.arg("write-tree");
        let tree = oid(&result_text(run(write)?)?)?;
        let head_tree = oid(&git_text(
            &self.root,
            &["rev-parse", &format!("{}^{{tree}}", self.head)],
        )?)?;
        if tree != staged && staged != head_tree {
            let staged_paths = changed_paths(&self.root, &head_tree, &staged)?;
            let staged_paths = entries(&staged_paths).collect::<BTreeSet<_>>();
            let edited_paths = changed_paths(&self.root, &staged, &tree)?;
            let overlap = entries(&edited_paths)
                .filter(|path| staged_paths.contains(path))
                .take(8)
                .map(|path| format!("{:?}", OsStr::from_bytes(path)))
                .collect::<Vec<_>>();
            if !overlap.is_empty() {
                return Err(format!(
                    "A branch {} tem versões diferentes no índice e no disco para {}. Revise e confirme com git add a versão que deve entrar na combinação.",
                    self.branch,
                    overlap.join(", "),
                ));
            }
        }
        if tree == head_tree {
            Ok(self.head.clone())
        } else {
            commit(
                &self.root,
                &tree,
                &[&self.head],
                &format!("Registrar alterações locais de {}", self.branch),
            )
        }
    }
}

fn copy_index(original: &Path, index: &Path) -> io::Result<()> {
    let mut source = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(original)?;
    if !source.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Índice Git inválido.",
        ));
    }
    let mut target = fs::File::create(index)?;
    io::copy(&mut source, &mut target)?;
    Ok(())
}

fn resolved_parent(path: &Path) -> Result<PathBuf, String> {
    let path = std::path::absolute(path)
        .map_err(|error| format!("A pasta de armazenamento está indisponível ({error})."))?;
    for parent in path.ancestors() {
        match parent.canonicalize() {
            Ok(path) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(format!(
                    "A pasta de armazenamento das worktrees está indisponível ({error})."
                ));
            }
        }
    }
    Err("A pasta de armazenamento das worktrees está indisponível.".into())
}

fn capture(dir: &Path) -> Result<Stamp, String> {
    candidate::capture(dir)?.ok_or_else(|| "Não foi possível conferir a versão da worktree.".into())
}

fn merge(root: &Path, combined: &str, tip: &str, branch: &str) -> Result<String, String> {
    if combined == tip || is_ancestor(root, tip, combined)? {
        return Ok(combined.to_owned());
    }
    if is_ancestor(root, combined, tip)? {
        return Ok(tip.to_owned());
    }
    check_config(root)?;
    let mut merge = command(root);
    merge.args([
        "merge-tree",
        "--write-tree",
        "--name-only",
        "--no-messages",
        "-z",
        combined,
        tip,
    ]);
    let (status, bytes) = run(merge)?;
    let mut fields = bytes.split(|byte| *byte == 0);
    if status.code() == Some(1) {
        let paths = fields
            .skip(1)
            .take_while(|path| !path.is_empty())
            .take(8)
            .map(|path| format!("{:?}", OsStr::from_bytes(path)))
            .collect::<Vec<_>>();
        let files = if paths.is_empty() {
            String::new()
        } else {
            format!(" Arquivos em conflito: {}.", paths.join(", "))
        };
        return Err(format!(
            "Conflito ao combinar a branch {branch}.{files} Revise as mudanças nas worktrees e tente novamente.",
        ));
    }
    if !status.success() {
        return Err("O Git não conseguiu simular a combinação. Confira o suporte a merge-tree --write-tree.".into());
    }
    let tree = fields
        .next()
        .and_then(|field| std::str::from_utf8(field).ok())
        .ok_or("O Git não retornou a árvore da combinação.")?;
    commit(
        root,
        &oid(tree)?,
        &[combined, tip],
        &format!("Combinar a branch {branch}"),
    )
}

fn commit(root: &Path, tree: &str, parents: &[&str], message: &str) -> Result<String, String> {
    let mut command = command(root);
    command.args([
        "-c",
        "commit.gpgSign=false",
        "commit-tree",
        tree,
        "-m",
        message,
    ]);
    for parent in parents {
        command.args(["-p", parent]);
    }
    oid(&result_text(run(command)?).map_err(
        |_| "O Git não pôde criar o commit da combinação. Confira a identidade configurada no Git.",
    )?)
}

fn is_ancestor(root: &Path, earlier: &str, later: &str) -> Result<bool, String> {
    let mut query = command(root);
    query.args(["merge-base", "--is-ancestor", earlier, later]);
    match run(query)?.0.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err("O Git não conseguiu conferir o histórico das branches.".into()),
    }
}

fn check_config(root: &Path) -> Result<(), String> {
    let mut query = command(root);
    query.args([
        "config",
        "--name-only",
        "--get-regexp",
        r"^(merge\..*\.driver|filter\..*\.(process|clean|smudge))$",
    ]);
    let (status, keys) = run(query)?;
    if status.code() != Some(1) || !keys.is_empty() {
        return Err(
            "Há filtros ou drivers personalizados de Git. Combine as worktrees pelo terminal."
                .into(),
        );
    }
    Ok(())
}

fn changed_paths(root: &Path, earlier: &str, later: &str) -> Result<Vec<u8>, String> {
    git_read(
        root,
        &[
            "diff-tree",
            "-r",
            "--name-only",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=none",
            "-z",
            earlier,
            later,
            "--",
        ],
    )
}

fn command(dir: &Path) -> Command {
    let mut cmd = git::local_command(dir);
    cmd.env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_NAMESPACE")
        .env_remove("GIT_CONFIG_GLOBAL")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"]);
    cmd
}

fn run(command: Command) -> Result<(ExitStatus, Vec<u8>), String> {
    git::capture(command, LIMIT)
}

fn successful((status, bytes): (ExitStatus, Vec<u8>)) -> Result<Vec<u8>, String> {
    if status.success() {
        Ok(bytes)
    } else {
        Err("O Git não conseguiu preparar a combinação local.".into())
    }
}

fn result_text(result: (ExitStatus, Vec<u8>)) -> Result<String, String> {
    String::from_utf8(successful(result)?)
        .map(|value| value.trim_end_matches('\n').to_owned())
        .map_err(|_| "O Git retornou um identificador fora de UTF-8.".into())
}

fn git_read(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut cmd = command(dir);
    cmd.args(args);
    successful(run(cmd)?)
}

fn git_text(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = command(dir);
    cmd.args(args);
    result_text(run(cmd)?)
}

fn git_path(dir: &Path, args: &[&str]) -> Result<PathBuf, String> {
    let output = git_read(dir, args)?;
    let path = Path::new(OsStr::from_bytes(
        output.strip_suffix(b"\n").unwrap_or(&output),
    ));
    if !path.is_absolute() {
        return Err("O Git não retornou um caminho absoluto.".into());
    }
    Ok(path.to_owned())
}

fn oid(value: &str) -> Result<String, String> {
    if matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(value.to_owned())
    } else {
        Err("O Git não retornou um identificador completo.".into())
    }
}

fn entries(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
}

fn display_paths(bytes: &[u8]) -> String {
    entries(bytes)
        .take(8)
        .map(|path| format!("{:?}", OsStr::from_bytes(path)))
        .collect::<Vec<_>>()
        .join(", ")
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, String> {
        let key = crate::chat::memory::new_key().map_err(|error| error.to_string())?;
        let path = std::env::temp_dir().join(format!("clodagy-combinacao-{key}"));
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|error| format!("Não foi possível criar o índice temporário ({error})."))?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Repo {
        scratch: Scratch,
        project: PathBuf,
        first: Worktree,
        second: Worktree,
    }

    impl Repo {
        fn new() -> Self {
            let scratch = Scratch::new().unwrap();
            let root = scratch.0.join("project");
            let project = root.join("app");
            fs::create_dir_all(&project).unwrap();
            git(&root, &["init", "-q", "-b", "principal"]);
            git(&root, &["config", "user.name", "Teste"]);
            git(&root, &["config", "user.email", "teste@example.invalid"]);
            git(&root, &["config", "commit.gpgSign", "false"]);
            fs::write(project.join("shared"), "base\n").unwrap();
            fs::write(root.join("outside"), "base\n").unwrap();
            fs::write(root.join(".gitignore"), "ignored\n").unwrap();
            fs::write(
                root.join(".gitattributes"),
                "shared filter=example merge=example\n",
            )
            .unwrap();
            git(&root, &["add", "."]);
            git(&root, &["commit", "-qm", "Base"]);
            let first = Worktree::create(&project, &scratch.0, "Primeira").unwrap();
            let second = Worktree::create(&project, &scratch.0, "Segunda").unwrap();
            Self {
                scratch,
                project,
                first,
                second,
            }
        }

        fn inputs(&self) -> [(Worktree, Stamp); 2] {
            [&self.first, &self.second].map(|tree| (tree.clone(), capture(&tree.dir).unwrap()))
        }

        fn prepare(&self, inputs: &[(Worktree, Stamp)]) -> Result<(Worktree, Stamp), String> {
            super::prepare(&self.project, &self.scratch.0, inputs)
        }

        fn refs(&self) -> String {
            git(
                &self.project,
                &[
                    "for-each-ref",
                    "--format=%(refname) %(objectname)",
                    "refs/heads",
                ],
            )
        }
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        // Independent test repositories must share an identical base commit
        // even if their creation straddles a wall-clock second.
        let result = super::command(dir)
            .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{args:?}: {:?}", result.status);
        String::from_utf8(result.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    }

    fn add(dir: &Path, name: &str, contents: &str) {
        fs::write(dir.join(name), contents).unwrap();
        git(dir, &["add", "--", name]);
    }

    fn index(dir: &Path) -> Vec<u8> {
        fs::read(git(
            dir,
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        ))
        .unwrap()
    }

    fn failure(result: Result<(Worktree, Stamp), String>) -> String {
        result.err().expect("a combinação deveria falhar")
    }

    #[test]
    fn preserves_ancestry_staged_additions_and_tracked_edits_in_an_isolated_subfolder() {
        let repo = Repo::new();
        add(&repo.first.dir, "committed-a", "primeira\n");
        git(&repo.first.dir, &["commit", "-qm", "Primeira entrega"]);
        add(&repo.second.dir, "committed-b", "segunda\n");
        git(&repo.second.dir, &["commit", "-qm", "Segunda entrega"]);
        add(&repo.first.dir, "staged", "já no índice\n");
        fs::write(repo.first.dir.join("shared"), "edição local\n").unwrap();
        fs::write(
            repo.second.dir.parent().unwrap().join("outside"),
            "mudança na raiz\n",
        )
        .unwrap();
        fs::write(repo.second.dir.join("ignored"), "gerado\n").unwrap();
        let inputs = repo.inputs();
        let indexes = [&repo.project, &repo.first.dir, &repo.second.dir].map(|dir| index(dir));
        let (result, stamp) = repo.prepare(&inputs).unwrap();
        assert!(result.dir.ends_with("app"));
        assert!(
            result
                .branch
                .starts_with(crate::worktree::COMBINED_BRANCH_PREFIX)
        );
        assert_eq!(result.base_commit, repo.first.base_commit);
        assert_eq!(stamp, capture(&result.dir).unwrap());
        for ((source, original), expected) in inputs
            .iter()
            .zip([&repo.first, &repo.second])
            .zip(&indexes[1..])
        {
            assert_eq!(index(&original.dir), *expected);
            assert_eq!(capture(&original.dir).unwrap(), source.1);
            assert!(is_ancestor(&result.dir, &source.1.head, &stamp.head).unwrap());
            assert_eq!(
                git(&original.dir, &["branch", "--show-current"]),
                original.branch
            );
        }
        assert_eq!(index(&repo.project), indexes[0]);
        for (name, contents) in [
            ("committed-a", "primeira\n"),
            ("committed-b", "segunda\n"),
            ("staged", "já no índice\n"),
            ("shared", "edição local\n"),
            ("../outside", "mudança na raiz\n"),
        ] {
            assert_eq!(fs::read_to_string(result.dir.join(name)).unwrap(), contents);
        }
        assert!(!result.dir.join("ignored").exists());
        assert_eq!(
            fs::read_to_string(repo.project.join("shared")).unwrap(),
            "base\n"
        );
        let plan = crate::integration::preview(&repo.project, &result).unwrap();
        assert_eq!(plan.from, stamp.head);
        assert!(plan.files.contains(&"app/staged".to_owned()));
        assert_eq!(git(&repo.project, &["rev-parse", "HEAD"]), plan.to);
    }

    #[test]
    fn reports_conflicts_without_changing_refs_indexes_or_files() {
        let repo = Repo::new();
        fs::write(repo.first.dir.join("shared"), "primeira\n").unwrap();
        fs::write(repo.second.dir.join("shared"), "segunda\n").unwrap();
        let inputs = repo.inputs();
        let refs = repo.refs();
        let indexes = [&repo.first.dir, &repo.second.dir].map(|dir| index(dir));
        let error = failure(repo.prepare(&inputs));
        assert!(
            error.contains("Conflito") && error.contains("app/shared"),
            "{error}"
        );
        assert_eq!(repo.refs(), refs);
        assert_eq!(repo.inputs()[0].1, inputs[0].1);
        assert_eq!(repo.inputs()[1].1, inputs[1].1);
        assert_eq!(
            [&repo.first.dir, &repo.second.dir].map(|dir| index(dir)),
            indexes
        );
    }

    #[test]
    fn rejects_stale_or_ambiguous_sources_and_untracked_files_before_creating_a_branch() {
        let repo = Repo::new();
        let first_inputs = repo.inputs();
        let refs = repo.refs();
        assert!(failure(repo.prepare(&first_inputs)).contains("não têm alterações"));
        assert!(
            failure(repo.prepare(&[first_inputs[0].clone(), first_inputs[0].clone()]))
                .contains("única vez")
        );
        fs::write(repo.first.dir.join("shared"), "mudança\n").unwrap();
        assert!(failure(repo.prepare(&first_inputs)).contains("mudou"));
        fs::write(repo.first.dir.join("untracked"), "novo\n").unwrap();
        let error = failure(repo.prepare(&repo.inputs()));
        assert!(
            error.contains("untracked") && error.contains("git add"),
            "{error}"
        );
        add(&repo.first.dir, "untracked", "no índice\n");
        fs::write(repo.first.dir.join("untracked"), "outra versão no disco\n").unwrap();
        let error = failure(repo.prepare(&repo.inputs()));
        assert!(
            error.contains("versões diferentes") && error.contains("untracked"),
            "{error}"
        );
        assert_eq!(repo.refs(), refs);
    }

    #[test]
    fn rejects_foreign_worktree_and_configured_commands_and_does_not_run_hooks() {
        let repo = Repo::new();
        let other = Repo::new();
        let inputs = [repo.inputs()[0].clone(), other.inputs()[1].clone()];
        assert_eq!(inputs[0].0.base_commit, inputs[1].0.base_commit);
        assert!(failure(repo.prepare(&inputs)).contains("mesmo repositório"));

        fs::write(repo.first.dir.join("shared"), "primeira\n").unwrap();
        let inputs = repo.inputs();
        let root = repo.project.parent().unwrap();
        let hook = root.join(".git/hooks/post-checkout");
        let marker = repo.scratch.0.join("executou");
        let script = format!("touch '{}'\n", marker.display());
        fs::write(&hook, format!("#!/bin/sh\n{script}")).unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).unwrap();
        git(root, &["config", "filter.example.clean", &script]);
        assert!(failure(repo.prepare(&inputs)).contains("filtros ou drivers"));
        git(root, &["config", "--unset", "filter.example.clean"]);
        git(root, &["config", "merge.example.driver", &script]);
        assert!(failure(repo.prepare(&inputs)).contains("filtros ou drivers"));
        git(root, &["config", "--unset", "merge.example.driver"]);
        assert!(repo.prepare(&inputs).is_ok());
        assert!(!marker.exists());
    }

    #[test]
    fn refuses_to_create_the_combination_inside_a_participating_worktree() {
        let repo = Repo::new();
        fs::write(repo.first.dir.join("shared"), "primeira\n").unwrap();
        let wrong_storage = repo.first.dir.join("novo/armazenamento");
        let refs = repo.refs();
        let error = failure(super::prepare(
            &repo.project,
            &wrong_storage,
            &repo.inputs(),
        ));
        assert!(error.contains("armazenamento"), "{error}");
        assert_eq!(repo.refs(), refs);
        assert!(!wrong_storage.exists());
    }
}
