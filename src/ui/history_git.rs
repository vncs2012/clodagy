//! Explicit, task-scoped Git operations. All filesystem work runs off the UI thread.
use super::{
    App, Dialog, style,
    task_list::{Group, TaskStatus},
};
use crate::{
    chat::display_time,
    checkpoint::{self, Preview, Record},
    comparison::evidence::Stamp,
    integration::{self, Plan},
    team::{self, State},
    workspace::Project,
    worktree::Worktree,
};
use eframe::egui::{self, RichText, Ui};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
};

#[derive(Clone)]
struct Scope {
    id: u64,
    project: PathBuf,
    dir: PathBuf,
    source: Option<Worktree>,
    combined: Result<Option<CombinedApproval>, String>,
}

#[derive(Clone, PartialEq, Eq)]
struct CombinedApproval {
    stamp: Stamp,
    base: String,
}

impl CombinedApproval {
    fn check_revisions(&self, source: &str, target: &str) -> Result<(), String> {
        if source != self.stamp.head {
            return Err("O commit da candidata combinada mudou após a aprovação da equipe.".into());
        }
        if target != self.base {
            return Err("A branch de destino saiu do commit base desta rodada. Combine e valide novamente a partir da base atual.".into());
        }
        Ok(())
    }

    fn check_stamp(&self, actual: Option<&Stamp>) -> Result<(), String> {
        if actual != Some(&self.stamp) {
            return Err("A pasta da candidata combinada mudou após a aprovação da equipe. Valide a nova versão antes de integrar.".into());
        }
        Ok(())
    }
}

fn is_combined_branch(source: &Worktree) -> bool {
    source
        .branch
        .starts_with(crate::worktree::COMBINED_BRANCH_PREFIX)
}

fn combined_approval(
    project: &Project,
    source: Option<&Worktree>,
) -> Result<Option<CombinedApproval>, String> {
    let Some(source) = source else {
        return Ok(None);
    };
    if source
        .branch
        .starts_with(crate::worktree::FLOW_CARD_BRANCH_PREFIX)
    {
        let mut matches = project
            .sessions
            .values()
            .filter_map(|meta| meta.team_chat.as_ref())
            .flat_map(|room| {
                room.board.cards.iter().filter_map(|card| {
                    let review = card.review.as_ref()?;
                    (card.status == crate::team::board::Status::Review
                        && card.flow_failure.is_none()
                        && std::path::Path::new(&review.worktree) == source.dir
                        && review.branch == source.branch
                        && source.base_commit.as_deref() == Some(review.base.as_str())
                        && review.steps.iter().any(|step| {
                            step.task.is_some_and(|id| {
                                project
                                    .sessions
                                    .get(&id)
                                    .and_then(|meta| meta.worktree.as_ref())
                                    == Some(source)
                            })
                        }))
                    .then_some(review)
                })
            });
        let review = matches.next().ok_or("A worktree não possui cartão aprovado com evidências válidas. Execute e valide o cartão novamente.")?;
        if matches.next().is_some() {
            return Err(
                "Mais de um cartão registra esta worktree. Revise os resultados antes de integrar."
                    .into(),
            );
        }
        return Ok(Some(CombinedApproval {
            stamp: review.candidate.clone(),
            base: review.base.clone(),
        }));
    }
    let mut matching = project
        .team_run
        .iter()
        .chain(
            project
                .sessions
                .values()
                .filter_map(|meta| meta.team_chat.as_ref()?.run.as_ref()),
        )
        .filter_map(|run| {
            run.steps
                .iter()
                .find(|step| step.combined && step.checkout.as_ref() == Some(source))
                .map(|step| (run, step))
        });
    let Some((run, step)) = matching.next() else {
        return if is_combined_branch(source) {
            Err("Não foi possível localizar a rodada que aprovou esta candidata combinada.".into())
        } else {
            Ok(None)
        };
    };
    if matching.next().is_some() {
        return Err("Mais de uma rodada registra esta candidata combinada. Confira a equipe antes de integrar.".into());
    }
    if run.steps.iter().any(|step| step.state != State::Done) {
        return Err(
            "Conclua todas as etapas da rodada antes de integrar a candidata combinada.".into(),
        );
    }
    let stamp = step
        .candidate
        .clone()
        .ok_or("A rodada não registrou a versão aprovada da candidata combinada.")?;
    let base = source
        .base_commit
        .clone()
        .ok_or("A rodada não registrou o commit base da candidata combinada.")?;
    Ok(Some(CombinedApproval { stamp, base }))
}

