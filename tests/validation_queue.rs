use std::{
    env, fs,
    io::{Read, Write},
    os::{
        linux::net::SocketAddrExt,
        unix::{
            fs::PermissionsExt,
            net::{SocketAddr, UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap();
        let root = env::temp_dir().join(format!(
            "clodagy-validation-test-{}-{}",
            std::process::id(),
            stamp.as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("config")).unwrap();
        Self(root)
    }

    fn lock(&self) -> PathBuf {
        self.0.join("config/claude-validation.lock")
    }

    fn set_capacity(&self, count: usize) {
        let temp = self.0.join("config/new-capacity");
        fs::write(&temp, format!("{count}\n")).unwrap();
        fs::rename(temp, self.0.join("config/claude-validation.capacity")).unwrap();
    }

    fn tool(&self, name: &str, body: &str) {
        let path = self.0.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn session(&self, project: &str, script: &str) -> Session {
        self.monitored(project, script, "")
    }

    fn monitored(&self, project: &str, script: &str, observer: &str) -> Session {
        let dir = self.0.join(project);
        fs::create_dir(&dir).unwrap();
        Session(
            Command::new(env!("CARGO_BIN_EXE_clodagy"))
                .args(["--clodagy-protocol", "/bin/sh", "-c", script])
                .current_dir(&dir)
                .env(
                    "PATH",
                    env::join_paths([self.0.as_path(), Path::new("/usr/bin"), Path::new("/bin")])
                        .unwrap(),
                )
                .env("CLODAGY_VALIDATION_OBSERVER", observer)
                .env("CLODAGY_VALIDATION_LOCK", self.lock())
                .env("CLODAGY_CONFIG_DIR", self.0.join("config"))
                .env("FIXTURE", &self.0)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }

    fn wait_for(&self, name: &str, expected: &str) {
        let start = Instant::now();
        loop {
            let current = fs::read_to_string(self.0.join(name));
            if current.as_ref().is_ok_and(|text| text.contains(expected)) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "{name}: {current:?}, esperado: {expected:?}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Session(Child);

impl Drop for Session {
    fn drop(&mut self) {
        self.0.stdin.take();
        let _ = self.0.wait();
    }
}

#[test]
fn claude_sessions_share_validation_slot_and_release_it_on_close() {
    let f = Fixture::new();
    f.tool(
        "npm",
        r#"
case "$*" in
    'ci hold')
        npx --yes jest nested
        touch "$FIXTURE/held"
        while :; do sleep 1; done ;;
    'ci first')
        mkdir "$FIXTURE/active" || exit 45
        printf 'start-first\n' >> "$FIXTURE/order"
        sleep .15
        printf 'end-first\n' >> "$FIXTURE/order"
        rmdir "$FIXTURE/active"
        exit 27 ;;
    'exec -- firebase-tools mcp') touch "$FIXTURE/light" ;;
    *) exit 46 ;;
esac
"#,
    );
    f.tool(
        "npx",
        r#"
case "$*" in
    '--yes jest nested') touch "$FIXTURE/nested" ;;
    '--yes jest second')
        mkdir "$FIXTURE/active" || exit 47
        printf 'start-second\n' >> "$FIXTURE/order"
        sleep .15
        printf 'end-second\n' >> "$FIXTURE/order"
        rmdir "$FIXTURE/active" ;;
    *) exit 48 ;;
esac
"#,
    );
    let holder = f.session("project-a", "npm ci hold");
    f.wait_for("held", "");
    assert!(f.0.join("nested").exists());

    let _waiting = f.session(
        "project-b",
        r#"
npm ci first 2> "$FIXTURE/npm.log" & first=$!
npx --yes jest second 2> "$FIXTURE/npx.log" & second=$!
npm exec -- firebase-tools mcp
wait "$first"; first_status=$?
wait "$second"; second_status=$?
echo "$first_status $second_status" > "$FIXTURE/status"
"#,
    );
    f.wait_for("npm.log", "aguardando outra validação");
    f.wait_for("npx.log", "aguardando outra validação");
    f.wait_for("light", "");
    assert!(!f.0.join("order").exists());
    drop(holder);

    f.wait_for("status", "27 0");
    let order = fs::read_to_string(f.0.join("order")).unwrap();
    assert!(matches!(
        order.as_str(),
        "start-first\nend-first\nstart-second\nend-second\n"
            | "start-second\nend-second\nstart-first\nend-first\n"
    ));
}

#[test]
fn resizing_the_queue_counts_active_slots_and_promotes_waiters() {
    let f = Fixture::new();
    f.set_capacity(2);
    f.tool(
        "npm",
        r#"
id=$2
if [ "$id" = second ]; then npx jest nested; fi
touch "$FIXTURE/started-$id"
while [ ! -f "$FIXTURE/release-$id" ]; do sleep .02; done
touch "$FIXTURE/ended-$id"
"#,
    );
    f.tool("npx", r#"touch "$FIXTURE/nested-second""#);
    let first = f.session("project-one", "npm test first");
    f.wait_for("started-first", "");
    let second = f.session("project-two", "npm test second");
    f.wait_for("started-second", "");
    assert!(f.0.join("nested-second").exists());

    let third = f.session("project-three", r#"npm test third 2> "$FIXTURE/third.log""#);
    f.wait_for("third.log", "aguardando outra validação");
    assert!(!f.0.join("started-third").exists());

    f.set_capacity(1);
    fs::write(f.0.join("release-first"), []).unwrap();
    f.wait_for("ended-first", "");
    drop(first);
    // Give the waiter multiple admission attempts with only slot 2 occupied.
    thread::sleep(Duration::from_millis(450));
    assert!(!f.0.join("started-third").exists());
    assert!(!f.0.join("ended-second").exists());

    f.set_capacity(2);
    f.wait_for("started-third", "");
    let fourth = f.session(
        "project-four",
        r#"npm test fourth 2> "$FIXTURE/fourth.log""#,
    );
    f.wait_for("fourth.log", "aguardando outra validação");
    assert!(!f.0.join("started-fourth").exists());

    fs::write(f.0.join("release-third"), []).unwrap();
    f.wait_for("started-fourth", "");
    assert!(!f.0.join("ended-second").exists());
    fs::write(f.0.join("release-second"), []).unwrap();
    fs::write(f.0.join("release-fourth"), []).unwrap();
    f.wait_for("ended-second", "");
    f.wait_for("ended-fourth", "");
    drop((second, third, fourth));
}

fn receive(listener: &UnixListener, waiting: bool) -> UnixStream {
    let start = Instant::now();
    listener.set_nonblocking(true).unwrap();
    let mut stream = loop {
        if let Ok((stream, _)) = listener.accept() {
            break stream;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "registro da fila ausente"
        );
        thread::sleep(Duration::from_millis(5));
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut metadata = [0; 2];
    stream.read_exact(&mut metadata).unwrap();
    // Only the allowlisted npm code and the wait flag, never the arguments.
    assert_eq!(metadata, [0, u8::from(waiting)]);
    stream.write_all(b"+").unwrap();
    stream
}

#[test]
fn cancelling_one_wait_does_not_kill_claude_or_release_the_holder() {
    let f = Fixture::new();
    f.tool(
        "npm",
        r#"
case "$*" in
    'ci hold') touch "$FIXTURE/held"; while :; do sleep 1; done ;;
    'test secret') touch "$FIXTURE/should-not-run" ;;
    'test next') touch "$FIXTURE/next" ;;
    *) exit 46 ;;
esac
"#,
    );
    let name = format!("{}-cancel", std::process::id());
    let listener =
        UnixListener::bind_addr(&SocketAddr::from_abstract_name(name.as_bytes()).unwrap()).unwrap();
    let holder = f.monitored("holder", "npm ci hold", &name);
    let mut running = receive(&listener, false);
    f.wait_for("held", "");
    let mut extra = Vec::new();
    running.read_to_end(&mut extra).unwrap();
    assert!(extra.is_empty());

    let _client = f.monitored(
        "waiting",
        r#"
npm test secret
echo "$?" > "$FIXTURE/cancelled"
npm test next
echo "$?" > "$FIXTURE/finished"
"#,
        &name,
    );
    let mut waiting = receive(&listener, true);
    waiting.write_all(b"-").unwrap();
    f.wait_for("cancelled", "126");
    waiting.read_to_end(&mut extra).unwrap();
    assert!(extra.is_empty());
    let mut next = receive(&listener, true);
    assert!(!f.0.join("should-not-run").exists());
    assert!(!f.0.join("next").exists());
    drop(holder);
    next.read_to_end(&mut extra).unwrap();
    assert_eq!(extra, b"R");
    f.wait_for("finished", "0");
    assert!(f.0.join("next").exists());
}

