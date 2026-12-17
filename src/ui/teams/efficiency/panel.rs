use super::*;
use crate::ui::style;
use egui::{RichText, Ui};
use std::path::Path;

pub(super) struct Panel {
    limits: Limits,
    agents: Vec<String>,
    run: Option<(usize, Option<u64>, u64)>,
}

impl Control {
    pub(in crate::ui::teams) fn open_limits(
        &mut self,
        limits: Limits,
        steps: &[crate::team::Step],
        run: Option<(usize, Option<u64>, u64)>,
    ) {
        let mut agents = Vec::new();
        for step in steps {
            if !agents.contains(&step.agent) {
                agents.push(step.agent.clone());
            }
        }
        self.panel = Some(Panel {
            limits,
            agents,
            run,
        });
    }
}

fn count<N: egui::emath::Numeric>(ui: &mut Ui, label: &str, value: &mut N, max: N, hint: &str) {
    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            let response = ui.add_sized(
                [96., 30.],
                egui::DragValue::new(value)
                    .range(N::from_f64(0.)..=max)
                    .speed(0.25),
            );
            ui.vertical(|ui| {
                let caption = ui.strong(label);
                response.labelled_by(caption.id);
                ui.weak(hint);
            });
        });
    });
}

impl Panel {
    fn settings(&mut self, ui: &mut Ui, running: usize) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Limites das equipes");
            ui.weak(format!("Em execução agora · {running}"));
        });
        ui.add_space(4.);
        let limits = &mut self.limits;
        count(
            ui,
            "Agentes simultâneos",
            &mut limits.concurrent,
            128,
            "Soma os executores das equipes em todos os projetos. Zero deixa livre.",
        );
        count(
            ui,
            "Rodadas por execução",
            &mut limits.rounds,
            1000,
            "Inclui a primeira rodada, correções e retomadas. Zero deixa livre.",
        );
        count(
            ui,
            "Correções por execução",
            &mut limits.retries,
            8,
            "De 1 a 8 correções supervisionadas. Zero mantém o padrão de 2.",
        );
        count(
            ui,
            "Tokens por execução",
            &mut limits.tokens,
            999_999_999,
            "Pausa novos envios ao atingir o consumo medido. Zero deixa livre.",
        );
        count(
            ui,
            "Pausa preventiva (% da cota usada)",
            &mut limits.warn_percent,
            100,
            "Zero desativa a pausa preventiva. Cota esgotada ainda pausa os envios.",
        );
        ui.add_space(5.);
        ui.weak("Os limites valem a partir do próximo envio. Turnos já iniciados podem ultrapassar o teto. Planejamento, síntese e conversas individuais ficam fora da soma.");
    }

    fn consumption(&self, ui: &mut Ui, run: &Run) {
        let current = Budget::total(run);
        style::settings_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!(
                    "Rodada {} · Correções {}",
                    current.rounds, current.retries
                ));
                ui.weak("·");
                ui.label(current.usage_label());
            });
            if self.limits.tokens > 0 && current.measured > 0 {
                let fraction = current.tokens as f32 / self.limits.tokens as f32;
                ui.add(
                    egui::ProgressBar::new(fraction.min(1.))
                        .desired_height(5.)
                        .fill(if fraction >= 1. {
                            ui.visuals().warn_fg_color
                        } else {
                            style::accent(!ui.visuals().dark_mode)
                        }),
                );
            }
            ui.collapsing("Consumo por etapa desta rodada", |ui| {
                for s in &run.steps {
                    let usage = match s.usage.and_then(|t| t.tokens) {
                        Some(tokens) => format!("{} tokens", number(tokens.total())),
                        None if s.started_task().is_none() => "não iniciada".to_owned(),
                        None => "sem medição".to_owned(),
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&s.role);
                        ui.weak(usage);
                    });
                }
            });
        });
    }
}

impl App {
    pub(in crate::ui) fn team_limits_open(&self) -> bool {
        self.teams.efficiency.panel.is_some()
    }

    fn quota_rows(&mut self, ui: &mut Ui, panel: &Panel) {
        ui.strong("Cota por perfil");
        for id in &panel.agents {
            let Some(agent) = self.catalog.agents.iter().find(|a| &a.id == id) else {
                ui.weak(format!("{id} · perfil indisponível"));
                continue;
            };
            let signal = self.profile_signal(agent);
            let usage = self.profile_usage.entry(id.clone()).or_default();
            let supported = Usage::supported(agent);
            ui.horizontal_wrapped(|ui| {
                ui.label(&agent.name);
                if let Some(q) = &signal {
                    let ink = if policy(q, panel.limits).is_some() {
                        ui.visuals().warn_fg_color
                    } else {
                        ui.visuals().text_color()
                    };
                    ui.colored_label(ink, describe(q));
                } else if !usage.reading() {
                    ui.weak("Sem medição");
                }
                if supported
                    && ui
                        .add_enabled(
                            self.scan.is_none() && !usage.reading(),
                            egui::Button::new(if usage.reading() {
                                "Consultando…"
                            } else {
                                "Consultar cota"
                            }),
                        )
                        .clicked()
                {
                    usage.start(agent, &self.catalog.path, Path::new("/"), ui.ctx());
                }
                if !supported {
                    ui.weak("Consulta indisponível nesta CLI");
                }
            });
            if usage.failed_or_empty() {
                ui.weak("A consulta não retornou uma medição geral atual. Confira os limites do perfil em Agentes locais.");
            }
        }
        ui.weak("A consulta usa a CLI local, sem enviar mensagens. Leituras gerais valem por até 15 minutos ou até a renovação, o que ocorrer antes.");
    }

    pub(in crate::ui) fn team_limits_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut panel) = self.teams.efficiency.panel.take() else {
            return;
        };
        let mut apply = false;
        let mut cancel = false;
        let response = style::modal(ctx, "team-limits").show(ctx, |ui| {
            style::dialog_width(ui, 610.);
            ui.label(RichText::new("Consumo e limites").font(style::title_font(23.)));
            ui.add_space(9.);
            egui::ScrollArea::vertical()
                .id_salt("limits-body")
                .max_height((ctx.screen_rect().height() - 180.).clamp(100., 650.))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if let Some((project, room, parent)) = panel.run
                        && let Some(run) = self
                            .state
                            .projects
                            .get(project)
                            .and_then(|p| p.team_view(room))
                            .filter(|r| r.parent == parent)
                    {
                        panel.consumption(ui, run);
                        ui.add_space(9.);
                    }
                    panel.settings(ui, acceptance::running_workers(&self.state.projects));
                    ui.add_space(7.);
                    ui.separator();
                    self.quota_rows(ui, &panel);
                });
            ui.add_space(11.);
            ui.horizontal_wrapped(|ui| {
                apply = style::primary(ui, "Salvar limites", true).clicked();
                cancel = ui.button("Cancelar").clicked();
                if ui.button("Restaurar padrão").clicked() {
                    panel.limits = Limits::default();
                }
            });
        });
        if apply {
            self.dirty |= self.state.team_limits != panel.limits;
            self.state.team_limits = panel.limits;
            ctx.request_repaint();
        } else if !cancel && !response.should_close() {
            self.teams.efficiency.panel = Some(panel);
        }
    }
}
