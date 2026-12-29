use super::{App, style};
use crate::palette;
use eframe::egui::{self, Align, Color32, RichText, vec2};

fn preferences_columns(width: f32) -> bool {
    width >= 790.
}

impl App {
    pub(super) fn preferences(&mut self, ui: &mut egui::Ui) {
        style::page_column(ui, 1320., |ui| {
            let width = ui.available_width();
            style::eyebrow(ui, "CONFIGURAÇÃO DO APLICATIVO");
            ui.heading("Preferências");
            ui.weak("Ajuste a aparência, as conexões locais e o teclado do Clodagy.");
            ui.add_space(12.);

            egui::ScrollArea::vertical()
                .id_salt("preferences-page")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let content_width = ui.available_width();
                    if preferences_columns(width) {
                        let gap = 16.;
                        let left = ((content_width - gap) * 0.46).min(600.);
                        let right = content_width - left - gap;
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            ui.allocate_ui_with_layout(
                                vec2(left, 0.),
                                egui::Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(left);
                                    self.display_preferences(ui);
                                },
                            );
                            ui.allocate_ui_with_layout(
                                vec2(right, 0.),
                                egui::Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(right);
                                    self.keyboard_preferences(ui);
                                },
                            );
                        });
                    } else {
                        self.display_preferences(ui);
                        ui.add_space(10.);
                        self.keyboard_preferences(ui);
                    }
                    ui.add_space(12.);
                });
        });
    }

    fn display_preferences(&mut self, ui: &mut egui::Ui) {
        card(ui, "Aparência", style::Icon::Sun, |ui| {
            ui.label("Tema do aplicativo");
            ui.horizontal_wrapped(|ui| {
                let current = (!self.state.follow_system_theme).then_some(self.state.light);
                for (label, light) in [
                    ("Seguir o sistema", None),
                    ("Claro", Some(true)),
                    ("Escuro", Some(false)),
                ] {
                    if ui.add(choice(label, current == light)).clicked() && current != light {
                        self.state.follow_system_theme = light.is_none();
                        if let Some(light) = light {
                            self.state.light = light;
                        }
                        self.dirty = true;
                        ui.ctx().request_repaint();
                    }
                }
            });
        });
        ui.add_space(7.);

        self.remote_preferences(ui);
        ui.add_space(7.);

        card(ui, "Aparência do terminal", style::Icon::Workspace, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Fonte para novas sessões");
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    self.dirty |= slider(
                        ui,
                        egui::Slider::new(&mut self.state.font, 10.0..=28.0)
                            .step_by(1.)
                            .fixed_decimals(0)
                            .suffix(" pt"),
                        "Tamanho da fonte do terminal",
                    );
                });
            });
            terminal_preview(ui, self.state.font);
            ui.add_space(4.);
            if ui.button("Terminais persistentes").clicked() {
                self.open_terminals(ui.ctx());
            }
        });
        ui.add_space(7.);

        card(ui, "Sessões de terminal", style::Icon::Clock, |ui| {
            ui.label("Histórico de rolagem para novas sessões");
            self.dirty |= slider(
                ui,
                egui::Slider::new(&mut self.state.history, 0..=10_000).suffix(" linhas"),
                "Linhas de histórico por nova sessão",
            );
            ui.small("Use 0 para desativar a rolagem de histórico.");
        });
        ui.add_space(7.);
        card(ui, "Privacidade", style::Icon::Settings, |ui| {
            self.dirty |= ui
                .checkbox(
                    &mut self.state.hide_notification_names,
                    "Ocultar nomes nos avisos do Linux",
                )
                .changed();
            ui.small("Os novos avisos mostram o estado da tarefa ou equipe sem identificar o projeto ou o trabalho.");
        });
    }

    fn remote_preferences(&mut self, ui: &mut egui::Ui) {
        card(ui, "Acesso remoto", style::Icon::Preview, |ui| {
            ui.label("Acompanhe as conversas pelo navegador do celular.");
            if let Some(server) = &mut self.remote {
                ui.small(server.tunnel_status());
                let private = server.private_link();
                let stop = ui
                    .horizontal_wrapped(|ui| {
                        if let Some(link) = private.as_ref()
                            && ui.button("Copiar link privado").clicked()
                        {
                            ui.ctx().copy_text(link.clone());
                        }
                        if ui.button("Abrir painel neste PC").clicked() {
                            ui.ctx()
                                .open_url(egui::OpenUrl::new_tab(server.local_link()));
                        }
                        style::destructive(ui, "Desativar").clicked()
                    })
                    .inner;
                if private.is_some() {
                    ui.small("Abra no celular conectado à mesma rede Tailscale.");
                } else {
                    ui.hyperlink_to(
                        "Configurar o Tailscale",
                        "https://tailscale.com/docs/install",
                    );
                }

                scope_note(
                    ui,
                    "ESCOPO DO LINK",
                    "Quem tem o link pode acessar as conversas. Quando a opção de equipe está ativa, também pode aprovar ou recusar etapas, emitir pareceres e parar lotes.",
                );
                let mut control = server.team_control.enabled();
                if ui
                    .checkbox(&mut control, "Permitir decisões de equipe pelo celular")
                    .changed()
                {
                    server.team_control.set_enabled(control);
                }
                ui.small("A permissão termina ao desativar o acesso ou fechar o Clodagy.");
                if self.remote_fixed.is_some() {
                    ui.small("Este link está salvo e volta a funcionar ao reabrir o Clodagy.");
                } else if private.is_some()
                    && ui
                        .button("Salvar link para reabrir depois")
                        .on_hover_text(
                            "Guarda o endereço e ativa o acesso remoto ao abrir o Clodagy.",
                        )
                        .clicked()
                {
                    self.save_remote_link();
                }
                if stop {
                    self.disable_remote();
                }
            } else {
                ui.small("Use o Tailscale no computador e no celular para gerar um link privado.");
                if style::primary(ui, "Ativar acesso remoto", true).clicked() {
                    self.activate_remote(ui.ctx());
                }
                if self.remote_fixed.is_some() {
                    ui.small("Há um link salvo, mas ele não está ativo nesta sessão.");
                    if style::destructive(ui, "Revogar link salvo").clicked() {
                        self.disable_remote();
                    }
                }
            }
            if let Some(error) = &self.remote_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        });
    }

    pub(super) fn restore_remote(&mut self, ctx: &egui::Context) {
        match crate::remote::FixedLink::load(&self.store.root) {
            Ok(Some(link)) => {
                self.remote_fixed = Some(link);
                self.activate_remote(ctx);
            }
            Ok(None) => {}
            Err(error) => self.remote_error = Some(format!("Falha ao ler o link salvo ({error}).")),
        }
    }

    pub(super) fn activate_remote(&mut self, ctx: &egui::Context) {
        self.remote_error = match crate::remote::Server::start(ctx, self.remote_fixed.as_ref()) {
            Ok(server) => {
                self.remote = Some(server);
                None
            }
            Err(error)
                if self.remote_fixed.is_some() && error.kind() == std::io::ErrorKind::AddrInUse =>
            {
                Some("A porta do link salvo está ocupada. Libere a porta e tente novamente.".into())
            }
            Err(error) => Some(format!("Falha ao iniciar o painel local ({error}).")),
        };
    }

    fn save_remote_link(&mut self) {
        let Some(link) = self
            .remote
            .as_ref()
            .and_then(crate::remote::Server::fixed_link)
        else {
            return;
        };
        self.remote_error = match link.save(&self.store.root) {
            Ok(()) => {
                self.remote_fixed = Some(link);
                None
            }
            Err(error) => Some(format!("Falha ao guardar o link fixo ({error}).")),
        };
    }

    fn disable_remote(&mut self) {
        self.remote = None;
        self.remote_error = match crate::remote::FixedLink::revoke(&self.store.root) {
            Ok(()) => {
                self.remote_fixed = None;
                None
            }
            Err(error) => Some(format!(
                "Acesso interrompido. O link salvo pode voltar ao reabrir, pois a revogação falhou ({error})."
            )),
        };
    }

    fn keyboard_preferences(&mut self, ui: &mut egui::Ui) {
        card(ui, "Atalhos de teclado", style::Icon::Keyboard, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(&mut self.state.shortcuts, "Atalhos globais do aplicativo")
                    .on_hover_text("Ativa ou desativa os comandos Ctrl+Alt do Clodagy")
                    .changed()
                {
                    self.dirty = true;
                }
                ui.small("Comandos Ctrl+Alt");
            });
            ui.add_space(5.);
            ui.separator();

            let key = ui.make_persistent_id("shortcut-group");
            let mut group = ui.data(|data| data.get_temp::<ShortcutGroup>(key).unwrap_or_default());
            ui.horizontal_wrapped(|ui| {
                for tab in ShortcutGroup::ALL {
                    if ui.add(choice(tab.title(), group == tab)).clicked() {
                        group = tab;
                        ui.data_mut(|data| data.insert_temp(key, tab));
                    }
                }
            });
            ui.add_space(6.);
            ui.horizontal(|ui| {
                style::eyebrow(ui, group.title());
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.small(format!("{} atalhos", group.commands().len()));
                });
            });
            ui.add_space(3.);
            shortcut_columns(ui, group.commands());
        });
    }
}

