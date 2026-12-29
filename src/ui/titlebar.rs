use super::{
    App, Page,
    style::{self, Icon},
};
use eframe::egui::{self, Align2, Color32, CursorIcon, ResizeDirection, ViewportCommand};

const HEIGHT: f32 = 48.;
const RESIZE_EDGE: f32 = 5.;

impl App {
    pub(super) fn titlebar(&mut self, ctx: &egui::Context, pending: usize, validations: usize) {
        let (maximized, fullscreen) = ctx.input(|i| {
            (
                i.viewport().maximized.unwrap_or(false),
                i.viewport().fullscreen.unwrap_or(false),
            )
        });
        let light = ctx.theme() == egui::Theme::Light;
        let fill = style::rail(light);
        egui::TopBottomPanel::top("window-titlebar")
            .exact_height(HEIGHT)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(fill))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                ui.painter().hline(
                    rect.x_range(),
                    rect.bottom() - 0.5,
                    (1., style::line(light)),
                );
                let buttons = [
                    (
                        style::Icon::Minimize,
                        "Minimizar",
                        ViewportCommand::Minimized(true),
                    ),
                    if maximized {
                        (
                            style::Icon::Restore,
                            "Restaurar janela",
                            ViewportCommand::Maximized(false),
                        )
                    } else {
                        (
                            style::Icon::Maximize,
                            "Maximizar",
                            ViewportCommand::Maximized(true),
                        )
                    },
                    (
                        style::Icon::Close,
                        "Fechar o Clodagy",
                        ViewportCommand::Close,
                    ),
                ];
                let controls_width = if self.system_titlebar { 0. } else { 108. };
                let content = egui::Rect::from_min_max(
                    rect.min + egui::vec2(10., RESIZE_EDGE),
                    rect.right_bottom() - egui::vec2(controls_width + 9., RESIZE_EDGE),
                );
                let mut nav = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(content)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                let width = content.width();
                nav.spacing_mut().item_spacing.x = if width < 410. { 2. } else { 6. };
                let compact = ctx.screen_rect().width() < 850.;
                let rail = self.rail_navigation(ctx);
                if rail || width >= 965. {
                    style::mark(&mut nav, 26.);
                    nav.label(egui::RichText::new("Clodagy").font(style::title_font(19.)));
                    nav.add_space(if rail { 73. } else { 14. });
                }
                let expanded = rail
                    || self.page == Page::Work
                        && if compact {
                            self.compact_nav
                        } else {
                            !self.sidebar_hidden
                        };
                if style::icon_button(&mut nav, Icon::Sidebar, "Projetos e tarefas", expanded)
                    .clicked()
                {
                    if !self.supports_rail(ctx) {
                        self.page = Page::Work;
                    }
                    if compact {
                        self.compact_nav = !expanded;
                    } else {
                        self.sidebar_hidden = expanded;
                    }
                }
                if rail {
                    nav.add_space(30.);
                    let label = match self.page {
                        Page::Work => self
                            .state
                            .projects
                            .get(self.state.current)
                            .map_or("Tarefas".into(), |p| p.name()),
                        Page::Dashboard => "Painel".into(),
                        Page::Inbox => "Pendências".into(),
                        Page::Validations => "Fila de validações".into(),
                        Page::Compare => "Comparar tentativas".into(),
                        Page::Teams => "Equipes".into(),
                        Page::Terminals => "Terminais".into(),
                        Page::Agents => "Agentes locais".into(),
                        Page::Preferences => "Preferências".into(),
                    };
                    let cap = (width - 545.).clamp(90., 355.);
                    let (crumb, _) =
                        nav.allocate_exact_size(egui::vec2(19., 30.), egui::Sense::hover());
                    style::draw_icon(
                        nav.painter(),
                        crumb.center(),
                        if self.page == Page::Work {
                            Icon::Folder
                        } else {
                            Icon::Sidebar
                        },
                        style::muted(light),
                    );
                    nav.allocate_ui_with_layout(
                        egui::vec2(cap, 32.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&label)
                                        .font(style::title_font(14.))
                                        .color(style::muted(light)),
                                )
                                .truncate(),
                            )
                            .on_hover_text(label);
                        },
                    );
                } else {
                    let labels = width >= 866.;
                    for (page, icon, label, count) in self.destinations(pending, validations) {
                        let active = self.page == page;
                        let ink = if active {
                            style::accent(light)
                        } else {
                            style::muted(light)
                        };
                        let title = nav.painter().layout_no_wrap(
                            if labels {
                                label.to_owned()
                            } else {
                                String::new()
                            },
                            style::title_font(14.),
                            ink,
                        );
                        let w = if !labels { 34. } else { 40. + title.size().x };
                        let badge = (count > 0 && width >= 490.).then(|| {
                            let color = if light {
                                Color32::from_rgb(125, 71, 8)
                            } else {
                                nav.visuals().warn_fg_color
                            };
                            nav.painter().layout_no_wrap(
                                if count > 99 {
                                    "99+".into()
                                } else {
                                    count.to_string()
                                },
                                style::title_font(12.),
                                color,
                            )
                        });
                        // Reserve the counter even when zero. Incoming decisions must not
                        // move the next destination while the pointer is over it.
                        let has_count =
                            matches!(page, Page::Inbox | Page::Validations | Page::Dashboard);
                        let w = w + if has_count && width >= 490. { 37. } else { 0. };
                        let (r, response) =
                            nav.allocate_exact_size(egui::vec2(w, 34.), egui::Sense::click());
                        let name = if count == 0 {
                            label.to_owned()
                        } else {
                            format!("{label} · {count}")
                        };
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::Button,
                                true,
                                active,
                                &name,
                            )
                        });
                        if response.hovered() || (!labels && active) {
                            nav.painter()
                                .rect_filled(r, 7., nav.visuals().selection.bg_fill);
                        }
                        if response.has_focus() {
                            nav.painter().rect_stroke(
                                r,
                                7.,
                                (1., style::focus_line(light)),
                                egui::StrokeKind::Inside,
                            );
                        }
                        style::draw_icon(
                            nav.painter(),
                            r.left_center() + egui::vec2(17., 0.),
                            icon,
                            ink,
                        );
                        nav.painter().galley(
                            egui::pos2(r.left() + 32., r.center().y - title.size().y / 2.),
                            title,
                            ink,
                        );
                        if let Some(badge) = badge {
                            let center =
                                r.right_center() - egui::vec2(badge.size().x / 2. + 12., 0.);
                            let bg = if light {
                                Color32::from_rgb(250, 230, 194)
                            } else {
                                Color32::from_rgb(66, 48, 31)
                            };
                            nav.painter().rect_filled(
                                egui::Rect::from_center_size(
                                    center,
                                    egui::vec2(badge.size().x + 11., 20.),
                                ),
                                10.,
                                bg,
                            );
                            nav.painter().galley(center - badge.size() / 2., badge, ink);
                        }
                        if active {
                            nav.painter()
                                .hline(r.x_range(), rect.bottom() - 1., (2., ink));
                        }
                        if count > 0 && width < 490. {
                            nav.painter().circle_filled(
                                r.right_top() + egui::vec2(-3., 5.),
                                3.,
                                nav.visuals().warn_fg_color,
                            );
                        }
                        let help = match page {
                            Page::Validations => "Fila de validações    Ctrl+Alt+U",
                            Page::Compare => "Comparar tentativas    Ctrl+Alt+M",
                            Page::Dashboard => "Painel, agendamentos e diagnóstico    Ctrl+Alt+1",
                            Page::Teams => "Equipes e execuções    Ctrl+Alt+E",
                            Page::Inbox => "Pendências    Ctrl+Alt+I",
                            _ => label,
                        };
                        let help = if count == 0 {
                            help.to_owned()
                        } else {
                            format!("{help}\n{name}")
                        };
                        if response
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(help)
                            .clicked()
                        {
                            self.compact_nav = false;
                            self.page = page;
                        }
                    }
                }
                let remaining = nav.available_rect_before_wrap();
                let mut end = nav.new_child(
                    egui::UiBuilder::new()
                        .max_rect(remaining)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                );
                if rail {
                    let theme_hint = if light {
                        "Usar tema escuro"
                    } else {
                        "Usar tema claro"
                    };
                    if style::icon_button(&mut end, Icon::Sun, theme_hint, false).clicked() {
                        self.state.follow_system_theme = false;
                        self.state.light = !light;
                        self.dirty = true;
                        ctx.request_repaint();
                    }
                } else {
                    for (page, icon, label) in [
                        (Page::Preferences, Icon::Settings, "Preferências"),
                        (
                            Page::Agents,
                            Icon::Agents,
                            "Agentes locais e limites de uso",
                        ),
                    ] {
                        if style::icon_button(&mut end, icon, label, self.page == page).clicked() {
                            self.compact_nav = false;
                            self.page = page;
                        }
                    }
                }
                let search = if end.available_width() >= 92. {
                    // Keep a drag target between the destinations and search.
                    let search_width = (end.available_width() - 28.).clamp(84., 242.);
                    let label = if self.state.shortcuts && search_width >= 184. {
                        "Buscar        Ctrl+Alt+K"
                    } else {
                        "Buscar"
                    };
                    let (r, res) = end
                        .allocate_exact_size(egui::vec2(search_width, 32.), egui::Sense::click());
                    res.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label)
                    });
                    let edge = if res.hovered() || res.has_focus() {
                        style::focus_line(light)
                    } else {
                        style::line(light)
                    };
                    end.painter().rect(
                        r,
                        7.,
                        style::surface(light),
                        (1., edge),
                        egui::StrokeKind::Inside,
                    );
                    style::draw_icon(
                        end.painter(),
                        r.left_center() + egui::vec2(17., 0.),
                        Icon::Search,
                        style::muted(light),
                    );
                    end.painter().text(
                        r.left_center() + egui::vec2(34., 0.),
                        Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(13.),
                        style::muted(light),
                    );
                    res.on_hover_cursor(CursorIcon::PointingHand)
                } else {
                    style::icon_button(
                        &mut end,
                        Icon::Search,
                        "Buscar em todos os projetos",
                        self.inbox.searching(),
                    )
                };
                if search.clicked() {
                    self.open_search(ctx);
                }
                if self.system_titlebar {
                    return;
                }
                let drag = ui.interact(
                    end.available_rect_before_wrap(),
                    ui.id().with("move"),
                    egui::Sense::click_and_drag(),
                );
                if self.dialog.is_none() && !self.inbox.searching() {
                    if drag.double_clicked() {
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                    } else if drag.drag_started() && !fullscreen {
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                }
                for (index, (icon, label, command)) in buttons.into_iter().enumerate() {
                    let center =
                        rect.right_top() + egui::vec2(-86. + index as f32 * 30., HEIGHT * 0.5 + 1.);
                    let area = egui::Rect::from_center_size(center, egui::vec2(27., 25.));
                    let response = ui.interact(area, ui.id().with(label), egui::Sense::click());
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label)
                    });
                    if response.hovered() || response.has_focus() {
                        let hover = if matches!(icon, style::Icon::Close) {
                            Color32::from_rgb(155, 47, 47)
                        } else {
                            ui.visuals().selection.bg_fill
                        };
                        ui.painter().rect_filled(area, 6., hover);
                    }
                    let ink = if matches!(icon, style::Icon::Close)
                        && (response.hovered() || response.has_focus())
                    {
                        Color32::WHITE
                    } else {
                        style::muted(light)
                    };
                    style::draw_icon(ui.painter(), center, icon, ink);
                    if response.on_hover_text(label).clicked() {
                        if matches!(command, ViewportCommand::Close) {
                            self.request_quit(ctx);
                        } else {
                            ctx.send_viewport_cmd(command);
                        }
                    }
                }
            });
    }
}

pub(super) fn resize_edges(ctx: &egui::Context) {
    if ctx.input(|i| i.viewport().maximized == Some(true) || i.viewport().fullscreen == Some(true))
    {
        return;
    }
    let Some(pos) = ctx.pointer_hover_pos() else {
        return;
    };
    let screen = ctx.screen_rect();
    if !screen.contains(pos) {
        return;
    }
    let direction = match (
        pos.x - screen.left() < RESIZE_EDGE,
        screen.right() - pos.x < RESIZE_EDGE,
        pos.y - screen.top() < RESIZE_EDGE,
        screen.bottom() - pos.y < RESIZE_EDGE,
    ) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (ResizeDirection::NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
        (true, _, _, _) => (ResizeDirection::West, CursorIcon::ResizeHorizontal),
        (_, true, _, _) => (ResizeDirection::East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (ResizeDirection::North, CursorIcon::ResizeVertical),
        (_, _, _, true) => (ResizeDirection::South, CursorIcon::ResizeVertical),
        _ => return,
    };
    if ctx
        .layer_id_at(pos)
        .is_some_and(|layer| layer.order >= egui::Order::Foreground)
    {
        return;
    }
    ctx.set_cursor_icon(direction.1);
    if ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary)) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction.0));
    }
}