enum Reply {
    List(PathBuf, Vec<Record>),
    Saved(Record, bool),
    Review(String, Preview),
    Integrate(Plan),
    Integrated(String),
}

enum Request {
    List,
    Save(String),
    Review(Record),
    Restore(Preview),
    Plan,
    Apply(Plan),
}

impl Scope {
    fn check_combined_source(&self, worktree: &Worktree) -> Result<(), String> {
        if let Some(approval) = self.combined.as_ref().map_err(Clone::clone)? {
            approval.check_stamp(team::candidate::capture(&worktree.dir)?.as_ref())?;
        }
        Ok(())
    }

    fn check_combined_plan(&self, plan: &Plan) -> Result<(), String> {
        if let Some(approval) = self.combined.as_ref().map_err(Clone::clone)? {
            approval.check_revisions(&plan.from, &plan.to)?;
        }
        Ok(())
    }

    fn run(&self, request: Request) -> Result<Reply, String> {
        let worktree = || {
            self.source
                .as_ref()
                .ok_or("A tarefa não tem worktree própria.")
        };
        match request {
            Request::List => {
                let root = checkpoint::checkout_root(&self.dir)?;
                Ok(Reply::List(root.clone(), checkpoint::list(&root, self.id)?))
            }
            Request::Save(label) => {
                checkpoint::create(&self.dir, self.id, &label).map(|r| Reply::Saved(r, false))
            }
            Request::Review(record) => checkpoint::preview(&self.dir, self.id, &record.id)
                .map(|preview| Reply::Review(record.label, preview)),
            Request::Restore(preview) => {
                checkpoint::restore(&self.dir, self.id, &preview).map(|r| Reply::Saved(r, true))
            }
            Request::Plan => {
                let source = worktree()?;
                self.check_combined_source(source)?;
                let plan = integration::preview(&self.project, source)?;
                self.check_combined_plan(&plan)?;
                Ok(Reply::Integrate(plan))
            }
            Request::Apply(plan) => {
                let source = worktree()?;
                self.check_combined_plan(&plan)?;
                self.check_combined_source(source)?;
                integration::apply(&self.project, source, &plan).map(Reply::Integrated)
            }
        }
    }
}

pub(super) struct Form {
    scope: Scope,
    name: String,
    integrating: bool,
    label: String,
    records: Vec<Record>,
    root: Option<PathBuf>,
    review: Option<(String, Preview)>,
    plan: Option<Plan>,
    job: Option<Receiver<Result<Reply, String>>>,
    mutating: bool,
    confirmed: bool,
    info: Option<String>,
    error: Option<String>,
    integrated: bool,
}

impl Form {
    pub(super) fn writing(&self) -> bool {
        self.mutating && self.job.is_some()
    }

