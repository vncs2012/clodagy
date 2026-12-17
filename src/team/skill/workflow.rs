//! Read the routing table and the numbered procedure it points to.
//! This projection is for inspection during import.
use super::{
    SKILL_FILE, Skill, directory, entry_root, fd_path, read_text, read_text_file, regular_entry,
    skill_name, split_markdown,
};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    hash::{BuildHasher, RandomState},
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
    rc::Rc,
    sync::OnceLock,
};

mod reports;
pub(crate) use reports::Stream;

const MAX_ROUTES: usize = 12;
const MAX_STAGES: usize = 24;
const DOCUMENT_BUDGET: u64 = 1024 * 1024;
const HEADERS: [&str; 3] = ["Pedido", "Consultar antes de executar", "Encerrar quando"];

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Route {
    pub title: String,
    pub references: Vec<String>,
    pub finish: String,
    pub stages: Vec<Stage>,
    pub ordered: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Stage {
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Phase {
    Running,
    Done,
    Blocked,
    Skipped,
}

impl Phase {
    fn parse(raw: &str) -> Option<Self> {
        Some(match raw {
            "iniciada" => Self::Running,
            "concluida" | "concluída" => Self::Done,
            "bloqueada" => Self::Blocked,
            "dispensada" => Self::Skipped,
            _ => return None,
        })
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Progress {
    pub routes: Vec<Route>,
    pub last: Option<(usize, usize)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<std::path::PathBuf>,
    reports: Vec<((usize, usize), Phase)>,
}

impl Progress {
    pub fn load(entry: &Path) -> Self {
        let mut budget = DOCUMENT_BUDGET;
        let routes = entry
            .parent()
            .and_then(|root| directory(root).ok())
            .and_then(|root| read_text(&fd_path(&root).join(super::SKILL_FILE), &mut budget).ok())
            .map_or_else(Vec::new, |body| read_from(entry, &body));
        Self {
            routes,
            entry: Some(entry.to_path_buf()),
            ..Self::default()
        }
    }

    pub fn phase(&self, route: usize, step: usize) -> Option<Phase> {
        self.reports
            .iter()
            .find_map(|&(key, phase)| (key == (route, step)).then_some(phase))
    }

    pub fn prompt(&self) -> String {
        if self.routes.is_empty() {
            return String::new();
        }
        let mut text = String::from(
            "\n\nAcompanhamento no Clodagy. Depois de escolher o modo pelo SKILL.md, \
             informe o andamento em linhas próprias da conversa principal, antes e depois de cada fase, \
             inclusive enquanto delega. Use o formato [[fluxo M E iniciada]], [[fluxo M E concluida]], \
             [[fluxo M E bloqueada]] ou [[fluxo M E dispensada]], trocando M pelo número do modo e E \
             pelo número da etapa abaixo. Emita cada linha como mensagem de progresso quando o fato ocorrer. \
             Reporte apenas fases do modo em uso e sinalize a conclusão quando houver evidência. \
             Esta lista serve para acompanhar a execução e não muda as decisões do SKILL.md.\n",
        );
        for (i, route) in self.routes.iter().enumerate() {
            text.push_str(&format!(
                "\n{} · {}\n",
                i + 1,
                crate::chat::excerpt(&route.title, 140)
            ));
            for (j, stage) in route.stages.iter().enumerate() {
                text.push_str(&format!(
                    "  {}. {}\n",
                    j + 1,
                    crate::chat::excerpt(&stage.title, 100)
                ));
            }
        }
        text
    }

    pub fn handoff(&self) -> Option<String> {
        let entry = self.entry.as_deref()?;
        let mut text = super::super::plan::native_context(entry);
        if let Some((mode, step)) = self.last
            && let Some(route) = self.routes.get(mode)
            && let Some(stage) = route.stages.get(step)
        {
            text.push_str(&format!(
                "\n\nÚltimo relato do orquestrador anterior\nModo: {}\nEtapa: {}\nConfira o estado real antes de continuar.",
                route.title, stage.title
            ));
        }
        text.push_str(&self.prompt());
        Some(text.trim().to_owned())
    }
}

pub(crate) fn read(skill: &Skill) -> Vec<Route> {
    read_from(&skill.path, &skill.body)
}

fn read_from(entry: &Path, body: &str) -> Vec<Route> {
    let mut budget = DOCUMENT_BUDGET;
    let root = entry.parent().and_then(|root| directory(root).ok());
    let (_, body) = split_markdown(body);
    routes(body, plain, |file| {
        reference(root.as_ref()?, file, |path| {
            read_text(path, &mut budget).map(Rc::from).map_err(|_| ())
        })
        .ok()
    })
}

fn reference<T>(
    root: &File,
    file: &Path,
    read: impl FnOnce(&Path) -> Result<T, ()>,
) -> Result<T, ()> {
    let mut folder = root.try_clone().map_err(|_| ())?;
    for dir in file.parent().ok_or(())?.components() {
        folder = directory(&fd_path(&folder).join(dir.as_os_str())).map_err(|_| ())?;
    }
    read(&fd_path(&folder).join(file.file_name().ok_or(())?))
}

#[derive(PartialEq, Eq, Hash)]
struct Revision {
    file: (u64, u64),
    len: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Revision {
    fn read(file: &File) -> Result<Self, ()> {
        let m = file.metadata().map_err(|_| ())?;
        if m.nlink() != 1 {
            return Err(());
        }
        Ok(Self {
            file: (m.dev(), m.ino()),
            len: m.len(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        })
    }

    fn matches(&self, path: &Path) -> Result<(), ()> {
        let (file, _) = regular_entry(path).map_err(|_| ())?;
        (Self::read(&file)? == *self).then_some(()).ok_or(())
    }
}

fn review_text(path: &Path, budget: &mut u64) -> Result<(Rc<str>, Revision), ()> {
    let (file, _) = regular_entry(path).map_err(|_| ())?;
    let revision = Revision::read(&file)?;
    let name = path.file_name().ok_or(())?.to_str().ok_or(())?;
    let body = read_text_file(&file, revision.len, name, budget).map_err(|_| ())?;
    if body.len() as u64 != revision.len || Revision::read(&file)? != revision {
        return Err(());
    }
    Ok((Rc::from(body), revision))
}

/// The remote approval uses the same bounded reads for the display and its version.
pub(crate) fn review(entry: &Path, expected_name: &str) -> Result<(Vec<Route>, [u64; 2]), ()> {
    let root = entry_root(entry).map_err(|_| ())?;
    let installed = fs::read_link(fd_path(&root)).map_err(|_| ())?;
    if installed.join(SKILL_FILE) != entry
        || installed
            .to_str()
            .is_none_or(|path| path.chars().any(char::is_control))
    {
        return Err(());
    }
    let mut budget = DOCUMENT_BUDGET;
    let (body, revision) = review_text(&fd_path(&root).join(SKILL_FILE), &mut budget)?;
    if body.is_empty() || skill_name(&body, &installed) != expected_name {
        return Err(());
    }
    let mut documents = BTreeMap::<PathBuf, _>::new();
    let (_, markdown) = split_markdown(&body);
    let routes = routes(markdown, review_label, |file| {
        let doc = documents
            .entry(file.to_owned())
            .or_insert_with(|| reference(&root, file, |path| review_text(path, &mut budget)));
        doc.as_ref().ok().map(|(body, _)| Rc::clone(body))
    });
    let current = entry_root(entry).map_err(|_| ())?;
    revision.matches(&fd_path(&current).join(SKILL_FILE))?;
    for (file, doc) in &documents {
        let (_, version) = doc.as_ref().map_err(|_| ())?;
        reference(&current, file, |path| version.matches(path))?;
    }
    static HASHERS: OnceLock<[RandomState; 2]> = OnceLock::new();
    let version = (entry, body, revision, documents);
    Ok((
        routes,
        HASHERS
            .get_or_init(Default::default)
            .each_ref()
            .map(|h| h.hash_one(&version)),
    ))
}

fn routes(
    body: &str,
    label: fn(&str) -> String,
    mut load: impl FnMut(&Path) -> Option<Rc<str>>,
) -> Vec<Route> {
    let mut result = Vec::new();
    let mut cells = Vec::new();
    let mut matching = false;
    for (event, range) in Parser::new_ext(body, Options::ENABLE_TABLES).into_offset_iter() {
        match event {
            Event::Start(Tag::Table(_)) => matching = false,
            Event::Start(Tag::TableHead | Tag::TableRow) => cells.clear(),
            Event::Start(Tag::TableCell) => cells.push(body[range].trim()),
            Event::End(TagEnd::TableHead) => matching = cells.iter().copied().eq(HEADERS),
            Event::End(TagEnd::TableRow) if matching => {
                let [title, consult, finish] = cells.as_slice() else {
                    continue;
                };
                if title.is_empty() {
                    continue;
                }
                let links: Vec<_> = crate::markdown::inline_links(consult).take(12).collect();
                let guide = links.first().and_then(|(_, url)| {
                    let path = url.split_once('#').map_or(url.as_ref(), |(path, _)| path);
                    let path = Path::new(path);
                    if !path.starts_with("references")
                        || path.extension()?.to_str()? != "md"
                        || !path.components().all(|p| matches!(p, Component::Normal(_)))
                    {
                        return None;
                    }
                    load(path)
                });
                let guide =
                    guide
                        .as_deref()
                        .and_then(|text| match links.first()?.1.split_once('#') {
                            Some((_, anchor)) => section(text, anchor),
                            None => Some(text),
                        });
                let stages = guide.and_then(|text| procedure(text, label));
                let ordered = stages.is_some();
                let references = links
                    .into_iter()
                    .map(|(_, url)| url.into_string())
                    .collect();
                let title = label(title);
                let finish = plain(finish);
                let stages = stages.unwrap_or_else(|| {
                    vec![
                        Stage {
                            title: "Consultar referências".into(),
                            detail: plain(consult),
                        },
                        Stage {
                            title: title.clone(),
                            detail: guide.and_then(opening_guidance).unwrap_or_else(|| {
                                "Siga o procedimento indicado nas referências deste modo.".into()
                            }),
                        },
                        Stage {
                            title: "Conferir condição de encerramento".into(),
                            detail: finish.clone(),
                        },
                    ]
                });
                result.push(Route {
                    title,
                    references,
                    finish,
                    stages,
                    ordered,
                });
                if result.len() == MAX_ROUTES {
                    break;
                }
            }
            _ => {}
        }
    }
    result
}

fn plain(markdown: &str) -> String {
    let mut text = String::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Text(value) | Event::Code(value) => text.push_str(&value),
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::CodeBlock) => text.push('\n'),
            _ => {}
        }
    }
    text.trim().to_owned()
}

fn review_label(markdown: &str) -> String {
    let mut text = String::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Text(value) => text.push_str(&value),
            Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::Paragraph) => break,
            Event::Code(_)
            | Event::Html(_)
            | Event::InlineHtml(_)
            | Event::Start(Tag::CodeBlock(_) | Tag::Image { .. }) => return String::new(),
            _ => {}
        }
    }
    text.trim().to_owned()
}

