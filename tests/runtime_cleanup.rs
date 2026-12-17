use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wait_for(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "Tempo de espera da fixture excedido."
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn closing_the_session_reaps_detached_descendants_before_removing_its_scratch() {
    let path = std::env::temp_dir().join(format!("clodagy-cleanup-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let fixture = Fixture(path);
    let config = fixture.0.join("config");
    fs::create_dir(&config).unwrap();
    let saved = config.join("workspace.json");
    File::create(&saved).unwrap();
    let unrelated = fixture.0.join("outro-temporario");
    fs::create_dir(&unrelated).unwrap();

    let mut helper = Command::new(env!("CARGO_BIN_EXE_clodagy"))
        .args([
            "--clodagy-protocol",
            "/bin/sh",
            "-c",
            r#"
                set -eu
                touch "$TMPDIR/build"
                printf '%s\n' "$TMPDIR" > "$FIXTURE/scratch"
                setsid /bin/sh -c 'echo $$ > "$FIXTURE/descendant"; exec sleep 60' &
                wait
            "#,
        ])
        .env("CLODAGY_CONFIG_DIR", &config)
        .env("FIXTURE", &fixture.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let descendant_file = fixture.0.join("descendant");
    wait_for(|| fs::read_to_string(&descendant_file).is_ok_and(|value| !value.trim().is_empty()));
    let pid = fs::read_to_string(descendant_file).unwrap();
    let proc_dir = Path::new("/proc").join(pid.trim());
    let scratch = fs::read_to_string(fixture.0.join("scratch")).unwrap();
    let scratch = Path::new(scratch.trim());
    assert!(proc_dir.exists());
    assert!(scratch.starts_with(config.join("temporarios")));
    assert!(scratch.join("build").is_file());

    drop(helper.stdin.take());
    wait_for(|| {
        helper
            .try_wait()
            .unwrap()
            .is_some_and(|status| status.success())
    });
    assert!(!proc_dir.exists());
    assert!(!scratch.exists());
    assert!(unrelated.is_dir());
    assert!(saved.is_file());
}
