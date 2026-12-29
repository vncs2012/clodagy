use super::super::{conversation::Conversation, style};
use super::*;
use crate::workspace::Project;
use egui::{RichText, Ui};

enum Intent {
    New,
    Back,
    Select(u64),
    Create,
    Run(usize),
    ConfirmB,
    CancelB,
    Pick(usize),
    Open(u64),
    Integrate(u64),
    Read(usize),
    Check(usize),
    CheckBoth,
}

impl App {
    pub(in crate::ui) fn comparison_page(&mut self, ui: &mut Ui) {
        let Some(project) = self
            .state
            .projects
            .get(self.state.current)
            .filter(|p| !p.standalone)
        else {
            ui.heading("Comparar tentativas");
            ui.label("Abra um projeto Git para comparar duas tentativas independentes.");
            if ui.button("Abrir projeto…").clicked() {
                self.pick_project(ui.ctx());
            }
            return;
        };
        if self.comparison.project.as_ref() != Some(&project.dir) {
            self.comparison.project = Some(project.dir.clone());
            self.comparison.draft = None;
            self.comparison
                .select(project.comparisons.last().map(|c| c.id));
            ui.ctx().request_repaint();
        }
        if self.comparison.draft.is_none() && self.comparison.selected.is_none() {
            self.new_comparison_draft(ui.ctx());
        }
        let mut active_side = self.comparison.side;
        let mut active_file = std::mem::take(&mut self.comparison.file);
        let mut draft = self.comparison.draft.take();
        let project = &self.state.projects[self.state.current];
        let mut intent = None;
        egui::ScrollArea::vertical()
            .id_salt(("comparison-page", self.comparison.selected))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let margin = if draft.is_some() { 0 } else if ui.available_width() > 700. { 18 } else { 8 };
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if let Some(form) = &mut draft {
                        if let Some(result) = form.lookup.as_ref().and_then(receive) {
                            form.base = Some(result);
                            form.lookup = None;
                        }
                        intent = form_ui(ui, form, project, &self.catalog);
                    } else if let Some(c) = project
                        .comparisons
                        .iter()
                        .find(|c| Some(c.id) == self.comparison.selected)
                    {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new("Comparar tentativas").font(style::title_font(24.)),
                            );
                            if ui.button("Nova comparação").clicked() {
                                intent = Some(Intent::New);
                            }
                            if project.comparisons.len() > 1 {
                                egui::ComboBox::from_id_salt("comparisons")
                                    .selected_text("Histórico")
                                    .show_ui(ui, |ui| {
                                        for item in project.comparisons.iter().rev() {
                                            let title = item
                                                .objective
                                                .lines()
                                                .next()
                                                .unwrap_or("")
                                                .chars()
                                                .take(54)
                                                .collect::<String>();
                                            if ui
                                                .selectable_label(
                                                    c.id == item.id,
                                                    format!("#{} · {title}", item.id),
                                                )
                                                .clicked()
                                            {
                                                intent = Some(Intent::Select(item.id));
                                            }
                                        }
                                    });
                            }
                        });
                        ui.label(RichText::new(&c.objective).strong());
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(project.name());
                            ui.monospace(format!("Base comum · {}", short(&c.base)))
                                .on_hover_text(&c.base);
                            ui.weak("Cada tentativa tem sua própria branch e pasta.");
                        });
                        ui.add_space(8.);
                        let narrow = ui.ctx().screen_rect().width() < 1100.;
                        if narrow {
                            ui.horizontal(|ui| {
                                ui.selectable_value(&mut active_side, 0, "Tentativa A");
                                ui.selectable_value(&mut active_side, 1, "Tentativa B");
                            });
                        }
                        let side = active_side;
                        let files = &self.comparison.files;
                        if files.binary_search(&active_file).is_err() {
                            active_file = files.first().cloned().unwrap_or_default();
                        }
                        let mut card = |ui: &mut Ui, i| {
                            ui.push_id(("attempt", c.id, i), |ui| {
                                if let Some(next) = self.attempt_card(ui, project, c, i) {
                                    intent = Some(next);
                                }
                            });
                        };
                        if !narrow {
                            ui.columns(2, |cols| {
                                card(&mut cols[0], 0);
                                card(&mut cols[1], 1);
                            });
                        } else {
                            card(ui, side);
                        }
                        ui.add_space(10.);
                        ui.strong("Validação comum");
                        ui.horizontal_wrapped(|ui| {
                            ui.label(&c.recipe.name);
                            ui.weak(format!(
                                "Pasta relativa · {}",
                                if c.recipe.folder.is_empty() {
                                    "."
                                } else {
                                    &c.recipe.folder
                                }
                            ));
                        });
                        ui.add(
                            egui::Label::new(RichText::new(&c.recipe.command).monospace()).wrap(),
                        );
                        let both = (0..2).all(|i| self.can_validate(c, i));
                        if ui
                            .add_enabled(both, style::secondary("Validar A e B na fila"))
                            .clicked()
                        {
                            intent = Some(Intent::CheckBoth);
                        }
                        if !files.is_empty() {
                            ui.add_space(8.);
                            ui.strong("Comparar arquivo");
                            egui::ComboBox::from_id_salt("arquivo-comparado")
                                .width(ui.available_width().min(440.))
                                .truncate()
                                .selected_text(&active_file)
                                .show_ui(ui, |ui| {
                                    let height = ui.spacing().interact_size.y;
                                    egui::ScrollArea::vertical().max_height(200.).show_rows(
                                        ui,
                                        height,
                                        files.len(),
                                        |ui, rows| {
                                            for name in &files[rows] {
                                                if ui
                                                    .selectable_label(name == &active_file, name)
                                                    .clicked()
                                                {
                                                    active_file.clone_from(name);
                                                }
                                            }
                                        },
                                    );
                                });
                            let file = &active_file;
                            let preview = |ui: &mut Ui, i: usize| {
                                ui.push_id(("diff-attempt", i), |ui| {
                                    ui.strong(format!("{} · {}", SIDES[i], c.attempts[i].caption));
                                    match self
                                        .comparison
                                        .snapshots
                                        .get(&(c.id, i))
                                        .and_then(|s| s.as_ref().ok())
                                    {
                                        None => {
                                            ui.weak("Atualize os arquivos desta tentativa.");
                                        }
                                        Some(s) => match s.patches.get(file) {
                                            None => {
                                                ui.weak("Sem alteração neste arquivo.");
                                            }
                                            Some(patch) => {
                                                egui::ScrollArea::both()
                                                    .min_scrolled_height(
                                                        (patch.lines().count() as f32 * 23.)
                                                            .clamp(50., 160.),
                                                    )
                                                    .max_height(190.)
                                                    .auto_shrink([false, true])
                                                    .show(ui, |ui| {
                                                        for line in patch.lines() {
                                                            let mut text =
                                                                RichText::new(line).monospace();
                                                            if line.starts_with('+') {
                                                                text = text.color(positive(ui));
                                                            }
                                                            if line.starts_with('-') {
                                                                text = text.color(
                                                                    ui.visuals().error_fg_color,
                                                                );
                                                            }
                                                            ui.label(text);
                                                        }
                                                    });
                                            }
                                        },
                                    }
                                });
                            };
                            if narrow {
                                preview(ui, side);
                            } else {
                                ui.columns(2, |cols| {
                                    preview(&mut cols[0], 0);
                                    preview(&mut cols[1], 1);
                                });
                            }
                        }
                        ui.weak(
                            "Selecionar mantém as duas branches. Integre os commits só depois de revisar a prévia.",
                        );
                    }
                });
            });
        self.comparison.side = active_side;
        self.comparison.file = active_file;
        self.comparison.draft = draft;
        if let Some(intent) = intent {
            let selected = self.comparison.selected;
            let result = match intent {
                Intent::New => {
                    self.new_comparison_draft(ui.ctx());
                    Ok(())
                }
                Intent::Back => {
                    self.comparison.draft = None;
                    Ok(())
                }
                Intent::Select(id) => {
                    self.comparison.select(Some(id));
                    ui.ctx().request_repaint();
                    Ok(())
                }
                Intent::Create => self.commit_comparison(ui.ctx()),
                Intent::Integrate(id) => {
                    self.open_git_history(id, true, ui.ctx());
                    Ok(())
                }
                Intent::Open(task) => {
                    self.open_inbox_task(task);
                    Ok(())
                }
                _ => {
                    if let Some(id) = selected {
                        match intent {
                            Intent::Run(i) => {
                                self.comparison.confirm_b = None;
                                self.start_attempt((id, i), ui.ctx())
                                    .inspect_err(|e| self.comparison_issue((id, i), e.clone()))
                            }
                            Intent::ConfirmB => {
                                self.comparison.confirm_b = Some((id, 1));
                                Ok(())
                            }
                            Intent::CancelB => {
                                self.comparison.confirm_b = None;
                                Ok(())
                            }
                            Intent::Read(i) => self.compare_snapshot((id, i), ui.ctx()),
                            Intent::Check(i) => self.run_comparison_check((id, i), ui.ctx()),
                            Intent::CheckBoth => self
                                .run_comparison_check((id, 0), ui.ctx())
                                .and_then(|()| self.run_comparison_check((id, 1), ui.ctx())),
                            Intent::Pick(i) => {
                                if let Some((p, n)) = self.comparison_location(id) {
                                    self.state.projects[p].comparisons[n].selected = Some(i);
                                    self.dirty = true;
                                }
                                Ok(())
                            }
                            _ => unreachable!(),
                        }
                    } else {
                        Ok(())
                    }
                }
            };
            if let Err(e) = result {
                self.notice = Some(e);
            }
        }
    }

    pub(super) fn can_validate(&self, c: &Comparison, i: usize) -> bool {
        let a = &c.attempts[i];
        let key = (c.id, i);
        a.tree.is_some()
            && a.task.is_some()
            && !a
                .task
                .is_some_and(|id| self.chats.get(&id).is_some_and(|chat| chat.busy))
            && self.comparison.results.ready(&key)
            && !self.comparison.results.busy(&key)
    }

    fn attempt_card(
        &self,
        ui: &mut Ui,
        project: &Project,
        comparison: &Comparison,
        side: usize,
    ) -> Option<Intent> {
        let attempt = &comparison.attempts[side];
        let key = (comparison.id, side);
        let creating = self
            .comparison
            .tree
            .as_ref()
            .is_some_and(|(pending, _)| *pending == key);
        let meta = attempt.task.and_then(|id| project.sessions.get(&id));
        let history = meta.and_then(|meta| meta.chat.as_ref());
        let conversation = attempt.task.and_then(|id| self.chats.get(&id));
        let status = history.map(|history| {
            conversation
                .map_or_else(
                    || Conversation::saved_status(history),
                    |conversation| conversation.status(history),
                )
                .0
        });
        let selected = comparison.selected == Some(side);
        let has_messages = history.is_some_and(|history| !history.messages.is_empty());
        let can_start = !self.comparison.creating_worktree()
            && !conversation.is_some_and(|chat| chat.busy)
            && (!has_messages
                || history.is_none_or(|history| history.outcome != Some(chat::Outcome::Completed)));
        let confirming = self.comparison.confirm_b == Some(key);
        let mut intent = None;
        let frame = style::settings_card(ui);
        let frame = if selected {
            frame.stroke((1., style::accent(!ui.visuals().dark_mode)))
        } else {
            frame
        };
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                style::eyebrow(ui, &format!("TENTATIVA {}", SIDES[side]));
                if selected {
                    let color = style::accent(!ui.visuals().dark_mode);
                    ui.label(RichText::new("Selecionada").strong().color(color));
                }
            });
            ui.label(RichText::new(&attempt.caption).font(style::title_font(20.)));
            if let Some(tree) = &attempt.tree {
                let branch = RichText::new(&tree.branch).monospace();
                ui.add(egui::Label::new(branch).truncate())
                    .on_hover_text(&tree.branch);
                let path = tree.dir.display().to_string();
                let caption = RichText::new(&path).small().weak();
                ui.add(egui::Label::new(caption).truncate())
                    .on_hover_text(path);
            }
            let status = if creating {
                "Criando pasta isolada…"
            } else {
                status.unwrap_or("Ainda não iniciada")
            };
            ui.label(status);
            if let Some(error) = &attempt.issue {
                ui.colored_label(ui.visuals().warn_fg_color, error);
            }
            if let Some(history) = history {
                let duration = history
                    .messages
                    .iter()
                    .rev()
                    .find_map(|message| message.reply_duration_ms);
                let total = history.meter.total;
                let (label, value) = crate::ui::conversation::meter::billing(total);
                ui.horizontal_wrapped(|ui| {
                    if let Some(ms) = duration {
                        ui.weak(format!("Última resposta · {}", elapsed(ms)));
                    }
                    let partial = if total.partial
                        && (total.usd_micros.is_some() || total.credit_micros.is_some())
                    {
                        " · parcial"
                    } else {
                        ""
                    };
                    ui.weak(format!("{label} · {value}{partial}"));
                });
            }
            ui.horizontal_wrapped(|ui| {
                if let Some(id) = attempt.task.filter(|_| meta.is_some())
                    && ui.button("Abrir tarefa").clicked()
                {
                    intent = Some(Intent::Open(id));
                }
                if can_start && !confirming {
                    let label = if has_messages {
                        "Tentar novamente"
                    } else if side == 0 {
                        "Iniciar A"
                    } else {
                        "Iniciar B…"
                    };
                    if style::primary(ui, label, true).clicked() {
                        intent = Some(if side == 0 {
                            Intent::Run(side)
                        } else {
                            Intent::ConfirmB
                        });
                    }
                }
                if !selected && has_messages && ui.button("Selecionar tentativa").clicked() {
                    intent = Some(Intent::Pick(side));
                }
                if selected
                    && let Some(id) = attempt.task.filter(|_| meta.is_some())
                    && ui.button("Integrar branch…").clicked()
                {
                    intent = Some(Intent::Integrate(id));
                }
            });
            if confirming {
                let message = format!(
                    "Iniciar {} usará a cota deste perfil e poderá gerar cobrança. \
                     O objetivo e o commit base serão os mesmos de A.",
                    attempt.caption,
                );
                ui.colored_label(ui.visuals().warn_fg_color, message);
                ui.horizontal_wrapped(|ui| {
                    if style::primary(ui, "Confirmar e iniciar B", !creating).clicked() {
                        intent = Some(Intent::Run(1));
                    }
                    if ui.button("Voltar").clicked() {
                        intent = Some(Intent::CancelB);
                    }
                });
            }
            if attempt.tree.is_none() {
                return;
            }
            ui.separator();
            let snapshot = self.comparison.snapshots.get(&key);
            if let Some(check) = &attempt.validation {
                let results = &self.comparison.results;
                let record = results.observation(&key).map(|evidence| &evidence.record);
                let current = snapshot.and_then(|result| result.as_ref().ok());
                validation_result(ui, check, results.busy(&key), record, current);
            } else {
                ui.weak("Ainda não validada.");
            }
            ui.horizontal_wrapped(|ui| {
                let validate = ui.add_enabled(
                    self.can_validate(comparison, side),
                    style::secondary("Validar"),
                );
                if validate.clicked() {
                    intent = Some(Intent::Check(side));
                }
                if let Some(task) = self.comparison.results.terminal(&key)
                    && self.sessions.contains_key(&task)
                    && ui.button("Ver terminal").clicked()
                {
                    intent = Some(Intent::Open(task));
                }
            });
            ui.separator();
            let reading = self
                .comparison
                .reads
                .iter()
                .any(|(pending, _)| *pending == key);
            let label = if reading {
                "Lendo arquivos…"
            } else {
                "Atualizar arquivos"
            };
            if ui.add_enabled(!reading, style::secondary(label)).clicked() {
                intent = Some(Intent::Read(side));
            }
            match snapshot {
                None => {
                    ui.weak("Consulte os arquivos locais em relação à base comum.");
                }
                Some(Err(error)) => {
                    ui.colored_label(ui.visuals().warn_fg_color, error);
                }
                Some(Ok(snapshot)) => {
                    ui.strong(format!(
                        "{} arquivo(s) em relação à base",
                        snapshot.patches.len()
                    ));
                }
            }
        });
        intent
    }
}

