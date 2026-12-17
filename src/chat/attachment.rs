use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    fs::{self, File},
    io::{self, Read},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

pub const LIMIT: usize = 10;
pub const MAX_BYTES: u64 = 25 * 1024 * 1024;
pub const MAX_IMAGE_PIXELS: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub path: PathBuf,
}

pub struct DraftFile {
    pub source: Option<PathBuf>,
    attachment: Option<Attachment>,
}

impl DraftFile {
    pub fn copy(storage: &Path, task: u64, source: PathBuf) -> io::Result<Self> {
        let path = source.canonicalize()?;
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(io::Error::other("Escolha um arquivo comum."));
        }
        let too_large = || io::Error::other("O arquivo excede 25 MiB.");
        if metadata.len() > MAX_BYTES {
            return Err(too_large());
        }
        let name = source
            .file_name()
            .ok_or_else(|| io::Error::other("Nome de arquivo inválido."))?
            .to_string_lossy()
            .into_owned();
        let pending = Self::create(storage, task, Some(source), name)?;
        let mut output = pending.open()?;
        if io::copy(&mut file.take(MAX_BYTES + 1), &mut output)? > MAX_BYTES {
            return Err(too_large());
        }
        Ok(pending)
    }

    pub fn png(storage: &Path, task: u64, number: usize, png: &[u8]) -> io::Result<Self> {
        use std::io::Write;
        if png.len() as u64 > MAX_BYTES {
            return Err(io::Error::other("O print excede 25 MiB."));
        }
        let pending = Self::create(storage, task, None, format!("print-{number}.png"))?;
        pending.open()?.write_all(png)?;
        Ok(pending)
    }

    fn create(
        storage: &Path,
        task: u64,
        source: Option<PathBuf>,
        name: String,
    ) -> io::Result<Self> {
        let parent = storage.join("anexos").join(task.to_string());
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&parent)?;
        let directory = parent.canonicalize()?.join(super::memory::new_key()?);
        if directory.to_str().is_none() {
            return Err(io::Error::other(
                "O caminho da pasta de anexos precisa ser texto válido.",
            ));
        }
        fs::DirBuilder::new().mode(0o700).create(&directory)?;
        Ok(Self {
            source,
            attachment: Some(Attachment {
                path: directory.join(&name),
                name,
            }),
        })
    }

    fn open(&self) -> io::Result<File> {
        File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&self.attachment().path)
    }

    pub fn attachment(&self) -> &Attachment {
        self.attachment.as_ref().unwrap()
    }

    pub fn keep(mut self) -> Attachment {
        self.attachment.take().unwrap()
    }
}

impl Drop for DraftFile {
    fn drop(&mut self) {
        if let Some(attachment) = &self.attachment {
            let _ = fs::remove_file(&attachment.path);
            if let Some(directory) = attachment.path.parent() {
                let _ = fs::remove_dir(directory);
            }
        }
    }
}

pub fn prompt<'a>(text: &'a str, files: &[DraftFile]) -> Cow<'a, str> {
    if files.is_empty() {
        return Cow::Borrowed(text);
    }
    let files: Vec<_> = files.iter().map(|file| file.attachment()).collect();
    let references = serde_json::to_string(&files).unwrap();
    let header =
        "Arquivos anexados pelo usuário. Abra os arquivos necessários nos caminhos locais abaixo.";
    if text.is_empty() {
        Cow::Owned(format!("{header}\n{references}"))
    } else {
        Cow::Owned(format!("{text}\n\n{header}\n{references}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sent_copy_survives_source_changes_but_a_removed_draft_is_discarded() {
        let root = std::env::temp_dir().join(format!(
            "clodagy-anexos-{}",
            crate::chat::memory::new_key().unwrap(),
        ));
        fs::create_dir(&root).unwrap();
        let source = root.join("Referência com espaços.pdf");
        fs::write(&source, b"arquivo original").unwrap();
        let removed = DraftFile::copy(&root, 17, source.clone()).unwrap();
        let removed_path = removed.attachment().path.clone();
        drop(removed);
        assert!(!removed_path.exists());
        assert!(source.exists());

        let file = DraftFile::copy(&root, 17, source.clone()).unwrap();
        let path = file.attachment().path.clone();
        fs::write(&source, b"atualizado fora do app").unwrap();
        let payload = prompt("Confira o documento.", std::slice::from_ref(&file));
        assert!(payload.contains(&path.display().to_string()));
        assert!(!payload.contains("arquivo original"));
        let mut history = crate::chat::History::default();
        history.append_user_with_files("Confira o documento.".into(), Some(100), vec![file.keep()]);
        let restored: crate::chat::History =
            serde_json::from_value(serde_json::to_value(history).unwrap()).unwrap();
        assert_eq!(restored.messages[0].attachments[0].path, path);
        assert_eq!(fs::read(&path).unwrap(), b"arquivo original");
        assert!(
            restored
                .recovery_context()
                .contains(&path.display().to_string())
        );
        fs::remove_dir_all(root).unwrap();
    }
}
