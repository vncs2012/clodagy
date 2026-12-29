//! Read-only local references. Content is shown to the human first. Nothing
//! here executes a skill, modifies a source or grants an agent access to it.
pub(crate) mod relevance;

use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Lesson {
    pub task: u64,
    pub role: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
}

impl Lesson {
    pub fn applies_to(&self, team: &str, role: &str) -> bool {
        self.team
            .as_deref()
            .is_none_or(|name| name == team && self.role == role)
    }
}

pub fn remember(
    lessons: &mut Vec<Lesson>,
    task: u64,
    role: &str,
    text: &str,
    team: Option<&str>,
) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 2000 {
        return Err("Escreva um aprendizado de até 2.000 caracteres.".into());
    }
    if lessons.iter().any(|l| l.task == task && l.text == text) {
        return Err("Este aprendizado já está salvo.".into());
    }
    if lessons.len() >= 200 {
        return Err("O projeto atingiu 200 aprendizados. Remova um antes de salvar outro.".into());
    }
    lessons.push(Lesson {
        task,
        role: role.into(),
        text: text.into(),
        team: team.map(str::to_owned),
    });
    Ok(())
}

pub struct Source {
    pub label: String,
    origin: Origin,
}
enum Origin {
    Text(String),
    File(PathBuf),
}
impl Source {
    pub(crate) fn search_terms(&self) -> relevance::Terms {
        let mut terms = relevance::Terms::default();
        let source_name = self
            .label
            .split_once(" · ")
            .map_or(self.label.as_str(), |(_, name)| name);
        terms.add(source_name);
        if let Origin::Text(text) = &self.origin {
            terms.add(text);
        }
        terms
    }

    pub fn read(&self) -> Result<String, String> {
        match &self.origin {
            Origin::Text(s) => Ok(s.clone()),
            Origin::File(p) => read(p, 512 * 1024)
                .map_err(|_| "Não foi possível ler esta referência local de até 512 KiB.".into()),
        }
    }
}

pub(crate) fn read(path: &Path, max: u64) -> io::Result<String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut data = String::new();
    file.take(max + 1).read_to_string(&mut data)?;
    if data.len() as u64 > max || data.contains('\0') {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(data)
}

fn configured(path: &Path, key: &str) -> Option<PathBuf> {
    let json: serde_json::Value =
        serde_json::from_str(&read(&path.canonicalize().ok()?, 128 * 1024).ok()?).ok()?;
    let p = PathBuf::from(json.get(key)?.as_str()?);
    p.is_absolute().then_some(p)
}

fn roots(home: &Path) -> (Option<PathBuf>, PathBuf) {
    let dir = [
        env::var_os("QA_SOURCES_ROOT").map(PathBuf::from),
        env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .and_then(|p| configured(&p.join("gales-qa.json"), "sources_root")),
        configured(&home.join(".claude/gales-qa.json"), "sources_root"),
        Some(PathBuf::from("/opt/sources")),
    ]
    .into_iter()
    .flatten()
    .filter(|p| p.is_absolute())
    .map(|p| p.join("conhecimento-gales"))
    .find(|p| p.is_dir());
    let data = configured(&home.join(".config/seu-bugnaldo/local.json"), "dados_dir")
        .unwrap_or_else(|| home.join(".local/share/seu-bugnaldo"));
    (dir, data.join("gales"))
}

pub fn catalog() -> Result<Vec<Source>, String> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
        .ok_or("Pasta pessoal indisponível.")?;
    let (base, history) = roots(&home);
    let list = sources(base.as_deref(), &history);
    if list.is_empty() {
        Err("Não encontrei rotinas ou aprendizados do GALES neste perfil. Confira QA_SOURCES_ROOT e o diretório da seu-bugnaldo.".into())
    } else {
        Ok(list)
    }
}