fn validation_result(
    ui: &mut Ui,
    check: &Validation,
    live: bool,
    record: Option<&evidence::Record>,
    current: Option<&Snapshot>,
) {
    let (message, color) = match (&check.error, check.code, live) {
        (Some(error), _, _) => (
            format!("Validação interrompida · {error}"),
            ui.visuals().error_fg_color,
        ),
        (None, Some(0), _) => ("Validação passou · código 0".into(), positive(ui)),
        (None, Some(code), _) => (
            format!("Validação falhou · código {code}"),
            ui.visuals().error_fg_color,
        ),
        (None, None, true) => {
            let label = if record.is_some_and(|record| record.started_at.is_some()) {
                "Validação em execução"
            } else {
                "Validação na fila"
            };
            (label.into(), ui.visuals().text_color())
        }
        (None, None, false) => (
            "Validação sem resultado registrado após reabrir".into(),
            ui.visuals().text_color(),
        ),
    };
    ui.label(RichText::new(message).strong().color(color));
    let label = if check.ticket.is_some() {
        "Checkout ao iniciar"
    } else {
        "Checkout ao solicitar"
    };
    if !check.head.is_empty() {
        ui.weak(format!(
            "{label} · {} · {}",
            short(&check.head),
            short(&check.fingerprint)
        ));
    }
    if let Some(error) = record.and_then(|record| record.capture_error.as_deref()) {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("Checkout indisponível · {error}"),
        );
    }
    if let Some((wait, run)) = record.and_then(|record| Some((record.wait_ms?, record.run_ms?))) {
        ui.weak(format!(
            "Execução · {}   Espera · {}",
            elapsed(run),
            elapsed(wait)
        ));
    } else if let Some(ms) = check.elapsed_ms {
        ui.weak(format!("Tempo com espera · {}", elapsed(ms)));
    }
    if !check.fingerprint.is_empty()
        && current.is_some_and(|snapshot| snapshot.fingerprint != check.fingerprint)
    {
        let warning = if check.ticket.is_some() {
            "Arquivos mudaram desde o início da validação. Valide novamente."
        } else {
            "Arquivos mudaram desde a solicitação. Valide novamente."
        };
        ui.colored_label(ui.visuals().warn_fg_color, warning);
    }
}

