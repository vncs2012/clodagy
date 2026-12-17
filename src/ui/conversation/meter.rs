use super::*;
use crate::chat::meter::{Ledger, Tokens, Total};
use crate::ui::usage::Usage;
use egui::{Color32, Layout, vec2};
use std::{collections::HashMap, ffi::OsStr, path::Path};

pub(super) const CONTEXT_WIDTH: f32 = 24.;

pub(in crate::ui) struct Scope<'a> {
    pub name: &'a str,
    pub ledger: &'a Ledger,
}

fn sum(history: &History, related: &[Scope<'_>]) -> Total {
    let mut all = history.meter.total;
    for scope in related {
        all.add(scope.ledger.total);
    }
    all
}

pub(in crate::ui) fn number(n: u64) -> String {
    let digits = n.to_string();
    let mut result = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            result.push('.');
        }
        result.push(digit);
    }
    result
}

pub(in crate::ui) fn value(micros: u64) -> String {
    if micros > 0 && micros < 100 {
        "< 0,0001".into()
    } else {
        let decimals = if micros > 0 && micros < 10_000 { 4 } else { 2 };
        format!("{:.decimals$}", micros as f64 / 1_000_000.).replace('.', ",")
    }
}

fn dollars(micros: u64) -> String {
    format!("US$ {}", value(micros))
}

fn has_metered_cost(total: Total) -> bool {
    total.usd_micros.is_some() || total.credit_micros.is_some()
}

pub(in crate::ui) fn billing(total: Total) -> (&'static str, String) {
    if let Some(usd) = total.usd_micros {
        ("Custo estimado", dollars(usd))
    } else if let Some(credits) = total.credit_micros {
        ("Créditos estimados", format!("{} créditos", value(credits)))
    } else if let Some(usd) = total.api_equivalent_micros {
        ("Equivalente na API", dollars(usd))
    } else if total.subscription {
        ("Cobrança", "Assinatura".into())
    } else {
        ("Custo", "Indisponível".into())
    }
}

pub(super) fn context_indicator(ui: &mut egui::Ui, history: &History, c: &Conversation) -> bool {
    let context = history.meter.context.filter(|(_, size)| *size > 0);
    let (progress, details) = if let Some((used, size)) = context {
        let progress = (used as f32 / size as f32).min(1.);
        let details = format!(
            "Contexto da conversa · {:.0}% usado\n{} de {} tokens",
            (progress * 100.).floor(),
            number(used),
            number(size)
        );
        (Some(progress), details)
    } else {
        (
            None,
            "Contexto da conversa\nA CLI ainda não informou a ocupação e o limite.".to_owned(),
        )
    };
    let light = !ui.visuals().dark_mode;
    let popup = ui.make_persistent_id("context-actions");
    let (rect, response) = ui.allocate_exact_size(vec2(CONTEXT_WIDTH, 24.), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        ui.memory_mut(|memory| memory.toggle_popup(popup));
    }
    let painter = ui.painter_at(rect);
    let focus = style::focus_line(light);
    if response.hovered() || ui.memory(|memory| memory.is_popup_open(popup)) {
        painter.rect_filled(rect, 6., ui.visuals().faint_bg_color);
    }
    if response.has_focus() {
        painter.rect_stroke(rect, 6., (1., focus), egui::StrokeKind::Inside);
    }
    let center = rect.center();
    let radius = 6.3;
    let track = style::line(light).lerp_to_gamma(focus, 0.64);
    let ink = match progress {
        Some(fraction) if fraction >= 0.90 => ui.visuals().error_fg_color,
        Some(fraction) if fraction >= 0.75 => {
            if light {
                Color32::from_rgb(128, 91, 0)
            } else {
                Color32::from_rgb(238, 193, 80)
            }
        }
        _ => style::accent(light),
    };
    let stroke = egui::Stroke::new(1.8, ink);
    if progress == Some(1.) {
        painter.circle_stroke(center, radius, stroke);
    } else {
        painter.circle_stroke(center, radius, (1.8, track));
        match progress {
            Some(fraction) if fraction > 0. => {
                let segments = (fraction * 32.).ceil() as u32;
                let points = (0..=segments)
                    .map(|step| {
                        let angle = std::f32::consts::TAU * fraction * step as f32
                            / segments as f32
                            - std::f32::consts::FRAC_PI_2;
                        center + egui::Vec2::angled(angle) * radius
                    })
                    .collect();
                painter.add(egui::Shape::line(points, stroke));
            }
            None => {
                painter.hline(center.x - 2. ..=center.x + 2., center.y, (1., track));
            }
            _ => {}
        }
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            format!("Opções de contexto · {details}"),
        )
    });
    if !ui.memory(|memory| memory.any_popup_open())
        && (response.has_focus() || ui.rect_contains_pointer(rect))
    {
        response.show_tooltip_text(details);
    }
    let selected = egui::popup::popup_below_widget(
        ui,
        popup,
        &response,
        egui::popup::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_width(190.);
            let unavailable = c.compaction_unavailable();
            let selected = ui
                .add_enabled(
                    unavailable.is_none(),
                    egui::Button::new("Compactar contexto").min_size(vec2(190., 32.)),
                )
                .clicked();
            if let Some(reason) = unavailable {
                ui.add(egui::Label::new(RichText::new(reason).small().weak()).wrap());
            }
            selected
        },
    )
    .unwrap_or(false);
    if selected {
        ui.memory_mut(|memory| memory.close_popup());
    }
    selected
}

