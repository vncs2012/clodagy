//! Independent native design review. All terminal content is illustrative.
mod focus_review;
mod paint;
mod terminal;

use eframe::egui::*;
use paint::*;
use terminal::{SESSIONS, Session, terminal};

const TITLES: [&str; 3] = ["Foco", "Bancada", "Índice"];
const ACCENT: [u32; 3] = [0xc6bcf1, 0x9be2ce, 0xf2c48d];

// Layout changes and profile selections share one set of example sessions.
const PROFILES: [(usize, &str, &str); 5] = [
    (0, "Principal", "claude"),
    (0, "claude-empresa", "claude-empresa"),
    (0, "claude-estagiario", "claude-estagiario"),
    (1, "Principal", "codex"),
    (2, "Principal", "agy"),
];

struct Review {
    profiles: [usize; 3],
    layout: usize,
    selected: usize,
    pair: [usize; 2],
    active_pane: usize,
    fraction: f32,
    choosing: Option<usize>,
}
impl Default for Review {
    fn default() -> Self {
        Self {
            profiles: [1, 3, 4],
            layout: 0,
            selected: 0,
            pair: [0, 1],
            active_pane: 0,
            fraction: 0.5,
            choosing: None,
        }
    }
}

impl Review {
    fn sessions(&self) -> [Session; 3] {
        let mut sessions = SESSIONS;
        for (session, &profile) in sessions.iter_mut().zip(&self.profiles) {
            (_, session.profile, session.command) = PROFILES[profile];
        }
        sessions
    }

    fn select(&mut self, i: usize) {
        self.selected = i;
        if let Some(slot) = self.pair.iter().position(|&s| s == i) {
            self.active_pane = slot;
        } else {
            self.pair[self.active_pane] = i;
        }
    }

    fn review_bar(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        fill(&p, r, 0, PAPER);
        let y = r.center().y;
        label(&p, 19., y, "Comparar layouts", BOLD, 16., INK);
        let mut x = 165.;
        for (i, title) in TITLES.iter().enumerate() {
            let w = [91., 116., 98.][i];
            let tab = rect(x, y - 16., w, 32.);
            let chosen = self.layout == i;
            if chosen {
                fill(&p, tab, 6, INK);
            } else {
                border(&p, tab, 6, 0xb7bab4);
            }
            let fg = if chosen { PAPER } else { INK };
            label(
                &p,
                x + 12.,
                y,
                ["A", "B", "C"][i],
                MONO,
                12.,
                if chosen { 0xbccabd } else { 0x536355 },
            );
            label(&p, x + 32., y, title, BOLD, 14., fg);
            if hit(ui, tab, ("layout", i), title, chosen) {
                self.layout = i;
            }
            x += w + 6.;
        }
        end(
            &p,
            r.right() - 20.,
            y,
            "Prévia  ·  sessões ilustrativas",
            BODY,
            14.,
            0x4a504a,
        );
    }

