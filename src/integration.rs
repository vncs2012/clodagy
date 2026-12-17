//! Review two local checkouts. Only move the destination to a previously reviewed tree.
//! A divergent merge is computed by Git before either working directory is touched.
use crate::{git, worktree::Worktree};
use std::{
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const LIMIT: usize = 768 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub source: String,
    pub target: String,
    pub from: String,
    pub to: String,
    pub commits: String,
    pub diff: String,
    pub files: Vec<String>,
    pub merge: bool,
    pub root: PathBuf,
    pub origin: PathBuf,
    tree: String,
}

fn command(dir: &Path) -> Command {
    let mut cmd = git::local_command(dir);
    cmd.env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_NAMESPACE")
        .env_remove("GIT_CONFIG_GLOBAL")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "-c",
            "merge.autoStash=false",
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
        ]);
    cmd
}

fn read(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut cmd = command(dir);
    cmd.args(args);
    let (status, bytes) = git::capture(cmd, LIMIT)?;
    if status.success() {
        Ok(bytes)
    } else {
        Err("O Git não pôde revisar esta operação local. Verifique as branches e a versão instalada.".into())
    }
}

fn text(dir: &Path, args: &[&str]) -> Result<String, String> {
    String::from_utf8(read(dir, args)?)
        .map(|s| s.trim_end_matches('\n').to_string())
        .map_err(|_| {
            "A revisão contém texto fora de UTF-8. Use o Git local para inspecionar os arquivos."
                .into()
        })
}

fn root(dir: &Path) -> Result<PathBuf, String> {
    let path = read(dir, &["rev-parse", "--show-toplevel"])?;
    let root = PathBuf::from(OsStr::from_bytes(path.strip_suffix(b"\n").unwrap_or(&path)))
        .canonicalize()
        .map_err(|_| "A pasta Git está indisponível.")?;
    if !dir.canonicalize().is_ok_and(|p| p.starts_with(&root)) {
        return Err("A configuração do Git aponta para outra pasta.".into());
    }
    Ok(root)
}

fn oid(value: &str) -> Result<String, String> {
    if matches!(value.len(), 40 | 64) && value.bytes().all(|c| c.is_ascii_hexdigit()) {
        Ok(value.to_owned())
    } else {
        Err("O Git não retornou um identificador completo.".into())
    }
}

fn checked_head(dir: &Path, side: &str) -> Result<(String, String), String> {
    let branch = text(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .map_err(|_| format!("A {side} precisa estar em uma branch local."))?;
    let head = oid(&text(dir, &["rev-parse", "--verify", "HEAD^{commit}"])?)?;
    let mut cfg = command(dir);
    cfg.args([
        "config",
        "--name-only",
        "--get-regexp",
        r"^(merge\..*\.driver|filter\..*\.(process|clean|smudge))$",
    ]);
    let (code, keys) = git::capture(cfg, 64 * 1024)?;
    if code.code() != Some(1) || !keys.is_empty() {
        return Err("Há filtros ou drivers personalizados de Git. Use o terminal para integrar este repositório.".into());
    }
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
        let path = text(dir, &["rev-parse", "--git-path", name])?;
        if dir.join(path).try_exists().unwrap_or(true) {
            return Err(format!("Conclua a operação Git em andamento na {side}."));
        }
    }
    if !read(
        dir,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=normal",
            "--ignore-submodules=none",
        ],
    )?
    .is_empty()
    {
        return Err(format!(
            "A {side} tem alterações locais. Revise os arquivos e faça o commit desejado antes de integrar."
        ));
    }
    let entries = read(dir, &["ls-files", "-v", "-z"])?;
    if entries
        .split(|b| *b == 0)
        .any(|entry| !entry.is_empty() && entry[0] != b'H')
    {
        return Err(format!(
            "A {side} tem arquivos fora do índice normal. Faça a integração pelo terminal."
        ));
    }
    Ok((branch, head))
}