    fn start(&mut self, ctx: &egui::Context, request: Request) {
        if self.job.is_some() {
            return;
        }
        self.mutating = matches!(
            request,
            Request::Save(_) | Request::Restore(_) | Request::Apply(_)
        );
        self.info = None;
        self.error = None;
        self.plan = None;
        self.review = None;
        self.confirmed = false;
        let scope = self.scope.clone();
        let repaint = ctx.clone();
        let (tx, rx) = mpsc::channel();
        match std::thread::Builder::new()
            .name("git-history".into())
            .spawn(move || {
                let _ = tx.send(scope.run(request));
                repaint.request_repaint();
            }) {
            Ok(_) => self.job = Some(rx),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.job else { return };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err("Operação interrompida. Verifique o estado da pasta.".into())
            }
        };
        self.job = None;
        // Center the modal again after the asynchronous content changes its size.
        ctx.request_repaint();
        match result {
            Err(e) => self.error = Some(e),
            Ok(Reply::List(root, records)) => {
                self.root = Some(root);
                self.records = records;
            }
            Ok(Reply::Saved(record, restored)) => {
                self.info = Some(if restored {
                    "Arquivos restaurados. Use o checkpoint de segurança para desfazer.".into()
                } else {
                    "Checkpoint salvo nesta tarefa.".into()
                });
                if !restored {
                    self.label.clear();
                }
                self.records.insert(0, record);
            }
            Ok(Reply::Review(label, preview)) => self.review = Some((label, preview)),
            Ok(Reply::Integrate(plan)) => self.plan = Some(plan),
            Ok(Reply::Integrated(message)) => {
                self.info = Some(message);
                self.integrated = true;
            }
        }
    }
    fn list(&mut self, ui: &mut Ui, free: bool, request: &mut Option<Request>) {
        ui.label("Salve os arquivos rastreados de todo o repositório. A conversa e os arquivos não rastreados ficam de fora.");
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.label)
                    .hint_text("Nome do checkpoint (opcional)")
                    .char_limit(100)
                    .desired_width((ui.available_width() - 172.).max(140.)),
            );
            if style::primary(ui, "Criar checkpoint", free).clicked() {
                let label = self.label.trim();
                *request = Some(Request::Save(if label.is_empty() {
                    "Checkpoint manual".to_owned()
                } else {
                    label.to_owned()
                }));
            }
        });
        ui.add_space(10.);
        style::eyebrow(ui, "Checkpoints desta tarefa");
        if self.records.is_empty() && self.error.is_none() {
            ui.weak("Crie o primeiro checkpoint antes de editar os arquivos.");
        }
        for record in &self.records {
            ui.separator();
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - 98.).max(70.));
                    ui.add(egui::Label::new(RichText::new(&record.label).strong()).truncate())
                        .on_hover_text(&record.label);
                    if let Some((time, date)) = display_time(Some(record.created)) {
                        ui.weak(format!("{date} · {time}"));
                    }
                });
                if ui.add(style::secondary("Revisar")).clicked() {
                    *request = Some(Request::Review(record.clone()))
                }
            });
        }
    }
}

impl App {
    pub(super) fn open_git_history(&mut self, id: u64, integrate: bool, ctx: &egui::Context) {
        if let Some(form) = self.git_review_form(id, integrate, ctx) {
            self.dialog = Some(Dialog::HistoryGit(form));
        }
    }

    fn git_review_form(&self, id: u64, integrate: bool, ctx: &egui::Context) -> Option<Box<Form>> {
        let (p, meta) = self
            .state
            .projects
            .iter()
            .find_map(|p| p.sessions.get(&id).map(|m| (p, m)))?;
        let scope = Scope {
            id,
            project: p.dir.clone(),
            dir: meta.directory(&p.dir).to_owned(),
            source: meta.worktree.clone(),
            combined: combined_approval(p, meta.worktree.as_ref()),
        };
        let integrating = integrate && scope.source.is_some();
        let mut form = Form {
            scope,
            name: meta.name.clone(),
            integrating,
            label: String::new(),
            records: vec![],
            root: None,
            review: None,
            plan: None,
            job: None,
            mutating: false,
            confirmed: false,
            info: None,
            error: None,
            integrated: false,
        };
        form.start(
            ctx,
            if integrating {
                Request::Plan
            } else {
                Request::List
            },
        );
        Some(Box::new(form))
    }

