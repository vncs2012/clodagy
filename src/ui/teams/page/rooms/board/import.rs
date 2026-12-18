use super::*;
use crate::{
    issues::{self, Issue, LIST_LIMIT, Query},
    pull_request::Provider,
    team::board::Board,
};

pub(super) enum Action {
    Confirm(Vec<Issue>),
    Close,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Link,
    Project,
}

#[derive(Clone, Default)]
pub(super) struct Dialog {
    mode: Mode,
    provider: Provider,
    link: String,
    project: String,
    labels: String,
    job: Option<async_channel::Receiver<Result<Vec<Issue>, String>>>,
    preview: Option<Vec<Row>>,
    error: Option<String>,
}

#[derive(Clone)]
struct Row {
    issue: Issue,
    selected: bool,
}

impl Dialog {
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        room_id: u64,
        board: &Board,
        fields: &mut FormFields,
        blocked: Option<&str>,
        commit_error: Option<&str>,
    ) -> Option<Action> {
        self.poll(board);
        let mut action = None;
        let modal = style::modal(ctx, ("room-board-import", room_id)).show(ctx, |ui| {
            style::dialog_width(ui, 550.);
            ui.label(RichText::new("Importar issues").font(style::title_font(20.)));
            ui.weak("Selecione as issues que entrarão em A fazer nesta sala.");
            ui.add_space(6.);
            ui.add_enabled_ui(self.job.is_none(), |ui| self.query_fields(ui, fields));
            if self.job.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Consultando issues…");
                });
            }
            if let Some(message) = blocked {
                ui.colored_label(ui.visuals().warn_fg_color, message);
            }
            if let Some(error) = self.error.as_deref().or(commit_error) {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            let capacity = MAX_CARDS.saturating_sub(board.cards.len());
            let selected = self.show_preview(ui, board);
            if selected > capacity {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("O quadro tem {capacity} vagas. Reduza a seleção."),
                );
            }
            ui.add_space(8.);
            ui.horizontal_wrapped(|ui| {
                if ui.add(style::secondary("Cancelar")).clicked() {
                    action = Some(Action::Close);
                }
                let label = format!("Importar ({selected})");
                let confirm = style::primary(
                    ui,
                    &label,
                    blocked.is_none() && !fields.pending() && selected > 0 && selected <= capacity,
                );
                if confirm.clicked() {
                    let issues = self
                        .preview
                        .iter()
                        .flatten()
                        .filter(|row| row.selected)
                        .map(|row| row.issue.clone())
                        .collect();
                    action = Some(Action::Confirm(issues));
                }
            });
        });
        if modal.should_close() {
            return Some(Action::Close);
        }
        action
    }

    fn query_fields(&mut self, ui: &mut Ui, fields: &mut FormFields) {
        let old_mode = self.mode;
        let old_provider = self.provider;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mode, Mode::Link, "Pelo link");
            ui.selectable_value(&mut self.mode, Mode::Project, "Do repositório");
        });
        let mut changed = old_mode != self.mode;
        let field = match self.mode {
            Mode::Link => fields.edit(
                ui,
                "Link da issue",
                &mut self.link,
                "https://…/issues/42",
                1,
                2048,
            ),
            Mode::Project => {
                let label = ui.label("Plataforma");
                egui::ComboBox::from_id_salt("issue-provider")
                    .selected_text(self.provider.service())
                    .show_ui(ui, |ui| {
                        for provider in [Provider::GitHub, Provider::GitLab] {
                            ui.selectable_value(&mut self.provider, provider, provider.service());
                        }
                    })
                    .response
                    .labelled_by(label.id);
                changed |= old_provider != self.provider;
                let (label, hint) = match self.provider {
                    Provider::GitHub => (
                        "Repositório HTTPS",
                        "https://github.com/organização/repositório",
                    ),
                    Provider::GitLab => (
                        "Projeto ou quadro HTTPS",
                        "https://gitlab.com/grupo/projeto/-/boards/18",
                    ),
                };
                changed |= fields
                    .edit(ui, label, &mut self.project, hint, 1, 2048)
                    .changed();
                fields.edit(
                    ui,
                    "Etiquetas (opcional)",
                    &mut self.labels,
                    "bug, manutenção",
                    1,
                    256,
                )
            }
        };
        if changed || field.changed() {
            self.preview = None;
            self.error = None;
        }
        let input = match self.mode {
            Mode::Link => &self.link,
            Mode::Project => &self.project,
        };
        let enabled = ui.is_enabled() && !fields.pending() && !input.trim().is_empty();
        let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if ui
            .add_enabled(enabled, style::secondary("Consultar issues"))
            .clicked()
            || (enabled && enter)
        {
            let query = match self.mode {
                Mode::Link => Query::Link(self.link.clone()),
                Mode::Project => Query::Project {
                    provider: self.provider,
                    url: self.project.clone(),
                    labels: self.labels.clone(),
                },
            };
            self.start(ui.ctx(), query);
        }
    }

    fn start(&mut self, ctx: &egui::Context, query: Query) {
        self.preview = None;
        self.error = None;
        let (send, receive) = async_channel::bounded(1);
        let repaint = ctx.clone();
        match std::thread::Builder::new()
            .name("board-issue-import".into())
            .spawn(move || {
                let _ = send.try_send(issues::load(query));
                repaint.request_repaint();
            }) {
            Ok(_) => self.job = Some(receive),
            Err(_) => self.error = Some("Não foi possível iniciar a consulta de issues.".into()),
        }
    }

    fn poll(&mut self, board: &Board) {
        let Some(job) = &self.job else { return };
        let result = match job.try_recv() {
            Ok(result) => result,
            Err(async_channel::TryRecvError::Empty) => return,
            Err(async_channel::TryRecvError::Closed) => {
                Err("A consulta de issues foi interrompida.".into())
            }
        };
        self.job = None;
        match result {
            Ok(issues) => {
                let select = self.mode == Mode::Link;
                self.preview = Some(
                    issues
                        .into_iter()
                        .map(|issue| Row {
                            selected: select && !board.contains_issue(&issue.source),
                            issue,
                        })
                        .collect(),
                );
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn show_preview(&mut self, ui: &mut Ui, board: &Board) -> usize {
        let Some(rows) = &mut self.preview else {
            return 0;
        };
        ui.add_space(5.);
        if rows.is_empty() {
            ui.weak("Nenhuma issue aberta corresponde à consulta.");
            return 0;
        }
        if rows.len() == LIST_LIMIT {
            ui.weak(format!(
                "Até {LIST_LIMIT} issues abertas por consulta. Use etiquetas para refinar."
            ));
        }
        let height = (ui.ctx().screen_rect().height() - 470.).clamp(85., 300.);
        egui::ScrollArea::vertical()
            .id_salt("issue-results")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (index, row) in rows.iter_mut().enumerate() {
                    ui.push_id(index, |ui| {
                        let already = board.contains_issue(&row.issue.source);
                        if already {
                            row.selected = false;
                        }
                        ui.add_enabled_ui(!already, |ui| {
                            ui.checkbox(&mut row.selected, &row.issue.title);
                        });
                        if let Some((label, url)) = row.issue.source.link() {
                            ui.horizontal_wrapped(|ui| {
                                ui.hyperlink_to(label, url);
                                if already {
                                    ui.weak("Já está no quadro");
                                }
                            });
                        }
                        if !row.issue.source.labels.is_empty() {
                            ui.weak(row.issue.source.labels.join(", "));
                        }
                        if !row.issue.details.is_empty() {
                            ui.collapsing("Descrição", |ui| {
                                ui.label(&row.issue.details);
                            });
                        }
                        if row.issue.shortened {
                            ui.weak("Texto ajustado ao limite do cartão. Veja a issue para ler na íntegra.");
                        }
                        ui.separator();
                    });
                }
            });
        rows.iter().filter(|row| row.selected).count()
    }
}
