use super::{pane::Action, style};
use crate::pull_request::{self, Base, Lookup, Provider, PullRequest, State};
use eframe::egui::{self, Color32, RichText};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

#[derive(Default)]
pub(super) struct Tracker {
    linked: Option<String>,
    directory: Option<PathBuf>,
    last_turn: Option<usize>,
    current: Option<PullRequest>,
    provider: Option<Provider>,
    error: Option<String>,
    checked: bool,
    pending: Option<Receiver<Lookup>>,
    refresh: bool,
    editor: Option<LinkEditor>,
}

struct LinkEditor {
    draft: String,
    focus: bool,
}

impl Tracker {
    pub fn refresh(&mut self, ctx: &egui::Context) {
        self.refresh = true;
        ctx.request_repaint();
    }

    pub fn sync(
        &mut self,
        ctx: &egui::Context,
        dir: &Path,
        linked: Option<&str>,
        turn: Option<usize>,
        discover_task: Option<&str>,
    ) {
        if self.linked.as_deref() != linked || self.directory.as_deref() != Some(dir) {
            self.linked = linked.map(str::to_owned);
            self.directory = Some(dir.to_path_buf());
            self.current = None;
            self.provider = None;
            self.error = None;
            self.checked = false;
            self.pending = None;
            self.refresh = true;
        }
        if let Some(turn) = turn
            && self.last_turn != Some(turn)
        {
            self.last_turn = Some(turn);
            self.refresh = true;
        }
        if let Some(rx) = &self.pending {
            self.error = match rx.try_recv() {
                Ok(lookup) => {
                    self.provider = lookup.provider;
                    match lookup.result {
                        Ok(pr) => {
                            self.current = pr;
                            None
                        }
                        Err(error) => Some(error),
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    Some("A consulta do PR ou MR foi interrompida.".into())
                }
            };
            self.checked = true;
            self.pending = None;
        }
        if std::mem::take(&mut self.refresh) || !self.checked {
            let dir = dir.to_path_buf();
            let url = self.linked.clone();
            let discover_task = discover_task.filter(|_| url.is_none()).map(str::to_owned);
            let ctx = ctx.clone();
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            thread::spawn(move || {
                let dir = discover_task
                    .and_then(|name| crate::git::review_directory(&dir, &name).ok())
                    .unwrap_or(dir);
                let _ = tx.send(pull_request::lookup(&dir, url.as_deref()));
                ctx.request_repaint();
            });
        }
    }

    pub fn base(&self) -> Option<Base> {
        self.current.as_ref().map(PullRequest::base)
    }

    pub fn awaiting_linked_branch(&self) -> bool {
        self.linked.is_some() && self.current.is_none() && self.pending.is_some()
    }

    fn provider(&self, linked: Option<&str>) -> Option<Provider> {
        linked
            .and_then(pull_request::provider_for_url)
            .or(self.provider)
    }

    pub fn title(&self, linked: Option<&str>) -> &'static str {
        self.provider(linked).map_or("PR ou MR", Provider::title)
    }

    pub fn edit(&mut self, link: Option<&str>) {
        self.editor = Some(LinkEditor {
            draft: link.unwrap_or_default().to_owned(),
            focus: true,
        });
    }

    pub fn close_editor(&mut self) {
        self.editor = None;
    }

    pub fn row(&mut self, ui: &mut egui::Ui, linked: Option<&str>, always: bool) {
        if !always && linked.is_none() && self.current.is_none() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_space(4.);
            let short = self.provider(linked).map_or("PR ou MR", Provider::short);
            if let Some(pr) = &self.current {
                link(ui, pr.reference(), &pr.url).on_hover_text(&pr.title);
                badge(ui, pr);
                if self.error.is_some() {
                    ui.weak("Último status");
                }
            } else if let Some(url) = linked.and_then(pull_request::normalized_url) {
                link(ui, format!("Abrir {short}"), &url);
                ui.weak(if self.pending.is_some() {
                    "Consultando…"
                } else {
                    "Status indisponível"
                });
            }
            let label = if linked.is_some() || self.current.is_some() {
                format!("Detalhes do {short}")
            } else {
                self.title(linked).to_owned()
            };
            if ui.small_button(label).clicked() {
                self.edit(linked);
            }
        });
    }

    pub fn dialog(&mut self, ctx: &egui::Context, id: u64, linked: Option<&str>) -> Option<Action> {
        let mut editor = self.editor.take()?;
        let draft = &mut editor.draft;
        let mut save = false;
        let mut close = false;
        let mut refresh = false;
        let modal = style::modal(ctx, ("pull-request", id)).show(ctx, |ui| {
            style::dialog_width(ui, 470.);
            let provider = pull_request::provider_for_url(draft).or(self.provider(linked));
            let short = provider.map_or("PR ou MR", Provider::short);
            ui.heading(provider.map_or("PR ou MR", Provider::title));
            if let Some(pr) = &self.current {
                ui.horizontal_wrapped(|ui| {
                    link(ui, pr.reference(), &pr.url);
                    badge(ui, pr);
                });
                ui.add(egui::Label::new(&pr.title).wrap());
            } else if self.pending.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak(format!("Consultando {short}…"));
                });
            } else if self.error.is_none() {
                ui.weak(format!("Nenhum {short} encontrado para a branch atual."));
            }
            if let Some(error) = &self.error {
                ui.add(
                    egui::Label::new(RichText::new(error).color(ui.visuals().warn_fg_color)).wrap(),
                );
            }
            refresh = ui
                .add_enabled(self.pending.is_none(), style::secondary("Atualizar status"))
                .clicked();
            ui.separator();
            let label = ui.strong(format!("Link do {short}"));
            let field = ui
                .add(
                    egui::TextEdit::singleline(draft)
                        .desired_width(f32::INFINITY)
                        .hint_text("Cole o link HTTPS do GitHub ou GitLab"),
                )
                .labelled_by(label.id);
            if std::mem::take(&mut editor.focus) {
                field.request_focus();
            }
            let link = pull_request::normalized_url(draft);
            if !draft.trim().is_empty() && link.is_none() {
                ui.weak("Informe um link HTTPS de PR do GitHub ou MR do GitLab.");
            } else {
                ui.weak("Deixe vazio para buscar pela branch.");
            }
            let valid = (draft.trim().is_empty() || link.is_some()) && link.as_deref() != linked;
            style::dialog_actions(ui, |ui| {
                save = style::primary(ui, "Salvar vínculo", valid).clicked();
                close = ui.add(style::secondary("Fechar")).clicked();
            });
        });
        if refresh {
            self.refresh(ctx);
        }
        if save {
            return Some(Action::SetPullRequest(
                id,
                pull_request::normalized_url(draft),
            ));
        }
        if !close && !modal.should_close() {
            self.editor = Some(editor);
        }
        None
    }
}

fn badge(ui: &mut egui::Ui, pr: &PullRequest) {
    let light = !ui.visuals().dark_mode;
    let color = match (light, &pr.state, pr.is_draft) {
        (true, State::Merged, _) => Color32::from_rgb(106, 54, 157),
        (false, State::Merged, _) => Color32::from_rgb(206, 164, 246),
        (true, State::Open, false) => Color32::from_rgb(22, 107, 68),
        (false, State::Open, false) => Color32::from_rgb(147, 225, 186),
        _ => style::muted(light),
    };
    ui.label(RichText::new(pr.label()).small().strong().color(color));
}

fn link(ui: &mut egui::Ui, label: impl Into<String>, url: &str) -> egui::Response {
    ui.hyperlink_to(
        RichText::new(label).color(ui.visuals().hyperlink_color),
        url,
    )
}
