//! Import is an isolated draft. Reading a skill never starts a model, saves a
//! template, edits a conversation or runs the scripts shipped with the skill.
use super::*;
use crate::team::{
    assisted,
    plan::{self, Level, Mode, Options},
    skill::{self, Skill, workflow},
};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TryRecvError},
    },
};

pub(super) fn label(path: &Path) -> String {
    path.parent()
        .and_then(Path::file_name)
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub(super) enum Action {
    Stay,
    Cancel,
    Use(Template),
}

enum Loaded {
    List(Vec<PathBuf>),
    Skill(Skill, Vec<workflow::Route>),
    Suggestion(Template),
}

struct Job {
    cancelled: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<Loaded, String>>,
    status: &'static str,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

#[derive(Default)]
pub(super) struct Wizard {
    list: Vec<PathBuf>,
    project: PathBuf,
    filter: String,
    focus: bool,
    job: Option<Job>,
    skill: Option<Arc<Skill>>,
    options: Options,
    profile: String,
    error: Option<String>,
    assisted: bool,
    planner: String,
    draft: Option<Result<Template, String>>,
    selected: usize,
    documented: Vec<workflow::Route>,
    document_mode: usize,
    document_stage: usize,
}

fn profiles(catalog: &Catalog) -> impl Iterator<Item = &Agent> {
    catalog.agents.iter().filter(|a| {
        matches!(a.family.as_str(), "claude" | "codex" | "agy") && Adapter::for_agent(a).is_some()
    })
}

impl Wizard {
    pub(super) fn new(ctx: &egui::Context, dir: &Path, profile: &str) -> Self {
        let mut wizard = Self {
            project: dir.into(),
            profile: profile.into(),
            focus: true,
            ..Default::default()
        };
        wizard.scan(ctx);
        wizard
    }

    fn start(
        &mut self,
        ctx: &egui::Context,
        status: &'static str,
        work: impl FnOnce(&AtomicBool) -> Result<Loaded, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);
        let repaint = ctx.clone();
        self.error = None;
        self.job = None;
        match std::thread::Builder::new()
            .name("team-import".into())
            .spawn(move || {
                let _ = tx.send(work(&flag));
                repaint.request_repaint();
            }) {
            Ok(_) => {
                self.job = Some(Job {
                    cancelled,
                    result: rx,
                    status,
                })
            }
            Err(err) => {
                self.error = Some(format!(
                    "Não foi possível abrir a tarefa de importação. {err}"
                ))
            }
        }
    }

    fn scan(&mut self, ctx: &egui::Context) {
        let root = self.project.clone();
        self.start(ctx, "Buscando skills locais…", move |_| {
            Ok(Loaded::List(skill::discover(&root)))
        });
    }

    pub(super) fn read(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.start(ctx, "Lendo a skill…", move |_| {
            let skill = skill::read(&path)?;
            let documented = if plan::is_bugnaldo(&skill) {
                workflow::read(&skill)
            } else {
                Vec::new()
            };
            Ok(Loaded::Skill(skill, documented))
        });
    }

    fn poll(&mut self, catalog: &Catalog) {
        let Some(job) = &self.job else { return };
        let result = match job.result.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("A importação foi interrompida.".into()),
            Ok(result) => result,
        };
        self.job = None;
        match result {
            Ok(Loaded::List(list)) => self.list = list,
            Ok(Loaded::Skill(s, documented)) => {
                self.options = Options {
                    mode: if plan::is_bugnaldo(&s) {
                        Mode::Native
                    } else {
                        Mode::Manual
                    },
                    ..Options::default()
                };
                let has_roles =
                    |a: &Agent| s.roles.is_empty() || s.roles.iter().any(|r| r.family == a.family);
                if let Some(a) = profiles(catalog).min_by_key(|a| {
                    (
                        !has_roles(a),
                        a.id != self.profile,
                        a.family != "codex",
                        a.profile.is_some(),
                    )
                }) {
                    self.profile = a.id.clone();
                }
                self.skill = Some(Arc::new(s));
                self.document_mode = documented
                    .iter()
                    .enumerate()
                    .max_by_key(|(i, route)| (route.stages.len(), std::cmp::Reverse(*i)))
                    .map_or(0, |(i, _)| i);
                self.documented = documented;
                self.document_stage = 0;
                self.draft = None;
                self.selected = 0;
                self.assisted = false;
            }
            Ok(Loaded::Suggestion(team)) => {
                self.draft = Some(Ok(team));
                self.selected = 0;
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub(super) fn screen(&self) -> u8 {
        if self.skill.is_none() {
            0
        } else if !self.assisted {
            1
        } else if self.draft.is_none() {
            2
        } else {
            3
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, catalog: &Catalog) -> Action {
        self.poll(catalog);
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Equipes").weak());
            ui.weak("/");
            ui.strong("Importar skill");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                cancel = ui
                    .add(style::secondary("Cancelar"))
                    .on_hover_text("Voltar ao rascunho anterior · Esc")
                    .clicked();
                if self.skill.is_some() && ui.add(style::secondary("Trocar skill")).clicked() {
                    self.job = None;
                    self.skill = None;
                    self.error = None;
                    self.draft = None;
                    self.focus = true;
                    if self.list.is_empty() {
                        self.scan(ui.ctx());
                    }
                }
            });
        });
        if cancel {
            return Action::Cancel;
        }
        ui.add_space(10.);
        if let Some(job) = &self.job {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(job.status);
            });
            if self.assisted && ui.button("Interromper sugestão").clicked() {
                self.job = None;
            }
            return Action::Stay;
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if let Some(skill) = self.skill.clone() {
            self.configure(ui, catalog, &skill)
        } else {
            self.pick(ui);
            Action::Stay
        }
    }

    fn pick(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Escolher uma skill").font(style::title_font(25.)));
        ui.weak("Abra uma skill para revisar as instruções e os perfis. A equipe só será salva no editor.");
        ui.add_space(12.);
        let mut enter = false;
        ui.horizontal(|ui| {
            let field = ui.add(
                TextEdit::singleline(&mut self.filter)
                    .hint_text("Buscar por nome ou colar o caminho de uma pasta ou SKILL.md…")
                    .margin(egui::Margin::symmetric(10, 8))
                    .desired_width((ui.available_width() - 154.).max(100.)),
            );
            if self.focus && !ui.is_sizing_pass() {
                field.request_focus();
                self.focus = false;
            }
            enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            enter |= ui
                .add_enabled(!self.filter.trim().is_empty(), style::secondary("Abrir"))
                .clicked();
            if style::icon_button(ui, style::Icon::Refresh, "Atualizar lista", false).clicked() {
                self.scan(ui.ctx());
            }
        });
        let search = self.filter.trim();
        let q = search.to_lowercase();
        let paths = self
            .list
            .iter()
            .filter(|p| q.is_empty() || p.to_string_lossy().to_lowercase().contains(&q))
            .collect::<Vec<_>>();
        if enter {
            let file = crate::agents::expanded(Path::new(search));
            let path = if file.is_absolute() {
                Some(file)
            } else if search.contains('/') || search == "SKILL.md" {
                Some(self.project.join(file))
            } else if paths.len() == 1
                || paths.first().is_some_and(|p| label(p).to_lowercase() == q)
            {
                paths.first().map(|p| (*p).clone())
            } else {
                None
            };
            if let Some(p) = path {
                self.read(ui.ctx(), p);
                return;
            }
            self.error =
                Some("Escolha uma das skills abaixo ou informe o caminho da pasta.".into());
        }
        ui.add_space(10.);
        ui.horizontal_wrapped(|ui| {
            style::section_title(ui, style::Icon::Folder, "Skills locais");
            ui.weak(format!("{} de {}", paths.len(), self.list.len()));
            if !q.is_empty() && ui.small_button("Limpar busca").clicked() {
                self.filter.clear();
                self.focus = true;
                ui.ctx().request_repaint();
            }
        });
        if paths.is_empty() {
            ui.add_space(6.);
            ui.label(if q.is_empty() {
                "Nenhuma skill encontrada. Cole o caminho completo e clique em Abrir."
            } else {
                "Nenhum resultado na lista. Tente outro nome ou abra o arquivo pelo caminho completo."
            });
            return;
        }
        ui.add_space(5.);
        let mut choice = None;
        egui::ScrollArea::vertical()
            .id_salt(("local-skills", &q))
            .max_height((ui.ctx().screen_rect().height() - 320.).max(124.))
            .auto_shrink([false, true])
            .show_rows(ui, 54., paths.len(), |ui, range| {
                for i in range {
                    let path = paths[i];
                    ui.push_id(path, |ui| {
                        let (rect, res) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 54.),
                            egui::Sense::click(),
                        );
                        let name = label(path);
                        let relative = path.strip_prefix(&self.project).ok();
                        res.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                        });
                        let light = !ui.visuals().dark_mode;
                        let active = res.hovered() || res.has_focus();
                        let p = ui.painter_at(rect);
                        p.rect_filled(
                            rect,
                            8.,
                            if active {
                                ui.visuals().selection.bg_fill
                            } else {
                                style::surface(light)
                            },
                        );
                        style::draw_icon(
                            &p,
                            rect.left_center() + egui::vec2(23., 0.),
                            if relative.is_some() {
                                style::Icon::Workspace
                            } else {
                                style::Icon::Folder
                            },
                            style::accent(light),
                        );
                        for (text, y, font, ink) in [
                            (
                                name,
                                -10.,
                                style::title_font(15.),
                                ui.visuals().strong_text_color(),
                            ),
                            (
                                match relative {
                                    Some(p) => format!("Projeto  ·  {}", p.display()),
                                    None => format!("Computador  ·  {}", path.display()),
                                },
                                10.,
                                egui::FontId::proportional(13.),
                                style::muted(light),
                            ),
                        ] {
                            let galley = p.layout(text, font, ink, f32::INFINITY);
                            p.with_clip_rect(
                                rect.intersect(ui.clip_rect()).shrink2(egui::vec2(7., 0.)),
                            )
                            .galley(
                                rect.left_center() + egui::vec2(46., y - galley.size().y / 2.),
                                galley,
                                ink,
                            );
                        }
                        if res
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(path.display().to_string())
                            .clicked()
                        {
                            choice = Some(path.clone());
                        }
                    });
                }
            });
        if let Some(path) = choice {
            self.read(ui.ctx(), path);
        }
    }

    fn configure(&mut self, ui: &mut Ui, catalog: &Catalog, skill: &Skill) -> Action {
        let bugnaldo = plan::is_bugnaldo(skill);
        let families = skill
            .roles
            .iter()
            .map(|r| r.family.as_str())
            .collect::<BTreeSet<_>>();
        let count = skill
            .roles
            .iter()
            .map(|r| r.name.as_str())
            .collect::<BTreeSet<_>>()
            .len();
        let previous = self.options.clone();
        let old_profile = self.profile.clone();
        let was_assisted = self.assisted;
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::Label::new(RichText::new(&skill.name).font(style::title_font(26.)))
                    .truncate(),
            )
            .on_hover_text(skill.path.display().to_string());
            if count > 0 {
                ui.weak(format!(
                    "{count} {}  ·  {} {}",
                    if count == 1 { "papel" } else { "papéis" },
                    families.len(),
                    if families.len() == 1 {
                        "formato"
                    } else {
                        "formatos"
                    }
                ));
            }
        });
        ui.add(
            egui::Label::new(
                RichText::new(skill.path.display().to_string())
                    .weak()
                    .small(),
            )
            .truncate(),
        )
        .on_hover_text(skill.path.display().to_string());
        ui.add_space(10.);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 31.;
            if bugnaldo {
                for (mode, label) in [
                    (Mode::Native, "Fluxo completo"),
                    (Mode::Implement, "Implementar"),
                    (Mode::Qa, "Só QA"),
                    (Mode::Test, "Só testes"),
                ] {
                    if ui
                        .selectable_label(!self.assisted && self.options.mode == mode, label)
                        .clicked()
                    {
                        self.assisted = false;
                        self.options.mode = mode;
                    }
                }
            }
            if ui
                .selectable_label(
                    !self.assisted && self.options.mode == Mode::Manual,
                    if count > 0 { "Por papel" } else { "Manual" },
                )
                .on_hover_text("Criar etapas editáveis a partir dos arquivos locais")
                .clicked()
            {
                self.assisted = false;
                self.options.mode = Mode::Manual;
            }
            if ui
                .selectable_label(self.assisted, "Sugerir com IA…")
                .on_hover_text("Revisar o texto antes de consultar uma CLI local")
                .clicked()
            {
                self.assisted = true;
            }
            ui.add_space(6.);
            ui.weak("Perfil");
            let caption = profiles(catalog)
                .find(|a| a.id == self.profile)
                .map_or_else(|| "Escolher perfil".into(), Agent::caption);
            egui::ComboBox::from_id_salt("team-import-provider")
                .selected_text(caption)
                .width(192.)
                .truncate()
                .show_ui(ui, |ui| {
                    for a in profiles(catalog) {
                        ui.selectable_value(&mut self.profile, a.id.clone(), a.caption());
                    }
                });
        });
        let Some(agent) = profiles(catalog).find(|a| a.id == self.profile) else {
            ui.label("Selecione um perfil local de conversa do Codex, Claude Code ou Antigravity em Agentes.");
            return Action::Stay;
        };
        let implementing = !self.assisted && self.options.mode == Mode::Implement;
        let native = !self.assisted && self.options.mode == Mode::Native;
        if !self.assisted && self.options.mode == Mode::Manual {
            ui.weak(if count == 0 {
                "O texto da skill será a instrução de uma etapa. Você poderá dividir o trabalho no editor."
            } else {
                "Cada papel vira uma etapa em sequência. Revise a ordem e remova os papéis alternativos antes de executar."
            });
        }
        if implementing || (!self.assisted && self.options.mode == Mode::Qa) {
            ui.add_space(8.);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().interact_size.y = 28.;
                if implementing {
                    ui.weak("Desenvolvedor");
                    let mut dev = if self.options.high_risk {
                        Level::Senior
                    } else {
                        self.options.level
                    };
                    ui.add_enabled_ui(!self.options.high_risk, |ui| {
                        ui.horizontal(|ui| {
                            for (level, name) in [
                                (Level::Junior, "Júnior"),
                                (Level::Pleno, "Pleno"),
                                (Level::Senior, "Sênior"),
                            ] {
                                if ui.selectable_value(&mut dev, level, name).clicked() {
                                    self.options.level = dev;
                                }
                            }
                        });
                    });
                    ui.checkbox(&mut self.options.high_risk, "Alto risco")
                        .on_hover_text("Selecionar Sênior e incluir uma revisão independente");
                }
                ui.checkbox(&mut self.options.triage, "Triagem")
                    .on_hover_text("Esclarecer requisitos antes do roteiro e da implementação");
                if implementing && agent.family == "codex" {
                    ui.checkbox(&mut self.options.sol, "Dev com Sol médio")
                        .on_hover_text("Usar GPT-6.2 Sol com esforço médio no desenvolvimento");
                }
            });
        }
        if self.options != previous || old_profile != self.profile || was_assisted != self.assisted
        {
            self.error = None;
            self.selected = 0;
            self.draft = None;
        }
        if self.draft.is_none() {
            if self.assisted {
                self.suggest(ui, catalog, skill);
                return Action::Stay;
            }
            self.draft = Some(plan::generate(
                skill,
                &agent.family,
                &agent.id,
                &self.options,
            ));
        }
        ui.add_space(12.);
        let mut revise = false;
        let team = match self.draft.as_ref().unwrap() {
            Ok(team) => team,
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                return Action::Stay;
            }
        };
        if native {
            show_documented_flow(
                ui,
                &self.documented,
                &mut self.document_mode,
                &mut self.document_stage,
            );
            ui.add_space(8.);
            ui.weak("O pedido define o modo que o orquestrador segue na CLI. Acompanhe os agentes na conversa da etapa.");
            return apply_team(ui, team, &skill.path);
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("Fluxo sugerido");
            ui.weak(format!(
                "Conversa principal + {} {}",
                team.steps.len(),
                if team.steps.len() == 1 {
                    "sessão"
                } else {
                    "sessões"
                }
            ));
            if self.assisted && ui.small_button("Rever pedido à IA").clicked() {
                revise = true;
            }
        });
        if revise {
            self.draft = None;
            return Action::Stay;
        }
        ui.add_space(5.);
        if ui.available_width() >= 690. && team.steps.len() > 1 {
            execution::preview(ui, team, &mut self.selected);
        } else {
            ui.horizontal_wrapped(|ui| {
                for (i, step) in team.steps.iter().enumerate() {
                    ui.selectable_value(&mut self.selected, i, format!("{}  {}", i + 1, step.role));
                }
            });
        }
        if implementing {
            let start = if self.options.triage {
                "Após a triagem, desenvolvimento e roteiro podem seguir em paralelo."
            } else {
                "Desenvolvimento e roteiro podem começar juntos."
            };
            let detail = if self.options.high_risk {
                "A revisão não recebe o relato do desenvolvedor."
            } else {
                "A validação usa uma nova sessão de QA."
            };
            ui.weak(format!("{start} {detail}"));
        }
        ui.add_space(9.);
        let step = &team.steps[self.selected];
        let developer = implementing && self.selected == usize::from(self.options.triage);
        let can_switch = !self.assisted
            && self.options.mode != Mode::Manual
            && !developer
            && agent.family == "codex";
        let mut toggle_sol = false;
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                style::eyebrow(ui, &format!("ETAPA {:02}", self.selected + 1));
                ui.label(RichText::new(&step.role).font(style::title_font(18.)));
                if !step.after.is_empty() {
                    ui.weak(format!(
                        "Após {}",
                        step.after
                            .iter()
                            .map(|&i| team.steps[i].role.as_str())
                            .collect::<Vec<_>>()
                            .join(" + ")
                    ));
                }
                if step.requires_approval {
                    ui.colored_label(ui.visuals().warn_fg_color, "Exige liberação");
                }
            });
            ui.horizontal_wrapped(|ui| {
                style::cli_icon(ui, &agent.family, &agent.caption());
                ui.label(executor(step, agent));
                if can_switch {
                    let changed = self.options.sol_roles.contains(&step.role);
                    toggle_sol = ui
                        .small_button(if changed {
                            "Usar perfil da skill"
                        } else {
                            "Usar Sol médio"
                        })
                        .clicked();
                }
            });
            instruction(ui, &step.instruction, self.selected);
        });
        if toggle_sol {
            if !self.options.sol_roles.remove(&step.role) {
                self.options.sol_roles.insert(step.role.clone());
            }
            self.draft = None;
            ui.ctx().request_repaint();
            return Action::Stay;
        }
        ui.add_space(7.);
        if count > 0 {
            egui::CollapsingHeader::new(format!("Ver papéis da skill · {count}"))
                .id_salt("available-roles")
                .show(ui, |ui| {
                    for role in skill.roles.iter().filter(|r| r.family == agent.family) {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(&role.name);
                            ui.weak(role.model.as_deref().unwrap_or("Padrão do perfil"));
                            if let Some(level) = &role.effort {
                                ui.weak(effort_label(level));
                            }
                        });
                    }
                });
        }
        if bugnaldo && !self.assisted && self.options.mode != Mode::Manual {
            ui.weak("Diagrama fixo. Use Fluxo completo para seguir a orquestração e os scripts da skill instalada.");
        } else {
            ui.weak("O editor recebe uma cópia das instruções. Confira modelos, permissões e ferramentas na CLI. Hooks e restrições da skill não são instalados.");
        }
        apply_team(ui, team, &skill.path)
    }

    fn suggest(&mut self, ui: &mut Ui, catalog: &Catalog, skill: &Skill) {
        ui.add_space(12.);
        ui.strong("Sugestão pelo Claude Code local");
        ui.label("O Claude Code pode enviar o nome e o conteúdo de SKILL.md ao provedor e consumir cota. Confira o pedido abaixo. O Clodagy não anexa o projeto nem os arquivos de perfis.");
        let supported = || profiles(catalog).filter(|a| assisted::supported(a));
        let Some(first) = supported().next() else {
            ui.colored_label(ui.visuals().warn_fg_color,"Nenhum perfil compatível para a sugestão. Use a importação local ou configure o Claude Code.");
            return;
        };
        if !supported().any(|a| a.id == self.planner) {
            self.planner = first.id.clone();
        }
        let agent = supported().find(|a| a.id == self.planner).unwrap();
        egui::ComboBox::from_id_salt("skill-planner")
            .width(236.)
            .truncate()
            .selected_text(agent.caption())
            .show_ui(ui, |ui| {
                for a in supported() {
                    ui.selectable_value(&mut self.planner, a.id.clone(), a.caption());
                }
            });
        let request = match assisted::request(skill) {
            Ok(s) => s,
            Err(msg) => {
                ui.colored_label(ui.visuals().error_fg_color, msg);
                return;
            }
        };
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical()
                .max_height(226.)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(&request).wrap().selectable(true));
                });
        });
        ui.weak("A sugestão exige liberação manual em todas as etapas. Nenhuma etapa inicia durante a importação.");
        ui.add_space(8.);
        if style::primary(
            ui,
            "Enviar à CLI e sugerir etapas",
            self.planner == agent.id,
        )
        .clicked()
        {
            let agent = agent.clone();
            let path = catalog.path.clone();
            let target = self.profile.clone();
            self.start(ui.ctx(), "Aguardando a sugestão da CLI…", move |cancel| {
                let reply = assisted::run(&agent, &path, &request, cancel)?;
                assisted::parse(&reply, &target).map(Loaded::Suggestion)
            });
        }
    }
}

