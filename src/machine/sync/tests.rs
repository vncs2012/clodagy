use super::*;
use std::fs;

struct Repo {
    base: PathBuf,
    root: PathBuf,
    machine: Machine,
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn git_ok(root: &Path, args: &[&str]) -> Vec<u8> {
    let result = git::local_command(root)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.test",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(result.status.success(), "{args:?}");
    result.stdout
}

fn repo() -> Repo {
    let base = std::env::temp_dir().join(format!(
        "clodagy-sync-{}",
        crate::chat::memory::new_key().unwrap()
    ));
    let root = base.join("pasta de 'teste'");
    fs::create_dir_all(&root).unwrap();
    git_ok(&root, &["init", "-q"]);
    fs::write(root.join("tracked"), b"start\n").unwrap();
    fs::write(root.join(".gitignore"), b"*.secret\n").unwrap();
    git_ok(&root, &["add", "."]);
    git_ok(&root, &["commit", "-qm", "base"]);
    let machine = Machine {
        host: "example".into(),
        directory: root.to_str().unwrap().into(),
        ..Default::default()
    };
    Repo {
        base,
        root,
        machine,
    }
}

// Run the exact POSIX commands against the private fixture. No SSH daemon, user
// profile, network or provider is involved.
fn script(repo: &Repo, script: &str, data: &[u8]) -> Result<Vec<u8>, String> {
    let mut shell = Command::new("/bin/sh");
    shell
        .current_dir(&repo.base)
        .env("HOME", &repo.base)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", script]);
    run(shell, data, "falha na cópia")
}

#[test]
fn round_trip_isolates_changes_and_keeps_local_index_and_untracked_files() {
    let r = repo();
    let path = &r.root;
    fs::write(path.join("tracked"), b"local\n").unwrap();
    fs::write(path.join("new"), b"new\n").unwrap();
    fs::write(path.join("local.secret"), b"ignored\n").unwrap();
    fs::write(path.join("private"), b"untracked\n").unwrap();
    git_ok(path, &["add", "--", "new"]);
    let index = git_ok(path, &["write-tree"]);
    let preview = Snapshot::read(path).unwrap();
    let session = preview.session().unwrap();
    let request = session.upload(&r.machine, true).unwrap();
    assert_eq!(
        script(&r, &request, &preview.changes.patch).unwrap(),
        b"clodagy-ready"
    );
    let copy = PathBuf::from(session.directory(&r.machine).unwrap());
    assert_eq!(fs::read(copy.join("tracked")).unwrap(), b"local\n");
    assert!(
        copy.join("new").exists()
            && !copy.join("private").exists()
            && !copy.join("local.secret").exists()
    );
    let fetch = session.download(&r.machine).unwrap();
    assert!(script(&r, &fetch, &[]).unwrap().is_empty());
    fs::write(copy.join("tracked"), b"agent\n").unwrap();
    fs::remove_file(copy.join("new")).unwrap();
    fs::write(copy.join("result"), [0, 1, 0, 25, 255]).unwrap();
    git_ok(&copy, &["add", "--", "result"]);
    assert!(script(&r, &request, &preview.changes.patch).is_err());
    let changes = Changes::new(path, script(&r, &fetch, &[]).unwrap()).unwrap();
    assert!(changes.summary.iter().any(|s| s.contains("Binário")));
    fs::write(copy.join("tracked"), "unreviewed\n").unwrap();
    session.apply(path, &changes).unwrap();
    assert_eq!(fs::read(path.join("tracked")).unwrap(), b"agent\n");
    assert_eq!(fs::read(path.join("result")).unwrap(), [0, 1, 0, 25, 255]);
    assert!(!path.join("new").exists());
    assert_eq!(fs::read(path.join("private")).unwrap(), b"untracked\n");
    assert_eq!(git_ok(path, &["write-tree"]), index);
    assert!(session.apply(path, &changes).is_err());
}

#[test]
fn clean_checkout_has_a_fixed_base_even_after_an_agent_commit() {
    let r = repo();
    let initial = Snapshot::read(&r.root).unwrap();
    assert!(initial.changes.patch.is_empty());
    let s = initial.session().unwrap();
    script(&r, &s.upload(&r.machine, false).unwrap(), &[]).unwrap();
    let copy = PathBuf::from(s.directory(&r.machine).unwrap());
    fs::write(copy.join("tracked"), "commit\n").unwrap();
    git_ok(&copy, &["commit", "-qam", "remote"]);
    let patch = script(&r, &s.download(&r.machine).unwrap(), &[]).unwrap();
    assert!(String::from_utf8_lossy(&patch).contains("+commit"));
    assert_eq!(fs::read(r.root.join("tracked")).unwrap(), b"start\n");
}

#[test]
fn changing_local_state_after_review_prevents_upload_and_application() {
    let r = repo();
    let session = Snapshot::read(&r.root).unwrap().session().unwrap();
    fs::write(r.root.join("tracked"), b"other work\n").unwrap();
    let changes = Snapshot::read(&r.root).unwrap().changes;
    assert_eq!(session.verified(&r.root).unwrap_err(), CHANGED);
    assert_eq!(session.apply(&r.root, &changes).unwrap_err(), CHANGED);
    assert_eq!(fs::read(r.root.join("tracked")).unwrap(), b"other work\n");
    git_ok(&r.root, &["commit", "-qam", "other"]);
    assert_eq!(session.verified(&r.root).unwrap_err(), CHANGED);
}

#[test]
fn refuses_subdirectories_and_invalid_saved_identifiers() {
    let r = repo();
    let dir = r.root.join("nested");
    fs::create_dir(&dir).unwrap();
    assert!(Snapshot::read(&dir).is_err());
    assert!(Snapshot::read(&r.base).is_err());
    let mut session = Snapshot::read(&r.root).unwrap().session().unwrap();
    session.id = "../another".into();
    assert!(session.directory(&r.machine).is_err());
    assert!(session.upload(&r.machine, false).is_err());
    assert!(session.download(&r.machine).is_err());
}

#[test]
fn a_new_local_file_prevents_even_the_nonconflicting_part_of_a_patch() {
    let r = repo();
    let s = Snapshot::read(&r.root).unwrap().session().unwrap();
    script(&r, &s.upload(&r.machine, false).unwrap(), &[]).unwrap();
    let copy = PathBuf::from(s.directory(&r.machine).unwrap());
    fs::write(copy.join("tracked"), b"remote\n").unwrap();
    fs::write(copy.join("new"), b"remote\n").unwrap();
    git_ok(&copy, &["add", "new"]);
    let patch = script(&r, &s.download(&r.machine).unwrap(), &[]).unwrap();
    fs::write(r.root.join("new"), b"local\n").unwrap();
    assert!(
        s.apply(&r.root, &Changes::new(&r.root, patch).unwrap())
            .is_err()
    );
    assert_eq!(fs::read(r.root.join("tracked")).unwrap(), b"start\n");
    assert_eq!(fs::read(r.root.join("new")).unwrap(), b"local\n");
}

#[test]
fn oversized_diffs_are_rejected_before_transfer() {
    let r = repo();
    fs::write(r.root.join("tracked"), vec![b'x'; LIMIT + 1]).unwrap();
    assert!(Snapshot::read(&r.root).err().unwrap().contains("4 MiB"));
}