pub(super) fn button(
    ui: &mut egui::Ui,
    history: &History,
    c: &mut Conversation,
    related: &[Scope<'_>],
) {
    let total = sum(history, related);
    let mut parts = Vec::new();
    if let Some(tokens) = total.tokens {
        parts.push(format!("{} tokens", number(tokens.total())));
    }
    if has_metered_cost(total) {
        parts.push(format!("{} est.", billing(total).1));
    } else if let Some(usd) = total.api_equivalent_micros {
        parts.push(format!("{} na API", dollars(usd)));
    } else if total.subscription {
        parts.push("Assinatura".to_owned());
    }
    let summary = if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    };
    let text = if ui.available_width() < 80. {
        "Uso"
    } else {
        summary.as_deref().unwrap_or("Uso da tarefa")
    };
    let light = !ui.visuals().dark_mode;
    let ink = if light {
        Color32::from_rgb(31, 75, 126)
    } else {
        Color32::from_rgb(177, 211, 251)
    };
    let fill = if light {
        Color32::from_rgb(208, 220, 231)
    } else {
        Color32::from_rgb(48, 64, 85)
    };
    if ui
        .add(
            egui::Button::new(RichText::new(text).small().color(ink))
                .fill(fill)
                .selected(c.review == Some(Tab::Usage))
                .truncate()
                .corner_radius(6),
        )
        .on_hover_text(summary.map_or_else(
            || "Uso da tarefa · tokens, turnos e custo".to_owned(),
            |summary| format!("Uso da tarefa · {summary}"),
        ))
        .clicked()
    {
        if c.review == Some(Tab::Usage) {
            c.review = None;
        } else {
            review::select(ui, c, Tab::Usage);
        }
        ui.ctx().request_repaint();
    }
}

pub(super) fn body(
    ui: &mut egui::Ui,
    history: &History,
    c: &mut Conversation,
    panel: &Panel<'_>,
    catalog: &Catalog,
    profile_usage: &mut HashMap<String, Usage>,
) {
    let all = sum(history, panel.ledger);
    egui::ScrollArea::vertical().id_salt(("meter-detail", panel.id)).auto_shrink([false, false])
        .show(ui, |ui| {
            overview(ui, all, history, panel.ledger);
            if let Some(agent) = catalog.agents.iter().find(|agent| {
                agent.id == history.agent && Usage::supported(agent)
            }) {
                let usage = profile_usage.entry(agent.id.clone()).or_default();
                plan(ui, usage, agent, &catalog.path);
            }
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut c.meter_by_agent, false, "Por turno");
                ui.selectable_value(&mut c.meter_by_agent, true, "Por agente");
            });
            ui.separator();
            if c.meter_by_agent {
                by_agent(ui, history, panel.ledger);
            } else {
                by_turn(ui, history, panel.ledger);
            }
            if all.tokens.is_some() || has_metered_cost(all) || all.api_equivalent_micros.is_some() {
                ui.add_space(8.);
                ui.add(egui::Label::new(RichText::new(
                    "Valores acumulados desde que o Clodagy começou a medir. As estimativas usam os turnos com preço disponível."
                ).small().weak()).wrap());
            }
        });
}