fn show_documented_flow(
    ui: &mut Ui,
    routes: &[workflow::Route],
    mode: &mut usize,
    stage: &mut usize,
) {
    ui.strong("Fluxo documentado no SKILL.md");
    if routes.is_empty() {
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong("Orquestração pela skill");
            ui.label("A prévia precisa da tabela de modos do SKILL.md. A CLI pode ler a skill instalada ao executar.");
        });
        return;
    }
    let previous = *mode;
    ui.horizontal_wrapped(|ui| {
        for (i, route) in routes.iter().enumerate() {
            ui.selectable_value(mode, i, &route.title);
        }
    });
    if *mode != previous {
        *stage = 0;
    }
    let route = &routes[*mode];
    if !route.ordered {
        ui.weak("Resumo do modo e da referência indicada pela skill.");
    }
    ui.add_space(5.);
    if ui.available_width() >= 690. {
        ui.push_id(("documented-flow", *mode), |ui| {
            execution::documented_preview(ui, &route.stages, stage);
        });
    }
    ui.add_space(7.);
    style::settings_card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            style::eyebrow(
                ui,
                &format!("ETAPA {} DE {}", *stage + 1, route.stages.len()),
            );
            egui::ComboBox::from_id_salt("documented-stage")
                .truncate()
                .selected_text(&route.stages[*stage].title)
                .show_ui(ui, |ui| {
                    for (i, item) in route.stages.iter().enumerate() {
                        ui.selectable_value(stage, i, format!("{}  {}", i + 1, item.title));
                    }
                });
        });
        ui.add(
            egui::Label::new(crate::chat::excerpt(&route.stages[*stage].detail, 4200))
                .wrap()
                .selectable(true),
        );
        if !route.finish.is_empty()
            && *stage + 1 == route.stages.len()
            && route.finish != route.stages[*stage].detail
        {
            ui.strong("Condição de encerramento");
            ui.add(
                egui::Label::new(crate::chat::excerpt(&route.finish, 4200))
                    .wrap()
                    .selectable(true),
            );
        }
    });
    if !route.references.is_empty() {
        egui::CollapsingHeader::new("Referências deste modo")
            .id_salt(("documented-sources", *mode))
            .show(ui, |ui| {
                for reference in &route.references {
                    ui.add(
                        egui::Label::new(crate::chat::excerpt(reference, 280))
                            .wrap()
                            .selectable(true),
                    );
                }
            });
    }
}

fn apply_team(ui: &mut Ui, team: &Template, path: &Path) -> Action {
    ui.add_space(10.);
    let mut apply = false;
    ui.horizontal_wrapped(|ui| {
        apply = style::primary(ui, "Usar no editor", true).clicked();
        ui.weak("Sem salvar ou iniciar a equipe.");
    });
    if apply {
        let mut copy = team.clone();
        copy.skill_path = Some(path.to_path_buf());
        return Action::Use(copy);
    }
    Action::Stay
}

fn instruction(ui: &mut Ui, text: &str, index: usize) {
    let line = text
        .lines()
        .find(|s| !s.trim().is_empty())
        .unwrap_or_default();
    ui.add(egui::Label::new(RichText::new(line).weak()).truncate());
    egui::CollapsingHeader::new(format!(
        "Conferir instrução · {} caracteres",
        text.chars().count()
    ))
    .id_salt(("import-instruction", index))
    .show(ui, |ui| {
        egui::ScrollArea::vertical()
            .max_height(184.)
            .show(ui, |ui| {
                ui.add(egui::Label::new(text).wrap().selectable(true));
            });
    });
}
