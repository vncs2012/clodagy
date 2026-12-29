use super::{App, Page, style};
use crate::agents::Agent;
use eframe::egui::{self, Align2, Color32, FontId, RichText, Stroke, StrokeKind};

fn tool_card(ui: &mut egui::Ui, agent: &Agent, count: usize, selected: bool, width: f32) -> bool {
    let light = !ui.visuals().dark_mode;
    let compact = ui.ctx().screen_rect().height() < 550.;
    let (rect, r) = ui.allocate_exact_size(
        egui::vec2(width, if compact { 58. } else { 112. }),
        egui::Sense::click(),
    );
    r.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            selected,
            &agent.name,
        )
    });
    let p = ui.painter_at(rect);
    let accent = style::accent(light);
    let fill = if selected {
        ui.visuals().selection.bg_fill
    } else if r.hovered() {
        ui.visuals().widgets.hovered.bg_fill
    } else {
        style::surface(light)
    };
    p.rect(
        rect,
        12.,
        fill,
        Stroke::new(
            if selected || r.has_focus() { 1.5 } else { 1. },
            if selected || r.has_focus() {
                accent
            } else {
                style::line(light)
            },
        ),
        StrokeKind::Inside,
    );
    let start = rect.min + egui::vec2(14., 12.);
    style::family_icon(
        &p,
        egui::Rect::from_min_size(start, egui::Vec2::splat(34.)),
        &agent.family,
        light,
    );
    if selected {
        let c = rect.right_top() + egui::vec2(-17., 17.);
        p.circle_filled(c, 7., accent);
        let pen = Stroke::new(
            1.5,
            if light {
                Color32::WHITE
            } else {
                style::rail(false)
            },
        );
        p.line_segment([c + egui::vec2(-3., 0.), c + egui::vec2(-0.5, 2.3)], pen);
        p.line_segment([c + egui::vec2(-0.5, 2.3), c + egui::vec2(3., -2.3)], pen);
    }
    let pos = start
        + if compact {
            egui::vec2(42., -3.)
        } else {
            egui::vec2(0., 43.)
        };
    let name = egui::WidgetText::from(RichText::new(&agent.name).font(style::title_font(17.)))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (rect.right() - pos.x - if compact { 28. } else { 12. }).max(1.),
            egui::TextStyle::Body,
        );
    p.galley(pos, name, ui.visuals().strong_text_color());
    p.text(
        pos + egui::vec2(0., if compact { 21. } else { 26. }),
        Align2::LEFT_TOP,
        format!("{count} {}", if count == 1 { "perfil" } else { "perfis" }),
        FontId::proportional(13.),
        style::muted(light),
    );
    r.on_hover_text(&agent.name)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn onboarding_card(
    ui: &mut egui::Ui,
    icon: style::Icon,
    title: &str,
    detail: &str,
    action: &str,
    primary: bool,
    enabled: bool,
) -> bool {
    let light = !ui.visuals().dark_mode;
    style::settings_card(ui)
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Reserve the actual button width before wrapping the description.
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 40.),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let clicked = if primary {
                        style::primary(ui, action, enabled).clicked()
                    } else {
                        ui.add_enabled(enabled, style::secondary(action)).clicked()
                    };
                    ui.add_space(4.);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(40.), egui::Sense::hover());
                        ui.painter().rect_filled(
                            rect,
                            10.,
                            style::accent(light).gamma_multiply(if light { 0.11 } else { 0.16 }),
                        );
                        style::draw_icon(ui.painter(), rect.center(), icon, style::accent(light));
                        ui.add_space(7.);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.;
                            ui.label(RichText::new(title).strong().font(style::title_font(16.)));
                            ui.add(egui::Label::new(detail).wrap());
                        });
                    });
                    clicked
                },
            )
            .inner
        })
        .inner
}

