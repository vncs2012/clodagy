use super::{Panel, Patch, git, style};
use crate::{pull_request::Base, worktree::Worktree};
use eframe::egui::{self, RichText};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

const STALE: &str = "O arquivo ou a versão mudou. Volte ao diff atualizado e selecione a linha novamente. O comentário será mantido.";

#[derive(Clone)]
struct Anchor {
    root: PathBuf,
    branch: String,
    head: Option<String>,
    file: git::File,
    path: PathBuf,
    section: &'static str,
    fingerprint: u64,
    number: usize,
    removed: bool,
    excerpt: String,
}

impl Anchor {
    fn select(
        repo: &git::Inventory,
        file: &git::File,
        patch: &Patch,
        index: usize,
    ) -> Option<Self> {
        let line = patch.lines.get(index)?;
        let section = patch.sections.iter().rev().find(|s| s.start <= index)?;
        let removed = line.right.is_none();
        let path = if removed {
            section.previous.as_ref().unwrap_or(&file.path)
        } else {
            &file.path
        };
        Some(Self {
            root: repo.root.clone(),
            branch: repo.branch.clone(),
            head: repo.head.clone(),
            file: file.clone(),
            path: path.to_owned(),
            section: section.title,
            fingerprint: section.fingerprint,
            number: line.right.or(line.left)?,
            removed,
            excerpt: line.text.clone(),
        })
    }

    fn version(&self) -> String {
        let side = if self.removed { "antes" } else { "depois" };
        let head = self
            .head
            .as_deref()
            .and_then(|s| s.get(..12))
            .unwrap_or("sem commit");
        format!(
            "{} · {side} · {head} · diff {:016x}",
            self.section, self.fingerprint
        )
    }

    fn note(&self, body: &str) -> String {
        format!(
            "Revisão de {:?}, linha {} ({})\n{}",
            self.path,
            self.number,
            self.version(),
            body.trim()
        )
    }

    fn verify(&self, tree: Option<&Worktree>, base: Option<&Base>) -> Result<(), String> {
        // Re-read even when the normal three-second poll still has a matching patch.
        let repo = git::inventory(&self.root, tree, base)?;
        if self.root != repo.root
            || self.branch != repo.branch
            || self.head != repo.head
            || !repo.files.contains(&self.file)
        {
            return Err(STALE.into());
        }
        let sections = git::patch(
            &repo.root,
            &self.file,
            repo.comparison.as_ref().ok().and_then(Option::as_ref),
        )?;
        if !sections
            .iter()
            .any(|s| s.title == self.section && s.fingerprint == self.fingerprint)
        {
            return Err(STALE.into());
        }
        Ok(())
    }
}

#[derive(Default)]
pub(in crate::ui::conversation) struct Editor {
    anchor: Option<Anchor>,
    text: String,
    focus: bool,
    checking: Option<Receiver<Result<(), String>>>,
    last_pass: u64,
    error: Option<String>,
}

impl Editor {
    pub(super) fn select(
        &mut self,
        repo: &git::Inventory,
        file: &git::File,
        patch: &Patch,
        index: usize,
    ) {
        if let Some(anchor) = Anchor::select(repo, file, patch, index) {
            self.anchor = Some(anchor);
            self.focus = true;
            self.error = None;
            self.checking = None;
        }
    }

    pub fn finish(&mut self, result: Result<(), &'static str>) {
        match result {
            Ok(()) => *self = Self::default(),
            Err(message) => self.error = Some(message.to_owned()),
        }
    }

