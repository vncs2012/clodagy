//! Compare raw worktree bytes with local index blobs, including files larger
//! than the checkpoint budget. Never run repository filters or lazy fetches.
use super::{MAX_CONTENTS, io_error};
use crate::{git, process};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    os::fd::AsRawFd,
    path::Path,
    process::{Child, ChildStdout, Stdio},
    time::{Duration, Instant},
};

pub(super) const TOO_LARGE: &str = "As alterações locais ultrapassam 64 MiB. Confira os arquivos alterados antes de criar o checkpoint.";
const INVALID: &str = "Não foi possível conferir o conteúdo do índice Git local.";

struct Reader {
    output: ChildStdout,
    query: process::Query,
    deadline: Instant,
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut fd = [process::poll_fd(self.output.as_raw_fd(), libc::POLLIN)];
        self.query
            .wait(&mut fd, self.deadline)
            .map_err(io::Error::other)?;
        self.output.read(buf)
    }
}

pub(super) struct Blobs {
    child: Child,
    input: BufReader<Reader>,
}

impl Drop for Blobs {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Blobs {
    pub(super) fn open(dir: &Path) -> Result<Self, String> {
        let query = process::Query::start().map_err(io_error)?;
        let mut child = git::local_command(dir)
            .env_remove("GIT_NAMESPACE")
            .args(["--no-replace-objects", "cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(io_error)?;
        let reader = Reader {
            output: child.stdout.take().unwrap(),
            query,
            deadline: Instant::now() + Duration::from_secs(120),
        };
        Ok(Self {
            child,
            input: BufReader::with_capacity(65536, reader),
        })
    }

    // Exactly one fixed-size request outstanding. A missing or non-blob
    // object stops the checkpoint before any reference to it can be saved.
    fn start(&mut self, oid: &str) -> Result<u64, String> {
        if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(INVALID.into());
        }
        writeln!(self.child.stdin.as_mut().unwrap(), "{oid}").map_err(io_error)?;
        let mut line = String::new();
        self.input
            .by_ref()
            .take(128)
            .read_line(&mut line)
            .map_err(io_error)?;
        line.strip_prefix(oid)
            .and_then(|s| s.strip_prefix(" blob "))
            .and_then(|s| s.strip_suffix('\n'))
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| INVALID.into())
    }

    fn finish(&mut self) -> Result<(), String> {
        let mut newline = [0];
        self.input.read_exact(&mut newline).map_err(io_error)?;
        if newline != [b'\n'] {
            return Err(INVALID.into());
        }
        Ok(())
    }

    pub(super) fn matches(
        &mut self,
        oid: &str,
        file: &mut File,
        size: u64,
    ) -> Result<bool, String> {
        let mut left = self.start(oid)?;
        let mut same = left == size;
        let mut local = [0; 65536];
        while left > 0 {
            let bytes = self.input.fill_buf().map_err(io_error)?;
            if bytes.is_empty() {
                return Err(INVALID.into());
            }
            let count = bytes.len().min(left as usize);
            if same {
                file.read_exact(&mut local[..count]).map_err(io_error)?;
                same = local[..count] == bytes[..count];
            }
            self.input.consume(count);
            left -= count as u64;
        }
        self.finish()?;
        Ok(same)
    }

    pub(super) fn read(&mut self, oid: &str, remaining: &mut usize) -> Result<Vec<u8>, String> {
        let size = self.start(oid)?;
        if size > (*remaining).min(MAX_CONTENTS) as u64 {
            return Err("Os arquivos a restaurar ultrapassam o limite de 64 MiB da prévia.".into());
        }
        let mut bytes = vec![0; size as usize];
        self.input.read_exact(&mut bytes).map_err(io_error)?;
        self.finish()?;
        *remaining -= bytes.len();
        Ok(bytes)
    }
}