    // Only display the cached plan here. A fresh review and explicit confirmation
    // in the integration dialog are still required before any write.
    pub(super) fn card_preview(&self, ui: &mut Ui, id: u64, cache: &mut Option<Box<Form>>) {
        if cache.as_ref().is_some_and(|f| f.scope.id != id) {
            *cache = None;
        }
        if ui
            .small_button(if cache.is_some() {
                "Atualizar prévia"
            } else {
                "Ver alterações"
            })
            .clicked()
            && cache.as_ref().is_none_or(|f| f.job.is_none())
        {
            *cache = self.git_review_form(id, true, ui.ctx());
        }
        if let Some(form) = cache {
            form.poll(ui.ctx());
            if form.job.is_some() {
                ui.spinner();
            } else if let Some(error) = &form.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            } else if let Some(plan) = &form.plan {
                if self.refresh_combined_approval(&form.scope).as_ref()
                    != form.scope.combined.as_ref()
                {
                    ui.weak("O cartão mudou. Atualize a prévia.");
                    return;
                }
                // Leave space for the decision controls below the preview.
                let preview_height = (ui.ctx().screen_rect().height() * 0.19).clamp(120., 270.);
                changes(ui, &plan.files, &plan.diff, &plan.commits, preview_height);
            }
        }
    }

    fn git_directory_busy(&self, f: &Form) -> bool {
        let affected = |path: &std::path::Path| {
            path.starts_with(&f.scope.dir) || (f.integrating && path.starts_with(&f.scope.project))
        };
        self.validations.active_in(affected)
            || self.state.projects.iter().any(|p| {
                p.sessions.iter().any(|(&id, m)| {
                    affected(m.directory(&p.dir))
                        && matches!(
                            TaskStatus::observe(
                                id,
                                m,
                                self.chats.get(&id),
                                &self.sessions,
                                &self.persistence
                            )
                            .group,
                            Group::Running | Group::Decision
                        )
                })
            })
    }

    fn refresh_combined_approval(&self, scope: &Scope) -> Result<Option<CombinedApproval>, String> {
        let Some(source) = scope.source.as_ref() else {
            return Ok(None);
        };
        for project in &self.state.projects {
            if project.dir == scope.project
                && project
                    .sessions
                    .get(&scope.id)
                    .and_then(|meta| meta.worktree.as_ref())
                    == Some(source)
            {
                return combined_approval(project, Some(source));
            }
        }
        if is_combined_branch(source)
            || source
                .branch
                .starts_with(crate::worktree::FLOW_CARD_BRANCH_PREFIX)
            || !matches!(&scope.combined, Ok(None))
        {
            return Err(
                "A tarefa da candidata combinada mudou desde que esta revisão foi aberta.".into(),
            );
        }
        Ok(None)
    }

    pub(super) fn git_history_form(&mut self, ui: &mut Ui, f: &mut Form) -> bool {
        f.poll(ui.ctx());
        if std::mem::take(&mut f.integrated)
            && let (Some(source), Ok(Some(approval))) = (&f.scope.source, &f.scope.combined)
            && source
                .branch
                .starts_with(crate::worktree::FLOW_CARD_BRANCH_PREFIX)
        {
            for project in self
                .state
                .projects
                .iter_mut()
                .filter(|project| project.dir == f.scope.project)
            {
                for room in project
                    .sessions
                    .values_mut()
                    .filter_map(|meta| meta.team_chat.as_mut())
                {
                    for card in &mut room.board.cards {
                        if card.status == crate::team::board::Status::Review
                            && card.review.as_ref().is_some_and(|review| {
                                std::path::Path::new(&review.worktree) == source.dir
                                    && review.branch == source.branch
                                    && review.base == approval.base
                                    && review.candidate == approval.stamp
                            })
                        {
                            card.status = crate::team::board::Status::Done;
                            self.dirty = true;
                        }
                    }
                }
            }
        }
        let mut close = false;
        let mut request = None;
        let busy = self.git_directory_busy(f);
        let ready = f.job.is_none();
        let height = ui.ctx().screen_rect().height();
        let compact = height < 550.;
        let confirmation = if ready {
            if let Some(plan) = &f.plan {
                Some(format!(
                    "Revisei os commits e autorizo atualizar a branch {}.",
                    plan.target
                ))
            } else {
                f.review
                    .as_ref()
                    .filter(|(_, preview)| !preview.files.is_empty())
                    .map(|_| "Revisei a prévia e quero restaurar estes arquivos.".to_owned())
            }
        } else {
            None
        };
        let pin_confirmation = compact && confirmation.is_some();
        let reserved = if pin_confirmation { 234. } else { 196. };
        ui.visuals_mut().selection.stroke.color = style::accent(!ui.visuals().dark_mode);
        let content_height = (height - reserved).max(90.);
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("git-content", f.integrating, f.review.is_some()))
            .max_height(content_height);
        if confirmation.is_some() {
            // The loading modal was short. Let the preview use the full height
            // immediately, still shrinking to fit short diffs.
            scroll = scroll.min_scrolled_height(content_height);
        }
        let scroll = if pin_confirmation {
            scroll.scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        } else {
            scroll
        };
        scroll.show(ui, |ui| {
            form_contents(ui, f, busy, pin_confirmation, &mut request);
            if !pin_confirmation && let Some(label) = &confirmation {
                ui.checkbox(&mut f.confirmed, label);
            }
        });
        if pin_confirmation && let Some(label) = &confirmation {
            let compact_label = if f.integrating {
                "Revisei os commits e autorizo atualizar a branch."
            } else {
                label
            };
            ui.checkbox(&mut f.confirmed, compact_label)
                .on_hover_text(label);
        }
        style::dialog_actions(ui, |ui| {
            if let Some((_, p)) = &f.review
                && !p.files.is_empty()
                && style::primary(ui, "Restaurar arquivos", !busy && f.confirmed).clicked()
            {
                request = Some(Request::Restore(p.clone()));
            }
            if let Some(p) = &f.plan
                && style::primary(ui, "Integrar localmente", !busy && f.confirmed).clicked()
            {
                request = Some(Request::Apply(p.clone()));
            }
            if ready && f.review.is_some() && ui.add(style::secondary("Voltar")).clicked() {
                request = Some(Request::List);
            }
            if ready
                && (f.error.is_some() || f.integrating)
                && ui.add(style::secondary("Atualizar")).clicked()
            {
                request = Some(if f.integrating {
                    Request::Plan
                } else {
                    Request::List
                });
            }
            close = ui
                .add_enabled(!f.writing(), style::secondary("Fechar"))
                .clicked();
        });
        if let Some(r) = request {
            if matches!(r, Request::Plan | Request::Apply(_)) {
                let current = self.refresh_combined_approval(&f.scope);
                if matches!(r, Request::Apply(_)) && current != f.scope.combined {
                    f.confirmed = false;
                    f.plan = None;
                    f.error = Some(current.err().unwrap_or_else(||
                        "A aprovação da equipe mudou desde a prévia. Clique em Atualizar para revisar novamente.".into()
                    ));
                    return false;
                }
                f.scope.combined = current;
            }
            f.start(ui.ctx(), r);
            return false;
        }
        close
    }
}