pub(crate) fn preview(project: &Path, source: &Worktree) -> Result<Plan, String> {
    let dir = root(project)?;
    let origin = root(&source.dir)?;
    let common = |cwd: &Path| -> Result<PathBuf, String> {
        let name = text(cwd, &["rev-parse", "--git-common-dir"])?;
        cwd.join(name)
            .canonicalize()
            .map_err(|_| "Não foi possível identificar o repositório.".into())
    };
    if dir == origin || common(&dir)? != common(&origin)? {
        return Err("Escolha uma worktree separada deste mesmo projeto.".into());
    }
    let (target, to) = checked_head(&dir, "pasta de destino")?;
    let (name, from) = checked_head(&origin, "worktree de origem")?;
    if name != source.branch || name == target {
        return Err("A worktree trocou de branch. Confira a tarefa antes de continuar.".into());
    }
    let base = text(&dir, &["merge-base", &to, &from])?;
    if base == from {
        return Err("Os commits desta worktree já estão integrados.".into());
    }
    let merge = base != to;
    let tree = if merge {
        let mut cmd = command(&dir);
        cmd.args(["merge-tree", "--write-tree", &to, &from]);
        let (code, bytes) = git::capture(cmd, LIMIT)?;
        if code.code() == Some(1) {
            let report = String::from_utf8_lossy(&bytes);
            let conflicts = report
                .lines()
                .filter(|s| s.starts_with("CONFLICT"))
                .take(10)
                .collect::<Vec<_>>()
                .join("\n");
            return Err(format!(
                "Conflito na simulação. Resolva os conflitos na worktree e revise novamente.\n{conflicts}"
            ));
        }
        if !code.success() {
            return Err("Este Git não conseguiu simular a mesclagem. Confira o suporte a merge-tree --write-tree.".into());
        }
        oid(String::from_utf8_lossy(&bytes).trim())?
    } else {
        oid(&text(&dir, &["rev-parse", &format!("{from}^{{tree}}")])?)?
    };
    let list = read(
        &dir,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--name-only",
            "-z",
            &to,
            &tree,
            "--",
        ],
    )?;
    let files = list
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|b| {
            String::from_utf8(b.to_vec())
                .map_err(|_| "Nome de arquivo inválido para a prévia.".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    // An ignored file is absent from status but must not be overwritten by a checkout.
    let added = read(
        &dir,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--name-only",
            "--diff-filter=A",
            "-z",
            &to,
            &tree,
            "--",
        ],
    )?;
    for path in added.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let mut dest = dir.clone();
        let relative = Path::new(OsStr::from_bytes(path));
        for component in relative.components() {
            if !matches!(component, std::path::Component::Normal(_)) {
                return Err("Caminho inválido.".into());
            }
            dest.push(component);
            match dest.symlink_metadata() {
                Ok(meta) if meta.is_dir() && dest != dir.join(relative) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                _ => {
                    return Err(format!(
                        "Um arquivo ou diretório local ocupa o destino de {}.",
                        relative.display()
                    ));
                }
            }
        }
    }
    let diff = text(
        &dir,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            &to,
            &tree,
            "--",
        ],
    )?;
    let commits = text(
        &dir,
        &[
            "log",
            "--no-show-signature",
            "--no-decorate",
            "--no-color",
            "--format=%h  %s",
            &format!("{to}..{from}"),
            "--",
        ],
    )?;
    Ok(Plan {
        source: name,
        target,
        from,
        to,
        root: dir,
        origin,
        tree,
        merge,
        files,
        diff,
        commits,
    })
}