fn shortcut_columns(ui: &mut egui::Ui, commands: &[(&'static str, &'static str)]) {
    let width = ui.available_width();
    if width < 610. {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            for (index, &(label, keys)) in commands.iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                shortcut_row(ui, label, keys);
            }
        });
        return;
    }

    let gap = 12.;
    let column_width = (width - gap) / 2.;
    for row in commands.chunks(2) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (label, keys) in row {
                ui.allocate_ui_with_layout(
                    vec2(column_width, 0.),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(column_width);
                        shortcut_row(ui, label, keys);
                    },
                );
            }
        });
        ui.add_space(3.);
    }
}

fn scope_note(ui: &mut egui::Ui, title: &str, body: &str) {
    let light = !ui.visuals().dark_mode;
    ui.add_space(7.);
    egui::Frame::new()
        .fill(
            ui.visuals()
                .warn_fg_color
                .gamma_multiply(if light { 0.07 } else { 0.09 }),
        )
        .stroke((1., style::line(light)))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .corner_radius(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            style::eyebrow(ui, title);
            ui.add_space(2.);
            ui.label(body);
        });
}

fn card(ui: &mut egui::Ui, label: &str, icon: style::Icon, content: impl FnOnce(&mut egui::Ui)) {
    let light = !ui.visuals().dark_mode;
    style::settings_card(ui)
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(32., 32.), egui::Sense::hover());
                ui.painter().rect_filled(
                    rect,
                    8.,
                    if light {
                        style::rail(true)
                    } else {
                        style::surface(false)
                    },
                );
                style::draw_icon(ui.painter(), rect.center(), icon, style::muted(light));
                ui.label(RichText::new(label).font(style::title_font(18.)));
            });
            ui.separator();
            content(ui);
        });
}