fn form_contents(
    ui: &mut Ui,
    f: &mut Form,
    busy: bool,
    compact_preview: bool,
    request: &mut Option<Request>,
) {
    let ready = f.job.is_none();
    let height = ui.ctx().screen_rect().height();
    if !compact_preview {
        ui.add(egui::Label::new(RichText::new(&f.name).strong()).truncate())
            .on_hover_text(&f.name);
        let dir = if f.integrating {
            f.plan.as_ref().map(|p| &p.origin)
        } else {
            f.root.as_ref()
        };
        let path = dir.unwrap_or(&f.scope.dir).display().to_string();
        ui.add(egui::Label::new(RichText::new(&path).monospace().weak()).truncate())
            .on_hover_text(path);
        ui.add_space(7.);
    }
    ui.add_enabled_ui(ready, |ui| {
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(!f.integrating, "Checkpoints").clicked() {
                f.integrating = false;
                *request = Some(Request::List);
            }
            if f.scope.source.is_some()
                && ui
                    .selectable_label(f.integrating, "Integrar branch")
                    .clicked()
            {
                f.integrating = true;
                *request = Some(Request::Plan);
            }
        });
    });
    ui.separator();
    if !ready {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(if f.writing() {
                "Salvando alterações locais…"
            } else {
                "Consultando o Git local…"
            });
        });
        return;
    }
    if let Some(error) = &f.error {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    if let Some(message) = &f.info {
        ui.colored_label(style::accent(!ui.visuals().dark_mode), message);
    }
    if busy {
        ui.colored_label(ui.visuals().warn_fg_color,"Há atividade nesta pasta. Aguarde os agentes e as validações e encerre os terminais ativos antes de gravar.");
    }
    ui.add_space(4.);
    if let Some((label, preview)) = &f.review {
        let title = format!("Restaurar · {label}");
        ui.add(egui::Label::new(RichText::new(&title).strong()).truncate())
            .on_hover_text(title);
        if preview.files.is_empty() {
            ui.label("Os arquivos já correspondem a este checkpoint.");
        } else {
            ui.label("O Clodagy salva uma cópia de segurança antes de substituir os arquivos rastreados.");
            changes(
                ui,
                &preview.files,
                &preview.diff,
                "",
                dialog_diff_height(height),
            );
        }
    } else if let Some(plan) = &f.plan {
        let title = format!("{}  →  {}", plan.source, plan.target);
        ui.add(egui::Label::new(RichText::new(&title).strong()).truncate())
            .on_hover_text(title);
        let method = if plan.merge {
            "Novo commit de merge"
        } else {
            "Avanço direto (fast-forward)"
        };
        ui.monospace(format!(
            "{} → {}   ·   {method}",
            &plan.from[..10],
            &plan.to[..10]
        ));
        let destination = format!("Destino local · {}", plan.root.display());
        ui.add(egui::Label::new(&destination).truncate())
            .on_hover_text(destination);
        ui.weak("Somente commits. A worktree de origem será mantida. Nenhum push será feito.");
        changes(
            ui,
            &plan.files,
            &plan.diff,
            &plan.commits,
            dialog_diff_height(height),
        );
    } else if !f.integrating {
        f.list(ui, !busy && f.root.is_some(), request);
    }
}