pub(crate) fn apply(project: &Path, source: &Worktree, plan: &Plan) -> Result<String, String> {
    if &preview(project, source)? != plan {
        return Err("A prévia mudou. Confira novamente os commits antes de integrar.".into());
    }
    let revision = if plan.merge {
        let subject = format!("Integrar {} em {}", plan.source, plan.target);
        oid(&text(
            &plan.root,
            &[
                "commit-tree",
                &plan.tree,
                "-p",
                &plan.to,
                "-p",
                &plan.from,
                "-m",
                &subject,
            ],
        )
        .map_err(
            |_| "Não foi possível criar o commit local. Verifique a identidade configurada no Git.",
        )?)?
    } else {
        plan.from.clone()
    };
    if text(&plan.root, &["rev-parse", "HEAD"])? != plan.to
        || text(&plan.root, &["symbolic-ref", "--short", "HEAD"])? != plan.target
    {
        return Err("O destino mudou durante a preparação. Revise a operação novamente.".into());
    }
    // Do not kill Git mid-checkout on a read timeout. The dialog blocks shutdown while writing.
    let status = command(&plan.root)
        .args([
            "merge",
            "--ff-only",
            "--no-edit",
            "--no-autostash",
            "--no-overwrite-ignore",
            &revision,
        ])
        .stdout(Stdio::null())
        .status()
        .map_err(|e| format!("Falha ao executar o Git ({e})."))?;
    if !status.success() || text(&plan.root, &["rev-parse", "HEAD"])? != revision {
        return Err(
            "O Git não confirmou a integração. Inspecione a pasta de destino antes de repetir."
                .into(),
        );
    }
    Ok(format!(
        "{} integrada em {} no commit {}. A worktree foi mantida.",
        plan.source,
        plan.target,
        &revision[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn git(dir: &Path, args: &[&str]) -> String {
        let result = Command::new("git")
            .current_dir(dir)
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap().trim().to_string()
    }
    struct Repo {
        base: PathBuf,
        target: PathBuf,
        tree: Worktree,
    }
    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }
    fn fixture() -> Repo {
        let base = std::env::temp_dir().join(format!(
            "clodagy-merge-{}",
            crate::chat::memory::new_key().unwrap()
        ));
        fs::create_dir(&base).unwrap();
        let dir = base.join("project");
        fs::create_dir(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["config", "user.name", "Test"]);
        git(&dir, &["config", "user.email", "test@example.invalid"]);
        git(&dir, &["config", "commit.gpgSign", "false"]);
        fs::write(dir.join("file"), "base\n").unwrap();
        fs::write(dir.join(".gitignore"), "local\n").unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-qm", "base"]);
        let tree = Worktree::create(&dir, &base, "experimento").unwrap();
        commit(&tree.dir, "file", "source\n");
        Repo {
            base,
            target: dir,
            tree,
        }
    }
    fn commit(dir: &Path, name: &str, value: &str) {
        fs::write(dir.join(name), value).unwrap();
        git(dir, &["add", "-f", "--", name]);
        git(dir, &["commit", "-qm", "mudança"]);
    }
    #[test]
    fn only_the_reviewed_tip_advances_the_target_and_keeps_the_worktree() {
        let r = fixture();
        let plan = preview(&r.target, &r.tree).unwrap();
        assert!(!plan.merge);
        assert_eq!(plan.files, ["file"]);
        assert!(plan.diff.contains("+source"));
        assert_eq!(git(&r.target, &["rev-parse", "HEAD"]), plan.to);
        apply(&r.target, &r.tree, &plan).unwrap();
        assert_eq!(git(&r.target, &["rev-parse", "HEAD"]), plan.from);
        assert_eq!(
            git(&r.tree.dir, &["branch", "--show-current"]),
            r.tree.branch
        );
        assert!(preview(&r.target, &r.tree).is_err());
    }
    #[test]
    fn refuses_a_checkout_redirected_to_an_unrelated_folder() {
        let r = fixture();
        let elsewhere = r.base.join("other");
        fs::create_dir(&elsewhere).unwrap();
        git(
            &r.target,
            &["config", "core.worktree", elsewhere.to_str().unwrap()],
        );
        assert!(root(&r.target).is_err());
        assert!(preview(&r.target, &r.tree).is_err());
    }

    #[test]
    fn changed_source_and_uncommitted_target_block_writes() {
        let r = fixture();
        let plan = preview(&r.target, &r.tree).unwrap();
        fs::write(r.target.join("file"), "my edits").unwrap();
        assert!(apply(&r.target, &r.tree, &plan).is_err());
        assert_eq!(
            fs::read_to_string(r.target.join("file")).unwrap(),
            "my edits"
        );
        fs::write(r.target.join("file"), "base\n").unwrap();
        commit(&r.tree.dir, "new", "extra");
        assert!(apply(&r.target, &r.tree, &plan).is_err());
        assert_eq!(git(&r.target, &["rev-parse", "HEAD"]), plan.to);
    }
    #[test]
    fn ignored_file_collision_and_foreign_worktree_are_rejected() {
        let r = fixture();
        let other = fixture();
        assert!(preview(&r.target, &other.tree).is_err());
        fs::write(r.target.join("local"), "ignored").unwrap();
        commit(&r.tree.dir, "local", "incoming");
        assert!(preview(&r.target, &r.tree).unwrap_err().contains("ocupa"));
        assert_eq!(
            fs::read_to_string(r.target.join("local")).unwrap(),
            "ignored"
        );
    }
    #[test]
    fn conflicts_are_reported_without_touching_the_index_or_files() {
        let r = fixture();
        commit(&r.target, "file", "different\n");
        assert!(preview(&r.target, &r.tree).is_err());
        assert_eq!(git(&r.target, &["status", "--porcelain"]), "");
        assert_eq!(
            fs::read_to_string(r.target.join("file")).unwrap(),
            "different\n"
        );
    }
    #[test]
    fn divergent_branches_use_reviewed_tree_and_both_parents() {
        let r = fixture();
        commit(&r.target, "other", "independent");
        let plan = preview(&r.target, &r.tree).unwrap();
        assert!(plan.merge);
        apply(&r.target, &r.tree, &plan).unwrap();
        assert_eq!(git(&r.target, &["rev-parse", "HEAD^{tree}"]), plan.tree);
        assert_eq!(git(&r.target, &["rev-parse", "HEAD^1"]), plan.to);
        assert_eq!(git(&r.target, &["rev-parse", "HEAD^2"]), plan.from);
    }
}