fn plan(ui: &mut egui::Ui, usage: &mut Usage, agent: &Agent, path: &OsStr) {
    ui.separator();
    egui::CollapsingHeader::new("Cota do plano")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Uso compartilhado da conta");
                let refresh = ui
                    .add_enabled(!usage.reading(), egui::Button::new("Atualizar").small())
                    .on_hover_text(agent.caption())
                    .clicked();
                if refresh || !usage.requested() {
                    usage.start(agent, path, Path::new("/"), ui.ctx());
                }
            });
            usage.details(ui);
        });
    ui.add_space(6.);
    ui.separator();
}

fn overview(ui: &mut egui::Ui, total: Total, history: &History, related: &[Scope<'_>]) {
    let (cost_label, amount) = billing(total);
    let note = if total.usd_micros.is_some()
        && (total.partial || total.subscription || total.credit_micros.is_some())
    {
        "Subtotal dos valores disponíveis"
    } else if has_metered_cost(total) {
        "Estimativa por uso"
    } else if total.api_equivalent_micros.is_some() {
        "Preço de referência da CLI"
    } else if total.subscription {
        "Estimativa em dólares indisponível"
    } else {
        "Aguardando dados da CLI"
    };
    let tokens = total
        .tokens
        .map_or("—".into(), |tokens| number(tokens.total()));
    if ui.available_width() >= 245. {
        ui.columns(2, |columns| {
            card(
                &mut columns[0],
                "Tokens acumulados",
                &tokens,
                "Entrada, cache e saída",
            );
            card(&mut columns[1], cost_label, &amount, note);
        });
    } else {
        card(ui, "Tokens acumulados", &tokens, "Entrada, cache e saída");
        card(ui, cost_label, &amount, note);
    }
    if let Some(tokens) = total.tokens {
        bars(ui, tokens);
    }
    if has_metered_cost(total)
        && let Some(usd) = total.api_equivalent_micros
    {
        card(ui, "Equivalente na API", &dollars(usd), "Uso da assinatura");
    }
    if total.usd_micros.is_some()
        && let Some(credits) = total.credit_micros
    {
        ui.small(format!("{} créditos estimados", value(credits)));
    }
    if let Some((used, size)) = history.meter.context {
        ui.small(format!(
            "Contexto informado · {} / {} tokens",
            number(used),
            number(size)
        ));
    }
    if !related.is_empty() {
        ui.small("Inclui as subtarefas com medição disponível.");
    }
    ui.add_space(5.);
}

fn card(ui: &mut egui::Ui, label: &str, amount: &str, note: &str) {
    let light = !ui.visuals().dark_mode;
    egui::Frame::new()
        .fill(style::rail(light))
        .stroke((1., style::line(light)))
        .corner_radius(8)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(label).small()).wrap());
            ui.add(egui::Label::new(RichText::new(amount).font(style::title_font(20.))).wrap());
            ui.add(egui::Label::new(RichText::new(note).small().weak()).wrap());
        });
}

fn bars(ui: &mut egui::Ui, tokens: Tokens) {
    let light = !ui.visuals().dark_mode;
    let parts = [
        ("Entrada", tokens.input, Color32::from_rgb(94, 151, 220)),
        ("Cache", tokens.cache(), Color32::from_rgb(115, 132, 159)),
        ("Saída", tokens.output, Color32::from_rgb(87, 168, 133)),
    ];
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2., style::line(light));
    let mut at = rect.left();
    for (_, quantity, color) in parts {
        let span = rect.width() * (quantity as f64 / tokens.total().max(1) as f64) as f32;
        painter.rect_filled(
            egui::Rect::from_min_size(egui::pos2(at, rect.top()), vec2(span, 5.)),
            0.,
            color,
        );
        at += span;
    }
    ui.horizontal_wrapped(|ui| {
        for (label, quantity, color) in parts {
            ui.colored_label(
                color,
                RichText::new(format!("• {label} {}", number(quantity))).small(),
            );
        }
    });
}

