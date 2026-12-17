//! Focus layout review. Preview sessions are in-memory design examples.
use super::paint::*;
use super::terminal::{SESSIONS, Session, terminal_in};
use super::{PROFILES, Review};
use eframe::egui::{self, *};

const BASE: u32 = 0x14171c;
const NAV: u32 = 0x1b1e25;
const HEADER: u32 = 0x191c22;
const EDGE: u32 = 0x363b46;
const ACCENT: u32 = 0xd1c7fa;
const SUB: u32 = 0xaeb5c4;
const PROJECTS: [(&str, &str); 2] = [("clodagy", "~/clodagy"), ("manual", "~/manual")];

struct Entry {
    title: String,
    profile: usize,
}
impl Entry {
    fn session(&self) -> Session {
        let (i, profile, command) = PROFILES[self.profile];
        let mut s = SESSIONS[i];
        s.profile = profile;
        s.command = command;
        s
    }
    fn matches(&self, q: &str) -> bool {
        let s = self.session();
        [self.title.as_str(), s.tool, s.profile, s.command]
            .iter()
            .any(|v| v.to_lowercase().contains(q))
    }
}

#[derive(Default)]
struct Project {
    entries: Vec<Entry>,
    active: usize,
    peer: Option<usize>,
    active_last: bool,
    reveal: bool,
    ratio: f32,
}
impl Project {
    fn select(&mut self, i: usize) {
        if self.peer == Some(i) {
            self.peer = Some(self.active);
            self.active_last = !self.active_last;
        }
        self.active = i;
        self.reveal = true;
    }
}
struct Draft {
    profile: usize,
    title: String,
}
enum Dialog {
    Projects,
    Create(Draft),
}

pub(super) struct FocusReview {
    original: Review,
    revised: bool,
    projects: [Project; 2],
    current: usize,
    folded: bool,
    query: String,
    focus_filter: bool,
    dialog: Option<Dialog>,
}
impl Default for FocusReview {
    fn default() -> Self {
        let mut first = Project::default();
        for (s, i) in SESSIONS.iter().zip([1, 3, 4]) {
            first.entries.push(Entry {
                title: s.name.into(),
                profile: i,
            });
        }
        Self {
            original: Review::default(),
            revised: true,
            projects: [first, Project::default()],
            current: 0,
            folded: false,
            query: String::new(),
            focus_filter: false,
            dialog: None,
        }
    }
}