    fn focus(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        let w = if r.width() < 1020. { 228. } else { 266. };
        let h = r.height();
        fill(&p, r, 0, 0x131417);
        fill(&p, rect(0., 0., w, h), 0, 0x1c1c23);
        line(&p, w, 0., w, h, 0x36343d);
        icon(&p, pos2(29., 32.), "mark", 1.05, ACCENT[0]);
        label(&p, 51., 32., "Clodagy", BOLD, 24., WHITE);
        line(&p, 18., 64., w - 18., 64., 0x36343d);
        label(&p, 20., 96., "PROJETO ABERTO", BOLD, 11., MUTED);
        icon(&p, pos2(30., 129.), "folder", 0.94, 0xc4c0d1);
        label(&p, 49., 129., "clodagy", BOLD, 18., WHITE);
        label(&p, 49., 153., "~/clodagy", MONO, 12., MUTED);
        line(&p, 20., 179., w - 20., 179., 0x36343d);
        label(&p, 20., 205., "SESSÕES", BOLD, 11., MUTED);
        end(&p, w - 23., 205., "03", MONO, 12., MUTED);
        for (i, s) in self.sessions().iter().enumerate() {
            let row = rect(12., 226. + i as f32 * 61., w - 24., 55.);
            let y = row.center().y;
            if self.selected == i {
                fill(&p, row, 7, 0x35303f);
                fill(&p, rect(row.left(), y - 11., 3., 22.), 1, ACCENT[0]);
            }
            icon(&p, pos2(33., y - 6.), s.icon, 0.85, s.color);
            label(&p, 52., y - 8., s.name, BOLD, 15., WHITE);
            label(&p, 52., y + 13., s.command, MONO, 11.5, MUTED);
            if hit(ui, row, ("tree", i), s.name, self.selected == i) {
                self.select(i);
            }
        }
        if new_button(ui, rect(18., h - 57., w - 36., 35.), 0x35313f, 0xe1dbee) {
            self.choosing = Some(self.profiles[self.selected]);
        }
        let x = w + 31.;
        icon(&p, pos2(x + 7., 31.), "folder", 0.85, MUTED);
        label(&p, x + 24., 31., "clodagy   /   Sessões", BODY, 14., MUTED);
        line(&p, w, 62., r.right(), 62., 0x2d2e33);
        let s = &self.sessions()[self.selected];
        label(&p, x, 108., s.name, BOLD, 34., WHITE);
        label(
            &p,
            x,
            146.,
            &format!("{}    /    {}", s.tool, s.profile),
            MONO,
            13.,
            0xbcb6ce,
        );
        let tr = rect(w + 12., 179., r.width() - w - 24., h - 190.);
        fill(&p, tr, 8, 0x1a1b1f);
        border(&p, tr, 8, 0x303136);
        icon(
            &p,
            pos2(tr.left() + 22., tr.top() + 18.),
            "terminal",
            0.8,
            ACCENT[0],
        );
        label(
            &p,
            tr.left() + 41.,
            tr.top() + 18.,
            "Terminal",
            BOLD,
            13.,
            0xd7d5df,
        );
        line(
            &p,
            tr.left() + 1.,
            tr.top() + 35.,
            tr.right() - 1.,
            tr.top() + 35.,
            0x303136,
        );
        terminal(
            ui,
            rect(
                tr.left() + 1.,
                tr.top() + 36.,
                tr.width() - 2.,
                tr.height() - 42.,
            ),
            &self.sessions()[self.selected],
            0x1a1b1f,
        );
    }

