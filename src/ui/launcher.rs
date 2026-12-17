use super::{App, Page, style};
use crate::agents::Agent;
use eframe::egui::{self, Align2, Color32, FontId, RichText, Stroke, StrokeKind};

fn tool_card(ui: &mut egui::Ui, agent: &Agent, count: usize, selected: bool, width: f32) -> bool {
    let light = !ui.visuals().dark_mode;
    let (rect, r) = ui.allocate_exact_size(egui::vec2(width, 112.), egui::Sense::click());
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
    p.text(
        start + egui::vec2(0., 43.),
        Align2::LEFT_TOP,
        &agent.name,
        style::title_font(17.),
        ui.visuals().strong_text_color(),
    );
    p.text(
        start + egui::vec2(0., 69.),
        Align2::LEFT_TOP,
        format!("{count} {}", if count == 1 { "perfil" } else { "perfis" }),
        FontId::proportional(13.),
        style::muted(light),
    );
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl App {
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
                ui.label("Cadastre o caminho de um executável instalado para iniciar uma tarefa.");
                if ui.button("Agentes locais").clicked() {
                    self.page = Page::Agents;
                }
            }
            return;
        }
        ui.label(RichText::new("Nova tarefa").font(style::title_font(27.)));
        ui.label(
            RichText::new("Escolha o perfil e confirme a pasta e o modo na próxima etapa.")
                .color(style::muted(light)),
        );
        ui.add_space(14.);
        style::eyebrow(ui, "FERRAMENTA");
        ui.add_space(2.);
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
        let width = if groups.len() == 1 {
            width.min(262.)
        } else {
            width
        };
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
        ui.add_space(20.);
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
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                for a in self.catalog.profiles(&family) {
                    let active = self.state.selected_agent == a.id;
                    let (rect, r) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 39.),
                        egui::Sense::click(),
                    );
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
                    let name_rect = p.text(
                        c + egui::vec2(17., 0.),
                        Align2::LEFT_CENTER,
                        a.profile_label(),
                        style::title_font(15.),
                        ui.visuals().text_color(),
                    );
                    let path_left = (name_rect.right() + 18.).max(rect.center().x - 28.);
                    if path_left < rect.right() - 65. {
                        let clip = egui::Rect::from_min_max(
                            egui::pos2(path_left, rect.top()),
                            rect.right_bottom() - egui::vec2(10., 0.),
                        );
                        p.with_clip_rect(clip).text(
                            rect.right_center() - egui::vec2(12., 0.),
                            Align2::RIGHT_CENTER,
                            &path,
                            FontId::monospace(12.),
                            style::muted(light),
                        );
                    }
                    if r.on_hover_text(format!("{}\n{path}", a.diagnostic))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.state.selected_agent = a.id.clone();
                        self.dirty = true;
                    }
                }
            });
        ui.add_space(13.);
        let selected = self
            .catalog
            .agents
            .iter()
            .find(|a| a.ready && a.id == self.state.selected_agent);
        let chat = selected.and_then(crate::chat::Adapter::for_agent).is_some();
        let ready = selected.is_some() && self.scan.is_none();
        ui.horizontal_wrapped(|ui| {
            if style::primary(ui, "Nova tarefa…", ready).clicked() {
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