fn choice(label: &str, selected: bool) -> egui::Button<'_> {
    egui::Button::new(label)
        .selected(selected)
        .min_size(vec2(0., 34.))
        .corner_radius(7)
}

fn slider(ui: &mut egui::Ui, slider: egui::Slider<'_>, label: &str) -> bool {
    let width = ui.available_width();
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = (width - 116.).clamp(60., 280.);
        ui.spacing_mut().slider_rail_height = 5.;
        let light = !ui.visuals().dark_mode;
        ui.visuals_mut().selection.bg_fill = if light {
            Color32::from_gray(143)
        } else {
            Color32::from_gray(104)
        };
        ui.add(slider.trailing_fill(true))
            .on_hover_text(label)
            .changed()
    })
    .inner
}

fn terminal_preview(ui: &mut egui::Ui, font_size: f32) {
    let light = !ui.visuals().dark_mode;
    let color = |index| {
        let [r, g, b] = palette::rgb(index);
        Color32::from_rgb(r, g, b)
    };
    ui.add_space(2.);
    egui::Frame::new()
        .fill(color(257))
        .stroke((1., style::line(light)))
        .corner_radius(8)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Prévia da fonte")
                    .size(12.)
                    .color(Color32::from_gray(178)),
            );
            ui.add(
                egui::Label::new(
                    RichText::new("$ echo Olá!")
                        .monospace()
                        .size(font_size)
                        .color(color(258)),
                )
                .truncate(),
            );
            ui.add(
                egui::Label::new(
                    RichText::new("Olá!")
                        .monospace()
                        .size(font_size)
                        .color(color(256)),
                )
                .truncate(),
            );
        });
}