fn sources(base: Option<&Path>, history: &Path) -> Vec<Source> {
    let mut list = Vec::new();
    if let Ok(text) = read(&history.join("TAREFAS.md"), 2 * 1024 * 1024) {
        for row in text.lines().rev().filter(|l| l.starts_with('|')).take(500) {
            let fields = row
                .trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect::<Vec<_>>();
            if let [iid, _, _, _, _, _, module, note] = fields.as_slice()
                && iid.parse::<u64>().is_ok()
                && !matches!(*note, "" | "—")
            {
                list.push(Source {
                    label: format!("Aprendido · #{iid} · {module}"),
                    origin: Origin::Text(note.to_string()),
                });
            }
        }
    }
    if let Ok(text) = read(&history.join("ARMADILHAS.md"), 2 * 1024 * 1024) {
        for line in text
            .lines()
            .rev()
            .filter_map(|l| l.strip_prefix("- "))
            .take(500)
        {
            let parts = line.splitn(4, '·').map(str::trim).collect::<Vec<_>>();
            if let [_, module, id, note] = parts.as_slice()
                && id.starts_with('#')
                && !note.is_empty()
            {
                list.push(Source {
                    label: format!("Armadilha · {id} · {module}"),
                    origin: Origin::Text(note.to_string()),
                });
            }
        }
    }
    if let Some(base) = base
        && let Ok(base) = base.canonicalize()
    {
        for section in ["rotinas", "codigo", "armadilhas"] {
            let folder = base.join(section);
            if !folder.canonicalize().is_ok_and(|p| p == folder) {
                continue;
            }
            if let Ok(entries) = fs::read_dir(&folder) {
                for entry in entries.flatten().take(2000) {
                    let path = entry.path();
                    if path.extension().is_some_and(|ext| ext == "md")
                        && entry.file_type().is_ok_and(|t| t.is_file())
                    {
                        list.push(Source {
                            label: format!("{section} · {}", entry.file_name().to_string_lossy()),
                            origin: Origin::File(path),
                        });
                    }
                }
            }
        }
    }
    list.sort_by(|a, b| a.label.cmp(&b.label));
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_only_reviewable_notes_and_regular_markdown_files() {
        let root = env::temp_dir().join(crate::chat::memory::new_key().unwrap());
        fs::create_dir_all(root.join("rotinas")).unwrap();
        fs::write(root.join("rotinas/caso.md"), "Critério observado").unwrap();
        fs::write(root.join("TAREFAS.md"),"| 123 | data | bug | feito | sigilo | mr | Cadastro | Regra anterior |\n| 125 | data | bug | feito | x | x | M | — |\n").unwrap();
        fs::write(
            root.join("ARMADILHAS.md"),
            "- data · Módulo · #123 · Atenção à revisão\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(root.join("TAREFAS.md"), root.join("rotinas/link.md")).unwrap();
        let list = sources(Some(&root), &root);
        assert_eq!(list.len(), 3);
        let values = list.iter().map(|s| s.read().unwrap()).collect::<Vec<_>>();
        assert_eq!(
            values,
            ["Regra anterior", "Atenção à revisão", "Critério observado"]
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn relevance_indexes_inline_notes_and_file_names_only() {
        let inline = Source {
            label: "Armadilha · #42 · Faturas".into(),
            origin: Origin::Text("Conferir inscrição estadual".into()),
        };
        let file = Source {
            label: "rotinas · pagar-boleto.md".into(),
            origin: Origin::File("/arquivo-que-nao-existe".into()),
        };
        let score = |query, source: &Source| {
            relevance::Search::new(query, "", "")
                .compare(&source.search_terms())
                .is_some()
        };
        assert!(score("inscricao", &inline));
        assert!(score("faturas", &inline));
        assert!(score("boleto", &file));
        assert!(!score("armadilha", &inline));
        assert!(!score("rotinas", &file));
        assert!(!score("inscricao", &file));
    }

    #[test]
    fn lessons_are_explicit_and_scoped_to_a_project() {
        let mut project = crate::workspace::Project::new("/a".into());
        let other = crate::workspace::Project::new("/b".into());
        remember(&mut project.lessons, 1, "QA", "Lição local", None).unwrap();
        assert!(remember(&mut project.lessons, 1, "QA", " Lição local ", None).is_err());
        let copy: crate::workspace::Project =
            serde_json::from_value(serde_json::to_value(project).unwrap()).unwrap();
        assert_eq!(copy.lessons[0].text, "Lição local");
        assert!(other.lessons.is_empty());
    }

    #[test]
    fn old_notes_are_shared_and_restricted_notes_match_exact_names() {
        let mut notes = vec![
            serde_json::from_value::<Lesson>(serde_json::json!({
                "task": 1, "role": "QA", "text": "Lição compartilhada"
            }))
            .unwrap(),
        ];
        remember(&mut notes, 2, "QA", "Lição da equipe", Some("Entrega")).unwrap();
        let notes: Vec<Lesson> =
            serde_json::from_value(serde_json::to_value(notes).unwrap()).unwrap();
        assert!(notes[0].applies_to("Qualquer equipe", "Implementação"));
        assert!(notes[1].applies_to("Entrega", "QA"));
        assert!(!notes[1].applies_to("Entrega", "qa"));
        assert!(!notes[1].applies_to("Outra equipe", "QA"));
        assert!(!notes[1].applies_to("entrega", "QA"));
    }
}