fn caption(p: &Painter, r: Rect, text: &str, kind: &str, size: f32, color: u32) {
    let mut job = text::LayoutJob::simple_singleline(text.to_owned(), font(kind, size), rgb(color));
    job.wrap = text::TextWrapping::truncate_at_width(r.width());
    let galley = p.layout_job(job);
    let top = r.center().y - galley.size().y * 0.5;
    p.galley(pos2(r.left(), top), galley, rgb(color));
}
fn action(ui: &mut Ui, r: Rect, id: impl std::hash::Hash, name: &str, selected: bool) -> Response {
    let res = ui
        .interact(r, ui.id().with(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    res.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, name));
    if res.hovered() {
        ui.painter()
            .rect_filled(r, 5, Color32::from_white_alpha(11));
    }
    if res.has_focus() {
        ui.painter()
            .rect_stroke(r.shrink(1.), 5, (1.5, rgb(0xa6c4ff)), StrokeKind::Inside);
    }
    res
}
fn cta(ui: &mut Ui, r: Rect, shortcut: bool) -> bool {
    let p = ui.painter();
    fill(p, r, 7, ACCENT);
    icon(
        p,
        pos2(r.left() + 16., r.center().y),
        "plus",
        0.96,
        0x292635,
    );
    label(
        p,
        r.left() + 32.,
        r.center().y,
        "Nova sessão",
        BOLD,
        15.,
        0x25242b,
    );
    if shortcut {
        end(
            p,
            r.right() - 12.,
            r.center().y,
            "Ctrl+Alt+T",
            MONO,
            11.,
            0x494351,
        );
    }
    action(ui, r, "add", "Nova sessão", false).clicked()
}
fn area(ui: &mut Ui, id: &str, r: Rect) -> Ui {
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(r)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(r.intersect(ui.clip_rect()));
    child
}
impl FocusReview {
    fn start(&mut self) {
        let project = &self.projects[self.current];
        self.dialog = Some(Dialog::Create(Draft {
            profile: project.entries.get(project.active).map_or(1, |e| e.profile),
            title: String::new(),
        }));
    }
    fn project(&mut self, index: usize) {
        self.current = index;
        self.query.clear();
    }
    fn navigation(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        let w = r.width();
        fill(&p, r, 0, NAV);
        line(&p, w - 1., 0., w - 1., r.bottom(), EDGE);
        let toggle = if self.folded {
            rect(8., 56., 36., 34.)
        } else {
            rect(w - 49., 11., 35., 32.)
        };
        if self.folded {
            icon(&p, pos2(25., 27.), "mark", 1.02, ACCENT);
        } else {
            fill(&p, rect(18., 14., 27., 27.), 7, 0x3b364b);
            icon(&p, pos2(30., 27.), "mark", 0.8, ACCENT);
            label(&p, 55., 27., "Clodagy", BOLD, 21., WHITE);
        }
        icon(&p, toggle.center(), "sidebar", 0.91, SUB);
        let verb = if self.folded {
            "Mostrar lateral"
        } else {
            "Recolher lateral"
        };
        if action(ui, toggle, "fold", verb, self.folded)
            .on_hover_text(verb)
            .clicked()
        {
            self.folded = !self.folded;
            return;
        }
        if self.folded {
            for (k, icon_name, y, tip) in [
                (0, "folder", 108., "Trocar projeto"),
                (1, "plus", 152., "Nova sessão"),
                (2, "search", 196., "Buscar sessão"),
            ] {
                let button = rect(8., y - 16., 36., 34.);
                if k == 1 {
                    fill(&p, button, 6, 0x383347);
                }
                icon(
                    &p,
                    button.center(),
                    icon_name,
                    0.95,
                    if k == 1 { ACCENT } else { SUB },
                );
                if action(ui, button, ("rail", k), tip, false)
                    .on_hover_text(tip)
                    .clicked()
                {
                    match k {
                        0 => self.dialog = Some(Dialog::Projects),
                        1 => self.start(),
                        _ => {
                            self.folded = false;
                            self.focus_filter = true;
                        }
                    }
                }
            }
            return;
        }
        line(&p, 15., 54., w - 15., 54., EDGE);
        label(&p, 18., 77., "Projeto", BOLD, 13., SUB);
        let project = rect(14., 91., w - 28., 48.);
        fill(&p, project, 7, 0x282c34);
        border(&p, project, 7, 0x3d424e);
        icon(&p, pos2(34., 115.), "folder", 0.98, ACCENT);
        label(&p, 54., 115., PROJECTS[self.current].0, BOLD, 17., WHITE);
        icon(&p, pos2(w - 33., 115.), "down", 0.9, SUB);
        if action(ui, project, "project", "Trocar projeto", false)
            .on_hover_text(PROJECTS[self.current].1)
            .clicked()
        {
            self.dialog = Some(Dialog::Projects);
        }
        if cta(ui, rect(14., 150., w - 28., 35.), w >= 250.) {
            self.start();
        }
        let project = &self.projects[self.current];
        label(&p, 19., 217., "Sessões", BOLD, 16., WHITE);
        let search = rect(14., 238., w - 28., 33.);
        fill(&p, search, 6, BASE);
        border(&p, search, 6, EDGE);
        icon(&p, pos2(30., 254.5), "search", 0.83, SUB);
        let has_query = !self.query.is_empty();
        let filter_id = Id::new("focus-query");
        if self.dialog.is_none()
            && !self.query.is_empty()
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.query.clear();
            ui.memory_mut(|m| m.surrender_focus(filter_id));
        }
        let edit = ui.put(
            rect(45., 240., w - 100., 28.),
            TextEdit::singleline(&mut self.query)
                .id(filter_id)
                .frame(false)
                .font(font(BODY, 13.))
                .margin(vec2(0., 5.))
                .hint_text(RichText::new("Buscar sessão").color(rgb(SUB))),
        );
        if self.focus_filter {
            edit.request_focus();
            self.focus_filter = false;
        }
        if edit.has_focus() {
            border(&p, search, 6, 0xa6c4ff);
        }
        if has_query {
            let clear = rect(w - 49., 239., 33., 31.);
            label(
                &p,
                clear.center().x - 4.,
                clear.center().y,
                "×",
                BOLD,
                17.,
                SUB,
            );
            if action(ui, clear, "clear", "Limpar busca", false)
                .on_hover_text("Limpar busca")
                .clicked()
            {
                self.query.clear();
            }
        } else {
            end(&p, w - 23., 254.5, "Ctrl+K", MONO, 10., SUB);
        }
        let query = self.query.trim().to_lowercase();
        let entries = &project.entries;
        let count = if query.is_empty() {
            entries.len().to_string()
        } else {
            format!(
                "{} de {}",
                entries.iter().filter(|e| e.matches(&query)).count(),
                entries.len()
            )
        };
        end(&p, w - 19., 217., &count, MONO, 12.5, SUB);
        let mut list = area(
            ui,
            "sessions-list",
            rect(9., 282., w - 18., r.bottom() - 291.),
        );
        let mut pick = None;
        ScrollArea::vertical()
            .id_salt(("project-rows", self.current))
            .auto_shrink([false, false])
            .show(&mut list, |ui| {
                let mut count = 0;
                for (i, entry) in entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.matches(&query))
                {
                    let (row, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 49.), Sense::hover());
                    let selected = i == project.active;
                    if selected && project.reveal {
                        ui.scroll_to_rect(row, None);
                    }
                    let s = entry.session();
                    let y = row.center().y;
                    let x = row.left();
                    let p = ui.painter();
                    if selected {
                        fill(p, row, 6, 0x322f40);
                        fill(p, rect(x, y - 13., 3., 26.), 1, ACCENT);
                    }
                    icon(p, pos2(x + 18., y - 6.), s.icon, 0.81, s.color);
                    caption(
                        p,
                        rect(x + 36., y - 17., row.width() - 43., 20.),
                        &entry.title,
                        BOLD,
                        15.,
                        WHITE,
                    );
                    let subtitle = format!("{} · {}", s.tool.trim_end_matches(" CLI"), s.profile);
                    caption(
                        p,
                        rect(x + 36., y + 4., row.width() - 43., 17.),
                        &subtitle,
                        BODY,
                        12.5,
                        SUB,
                    );
                    let full = format!("{}\n{} · {}", entry.title, s.tool, s.profile);
                    if action(ui, row, ("entry", i), &full, selected)
                        .on_hover_text(full)
                        .clicked()
                    {
                        pick = Some(i);
                    }
                    count += 1;
                }
                if count == 0 {
                    ui.add_space(5.);
                    ui.label(
                        RichText::new(if entries.is_empty() {
                            "Nenhuma sessão neste projeto"
                        } else {
                            "Nenhuma sessão encontrada"
                        })
                        .color(rgb(SUB)),
                    );
                    if !query.is_empty() && ui.button("Limpar busca").clicked() {
                        self.query.clear();
                    }
                }
            });
        self.projects[self.current].reveal = false;
        if let Some(i) = pick {
            self.projects[self.current].select(i);
        }
    }
    fn workspace(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        let x = r.left();
        fill(&p, r, 0, BASE);
        let (project_name, path) = PROJECTS[self.current];
        let project = &mut self.projects[self.current];
        if project.entries.is_empty() {
            let mid = r.center();
            icon(&p, pos2(mid.x, mid.y - 72.), "folder", 1.6, ACCENT);
            p.text(
                pos2(mid.x, mid.y - 28.),
                Align2::CENTER_CENTER,
                "Primeira sessão",
                font(BOLD, 26.),
                rgb(WHITE),
            );
            p.text(
                pos2(mid.x, mid.y + 2.),
                Align2::CENTER_CENTER,
                format!("Escolha um perfil para trabalhar em {project_name}."),
                font(BODY, 15.),
                rgb(SUB),
            );
            if ui
                .push_id("empty-project", |ui| {
                    cta(ui, rect(mid.x - 62., mid.y + 30., 124., 36.), false)
                })
                .inner
            {
                self.start();
            }
            return;
        }
        let header = rect(x, 0., r.width(), 78.);
        fill(&p, header, 0, HEADER);
        let selected = &project.entries[project.active];
        let s = selected.session();
        let title = rect(x + 24., 8., r.width() - 168., 31.);
        caption(&p, title, &selected.title, BOLD, 24., WHITE);
        ui.interact(title, ui.id().with("full-title"), Sense::hover())
            .on_hover_text(&selected.title);
        icon(&p, pos2(x + 31., 55.), s.icon, 0.78, s.color);
        let meta = format!("{}   /   {}", s.tool, s.profile);
        caption(
            &p,
            rect(x + 47., 43., r.width() - 191., 24.),
            &meta,
            MONO,
            12.5,
            SUB,
        );
        let split_btn = rect(r.right() - 113., 22., 94., 33.);
        let split = project.peer.is_some();
        let enabled = project.entries.len() >= 2;
        let verb = if split { "Reunir" } else { "Dividir" };
        fill(&p, split_btn, 6, if enabled { 0x292e38 } else { HEADER });
        border(&p, split_btn, 6, EDGE);
        let color = if enabled { WHITE } else { SUB };
        icon(
            &p,
            pos2(split_btn.left() + 18., split_btn.center().y),
            "split",
            0.83,
            color,
        );
        label(
            &p,
            split_btn.left() + 36.,
            split_btn.center().y,
            verb,
            BOLD,
            14.,
            color,
        );
        if enabled {
            if action(ui, split_btn, "split", verb, split)
                .on_hover_text(if split {
                    "Voltar a um terminal"
                } else {
                    "Mostrar duas sessões deste projeto"
                })
                .clicked()
            {
                project.peer = if split {
                    None
                } else {
                    Some((project.active + 1) % project.entries.len())
                };
                project.ratio = 0.5;
                project.active_last = false;
            }
        } else {
            ui.interact(split_btn, ui.id().with("disabled-split"), Sense::hover())
                .on_hover_text("Crie outra sessão neste projeto para dividir.");
        }
        line(&p, x, 77., r.right(), 77., EDGE);
        let bottom = r.bottom() - 27.;
        let body = Rect::from_min_max(pos2(x, 78.), pos2(r.right(), bottom));
        if let Some(second) = project.peer {
            let horizontal = r.width() >= 820.;
            let (start, span) = if horizontal {
                (body.left(), body.width())
            } else {
                (body.top(), body.height())
            };
            let split_at = start + project.ratio * span;
            let handle = if horizontal {
                rect(split_at - 4., body.top(), 8., body.height())
            } else {
                rect(x, split_at - 4., body.width(), 8.)
            };
            let drag = ui
                .interact(handle, ui.id().with("split-divider"), Sense::drag())
                .on_hover_cursor(if horizontal {
                    CursorIcon::ResizeHorizontal
                } else {
                    CursorIcon::ResizeVertical
                });
            if drag.dragged()
                && let Some(pos) = drag.interact_pointer_pos()
            {
                project.ratio =
                    (((if horizontal { pos.x } else { pos.y }) - start) / span).clamp(0.35, 0.65);
            }
            let cut = start + project.ratio * span;
            let (first, last) = if horizontal {
                (
                    Rect::from_min_max(body.min, pos2(cut - 3., body.bottom())),
                    Rect::from_min_max(pos2(cut + 3., body.top()), body.max),
                )
            } else {
                (
                    Rect::from_min_max(body.min, pos2(body.right(), cut - 3.)),
                    Rect::from_min_max(pos2(x, cut + 3.), body.max),
                )
            };
            fill(&p, body, 0, EDGE);
            let mut switch = false;
            let ids = if project.active_last {
                [second, project.active]
            } else {
                [project.active, second]
            };
            for (pane, idx) in [first, last].into_iter().zip(ids) {
                let e = &project.entries[idx];
                let s = e.session();
                let head = rect(pane.left(), pane.top(), pane.width(), 32.);
                let active = idx == project.active;
                fill(&p, head, 0, if active { 0x302d39 } else { 0x242730 });
                icon(
                    &p,
                    pos2(head.left() + 14., head.center().y),
                    s.icon,
                    0.8,
                    s.color,
                );
                let text = format!("{}  ·  {}", e.title, s.profile);
                caption(
                    &p,
                    rect(head.left() + 29., head.top(), head.width() - 35., 32.),
                    &text,
                    BOLD,
                    13.,
                    WHITE,
                );
                if active {
                    fill(&p, rect(head.left(), head.top(), 3., 32.), 0, ACCENT);
                }
                let tr = Rect::from_min_max(pos2(pane.left(), head.bottom()), pane.max);
                terminal_in(ui, tr, &s, BASE, path);
                let res = action(ui, head, ("pane", idx), &text, active).on_hover_text(text);
                let body_click = ui
                    .interact(tr, ui.id().with(("focus-pane", idx)), Sense::click())
                    .clicked();
                if !active && (res.clicked() || body_click) {
                    switch = true;
                }
            }
            if switch {
                project.select(second);
            }
        } else {
            terminal_in(ui, body, &s, BASE, path);
        }
        fill(&p, rect(x, bottom, r.width(), 27.), 0, HEADER);
        line(&p, x, bottom, r.right(), bottom, EDGE);
        icon(&p, pos2(x + 18., bottom + 14.), "folder", 0.7, SUB);
        label(&p, x + 33., bottom + 14., path, MONO, 11.5, SUB);
        if project.entries.len() > 1 {
            end(
                &p,
                r.right() - 15.,
                bottom + 14.,
                &format!("{} sessões nesta pasta", project.entries.len()),
                BODY,
                12.,
                SUB,
            );
        }
    }

    fn review_bar(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        fill(&p, r, 0, 0x20232a);
        line(&p, 0., r.top(), r.right(), r.top(), EDGE);
        label(&p, 14., r.center().y, "Revisão do layout A", BOLD, 13., SUB);
        for (i, (name, x, w)) in [("Original", 154., 78.), ("Refinado", 235., 88.)]
            .into_iter()
            .enumerate()
        {
            let selected = self.revised == (i == 1);
            let item = rect(x, r.center().y - 14., w, 28.);
            if selected {
                fill(&p, item, 5, 0x413d50);
            }
            p.text(
                item.center(),
                Align2::CENTER_CENTER,
                name,
                font(BOLD, 13.),
                rgb(if selected { 0xeee9fd } else { SUB }),
            );
            if action(ui, item, ("version", i), name, selected)
                .on_hover_text(if i == 0 { "Alt+1" } else { "Alt+2" })
                .clicked()
            {
                self.revised = i == 1;
            }
        }
        end(
            &p,
            r.right() - 16.,
            r.center().y,
            "Prévia · sessões ilustrativas",
            BODY,
            12.,
            SUB,
        );
    }

    fn dialogs(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let frame = Frame::new()
            .fill(rgb(NAV))
            .stroke((1., rgb(EDGE)))
            .corner_radius(11)
            .inner_margin(22);
        let modal = Modal::new(Id::new("refined-dialog"))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(155))
            .show(ctx, |ui| {
                ui.set_width(420.);
                ui.spacing_mut().item_spacing = vec2(8., 7.);
                match &mut dialog {
                    Dialog::Projects => {
                        ui.label(
                            RichText::new("Trocar projeto")
                                .font(font(BOLD, 23.))
                                .color(rgb(WHITE)),
                        );
                        ui.add_space(7.);
                        for (i, (name, path)) in PROJECTS.iter().enumerate() {
                            let (r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 47.),
                                Sense::hover(),
                            );
                            if self.current == i {
                                fill(ui.painter(), r, 5, 0x32303e);
                            }
                            icon(
                                ui.painter(),
                                pos2(r.left() + 15., r.center().y),
                                "folder",
                                0.88,
                                ACCENT,
                            );
                            label(
                                ui.painter(),
                                r.left() + 33.,
                                r.center().y - 8.,
                                name,
                                BOLD,
                                15.,
                                WHITE,
                            );
                            label(
                                ui.painter(),
                                r.left() + 33.,
                                r.center().y + 10.,
                                path,
                                MONO,
                                11.5,
                                SUB,
                            );
                            end(
                                ui.painter(),
                                r.right() - 12.,
                                r.center().y,
                                &match self.projects[i].entries.len() {
                                    1 => "1 sessão".to_owned(),
                                    n => format!("{n} sessões"),
                                },
                                BODY,
                                13.,
                                SUB,
                            );
                            if action(ui, r, ("project", i), name, self.current == i).clicked() {
                                self.project(i);
                                return true;
                            }
                        }
                        ui.button("Voltar").clicked()
                    }
                    Dialog::Create(draft) => {
                        ui.label(
                            RichText::new("Nova sessão")
                                .font(font(BOLD, 24.))
                                .color(rgb(WHITE)),
                        );
                        ui.label(
                            RichText::new(PROJECTS[self.current].1)
                                .font(font(MONO, 12.))
                                .color(rgb(SUB)),
                        );
                        ui.add_space(7.);
                        ui.label(
                            RichText::new("Ferramenta")
                                .font(font(BOLD, 14.))
                                .color(rgb(WHITE)),
                        );
                        ui.horizontal(|ui| {
                            for (i, s) in SESSIONS.iter().enumerate() {
                                let selected = PROFILES[draft.profile].0 == i;
                                let res =
                                    ui.add_sized(
                                        [124., 30.],
                                        egui::Button::new(
                                            RichText::new(s.tool).color(rgb(if selected {
                                                WHITE
                                            } else {
                                                SUB
                                            })),
                                        )
                                        .fill(rgb(if selected { 0x433d54 } else { 0x282c34 })),
                                    );
                                if res.clicked() && !selected {
                                    draft.profile = PROFILES.iter().position(|v| v.0 == i).unwrap();
                                }
                            }
                        });
                        ui.add_space(2.);
                        ui.label(
                            RichText::new("Perfil de execução")
                                .font(font(BOLD, 14.))
                                .color(rgb(WHITE)),
                        );
                        let tool = PROFILES[draft.profile].0;
                        for (i, &(family, name, command)) in
                            PROFILES.iter().enumerate().filter(|(_, v)| v.0 == tool)
                        {
                            let (r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 29.),
                                Sense::hover(),
                            );
                            let selected = i == draft.profile;
                            if selected {
                                fill(ui.painter(), r, 4, 0x322f40);
                            }
                            let center = pos2(r.left() + 14., r.center().y);
                            ui.painter().circle_stroke(
                                center,
                                5.5,
                                (1., rgb(if selected { ACCENT } else { SUB })),
                            );
                            if selected {
                                ui.painter().circle_filled(center, 2.5, rgb(ACCENT));
                            }
                            label(
                                ui.painter(),
                                r.left() + 29.,
                                r.center().y,
                                name,
                                BODY,
                                14.,
                                WHITE,
                            );
                            end(
                                ui.painter(),
                                r.right() - 9.,
                                r.center().y,
                                &format!("$ {command}"),
                                MONO,
                                12.,
                                SUB,
                            );
                            if action(ui, r, ("profile", family, i), name, selected).clicked() {
                                draft.profile = i;
                            }
                        }
                        ui.add_space(3.);
                        ui.label(
                            RichText::new("Nome da sessão")
                                .font(font(BOLD, 14.))
                                .color(rgb(WHITE)),
                        );
                        let proposed =
                            format!("{} · {}", SESSIONS[tool].tool, PROFILES[draft.profile].1);
                        let edit = ui.add_sized(
                            [ui.available_width(), 31.],
                            TextEdit::singleline(&mut draft.title)
                                .char_limit(120)
                                .hint_text(RichText::new(&proposed).color(rgb(SUB))),
                        );
                        ui.add_space(5.);
                        let confirm = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        let (create, cancel) = ui
                            .horizontal(|ui| {
                                let create = ui
                                    .add_sized(
                                        [137., 33.],
                                        Button::new(
                                            RichText::new("Criar na prévia")
                                                .color(rgb(0x25242b))
                                                .strong(),
                                        )
                                        .fill(rgb(ACCENT)),
                                    )
                                    .clicked();
                                (
                                    create,
                                    ui.add_sized([73., 33.], Button::new("Voltar")).clicked(),
                                )
                            })
                            .inner;
                        if create || confirm {
                            let project = &mut self.projects[self.current];
                            let title = draft.title.trim();
                            project.entries.push(Entry {
                                title: if title.is_empty() {
                                    proposed
                                } else {
                                    title.into()
                                },
                                profile: draft.profile,
                            });
                            project.select(project.entries.len() - 1);
                            self.query.clear();
                            return true;
                        }
                        cancel
                    }
                }
            });
        if !modal.inner && !modal.should_close() {
            self.dialog = Some(dialog);
        }
    }
}

impl eframe::App for FocusReview {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if self.dialog.is_none() && self.original.choosing.is_none() {
            for (key, revised) in [(Key::Num1, false), (Key::Num2, true)] {
                if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, key)) {
                    self.revised = revised;
                }
            }
            if self.revised {
                if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::K)) {
                    self.folded = false;
                    self.focus_filter = true;
                }
                if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::ALT, Key::T)) {
                    self.start();
                }
            }
        }
        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            let all = ui.max_rect();
            let bar = rect(0., all.height() - 38., all.width(), 38.);
            let work = Rect::from_min_max(all.min, pos2(all.right(), bar.top()));
            if self.revised {
                let w = if self.folded {
                    53.
                } else if all.width() < 1000. {
                    225.
                } else {
                    263.
                };
                self.navigation(ui, rect(0., 0., w, work.height()));
                self.workspace(ui, rect(w, 0., work.width() - w, work.height()));
            } else {
                self.original.focus(ui, work);
            }
            self.review_bar(ui, bar);
        });
        if self.revised {
            self.dialogs(ctx);
        } else if let Some(profile) = self.original.choosing {
            self.original.profile_dialog(ctx, profile);
        }
    }
}