fn shortcut_row(ui: &mut egui::Ui, label: &str, keys: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 9.;
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let light = !ui.visuals().dark_mode;
            egui::Frame::new()
                .fill(if light {
                    style::rail(true)
                } else {
                    style::surface(false)
                })
                .stroke((1., style::line(light)))
                .inner_margin(egui::Margin::symmetric(7, 3))
                .corner_radius(6)
                .show(ui, |ui| {
                    ui.label(RichText::new(keys).monospace().size(12.));
                });
            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(label).size(14.)).wrap());
            });
        });
    });
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum ShortcutGroup {
    #[default]
    Workspace,
    Conversation,
    Terminal,
}
impl ShortcutGroup {
    const ALL: [Self; 3] = [Self::Workspace, Self::Conversation, Self::Terminal];

    fn title(self) -> &'static str {
        match self {
            Self::Workspace => "Área de trabalho",
            Self::Conversation => "Conversa",
            Self::Terminal => "Terminal",
        }
    }

    fn commands(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Workspace => &[
                ("Painel e relatórios", "Ctrl+Alt+1"),
                ("Histórico Git da tarefa", "Ctrl+Alt+Z"),
                ("Buscar em todos os projetos", "Ctrl+Alt+K"),
                ("Abrir pendências", "Ctrl+Alt+I"),
                ("Fila de validações", "Ctrl+Alt+U"),
                ("Comparar tentativas", "Ctrl+Alt+M"),
                ("Equipes e execuções", "Ctrl+Alt+E"),
                ("Terminais persistentes", "Ctrl+Alt+S"),
                ("Receitas do projeto", "Ctrl+Alt+L"),
                ("Ir à próxima decisão", "Ctrl+Alt+D"),
                ("Abrir projeto", "Ctrl+Alt+O"),
                ("Nova sessão de terminal", "Ctrl+Alt+T"),
                ("Próxima tarefa", "Ctrl+Alt+N"),
                ("Renomear tarefa", "Ctrl+Alt+R"),
                ("Dividir à direita", "Ctrl+Alt+H"),
                ("Dividir abaixo", "Ctrl+Alt+J"),
                ("Trocar agente da tarefa", "Ctrl+Alt+G"),
                ("Fechar aba", "Ctrl+Alt+W"),
                ("Abrir Agentes locais", "Ctrl+Alt+A"),
                ("Abrir Preferências", "Ctrl+Alt+P"),
                ("Voltar à área de trabalho", "Ctrl+Alt+B"),
                ("Sair do Clodagy", "Ctrl+Alt+Q"),
            ],
            Self::Conversation => &[
                ("Enviar mensagem", "Ctrl+Enter"),
                ("Buscar uma skill no rascunho vazio", "/"),
            ],
            Self::Terminal => &[
                ("Interromper a CLI", "Ctrl+C"),
                ("Copiar seleção", "Ctrl+Shift+C"),
                ("Colar", "Ctrl+V / Ctrl+Shift+V"),
                ("Subir no histórico", "Shift+PageUp"),
                ("Descer no histórico", "Shift+PageDown"),
                (
                    "Selecionar texto com a CLI capturando o mouse",
                    "Shift + arrastar",
                ),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn preference_columns_collapse_before_controls_get_too_narrow() {
        assert!(!preferences_columns(500.));
        assert!(!preferences_columns(789.));
        assert!(preferences_columns(790.));
        assert!(preferences_columns(1320.));
    }

    #[test]
    fn shortcut_groups_have_names_and_no_duplicate_bindings() {
        let mut titles = HashSet::new();
        for group in ShortcutGroup::ALL {
            assert!(titles.insert(group.title()));
            assert!(!group.commands().is_empty());
            let mut keys = HashSet::new();
            for (label, binding) in group.commands() {
                assert!(!label.trim().is_empty());
                assert!(keys.insert(binding), "duplicate shortcut: {binding}");
            }
        }
    }
}