fn positive(ui: &Ui) -> egui::Color32 {
    if ui.visuals().dark_mode {
        egui::Color32::from_rgb(134, 212, 167)
    } else {
        egui::Color32::from_rgb(37, 109, 68)
    }
}

fn short(s: &str) -> &str {
    s.get(..12).unwrap_or(s)
}
fn elapsed(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{} s", ms / 1000)
    } else {
        format!("{} min {} s", ms / 60000, (ms / 1000) % 60)
    }
}

fn comparison_blocker(form: &Draft, agents: &[&crate::agents::Agent]) -> Option<&'static str> {
    if !form.base.as_ref().is_some_and(Result::is_ok) {
        return Some("Aguarde uma base Git válida para iniciar.");
    }
    if agents.len() < 2 {
        return Some("Configure dois perfis de conversa em Agentes locais.");
    }
    if form
        .profiles
        .iter()
        .any(|id| !agents.iter().any(|a| a.id == *id))
    {
        return Some("Selecione um perfil disponível para cada tentativa.");
    }
    if form.profiles[0] == form.profiles[1] {
        return Some("Escolha perfis diferentes para A e B.");
    }
    input_blocker(&form.objective, &form.recipe.command)
}

fn input_blocker(objective: &str, command: &str) -> Option<&'static str> {
    let objective = objective.trim();
    if objective.is_empty() {
        return Some("Descreva o objetivo das duas tentativas.");
    }
    if objective.len() > chat::MAX_PROMPT_BYTES {
        return Some("Reduza o objetivo para até 64 kB.");
    }
    if command.trim().is_empty() {
        return Some("Informe o comando que validará as duas tentativas.");
    }
    None
}