    pub fn show(
        &mut self,
        ui: &egui::Ui,
        panel: &Panel<'_>,
        base: Option<Base>,
        concurrent: bool,
    ) -> Option<String> {
        let anchor = self.anchor.as_ref()?;
        let pass = ui.ctx().cumulative_pass_nr();
        if self.checking.is_some() && pass > self.last_pass.saturating_add(1) {
            // A tab switch must not deliver a previously verified note much later.
            self.checking = None;
            self.error = Some("A revisão foi interrompida. Confira a versão novamente.".into());
        }
        self.last_pass = pass;
        let mut back = false;
        let mut discard = false;
        let mut check = false;
        let modal = style::modal(ui.ctx(), ("diff-note", panel.id)).show(ui.ctx(), |ui| {
            style::dialog_width(ui, 490.);
            ui.strong(format!("Comentário na linha {}", anchor.number));
            ui.add(
                egui::Label::new(RichText::new(format!("{:?}", anchor.path)).monospace())
                    .truncate(),
            )
            .on_hover_text(anchor.root.display().to_string());
            ui.small(anchor.version());
            ui.add(egui::Label::new(RichText::new(&anchor.excerpt).monospace()).truncate());
            if concurrent {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Há outra execução nesta pasta. A versão pode mudar.",
                );
            }
            let field = egui::ScrollArea::vertical()
                .id_salt(("comment-scroll", panel.id))
                .max_height(92.)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add_enabled(
                        self.checking.is_none(),
                        egui::TextEdit::multiline(&mut self.text)
                            .id_salt(("review-text", panel.id))
                            .char_limit(16_000)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text("Descreva a alteração que deseja revisar"),
                    )
                })
                .inner;
            if std::mem::take(&mut self.focus) {
                field.request_focus();
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().warn_fg_color, error);
            }
            ui.horizontal_wrapped(|ui| {
                if self.checking.is_some() {
                    ui.spinner();
                    ui.label("Conferindo versão…");
                } else {
                    check = style::primary(ui, "Levar ao rascunho", !self.text.trim().is_empty())
                        .clicked();
                }
                back = ui.button("Voltar ao diff").clicked();
                discard = ui.button("Descartar").clicked();
            });
        });
        if discard || back || modal.should_close() {
            self.anchor = None;
            self.checking = None;
            if discard {
                self.text.clear();
            }
            return None;
        }
        if check {
            let anchor = anchor.clone();
            let tree = panel
                .worktree
                .filter(|tree| tree.dir.starts_with(&anchor.root))
                .cloned();
            let ctx = ui.ctx().clone();
            let (tx, rx) = mpsc::channel();
            self.checking = Some(rx);
            self.error = None;
            let _ = thread::Builder::new().spawn(move || {
                let _ = tx.send(anchor.verify(tree.as_ref(), base.as_ref()));
                ctx.request_repaint();
            });
        }
        let result = match self.checking.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Err("Verificação interrompida. Tente novamente.".into())
            }
        };
        self.checking = None;
        match result {
            Ok(()) => Some(anchor.note(&self.text)),
            Err(error) => {
                self.error = Some(error);
                ui.ctx().request_repaint();
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::conversation::{Conversation, changes::Kind, git::tests::TestRepo};
    use std::fs;

    #[test]
    fn checks_version_before_appending_without_transmitting_file_content() {
        let fixture = TestRepo::new("main");
        let path = fixture.0.join("file name");
        fs::write(&path, "original\n").unwrap();
        fixture.run(&["add", "."]);
        fixture.run(&["commit", "-m", "base"]);
        fs::write(&path, "secret code\n").unwrap();
        let repo = git::inventory(&fixture.0, None, None).unwrap();
        let file = &repo.files[0];
        let patch = Patch::new(git::patch(&repo.root, file, None).unwrap());
        assert!(Anchor::select(&repo, file, &patch, 0).is_none());
        let added = patch
            .lines
            .iter()
            .position(|l| matches!(l.kind, Kind::Added))
            .unwrap();
        let anchor = Anchor::select(&repo, file, &patch, added).unwrap();
        assert!(anchor.verify(None, None).is_ok());
        let note = anchor.note("Conferir entrada");
        assert!(note.contains("file name") && note.contains("linha 1") && note.contains("depois"));
        assert!(!note.contains("secret code"));
        let mut chat = Conversation {
            draft: "Rascunho".into(),
            away_from_end: true,
            ..Default::default()
        };
        chat.append_to_draft(&note).unwrap();
        assert_eq!(chat.draft, format!("Rascunho\n\n{note}"));
        assert!(chat.away_from_end && !chat.go_latest && !chat.busy);
        let before = chat.draft.clone();
        assert!(chat.append_to_draft(&"x".repeat(16_000)).is_err());
        assert_eq!(chat.draft, before);
        fs::write(&path, "another revision\n").unwrap();
        assert_eq!(anchor.verify(None, None).unwrap_err(), STALE);
    }

    #[test]
    fn removed_line_in_a_rename_refers_to_the_old_path_and_old_number() {
        let fixture = TestRepo::new("main");
        let root = &fixture.0;
        fs::write(
            root.join("old.txt"),
            "first\nsecond\nthird\nfourth\nfifth\n",
        )
        .unwrap();
        fixture.run(&["add", "."]);
        fixture.run(&["commit", "-m", "base"]);
        fixture.run(&["mv", "old.txt", "new.txt"]);
        fs::write(root.join("new.txt"), "first\nsecond\nfourth\nfifth\n").unwrap();
        fixture.run(&["add", "new.txt"]);
        let repo = git::inventory(root, None, None).unwrap();
        let file = &repo.files[0];
        let patch = Patch::new(git::patch(&repo.root, file, None).unwrap());
        let removed = patch
            .lines
            .iter()
            .position(|l| matches!(l.kind, Kind::Removed))
            .unwrap();
        let anchor = Anchor::select(&repo, file, &patch, removed).unwrap();
        assert_eq!(anchor.path, PathBuf::from("old.txt"));
        assert_eq!(anchor.number, 3);
        assert!(anchor.note("Conferir").contains("antes"));
        assert!(anchor.verify(None, None).is_ok());
    }
}