fn opening_guidance(source: &str) -> Option<String> {
    let mut paragraphs = Vec::new();
    for (event, range) in Parser::new(source).into_offset_iter() {
        match event {
            Event::Start(Tag::Paragraph | Tag::CodeBlock(_)) => {
                paragraphs.push(plain(&source[range]));
                if paragraphs.len() == 3 {
                    break;
                }
            }
            Event::Start(Tag::Heading { .. } | Tag::List(_)) if !paragraphs.is_empty() => break,
            _ => {}
        }
    }
    (!paragraphs.is_empty()).then(|| paragraphs.join("\n\n"))
}

fn section<'a>(source: &'a str, anchor: &str) -> Option<&'a str> {
    let mut heading = None;
    let mut found = None;
    for (event, range) in Parser::new(source).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                if let Some((target, from)) = found
                    && level <= target
                {
                    return Some(&source[from..range.start]);
                }
                heading = Some((level, range.clone(), String::new()));
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, _, title)) = &mut heading {
                    title.push_str(&text);
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                let Some((level, bounds, title)) = heading.take() else {
                    continue;
                };
                let slug: String = title
                    .to_lowercase()
                    .chars()
                    .filter_map(|c| {
                        if c.is_whitespace() {
                            Some('-')
                        } else {
                            (c.is_alphanumeric() || c == '-' || c == '_').then_some(c)
                        }
                    })
                    .collect();
                if found.is_none() && slug == anchor {
                    found = Some((level, bounds.end));
                }
            }
            _ => {}
        }
    }
    found.map(|(_, from)| &source[from..])
}