fn attempt_profile(ui: &mut Ui, agents: &[&crate::agents::Agent], profile: &mut String, i: usize) {
    let selected = agents.iter().find(|a| a.id == *profile);
    style::settings_card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            if let Some(agent) = selected {
                style::cli_icon(ui, &agent.family, &agent.caption());
            }
            ui.label(RichText::new(format!("Tentativa {}", SIDES[i])).font(style::title_font(17.)));
            ui.weak(if i == 0 {
                "Inicia primeiro"
            } else {
                "Exige confirmação"
            });
        });
        ui.add_space(4.);
        egui::ComboBox::from_id_salt(("compare-agent", i))
            .width(ui.available_width())
            .truncate()
            .selected_text(selected.map_or_else(|| "Escolher perfil".into(), |a| a.caption()))
            .show_ui(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                for agent in agents {
                    ui.selectable_value(profile, agent.id.clone(), agent.caption());
                }
            });
    });
}

fn form_ui(
    ui: &mut Ui,
    form: &mut Draft,
    project: &Project,
    catalog: &crate::agents::Catalog,
) -> Option<Intent> {
    let agents: Vec<_> = catalog
        .agents
        .iter()
        .filter(|a| Adapter::for_agent(a).is_some())
        .collect();
    // Discovery may complete after the form is open. Never replace an explicit choice.
    for i in 0..2 {
        if form.profiles[i].is_empty()
            && let Some(agent) = agents.iter().find(|a| a.id != form.profiles[1 - i])
        {
            form.profiles[i] = agent.id.clone();
        }
    }
    let mut intent = None;
    style::page_column(ui, 960., |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Nova comparação").font(style::title_font(25.)));
            ui.weak(project.name())
                .on_hover_text(project.dir.display().to_string());
            if let Some(Ok((base, _))) = &form.base {
                ui.label(
                    RichText::new(format!("Base · {}", short(base.commit())))
                        .monospace()
                        .color(style::accent(!ui.visuals().dark_mode)),
                )
                .on_hover_text(base.commit());
            }
        });
        ui.weak(
            "As duas tentativas partem do mesmo commit, cada uma em sua própria pasta e branch.",
        );
        match &form.base {
            Some(Ok((_, true))) => {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Há alterações locais. Só o conteúdo do commit entra nas tentativas.",
                );
            }
            Some(Err(error)) => {
                ui.colored_label(ui.visuals().warn_fg_color, error);
                if ui.button("Consultar base novamente").clicked() {
                    let dir = project.dir.clone();
                    form.lookup = Some(job(ui.ctx(), move || Base::inspect(&dir)));
                    form.base = None;
                }
            }
            None => {
                ui.weak("Conferindo o commit do projeto…");
            }
            _ => {}
        }
        ui.add_space(14.);
        style::section_title(ui, style::Icon::Compare, "Objetivo comum");
        ui.add(
            egui::TextEdit::multiline(&mut form.objective)
                .id_salt("comparison-objective")
                .desired_width(f32::INFINITY)
                .desired_rows(3)
                .margin(egui::Margin::same(9))
                .hint_text("O que as duas tentativas devem entregar?"),
        );
        ui.add_space(8.);
        if ui.available_width() >= 680. {
            ui.columns(2, |cols| {
                for (i, col) in cols.iter_mut().enumerate() {
                    attempt_profile(col, &agents, &mut form.profiles[i], i);
                }
            });
        } else {
            for (i, profile) in form.profiles.iter_mut().enumerate() {
                attempt_profile(ui, &agents, profile, i);
            }
        }
        ui.add_space(10.);
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                style::section_title(ui, style::Icon::Queue, "Validação comum");
                let recipes = project
                    .recipes
                    .iter()
                    .filter(|r| r.kind == Kind::Validation);
                if recipes.clone().next().is_some() {
                    egui::ComboBox::from_id_salt("comparison-recipe")
                        .selected_text("Usar receita do projeto…")
                        .show_ui(ui, |ui| {
                            for recipe in recipes {
                                if ui
                                    .selectable_label(form.recipe == *recipe, &recipe.name)
                                    .clicked()
                                {
                                    form.recipe = recipe.clone();
                                }
                            }
                        });
                }
            });
            ui.add_space(5.);
            ui.label("Pasta relativa");
            ui.add(
                egui::TextEdit::singleline(&mut form.recipe.folder)
                    .desired_width(f32::INFINITY)
                    .hint_text("Deixe em branco para usar a raiz de cada tarefa"),
            );
            ui.label("Comando · /bin/sh");
            ui.add(
                egui::TextEdit::multiline(&mut form.recipe.command)
                    .code_editor()
                    .desired_rows(1)
                    .desired_width(f32::INFINITY)
                    .hint_text("Exemplo: cargo test"),
            );
            ui.weak("A fila só executa o comando quando você clicar em Validar.");
        });
        ui.add_space(8.);
        let blocker = comparison_blocker(form, &agents);
        ui.horizontal_wrapped(|ui| {
            if style::primary(ui, "Criar e iniciar A", blocker.is_none()).clicked() {
                intent = Some(Intent::Create);
            }
            if !project.comparisons.is_empty() && ui.button("Voltar").clicked() {
                intent = Some(Intent::Back);
            }
            if let Some(reason) = blocker {
                ui.weak(reason);
            }
        });
        ui.add_space(10.);
    });
    intent
}

#[cfg(test)]
mod tests {
    use super::{chat, input_blocker};

    #[test]
    fn comparison_requires_both_objective_and_validation_command() {
        assert!(input_blocker(" \n ", "cargo test").is_some());
        assert!(input_blocker("Corrigir a busca", "  \t").is_some());
        assert!(input_blocker(" Corrigir a busca ", "cargo test").is_none());
    }

    #[test]
    fn comparison_limit_counts_the_trimmed_utf8_bytes() {
        let limit = "á".repeat(chat::MAX_PROMPT_BYTES / 2);
        assert!(input_blocker(&format!(" {limit}\n"), "cargo test").is_none());
        assert!(input_blocker(&format!("{limit}a"), "cargo test").is_some());
    }
}