#[test]
fn a_waiter_reconnects_for_cancellation_when_its_observer_exits() {
    let f = Fixture::new();
    f.tool(
        "npm",
        r#"
case "$*" in
    'ci hold') touch "$FIXTURE/held"; while :; do sleep 1; done ;;
    'test queued') touch "$FIXTURE/ran" ;;
    *) exit 46 ;;
esac
"#,
    );
    let publish_observer = |suffix| {
        let name = format!("{}-reattach-{suffix}", std::process::id());
        let address = SocketAddr::from_abstract_name(name.as_bytes()).unwrap();
        let listener = UnixListener::bind_addr(&address).unwrap();
        let temp = f.0.join("new-observer");
        fs::write(&temp, name).unwrap();
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o600)).unwrap();
        fs::rename(temp, f.0.join("observer")).unwrap();
        listener
    };
    let _holder = f.session("holder", "npm ci hold");
    f.wait_for("held", "");
    let original = publish_observer("initial");
    let _waiter = f.session(
        "reattached",
        r#"
CLODAGY_VALIDATION_ROUTE="$FIXTURE/observer" npm test queued
echo "$?" > "$FIXTURE/cancelled"
"#,
    );
    let old_channel = receive(&original, true);
    let replacement = publish_observer("replacement");
    drop((old_channel, original));
    let mut new_channel = receive(&replacement, true);

    new_channel.write_all(b"-").unwrap();
    f.set_capacity(2);
    f.wait_for("cancelled", "126");
    assert!(!f.0.join("ran").exists());
}

#[test]
fn validation_recipe_uses_claude_slot_and_preserves_shell_exit_status() {
    let f = Fixture::new();
    f.tool("npm", r#"touch "$FIXTURE/held"; while :; do sleep 1; done"#);
    let holder = f.session("claude", "npm ci");
    f.wait_for("held", "");
    let mut recipe = Command::new(env!("CARGO_BIN_EXE_clodagy"))
        .args([
            "--clodagy-run-validation",
            "validation-recipe",
            "-c",
            "touch ran; exit 29",
        ])
        .current_dir(&f.0)
        .env("CLODAGY_VALIDATION_LOCK", f.lock())
        .env_remove("CLODAGY_VALIDATION_OBSERVER")
        .stderr(fs::File::create(f.0.join("wait.log")).unwrap())
        .spawn()
        .unwrap();
    f.wait_for("wait.log", "aguardando outra validação");
    assert!(!f.0.join("ran").exists());
    drop(holder);
    assert_eq!(recipe.wait().unwrap().code(), Some(29));
    assert!(f.0.join("ran").exists());
}
