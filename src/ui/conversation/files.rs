use crate::chat::attachment::{DraftFile, LIMIT};
use crate::ui::{
    clipboard::{Clipboard, Pasted},
    file_drop::Files,
};
use eframe::egui;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

#[derive(Default)]
pub(super) struct Draft {
    pub files: Vec<DraftFile>,
    pub error: Option<String>,
    pending: Option<Receiver<Batch>>,
}

#[derive(Default)]
struct Batch {
    files: Vec<DraftFile>,
    text: Option<String>,
    error: Option<String>,
}

impl Draft {
    pub fn importing(&self) -> bool {
        self.pending.is_some()
    }

    pub fn can_add(&self) -> bool {
        !self.importing() && self.files.len() < LIMIT
    }

    pub fn add(&mut self, storage: PathBuf, task: u64, files: Files, ctx: &egui::Context) {
        if !self.can_add() {
            return;
        }
        let remaining = LIMIT - self.files.len();
        let previous: Vec<_> = self
            .files
            .iter()
            .filter_map(|file| file.source.clone())
            .collect();
        self.import(ctx, move || {
            let paths = match files.paths() {
                Ok(paths) => paths,
                Err(error) => {
                    return Batch {
                        error: Some(format!("Falha ao receber os arquivos ({error}).")),
                        ..Batch::default()
                    };
                }
            };
            let mut unique = Vec::new();
            for path in paths {
                if !previous.contains(&path) && !unique.contains(&path) {
                    unique.push(path);
                    if unique.len() > remaining {
                        break;
                    }
                }
            }
            let mut batch = Batch {
                error: (unique.len() > remaining)
                    .then(|| format!("Cada mensagem aceita até {LIMIT} arquivos.")),
                ..Batch::default()
            };
            for path in unique.into_iter().take(remaining) {
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                match DraftFile::copy(&storage, task, path) {
                    Ok(file) => batch.files.push(file),
                    Err(error) => {
                        batch
                            .error
                            .get_or_insert_with(|| format!("Falha ao anexar {name} ({error})."));
                    }
                }
            }
            batch
        });
    }

    pub(in crate::ui) fn paste(
        &mut self,
        storage: PathBuf,
        task: u64,
        clipboard: &mut Clipboard,
        allow_image: bool,
        ctx: &egui::Context,
    ) {
        if self.importing() {
            return;
        }
        let clipboard = match clipboard.request_paste(allow_image && self.can_add()) {
            Ok(Some(read)) => read,
            Ok(None) => return,
            Err(error) => {
                self.error = Some(format!("Falha ao colar ({error})."));
                return;
            }
        };
        let number = self.files.len() + 1;
        self.import(ctx, move || {
            let result = clipboard.read().and_then(|pasted| match pasted {
                Some(Pasted::Text(text)) => Ok(Batch {
                    text: Some(text),
                    ..Batch::default()
                }),
                Some(Pasted::Png(png)) => Ok(Batch {
                    files: vec![DraftFile::png(&storage, task, number, &png)?],
                    ..Batch::default()
                }),
                None => Ok(Batch::default()),
            });
            match result {
                Ok(batch) => batch,
                Err(error) => Batch {
                    error: Some(format!("Falha ao colar ({error}).")),
                    ..Batch::default()
                },
            }
        });
    }

    fn import(&mut self, ctx: &egui::Context, job: impl FnOnce() -> Batch + Send + 'static) {
        self.error = None;
        let (sender, receiver) = mpsc::channel();
        self.pending = Some(receiver);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = sender.send(job());
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self) -> Option<String> {
        let receiver = self.pending.as_ref()?;
        match receiver.try_recv() {
            Ok(mut batch) => {
                self.pending = None;
                self.files.append(&mut batch.files);
                self.error = batch.error;
                batch.text
            }
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                self.error = Some("A importação dos anexos foi interrompida.".into());
                None
            }
            Err(TryRecvError::Empty) => None,
        }
    }
}