    fn bench(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        let width = r.width();
        let h = r.height();
        let rail = 60.;
        fill(&p, r, 0, 0x101719);
        fill(&p, rect(0., 0., rail, h), 0, 0x172125);
        icon(&p, pos2(28., 29.), "mark", 1., ACCENT[1]);
        line(&p, 12., 57., rail - 12., 57., 0x394748);
        let project = rect(10., 74., 40., 40.);
        fill(&p, project, 10, 0x30473f);
        label(&p, 17., 94., "cl", MONO, 17., 0xbae5c7);
        line(&p, rail, 0., rail, h, 0x374246);
        label(&p, rail + 21., 27., "clodagy", BOLD, 24., WHITE);
        label(
            &p,
            rail + 118.,
            28.,
            "/    Bancada de terminais",
            BODY,
            15.,
            MUTED,
        );
        if new_button(ui, rect(width - 136., 12., 120., 32.), ACCENT[1], 0x162b27) {
            self.choosing = Some(self.profiles[self.selected]);
        }
        line(&p, rail, 55., width, 55., 0x344044);
        let tabw = ((width - rail - 32.) / 3.).min(226.);
        for (i, s) in self.sessions().iter().enumerate() {
            let x = rail + 8. + i as f32 * tabw;
            let tab = rect(x, 60., tabw - 3., 41.);
            if self.selected == i {
                fill(&p, tab, 4, 0x233437);
                fill(&p, rect(x + 1., 99., tab.width() - 2., 2.), 0, ACCENT[1]);
            }
            icon(&p, pos2(x + 18., 80.), s.icon, 0.82, s.color);
            label(
                &p,
                x + 35.,
                80.,
                s.name,
                BOLD,
                14.,
                if self.selected == i { WHITE } else { MUTED },
            );
            if hit(ui, tab, ("tab", i), s.name, self.selected == i) {
                self.select(i);
            }
        }
        line(&p, rail, 103., width, 103., 0x344044);
        let left = rail + 10.;
        let right = width - 10.;
        let mut x = left + (right - left) * self.fraction;
        let handle = ui
            .interact(
                rect(x - 5., 112., 10., h - 128.),
                ui.id().with("divider"),
                Sense::drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        if handle.dragged()
            && let Some(pos) = handle.interact_pointer_pos()
        {
            self.fraction = ((pos.x - left) / (right - left)).clamp(0.36, 0.64);
            x = left + (right - left) * self.fraction;
        }
        for (n, (start, end_x)) in [(left, x - 4.), (x + 4., right)].into_iter().enumerate() {
            let active = self.active_pane == n;
            let pr = rect(start, 115., end_x - start, h - 127.);
            let s = &self.sessions()[self.pair[n]];
            let bg = if active { 0x111b1e } else { 0x141b1e };
            fill(&p, pr, 5, bg);
            border(&p, pr, 5, if active { 0x5e8c82 } else { 0x344146 });
            let head = rect(start + 1., 116., pr.width() - 2., 60.);
            fill(&p, head, 4, if active { 0x20312f } else { 0x20292d });
            icon(
                &p,
                pos2(start + 22., 135.),
                "terminal",
                0.85,
                if active { ACCENT[1] } else { MUTED },
            );
            label(&p, start + 40., 135., s.tool, BOLD, 16., WHITE);
            label(&p, start + 40., 157., s.profile, MONO, 12., MUTED);
            if pr.width() > 340. {
                end(
                    &p,
                    end_x - 13.,
                    135.,
                    if active { "Em foco" } else { "Painel" },
                    BODY,
                    12.,
                    if active { ACCENT[1] } else { MUTED },
                );
            }
            terminal(
                ui,
                rect(start + 2., 177., pr.width() - 4., pr.bottom() - 181.),
                s,
                bg,
            );
            let body = Rect::from_min_max(pos2(pr.left(), head.bottom()), pr.max);
            let clicked_body = ui
                .interact(body, ui.id().with(("terminal", n)), Sense::click())
                .clicked();
            if hit(ui, head, ("pane", n), &format!("Focar {}", s.name), active) || clicked_body {
                self.active_pane = n;
                self.selected = self.pair[n];
            }
        }
        fill(&p, rect(x - 1., h / 2. + 20., 2., 22.), 1, 0x6e8881);
    }

    fn index(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        let width = r.width();
        let compact = r.height() < 680.;
        let m = if width < 1020. { 23. } else { 40. };
        let amber = ACCENT[2];
        fill(&p, r, 0, 0x211f1d);
        fill(&p, rect(0., 0., width, 54.), 0, 0x191917);
        icon(&p, pos2(m + 8., 27.), "mark", 0.92, amber);
        label(&p, m + 28., 27., "Clodagy", BOLD, 20., WHITE);
        line(&p, m + 116., 17., m + 116., 37., 0x55524b);
        icon(&p, pos2(m + 140., 27.), "folder", 0.82, 0xccc6ba);
        label(&p, m + 157., 27., "clodagy", BODY, 15., 0xe5e1d7);
        if new_button(
            ui,
            rect(width - m - 119., 11., 119., 32.),
            0xe4c19a,
            0x292521,
        ) {
            self.choosing = Some(self.profiles[self.selected]);
        }
        let title_y = if compact { 82. } else { 96. };
        label(
            &p,
            m,
            title_y,
            "Sessões do projeto",
            BOLD,
            if compact { 26. } else { 32. },
            0xf2ebdc,
        );
        end(&p, width - m, title_y, "~/clodagy", MONO, 13., 0xc3b8aa);
        let table_y = title_y + if compact { 30. } else { 42. };
        let col1 = m + 18.;
        let col2 = width * 0.39;
        let col3 = width * 0.60;
        let col4 = width * 0.80;
        for (pos, title) in [
            (col1, "SESSÃO"),
            (col2, "FERRAMENTA"),
            (col3, "PERFIL"),
            (col4, "COMANDO"),
        ] {
            label(&p, pos, table_y, title, BOLD, 11., 0xbab3a7);
        }
        let rh = if compact { 34. } else { 43. };
        let start = table_y + 14.;
        for (i, s) in self.sessions().iter().enumerate() {
            let row = rect(m, start + i as f32 * rh, width - 2. * m, rh);
            let y = row.center().y;
            if self.selected == i {
                fill(&p, row, 3, 0x40382e);
                fill(&p, rect(m, y - 9., 3., 18.), 1, amber);
            } else {
                line(&p, m, row.bottom(), width - m, row.bottom(), 0x38352f);
            }
            icon(&p, pos2(col1 + 6., y), s.icon, 0.85, s.color);
            label(&p, col1 + 28., y, s.name, BOLD, 15., 0xf2eee7);
            label(&p, col2, y, s.tool, BODY, 14., 0xdad8d1);
            label(&p, col3, y, s.profile, MONO, 12.5, 0xcfc6b9);
            label(&p, col4, y, s.command, MONO, 12.5, 0xcfc6b9);
            if hit(ui, row, ("index", i), s.name, self.selected == i) {
                self.select(i);
            }
        }
        let top = start + 3. * rh + if compact { 15. } else { 24. };
        line(&p, 0., top, width, top, 0x605548);
        fill(&p, rect(0., top + 1., width, 39.), 0, 0x302b25);
        icon(&p, pos2(m + 8., top + 20.), "terminal", 0.92, amber);
        label(
            &p,
            m + 29.,
            top + 20.,
            self.sessions()[self.selected].name,
            BOLD,
            15.,
            0xf4e8d7,
        );
        end(
            &p,
            width - m,
            top + 20.,
            "Terminal da sessão",
            BODY,
            13.,
            0xcdc3b6,
        );
        terminal(
            ui,
            rect(0., top + 40., width, r.height() - top - 40.),
            &self.sessions()[self.selected],
            0x161615,
        );
    }
}

impl Review {
    fn profile_dialog(&mut self, ctx: &Context, mut profile: usize) {
        let accent = ACCENT[self.layout];
        let frame = Frame::new()
            .fill(rgb(0x232529))
            .stroke((1., rgb(0x50545c)))
            .corner_radius(10)
            .inner_margin(22);
        let modal = Modal::new(Id::new("profiles"))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(165))
            .show(ctx, |ui| {
                ui.set_width(370.);
                ui.spacing_mut().item_spacing = vec2(7., 8.);
                ui.label(
                    RichText::new("Nova sessão")
                        .font(font(BOLD, 25.))
                        .color(rgb(WHITE)),
                );
                ui.label(
                    RichText::new("Escolha o perfil para visualizar um terminal de exemplo.")
                        .font(font(BODY, 14.))
                        .color(rgb(MUTED)),
                );
                ui.add_space(5.);
                for (i, &(session, profile_name, _)) in PROFILES.iter().enumerate() {
                    let s = &SESSIONS[session];
                    let (r, response) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 37.), Sense::click());
                    response.widget_info(|| {
                        WidgetInfo::selected(
                            WidgetType::SelectableLabel,
                            true,
                            profile == i,
                            format!("{} {}", s.tool, profile_name),
                        )
                    });
                    let p = ui.painter();
                    if profile == i || response.hovered() {
                        fill(p, r, 5, 0x33363b);
                    }
                    if response.has_focus() {
                        border(p, r, 5, 0x73a9ee);
                    }
                    icon(p, pos2(r.left() + 18., r.center().y), s.icon, 0.9, s.color);
                    label(p, r.left() + 37., r.center().y, s.tool, BOLD, 15., WHITE);
                    end(
                        p,
                        r.right() - 12.,
                        r.center().y,
                        profile_name,
                        MONO,
                        12.,
                        if profile == i { accent } else { MUTED },
                    );
                    if response.clicked() {
                        profile = i;
                    }
                }
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    let open = ui
                        .add(
                            Button::new(
                                RichText::new("Visualizar terminal")
                                    .color(rgb(INK))
                                    .strong(),
                            )
                            .fill(rgb(accent))
                            .min_size(vec2(146., 32.)),
                        )
                        .clicked();
                    let cancel = ui.button("Voltar").clicked();
                    (open, cancel)
                })
                .inner
            });
        self.choosing = Some(profile);
        if modal.inner.0 {
            let session = PROFILES[profile].0;
            self.profiles[session] = profile;
            self.select(session);
            self.choosing = None;
        }
        if modal.inner.1 || modal.should_close() {
            self.choosing = None;
        }
    }
}
impl eframe::App for Review {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if self.choosing.is_none() {
            for (i, k) in [Key::Num1, Key::Num2, Key::Num3].into_iter().enumerate() {
                if ctx.input_mut(|kb| kb.consume_key(Modifiers::NONE, k)) {
                    self.layout = i;
                }
            }
        }
        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            let all = ui.max_rect();
            let bar = rect(0., all.bottom() - 52., all.width(), 52.);
            let workspace = Rect::from_min_max(all.min, pos2(all.right(), bar.top()));
            ui.push_id(self.layout, |ui| match self.layout {
                0 => self.focus(ui, workspace),
                1 => self.bench(ui, workspace),
                _ => self.index(ui, workspace),
            });
            self.review_bar(ui, bar);
        });
        if let Some(profile) = self.choosing {
            self.profile_dialog(ctx, profile);
        }
    }
}

fn main() -> eframe::Result {
    let review = std::env::args().any(|arg| arg == "--revisar-a");
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1180., 750.])
            .with_min_inner_size([800., 570.])
            .with_app_id(if review {
                "clodagy-revisao-foco"
            } else {
                "clodagy-layouts"
            }),
        ..Default::default()
    };
    eframe::run_native(
        if review {
            "Clodagy · Revisão do Foco"
        } else {
            "Clodagy · Comparar layouts"
        },
        options,
        Box::new(move |cc| {
            fonts(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(Visuals::dark());
            if review {
                Ok(Box::new(focus_review::FocusReview::default()))
            } else {
                Ok(Box::new(Review::default()))
            }
        }),
    )
}