impl App {
    pub(super) fn welcome(&mut self, ui: &mut egui::Ui) {
        let scanning = self.scan.is_some();
        let ready = self.catalog.agents.iter().any(|a| a.ready);
        let width = ui.available_width().min(820.);
        let short = ui.available_height() < 420.;
        let top = ((ui.available_height() - 430.) * 0.38).max(if short { 0. } else { 12. });
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(top);
                let left = ((ui.available_width() - width) * 0.5).max(0.);
                ui.horizontal(|ui| {
                    ui.add_space(left);
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, ui.available_height()),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                        ui.set_width(width);
                        if !short {
                            style::mark(ui, 46.);
                            ui.add_space(12.);
                        }
                        ui.label(
                            RichText::new("Vamos preparar sua primeira tarefa")
                                .font(style::title_font(if width < 560. { 24. } else { 29. })),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(if scanning {
                                    "O Clodagy usa agentes instalados neste computador. Estamos verificando as ferramentas locais."
                                } else if ready {
                                    "O Clodagy usa agentes instalados neste computador. Escolha uma pasta de trabalho e confira os perfis disponíveis."
                                } else {
                                    "O Clodagy usa agentes instalados neste computador. Escolha uma pasta e configure uma CLI para começar."
                                })
                                .color(style::muted(!ui.visuals().dark_mode)),
                            )
                            .wrap(),
                        );
                        ui.add_space(if short { 4. } else { 18. });
                        let choose_project = onboarding_card(
                            ui,
                            style::Icon::Folder,
                            "Abra um projeto",
                            "Escolha a pasta onde o agente vai trabalhar.",
                            "Escolher pasta",
                            false,
                            true,
                        );
                        ui.add_space(if short { 2. } else { 10. });
                        let setup_agent = onboarding_card(
                            ui,
                            style::Icon::Agents,
                            "Configure um agente",
                            if scanning {
                                "Verificando CLIs e perfis locais…"
                            } else if ready {
                                "Confira as CLIs e os perfis disponíveis neste computador."
                            } else {
                                "Nenhuma CLI foi encontrada neste computador."
                            },
                            if scanning {
                                "Verificando…"
                            } else {
                                "Ver agentes locais"
                            },
                            true,
                            ready || !scanning,
                        );
                        if choose_project {
                            self.pick_project(ui.ctx());
                        }
                        if setup_agent {
                            self.page = Page::Agents;
                        }
                        ui.add_space(if short { 2. } else { 12. });
                        if scanning {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.weak("A verificação acontece localmente.");
                            });
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Já instalou uma CLI?")
                                        .color(style::muted(!ui.visuals().dark_mode)),
                                );
                                let refresh = ui.add(
                                    egui::Button::new(
                                        RichText::new("Verificar novamente")
                                            .strong()
                                            .color(style::accent(!ui.visuals().dark_mode)),
                                    )
                                    .frame(false),
                                );
                                if refresh.clicked() {
                                    self.refresh(ui.ctx());
                                }
                            });
                        }
                        },
                    );
                });
            });
    }

    pub(super) fn launcher(&mut self, ui: &mut egui::Ui) {
        let light = !ui.visuals().dark_mode;
        let groups = self.catalog.groups();
        if groups.is_empty() {
            ui.heading(if self.scan.is_some() {
                "Verificando ferramentas…"
            } else {
                "Nenhuma CLI disponível"
            });
            if self.scan.is_none() {
                ui.label("Instale uma CLI, faça login nela se necessário e verifique novamente em Agentes locais.");
                if style::primary(ui, "Abrir agentes locais", true).clicked() {
                    self.page = Page::Agents;
                }
            }
            return;
        }
        let compact = ui.ctx().screen_rect().height() < 550.;
        if !compact {
            ui.label(RichText::new("Escolha um agente").font(style::title_font(27.)));
            ui.label(
            RichText::new("Depois de escolher o perfil, confirme a pasta e abra uma conversa ou um terminal.")
                .color(style::muted(light)),
        );
            ui.add_space(8.);
        }
        let selected = self
            .catalog
            .agents
            .iter()
            .find(|a| a.id == self.state.selected_agent)
            .map(|a| a.family.clone());
        let available = ui.available_width();
        let columns = (((available + 10.) / 167.).floor() as usize)
            .clamp(1, 4)
            .min(groups.len());
        let width = (available - (columns.saturating_sub(1) as f32) * 10.) / columns as f32;
        let width = width.min(270.);
        for row in groups.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.;
                for a in row {
                    let active = Some(&a.family) == selected.as_ref();
                    if tool_card(
                        ui,
                        a,
                        self.catalog.profiles(&a.family).count(),
                        active,
                        width,
                    ) && !active
                    {
                        self.state.selected_agent = a.id.clone();
                        self.dirty = true;
                    }
                }
            });
        }
        ui.add_space(if compact { 3. } else { 20. });
        let Some(agent) = self
            .catalog
            .agents
            .iter()
            .find(|a| a.ready && a.id == self.state.selected_agent)
        else {
            ui.label("Selecione uma ferramenta disponível.");
            return;
        };
        let family = agent.family.clone();
        style::eyebrow(ui, "PERFIL DE EXECUÇÃO");
        egui::Frame::new()
            .fill(style::surface(light))
            .stroke((1., style::line(light)))
            .corner_radius(11)
            .inner_margin(if compact { 5 } else { 8 })
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if compact {
                    ui.spacing_mut().item_spacing.y = 3.;
                }
                for a in self.catalog.profiles(&family) {
                    let active = self.state.selected_agent == a.id;
                    let (rect, r) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), if compact { 33. } else { 39. }),
                        egui::Sense::click(),
                    );
                    if r.gained_focus() {
                        r.scroll_to_me(None);
                    }
                    if !ui.is_rect_visible(rect) && !r.has_focus() && !r.clicked() {
                        continue;
                    }
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::RadioButton,
                            true,
                            active,
                            a.profile_label(),
                        )
                    });
                    let p = ui.painter_at(rect);
                    if active || r.hovered() {
                        p.rect_filled(
                            rect,
                            6.,
                            if active {
                                ui.visuals().selection.bg_fill
                            } else {
                                ui.visuals().widgets.hovered.bg_fill
                            },
                        );
                    }
                    if r.has_focus() {
                        p.rect_stroke(rect, 6., (1., style::accent(light)), StrokeKind::Inside);
                    }
                    let c = egui::pos2(rect.left() + 15., rect.center().y);
                    p.circle_stroke(
                        c,
                        6.,
                        (
                            1.3,
                            if active {
                                style::accent(light)
                            } else {
                                style::muted(light)
                            },
                        ),
                    );
                    if active {
                        p.circle_filled(c, 3., style::accent(light));
                    }
                    let path = a
                        .config_home
                        .as_ref()
                        .map(|v| v.path())
                        .or(a.exe.as_deref())
                        .map(|path| path.display().to_string())
                        .unwrap_or_default();
                    let name_pos = c + egui::vec2(17., 0.);
                    let font = style::title_font(15.);
                    let name = style::middle_ellipsis(
                        ui,
                        a.profile_label(),
                        font.clone(),
                        rect.right() - name_pos.x - 10.,
                    );
                    let name_rect = p.text(
                        name_pos,
                        Align2::LEFT_CENTER,
                        name,
                        font,
                        ui.visuals().text_color(),
                    );
                    let path_left = (name_rect.right() + 18.).max(rect.center().x - 28.);
                    if path_left < rect.right() - 65. {
                        let clip = egui::Rect::from_min_max(
                            egui::pos2(path_left, rect.top()),
                            rect.right_bottom() - egui::vec2(10., 0.),
                        );
                        let font = FontId::monospace(12.);
                        let shown =
                            style::middle_ellipsis(ui, &path, font.clone(), clip.width() - 2.);
                        p.with_clip_rect(clip).text(
                            rect.right_center() - egui::vec2(12., 0.),
                            Align2::RIGHT_CENTER,
                            shown,
                            font,
                            style::muted(light),
                        );
                    }
                    if r.on_hover_text(format!("{}\n{}\n{path}", a.profile_label(), a.diagnostic))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.state.selected_agent = a.id.clone();
                        self.dirty = true;
                    }
                }
            });
        ui.add_space(if compact { 1. } else { 13. });
        let selected = self
            .catalog
            .agents
            .iter()
            .find(|a| a.ready && a.id == self.state.selected_agent);
        let chat = selected.and_then(crate::chat::Adapter::for_agent).is_some();
        let ready = selected.is_some() && self.scan.is_none();
        ui.horizontal_wrapped(|ui| {
            if style::primary(ui, "Configurar tarefa", ready).clicked() {
                self.open_new_task();
            }
            if ready {
                ui.weak(if chat {
                    "Conversa e Terminal"
                } else {
                    "Somente Terminal"
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onboarding_wraps_before_the_action_at_minimum_width() {
        let ctx = egui::Context::default();
        style::load_fonts(&ctx);
        style::install(&ctx);
        let detail = "Confira as CLIs e os perfis disponíveis neste computador.";
        let action = "Ver agentes locais";
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            ctx.set_theme(theme);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(500., 430.),
                )),
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    onboarding_card(
                        ui,
                        style::Icon::Agents,
                        "Configure um agente",
                        detail,
                        action,
                        true,
                        true,
                    );
                });
            });
            let bounds = |label: &str| {
                out.shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.text() == label => {
                            let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                            assert!(shape.clip_rect.contains_rect(rect));
                            Some(rect)
                        }
                        _ => None,
                    })
                    .expect("texto visível no cartão de configuração")
            };
            assert!(bounds(detail).right() < bounds(action).left());
        }
    }
}
