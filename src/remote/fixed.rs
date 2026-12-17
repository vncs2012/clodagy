use super::tailscale::valid_dns;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

const FILE: &str = "remote-link.json";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FixedLink {
    pub(super) authority: String,
    pub(super) port: u16,
    pub(super) key: String,
}

impl FixedLink {
    pub fn load(root: &Path) -> io::Result<Option<Self>> {
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(root.join(FILE))
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let meta = file.metadata()?;
        if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "O arquivo do link fixo precisa ser privado.",
            ));
        }
        let mut bytes = Vec::new();
        file.take(1025).read_to_end(&mut bytes)?;
        let saved = if bytes.len() <= 1024 {
            serde_json::from_slice::<Self>(&bytes).ok()
        } else {
            None
        };
        saved.filter(Self::valid).map(Some).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "O link fixo salvo é inválido.")
        })
    }

    pub fn save(&self, root: &Path) -> io::Result<()> {
        let path = root.join(FILE);
        let temporary = root.join(format!(
            ".remote-link-{}.tmp",
            crate::chat::memory::new_key()?
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        let result = (|| {
            serde_json::to_writer(&mut file, self)?;
            file.sync_all()?;
            fs::rename(&temporary, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }

    pub fn revoke(root: &Path) -> io::Result<()> {
        match fs::remove_file(root.join(FILE)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    fn valid(&self) -> bool {
        self.port >= 1024
            && self
                .authority
                .rsplit_once(':')
                .is_some_and(|(dns, port)| valid_dns(dns) && port == self.port.to_string())
            && self.key.len() == 32
            && self
                .key
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn saved_link_keeps_its_address_and_key_and_requires_private_storage() {
        let root = std::env::temp_dir().join(format!(
            "clodagy-fixed-link-{}",
            crate::chat::memory::new_key().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let link = FixedLink {
            authority: "desktop.example.ts.net:41981".into(),
            port: 41981,
            key: "123456789012345678901234567890ab".into(),
        };
        assert!(FixedLink::load(&root).unwrap().is_none());
        link.save(&root).unwrap();
        let path = root.join(FILE);
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o077, 0);
        let loaded = FixedLink::load(&root).unwrap().unwrap();
        assert_eq!(loaded.authority, link.authority);
        assert_eq!(loaded.port, link.port);
        assert_eq!(loaded.key, link.key);

        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(
            matches!(FixedLink::load(&root), Err(error) if error.kind() == io::ErrorKind::PermissionDenied)
        );

        let other = root.join("elsewhere.json");
        fs::rename(&path, &other).unwrap();
        symlink(&other, &path).unwrap();
        assert!(FixedLink::load(&root).is_err());
        FixedLink::revoke(&root).unwrap();
        assert!(other.exists());
        assert!(FixedLink::load(&root).unwrap().is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