fn by_turn(ui: &mut egui::Ui, history: &History, related: &[Scope<'_>]) {
    let mut turns = history
        .meter
        .turns
        .iter()
        .map(|turn| ("", turn))
        .chain(
            related
                .iter()
                .flat_map(|scope| scope.ledger.turns.iter().map(|turn| (scope.name, turn))),
        )
        .collect::<Vec<_>>();
    turns.sort_by_key(|(_, turn)| std::cmp::Reverse(turn.time));
    if turns.is_empty() {
        ui.weak("A CLI ainda não informou uso por turno.");
    }
    for (scope, turn) in turns.into_iter().take(100) {
        let mut subtitle = format!(
            "Turno {} · {}",
            turn.number,
            if scope.is_empty() { &turn.agent } else { scope }
        );
        if turn.total.searches != 0 {
            subtitle.push_str(&format!(
                " · {} {}",
                number(turn.total.searches),
                if turn.total.searches == 1 {
                    "busca web"
                } else {
                    "buscas web"
                }
            ));
        }
        let label = if turn.label.is_empty() {
            "Uso registrado"
        } else {
            &turn.label
        };
        row(ui, label, &subtitle, turn.total);
    }
}

fn by_agent(ui: &mut egui::Ui, history: &History, related: &[Scope<'_>]) {
    if history.meter.agents.is_empty() && related.is_empty() {
        ui.weak("A CLI ainda não informou uso por agente.");
    }
    for (name, total) in &history.meter.agents {
        row(ui, name, "Atividade nesta conversa", *total);
    }
    for scope in related {
        row(
            ui,
            scope.name,
            "Subtarefa com conversa própria",
            scope.ledger.total,
        );
    }
    ui.add(egui::Label::new(RichText::new(
        "Subagentes nativos aparecem individualmente quando a CLI informa seu uso separado."
    ).small().weak()).wrap());
}

fn row(ui: &mut egui::Ui, label: &str, subtitle: &str, total: Total) {
    ui.horizontal_top(|ui| {
        let available = ui.available_width();
        let metrics = (available * 0.40).min(133.);
        let caption = (available - metrics - ui.spacing().item_spacing.x).max(1.);
        ui.allocate_ui_with_layout(
            vec2(caption, 0.),
            Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(caption);
                ui.add(egui::Label::new(RichText::new(label).strong()).truncate())
                    .on_hover_text(label);
                ui.add(egui::Label::new(RichText::new(subtitle).small().weak()).truncate())
                    .on_hover_text(subtitle);
            },
        );
        ui.allocate_ui_with_layout(
            vec2(metrics, 0.),
            Layout::top_down(egui::Align::Max),
            |ui| {
                ui.set_width(metrics);
                if let Some(tokens) = total.tokens {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("{} tokens", number(tokens.total()))).small(),
                        )
                        .truncate(),
                    );
                }
                let (label, mut cost) = billing(total);
                if !has_metered_cost(total) && total.api_equivalent_micros.is_some() {
                    cost.push_str(" na API");
                }
                ui.add(egui::Label::new(RichText::new(&cost).small()).truncate())
                    .on_hover_text(format!("{label} · {cost}"));
                if has_metered_cost(total)
                    && let Some(usd) = total.api_equivalent_micros
                {
                    let reference = format!("{} na API", dollars(usd));
                    ui.add(egui::Label::new(RichText::new(&reference).small()).truncate())
                        .on_hover_text(reference);
                }
            },
        );
    });
    if total.searches > 0 {
        ui.add(
            egui::Label::new(
                RichText::new("Taxa das buscas indisponível separadamente.")
                    .small()
                    .weak(),
            )
            .wrap(),
        );
    }
    ui.separator();
}