fn dialog_diff_height(height: f32) -> f32 {
    if height < 550. {
        90.
    } else {
        (height - 492.).clamp(120., 362.)
    }
}

fn changes(ui: &mut Ui, files: &[String], diff: &str, commits: &str, max_height: f32) {
    ui.add_space(5.);
    let heading = format!("Arquivos alterados · {}", files.len());
    if max_height < 120. {
        ui.horizontal_wrapped(|ui| {
            ui.strong(heading);
            ui.weak("↓ Role para ver a prévia");
        });
    } else {
        ui.strong(heading);
    }
    let light = !ui.visuals().dark_mode;
    let lines: Vec<&str> = files
        .iter()
        .map(String::as_str)
        .chain(std::iter::once(""))
        .chain(commits.lines())
        .chain(diff.lines())
        .collect();
    let row = ui.text_style_height(&egui::TextStyle::Monospace);
    style::settings_card(ui).show(ui, |ui| {
        egui::ScrollArea::both()
            .auto_shrink([false, true])
            .max_height(max_height)
            .show_rows(ui, row, lines.len(), |ui, range| {
                for &line in &lines[range] {
                    let ink = match line.as_bytes().first() {
                        Some(b'+') => {
                            if light {
                                egui::Color32::from_rgb(18, 102, 70)
                            } else {
                                egui::Color32::from_rgb(130, 211, 173)
                            }
                        }
                        Some(b'-') => ui.visuals().error_fg_color,
                        Some(b'@') => style::accent(light),
                        _ => ui.visuals().text_color(),
                    };
                    ui.add(egui::Label::new(RichText::new(line).monospace().color(ink)).extend());
                }
            });
    });
    ui.add_space(6.);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        team::{Run, Step, Template, room::Room},
        workspace::{AgentRun, Meta},
    };

    fn fixture() -> (Project, Template, Run, Worktree, Stamp) {
        let project = Project::new(PathBuf::from("/projeto"));
        let source = Worktree {
            dir: PathBuf::from("/candidata"),
            branch: "clodagy/integracao/integracao-equipe-0000000000000001".into(),
            base_commit: Some("a".repeat(40)),
        };
        let expected = Stamp {
            head: "b".repeat(40),
            fingerprint: "v1:abcdef0123456789".into(),
        };
        let template = Template {
            name: "Entrega".into(),
            steps: ["Combinação", "QA"]
                .into_iter()
                .map(|role| Step {
                    role: role.into(),
                    agent: "codex".into(),
                    instruction: "Revisar".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut run = Run::new(1, &template, "Publicar a entrega", false).unwrap();
        run.steps[0].combined = true;
        run.steps[0].checkout = Some(source.clone());
        run.steps[0].candidate = Some(expected.clone());
        run.steps[0].state = State::Done;
        run.steps[1].state = State::Done;
        (project, template, run, source, expected)
    }

    #[test]
    fn checks_the_project_round_and_keeps_manual_worktrees_available() {
        let (mut project, _, mut run, source, _) = fixture();
        let manual = Worktree {
            branch: "clodagy/integracao-equipe-0000000000000001".into(),
            ..source.clone()
        };
        assert!(matches!(
            combined_approval(&project, Some(&manual)),
            Ok(None)
        ));
        assert!(combined_approval(&project, Some(&source)).is_err());
        run.steps[1].state = State::Rejected;
        project.team_run = Some(run);
        let error = combined_approval(&project, Some(&source)).err().unwrap();
        assert!(error.contains("todas as etapas"));
        let run = project.team_run.as_mut().unwrap();
        run.steps[1].state = State::Done;
        run.steps[0].candidate = None;
        let error = combined_approval(&project, Some(&source)).err().unwrap();
        assert!(error.contains("versão aprovada"));
    }

    #[test]
    fn matches_the_room_round_to_the_entire_saved_checkout() {
        let (mut project, template, run, source, expected) = fixture();
        let mut room = Room::new(template, "codex".into());
        room.run = Some(run);
        let mut meta = Meta::new(
            "Equipe".into(),
            AgentRun {
                agent: "codex".into(),
                tool: "codex".into(),
            },
        );
        meta.team_chat = Some(room);
        project.sessions.insert(1, meta);
        let approval = combined_approval(&project, Some(&source)).unwrap().unwrap();
        assert_eq!(approval.stamp, expected);
        let moved = Worktree {
            dir: PathBuf::from("/outra-pasta"),
            ..source
        };
        assert!(combined_approval(&project, Some(&moved)).is_err());
    }

    #[test]
    fn only_allows_the_approved_stamp_and_original_base() {
        let (mut project, _, run, source, expected) = fixture();
        project.team_run = Some(run);
        let approval = combined_approval(&project, Some(&source)).unwrap().unwrap();
        let base = source.base_commit.as_deref().unwrap();
        assert!(approval.check_revisions(&expected.head, base).is_ok());
        assert!(approval.check_stamp(Some(&expected)).is_ok());
        assert!(
            approval
                .check_revisions(&expected.head, &"c".repeat(40))
                .is_err()
        );
        assert!(approval.check_revisions(&"c".repeat(40), base).is_err());
        let changed = Stamp {
            fingerprint: "v1:0123456789abcdef".into(),
            ..expected
        };
        assert!(approval.check_stamp(Some(&changed)).is_err());
    }

    #[test]
    fn flow_card_requires_matching_review_and_validated_version() {
        let (mut project, template, _, mut source, expected) = fixture();
        source.branch = format!("{}cartao-1", crate::worktree::FLOW_CARD_BRANCH_PREFIX);
        let mut room = Room::new(template.clone(), "codex".into());
        let id = room.board.create(&template, "Corrigir", "", None).unwrap();
        let mut candidate_task = Meta::new(
            "Implementação".into(),
            AgentRun {
                agent: "codex".into(),
                tool: "codex".into(),
            },
        );
        candidate_task.worktree = Some(source.clone());
        project.sessions.insert(7, candidate_task);
        assert!(combined_approval(&project, Some(&source)).is_err());
        let card = room
            .board
            .cards
            .iter_mut()
            .find(|card| card.id == id)
            .unwrap();
        card.status = crate::team::board::Status::Review;
        card.review = Some(crate::team::board::Review {
            worktree: source.dir.to_string_lossy().into_owned(),
            branch: source.branch.clone(),
            base: source.base_commit.clone().unwrap(),
            candidate: expected.clone(),
            steps: vec![crate::team::board::ReviewStep {
                role: "Testes".into(),
                state: "Concluído".into(),
                task: Some(7),
                verdict: None,
                validation: None,
            }],
        });
        let mut meta = Meta::new(
            "Equipe".into(),
            AgentRun {
                agent: "codex".into(),
                tool: "codex".into(),
            },
        );
        meta.team_chat = Some(room);
        project.sessions.insert(1, meta);
        let approval = combined_approval(&project, Some(&source)).unwrap().unwrap();
        assert!(approval.check_stamp(Some(&expected)).is_ok());
        assert!(
            approval
                .check_revisions(&expected.head, source.base_commit.as_deref().unwrap())
                .is_ok()
        );
        let changed = Stamp {
            fingerprint: "v1:changed".into(),
            ..expected.clone()
        };
        assert!(approval.check_stamp(Some(&changed)).is_err());
        assert!(
            approval
                .check_revisions(&expected.head, &"c".repeat(40))
                .is_err()
        );
        project
            .sessions
            .get_mut(&1)
            .unwrap()
            .team_chat
            .as_mut()
            .unwrap()
            .board
            .cards[0]
            .status = crate::team::board::Status::Blocked;
        assert!(combined_approval(&project, Some(&source)).is_err());
    }
}
