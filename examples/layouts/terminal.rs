use super::paint::*;
use eframe::egui::*;

#[derive(Clone, Copy)]
pub struct Session {
    pub name: &'static str,
    pub tool: &'static str,
    pub profile: &'static str,
    pub command: &'static str,
    pub icon: &'static str,
    pub color: u32,
    question: &'static str,
    action: &'static str,
    files: [&'static str; 2],
    reply: &'static str,
}
pub const SESSIONS: [Session; 3] = [
    Session {
        name: "Revisão de perfis",
        tool: "Claude Code",
        profile: "claude-empresa",
        command: "claude-empresa",
        icon: "claude",
        color: 0xefac86,
        question: "Como os perfis aparecem no seletor?",
        action: "Lendo a descoberta de perfis",
        files: ["src/agents/profiles.rs", "src/ui/launcher.rs"],
        reply: "O seletor agrupa os perfis por ferramenta. O nome escolhido acompanha a sessão no terminal.",
    },
    Session {
        name: "Testes do terminal",
        tool: "Codex CLI",
        profile: "Principal",
        command: "codex",
        icon: "codex",
        color: 0x8edbc9,
        question: "Quais cenários de terminal devo testar?",
        action: "Consultando os cenários documentados",
        files: ["docs/VALIDACAO.md", "src/terminal.rs"],
        reply: "Comece com entrada e saída, alterne entre duas sessões e redimensione cada painel.",
    },
    Session {
        name: "Documentação",
        tool: "Antigravity CLI",
        profile: "Principal",
        command: "agy",
        icon: "agy",
        color: 0x9eb9f2,
        question: "Onde está documentado o cadastro manual?",
        action: "Procurando as instruções do projeto",
        files: ["README.md", "docs/PERFIS.md"],
        reply: "O guia de perfis descreve o cadastro por caminho e como identificar o executável local.",
    },
];

fn paragraph(p: &Painter, x: f32, y: f32, width: f32, content: &str, size: f32, color: u32) -> f32 {
    let galley = p.layout(
        content.to_owned(),
        font(MONO, size),
        rgb(color),
        width.max(40.),
    );
    let height = galley.size().y;
    p.galley(pos2(x, y), galley, rgb(color));
    y + height
}

pub fn terminal(ui: &Ui, r: Rect, s: &Session, background: u32) {
    terminal_in(ui, r, s, background, "~/clodagy");
}

pub fn terminal_in(ui: &Ui, r: Rect, s: &Session, background: u32, directory: &str) {
    let p = ui.painter_at(r);
    fill(&p, r, 0, background);
    let compact = r.height() < 400.;
    let narrow = r.width() < 570.;
    let pad = if compact {
        18.
    } else if narrow {
        22.
    } else {
        34.
    };
    let x = r.left() + pad;
    let inner = r.width() - pad * 2.;
    let prompt_y = r.bottom() - if compact { 33. } else { 59. };
    let scroll =
        p.with_clip_rect(Rect::from_min_max(r.min, pos2(r.right(), prompt_y - 8.)).intersect(r));
    let size = if narrow || compact { 13. } else { 15. };
    let mut y = r.top() + if compact { 14. } else { 28. };
    if !compact {
        label(&scroll, x, y + 4., directory, MONO, size, 0x8c99a7);
        label(
            &scroll,
            x,
            y + 30.,
            &format!("$ {}", s.command),
            MONO,
            size,
            WHITE,
        );
        y += if narrow { 67. } else { 76. };
    }
    fill(
        &scroll,
        rect(x, y, 3., if compact { 33. } else { 42. }),
        1,
        s.color,
    );
    let ident = if compact {
        format!("{}  /  {}", s.tool, s.profile)
    } else {
        s.tool.to_string()
    };
    label(
        &scroll,
        x + 13.,
        y + 9.,
        &ident,
        MONO,
        if compact { 14. } else { 18. },
        s.color,
    );
    if !compact {
        label(
            &scroll,
            x + 13.,
            y + 32.,
            &format!("perfil  {}", s.profile),
            MONO,
            12.,
            MUTED,
        );
    }
    y += if compact { 36. } else { 70. };
    y = paragraph(
        &scroll,
        x,
        y,
        inner,
        &format!("› {}", s.question),
        size,
        0xe2e5eb,
    ) + if compact { 10. } else { 22. };
    if r.height() > 240. {
        y = paragraph(&scroll, x, y, inner, s.action, size, 0xa6afbb) + 8.;
        for (n, f) in s.files.iter().enumerate() {
            label(
                &scroll,
                x + 8.,
                y + 9.,
                if n == 0 { "├" } else { "└" },
                MONO,
                size,
                0x788292,
            );
            label(&scroll, x + 28., y + 9., f, MONO, size, 0xbdc8d9);
            y += size + 7.;
        }
        y += 18.;
    }
    paragraph(&scroll, x, y, inner, s.reply, size, 0xd3d6df);
    line(&p, x, prompt_y, r.right() - pad, prompt_y, 0x3a404a);
    label(&p, x + 3., prompt_y + 17., "›", MONO, 17., s.color);
    fill(&p, rect(x + 24., prompt_y + 11., 7., 14.), 0, s.color);
    if !compact {
        label(&p, x, r.bottom() - 12., "?  atalhos", MONO, 11., MUTED);
    }
}
