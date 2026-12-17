//! Private ai-memory MCP store per chat. The CLI sees only the selected checkpoint.
use super::{History, Message};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    ops::RangeInclusive,
    os::{
        fd::OwnedFd,
        unix::{
            fs::{DirBuilderExt, PermissionsExt},
            net::UnixStream,
        },
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::Duration,
};

const PAGE: &str = "notes/conversa.md";
const HEADING: &str = "# Memória da tarefa\n\n";
#[derive(Serialize, Deserialize)]
pub struct Checkpoint {
    key: String,
    through: usize,
    opening: String,
    recent: String,
}

impl Checkpoint {
    fn capture(key: String, h: &History) -> Self {
        Self {
            key,
            through: h.count(),
            opening: h.opening.clone(),
            recent: h.context(),
        }
    }
    fn context(&self) -> String {
        if self.opening.is_empty() || self.recent.contains(&self.opening) {
            self.recent.clone()
        } else {
            format!(
                "Início da tarefa:\n{}\n\nMensagens recentes:\n{}",
                self.opening, self.recent
            )
        }
    }
}

#[cfg(test)]
pub fn preview(h: &History) -> String {
    if let Some(key) = h.memory_id() {
        Checkpoint::capture(key.to_owned(), h).context()
    } else {
        h.context()
    }
}
pub fn opening(messages: &[Message]) -> String {
    messages
        .iter()
        .take(4)
        .map(|m| {
            let mut text: String = m.text.chars().take(768).collect();
            if text.len() < m.text.len() {
                text.push('…');
            }
            serde_json::to_string(&super::SharedMessage {
                author: &m.author.chars().take(120).collect::<String>(),
                text: &text,
                attachments: &m.attachments,
            })
            .unwrap()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn new_key() -> io::Result<String> {
    let mut bytes = [0; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
fn valid(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit())
}
fn executable() -> Option<PathBuf> {
    let valid = |p: &Path| {
        p.is_absolute()
            && p.is_file()
            && p.metadata()
                .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    };
    if let Some(p) = env::var_os("CLODAGY_AI_MEMORY") {
        let p = PathBuf::from(p);
        return valid(&p).then_some(p);
    }
    env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".local/bin"))
        .into_iter()
        .chain(env::split_paths(&env::var_os("PATH").unwrap_or_default()))
        .map(|dir| dir.join("ai-memory"))
        .find(|p| valid(p))
        .or_else(|| {
            let exe = env::current_exe().ok()?;
            let directory = exe.parent()?;
            [
                directory.join("lib/clodagy/ai-memory"),
                directory.join("../lib/clodagy/ai-memory"),
            ]
            .into_iter()
            .find(|p| valid(p))
        })
}

type Reply = io::Result<String>;
type Notify = Box<dyn FnOnce(Reply) + Send>;
enum Job {
    Save(Checkpoint, Notify),
    Load(String, RangeInclusive<usize>, Notify),
}
pub struct Memory {
    pub binary: Option<PathBuf>,
    tx: Option<SyncSender<Job>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Memory {
    pub fn new(root: PathBuf) -> Self {
        let binary = executable();
        let exe = binary.clone();
        let (tx, rx) = mpsc::sync_channel(16);
        let worker = thread::spawn(move || {
            for job in rx {
                let (key, save, through, done) = match job {
                    Job::Save(doc, done) => (doc.key.clone(), Some(doc), 0..=0, done),
                    Job::Load(key, through, done) => (key, None, through, done),
                };
                let res = exe
                    .as_ref()
                    .ok_or_else(|| io::Error::other("ai-memory indisponível."))
                    .and_then(|exe| exchange(exe, &root, &key, save.as_ref(), through));
                done(res);
            }
        });
        Self {
            binary,
            tx: Some(tx),
            worker: Some(worker),
        }
    }
    fn queue(&self, job: Job) -> io::Result<()> {
        self.tx
            .as_ref()
            .unwrap()
            .try_send(job)
            .map_err(|_| io::Error::other("Fila da memória indisponível."))
    }
    pub fn save(&self, h: &History, notify: impl FnOnce(Reply) + Send + 'static) -> io::Result<()> {
        let key = h
            .memory_id()
            .map(str::to_owned)
            .ok_or_else(|| io::Error::other("Memória desativada."))?;
        self.queue(Job::Save(Checkpoint::capture(key, h), Box::new(notify)))
    }
    pub fn load(&self, key: String, through: usize) -> io::Result<Receiver<Reply>> {
        self.load_revision(key, through..=through, || {})
    }

    pub fn load_for_delegation(
        &self,
        h: &History,
        repaint: impl FnOnce() + Send + 'static,
    ) -> io::Result<Receiver<Reply>> {
        let key = h
            .memory_id()
            .ok_or_else(|| io::Error::other("Memória desativada."))?;
        self.load_revision(key.to_owned(), 0..=h.count(), repaint)
    }

    fn load_revision(
        &self,
        key: String,
        through: RangeInclusive<usize>,
        repaint: impl FnOnce() + Send + 'static,
    ) -> io::Result<Receiver<Reply>> {
        let (tx, rx) = mpsc::channel();
        self.queue(Job::Load(
            key,
            through,
            Box::new(move |r| {
                let _ = tx.send(r);
                repaint();
            }),
        ))?;
        Ok(rx)
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
fn exchange(
    exe: &Path,
    root: &Path,
    key: &str,
    save: Option<&Checkpoint>,
    through: RangeInclusive<usize>,
) -> Reply {
    if !valid(key) {
        return Err(io::Error::other("Identificador de memória inválido."));
    }
    let dir = root.join(key);
    if save.is_none() && !dir.is_dir() {
        return Err(io::Error::other(
            "Ainda não há uma gravação para esta tarefa.",
        ));
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let (socket, cli) = UnixStream::pair()?;
    let timeout = Some(Duration::from_secs(5));
    socket.set_read_timeout(timeout)?;
    socket.set_write_timeout(timeout)?;
    let scratch = crate::process::Scratch::new(root)?;
    let mut command = Command::new(exe);
    command
        .args(["--data-dir"])
        .arg(&dir)
        .args([
            "serve",
            "--transport",
            "stdio",
            "--no-watcher",
            "--workspace",
            "clodagy",
            "--project",
            "tarefa",
        ])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .env("AI_MEMORY_EMBEDDING_PROVIDER", "none")
        .env("RUST_LOG", "error")
        .stdin(Stdio::from(OwnedFd::from(cli.try_clone()?)))
        .stdout(Stdio::from(OwnedFd::from(cli)))
        .stderr(Stdio::null());
    scratch.configure(&mut command);
    let mut child = command.spawn()?;
    let mut reader = BufReader::new(socket);
    let result = (|| {
        rpc(
            &mut reader,
            1,
            "initialize",
            json!({"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"clodagy","version":env!("CARGO_PKG_VERSION")}}),
        )?;
        writeln!(
            reader.get_mut(),
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )?;
        let mut args = json!({"workspace":"clodagy","project":"tarefa","path":PAGE});
        let name = if let Some(doc) = save {
            // Keep the JSON on one line for exact round-trips through Markdown.
            args["body"] = json!(format!("{HEADING}{}", serde_json::to_string(doc)?));
            args["tier"] = json!("episodic");
            "memory_write_page"
        } else {
            args["max_chars"] = json!(64000);
            "memory_read_page"
        };
        let v = rpc(
            &mut reader,
            2,
            "tools/call",
            json!({"name":name,"arguments":args}),
        )?;
        if v["isError"] == true {
            return Err(io::Error::other("O ai-memory recusou a operação."));
        }
        let payload: Value = serde_json::from_str(v["content"][0]["text"].as_str().unwrap_or(""))?;
        if payload["path"] != PAGE {
            return Err(io::Error::other("Página de memória inesperada."));
        }
        if save.is_some() {
            return Ok("Memória salva".into());
        }
        let doc: Checkpoint = serde_json::from_str(
            payload["body"]
                .as_str()
                .and_then(|s| s.strip_prefix(HEADING))
                .unwrap_or(""),
        )?;
        if doc.key != key || !through.contains(&doc.through) {
            return Err(io::Error::other(
                "A gravação não corresponde à última revisão da tarefa.",
            ));
        }
        Ok(doc.context())
    })();
    drop(reader);
    // Allow the server to flush and release the SQLite lock, including on errors.
    for _ in 0..20 {
        if child.try_wait().ok().flatten().is_some() {
            return result;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
    result
}
fn rpc(r: &mut BufReader<UnixStream>, id: u32, method: &str, params: Value) -> io::Result<Value> {
    writeln!(
        r.get_mut(),
        "{}",
        json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
    )?;
    for _ in 0..16 {
        let mut line = Vec::new();
        r.by_ref().take(1024 * 1024).read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            return Err(io::Error::other("Resposta MCP incompleta."));
        }
        let v: Value = serde_json::from_slice(&line)?;
        if v["id"] == id {
            return v
                .get("result")
                .cloned()
                .ok_or_else(|| io::Error::other("Falha no protocolo MCP do ai-memory."));
        }
    }
    Err(io::Error::other("Sem resposta do ai-memory."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_task_ids_and_keeps_opening_after_local_history_rotates() {
        assert!(!valid("../tarefa"));
        let mut h = History {
            memory_key: Some(new_key().unwrap()),
            ..Default::default()
        };
        h.append("Você".into(), "decisão inicial".into());
        for n in 0..180 {
            h.append("CLI".into(), format!("andamento {n}"));
        }
        assert!(!h.context().contains("decisão inicial"));
        let context = preview(&h);
        assert!(context.contains("decisão inicial") && context.contains("andamento 179"));
        assert!(!context.contains("andamento 30"));
    }
    #[test]
    #[ignore = "Requer o executável local ai-memory"]
    fn real_ai_memory_isolates_revisions_and_recovers_after_restart() {
        let root = std::env::temp_dir().join(format!("clodagy-test-{}", new_key().unwrap()));
        let exe = executable().expect("ai-memory");
        let mut states = Vec::new();
        for mark in ["A-7193", "B-8214"] {
            let key = new_key().unwrap();
            let mut h = History {
                memory_key: Some(key.clone()),
                ..Default::default()
            };
            h.append("CLI".into(), mark.into());
            for n in 0..30 {
                h.append("Você".into(), n.to_string());
            }
            let doc = Checkpoint::capture(key.clone(), &h);
            exchange(&exe, &root, &key, Some(&doc), 0..=0).unwrap();
            states.push((key, h.count()));
        }
        for (i, (key, count)) in states.iter().enumerate() {
            let read = exchange(&exe, &root, key, None, *count..=*count).unwrap();
            assert_eq!(read.contains("A-7193"), i == 0);
            assert_eq!(read.contains("B-8214"), i == 1);
            assert!(exchange(&exe, &root, key, None, count + 1..=count + 1).is_err());
            assert_eq!(
                exchange(&exe, &root, key, None, 0..=count + 1).unwrap(),
                read
            );
            assert!(exchange(&exe, &root, key, None, 0..=count - 1).is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
