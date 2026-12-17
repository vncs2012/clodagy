use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub(super) const DESCRIPTION: &str = "O Claude Code pode carregar configurações, hooks e ferramentas desta pasta. A autorização vale até fechar o Clodagy.";
pub(super) const REQUIRED: &str = "Confirme a pasta para usar o Claude Code nesta conversa.";
pub(super) const CHANGED: &str =
    "A pasta ou o agente mudou. Confira a conversa antes de autorizar.";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Folder {
    path: PathBuf,
    device: u64,
    inode: u64,
}

impl Folder {
    pub(super) fn resolve(directory: &Path) -> io::Result<Self> {
        let path = directory.canonicalize()?;
        let meta = fs::metadata(&path)?;
        if !meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "A pasta de trabalho está indisponível.",
            ));
        }
        Ok(Self {
            path,
            device: meta.dev(),
            inode: meta.ino(),
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn display(&self) -> String {
        self.path
            .to_str()
            .filter(|path| path.chars().all(|c| c.escape_debug().count() == 1))
            .map_or_else(|| format!("{:?}", self.path), str::to_owned)
    }

    pub(super) fn confirmation(&self, task: u64, agent: &str) -> String {
        // Compare the exact directory identity even when its display path is lossy.
        format!(
            "{task}:{}:{}:{}:{}",
            self.device,
            self.inode,
            URL_SAFE_NO_PAD.encode(agent),
            URL_SAFE_NO_PAD.encode(self.path.as_os_str().as_encoded_bytes())
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn confirmation_tracks_the_resolved_directory_task_and_profile() {
        let root = std::env::temp_dir().join(format!(
            "clodagy-claude-trust-{}",
            crate::chat::memory::new_key().unwrap()
        ));
        let path = root.join("pasta");
        fs::create_dir_all(&path).unwrap();
        let alias = root.join("alias");
        symlink(&path, &alias).unwrap();
        let granted = Folder::resolve(&alias).unwrap();
        assert_eq!(granted, Folder::resolve(&path).unwrap());
        let confirmation = granted.confirmation(10, "claude");
        assert_ne!(confirmation, granted.confirmation(11, "claude"));
        assert_ne!(confirmation, granted.confirmation(10, "claude-perfil"));

        fs::rename(&path, root.join("anterior")).unwrap();
        fs::create_dir(&path).unwrap();
        let replacement = Folder::resolve(&alias).unwrap();
        assert_eq!(replacement.display(), granted.display());
        assert_ne!(replacement, granted);
        assert_ne!(confirmation, replacement.confirmation(10, "claude"));
        fs::remove_dir_all(root).unwrap();
    }
}