fn procedure(section: &str, label: fn(&str) -> String) -> Option<Vec<Stage>> {
    let mut events = Parser::new(section).into_offset_iter();
    if !matches!(events.next()?, (Event::Start(Tag::List(Some(1))), _)) {
        return None;
    }
    let mut depth = 1;
    let mut stages = Vec::new();
    for (event, range) in events {
        match event {
            Event::Start(Tag::List(_)) => depth += 1,
            Event::End(TagEnd::List(_)) => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Event::Start(Tag::Item) if depth == 1 => {
                let text = section[range]
                    .trim_start()
                    .split_once(char::is_whitespace)?
                    .1;
                let text = text.trim_start();
                let detail = plain(text);
                let title = crate::markdown::inline_links(text)
                    .next()
                    .filter(|(range, _)| {
                        range.start <= 24 && text[..range.start].split_whitespace().count() <= 3
                    })
                    .map(|(range, _)| label(&text[range]))
                    .unwrap_or_else(|| {
                        let labeled = label(text);
                        let first = labeled.lines().next().unwrap_or_default();
                        first
                            .split_once(". ")
                            .map_or(first, |(sentence, _)| sentence)
                            .to_owned()
                    });
                let mut chars = title.chars();
                let title = chars.next().map_or_else(String::new, |first| {
                    first.to_uppercase().chain(chars).collect()
                });
                stages.push(Stage { title, detail });
                if stages.len() > MAX_STAGES {
                    return None;
                }
            }
            _ => {}
        }
    }
    (!stages.is_empty()).then_some(stages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_list_linked_from_the_skill_in_document_order() {
        let skill = "| Pedido | Consultar antes de executar | Encerrar quando |\n| --- | --- | --- |\n| Executar | [Guia](references/flow.md#execução) | Evidências prontas |\n";
        let result = routes(skill, plain, |path| {
            assert_eq!(path, Path::new("references/flow.md"));
            Some("# Guia\n\n## Execução\n\n1. [Preparar](inicio.md) e ler entradas.\n2. Para [validar](qa.md), gere evidência.\n\n## Outro modo\n\n1. Ignorar.".into())
        });
        let route = &result[0];
        assert_eq!(
            route
                .stages
                .iter()
                .map(|step| step.title.as_str())
                .collect::<Vec<_>>(),
            ["Preparar", "Validar"]
        );
        assert_eq!(route.stages[1].detail, "Para validar, gere evidência.");
        assert_eq!(route.finish, "Evidências prontas");
    }

    #[test]
    fn remote_and_parent_links_are_only_displayed_as_references() {
        let skill = "| Pedido | Consultar antes de executar | Encerrar quando |\n| --- | --- | --- |\n| Um | [Remoto](https://example.test/flow.md#passos) | Pronto |\n| Dois | [Externo](references/../flow.md#passos) | Pronto |\n";
        let result = routes(skill, plain, |_| panic!("A referência está fora do pacote"));
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].stages[0].detail, "Remoto");
        assert_eq!(result[1].stages[2].detail, "Pronto");
    }

    #[test]
    fn a_prose_guide_preserves_its_conditions_and_script_example() {
        let skill = "| Pedido | Consultar antes de executar | Encerrar quando |\n| --- | --- | --- |\n| Buscar | [Busca](references/git.md#coleta) | Lista entregue |\n";
        let result = routes(skill, plain, |_| {
            Some("# Git\n\n## Coleta\n\nBusque em todas as páginas.\n\nColete quando o pedido exigir evidências.\n\n```bash\npython3 scripts/coletar.py\n```".into())
        });
        assert!(!result[0].ordered);
        let stage = &result[0].stages[1];
        assert!(stage.detail.contains("quando o pedido exigir"));
        assert!(stage.detail.contains("python3 scripts/coletar.py"));
    }

    #[test]
    fn reports_are_validated_against_the_documented_stages_and_saved_as_json() {
        let table = "| Pedido | Consultar antes de executar | Encerrar quando |\n| --- | --- | --- |\n| Buscar | [Busca](references/a.md#coleta) | Lista pronta |\n";
        let mut progress = Progress {
            routes: routes(table, plain, |_| None),
            ..Progress::default()
        };
        let mut visible = String::new();
        assert!(progress.take_reports(
            concat!(
                "[[fluxo 1 1 concluida]]\n",
                "[[fluxo 1 2 iniciada]]\n",
                "[[fluxo 1 4 concluida]]\n",
                "Relato do agente."
            ),
            &mut visible
        ));
        assert_eq!(visible, "[[fluxo 1 4 concluida]]\nRelato do agente.");
        assert_eq!(progress.last, Some((0, 1)));
        assert_eq!(progress.phase(0, 0), Some(Phase::Done));
        assert_eq!(progress.phase(0, 1), Some(Phase::Running));
        assert_eq!(progress.phase(0, 2), None);
        let restored: Progress =
            serde_json::from_str(&serde_json::to_string(&progress).unwrap()).unwrap();
        assert_eq!(restored.phase(0, 1), Some(Phase::Running));
    }
}
