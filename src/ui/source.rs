use super::style;
use crate::{
    chat::work_location::{self, Evidence, Location},
    git,
    pull_request::Base,
    workspace::Meta,
};
use eframe::egui::{self, Align2, FontId, RichText, vec2};
use std::{
    cmp::Reverse,
    collections::BTreeSet,
    ffi::OsStr,
    fs::File,
    io::{self, Read},
    os::unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

pub(super) mod links;
mod syntax;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Reference {
    path: PathBuf,
    lines: Option<(usize, usize)>,
}

#[derive(Clone)]
pub(super) struct Request {
    reference: Reference,
    nearby: Vec<Reference>,
}

pub(super) struct Viewer {
    reference: Reference,
    state: State,
    jump_to_range: bool,
    editor_pending: Option<Receiver<Result<(), String>>>,
    editor_error: Option<String>,
    file_filter: String,
    syntax: Option<Syntax>,
    syntax_light: bool,
}

enum Syntax {
    Loading(Receiver<syntax::Colors>),
    Ready(syntax::Colors),
}

enum State {
    Loading(Receiver<Result<Resolved, String>>),
    Ready(Result<Resolved, String>),
}

enum Resolved {
    File(SourceFile),
    Choices {
        root: PathBuf,
        paths: Vec<PathBuf>,
        related: Vec<Reference>,
    },
}

struct SourceFile {
    path: PathBuf,
    relative: PathBuf,
    lines: Arc<[String]>,
    longest: usize,
}

const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_INDEX_BYTES: usize = 32 * 1024 * 1024;
const ROW_HEIGHT: f32 = 21.;
const UNAVAILABLE: &str = "Não foi possível ler o arquivo na pasta desta tarefa.";
const OUTSIDE: &str = "A referência aponta para fora da pasta desta tarefa.";

struct TaskScope {
    project: PathBuf,
    directory: PathBuf,
    name: String,
    work: Vec<Location>,
    base: Option<Base>,
    discover: bool,
}

impl Viewer {
    pub fn new(
        ctx: &egui::Context,
        Request { reference, nearby }: Request,
        project: &Path,
        task: &Meta,
        base: Option<Base>,
    ) -> Self {
        let previous = task
            .previous_dir
            .as_deref()
            .filter(|dir| reference.path.starts_with(dir));
        let directory = previous
            .or(task.review_dir.as_deref())
            .unwrap_or_else(|| task.directory(project));
        let discover = previous.is_none()
            && task.review_dir.is_none()
            && (task.worktree.is_none()
                || task.chat.as_ref().is_some_and(|history| {
                    history
                        .work_locations
                        .iter()
                        .any(|location| location.evidence != Evidence::Session)
                }));
        let mut work = Vec::new();
        if discover && let Some(history) = &task.chat {
            work.extend(work_location::from_history(history));
            work.extend(history.work_locations.iter().cloned());
        }
        let task = TaskScope {
            project: previous.unwrap_or(project).to_path_buf(),
            directory: directory.to_path_buf(),
            name: task.name.clone(),
            work,
            base,
            discover,
        };
        let path = reference.path.clone();
        let lines = reference.lines;
        Self {
            reference,
            state: State::Loading(background(ctx, move || {
                resolve(&path, lines, &nearby, task)
            })),
            jump_to_range: true,
            editor_pending: None,
            editor_error: None,
            file_filter: String::new(),
            syntax: None,
            syntax_light: false,
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) -> bool {
        if let Some(receiver) = &self.editor_pending {
            match receiver.try_recv() {
                Ok(result) => {
                    self.editor_pending = None;
                    self.editor_error = result.err();
                }
                Err(TryRecvError::Disconnected) => {
                    self.editor_pending = None;
                    self.editor_error = Some("A abertura do VS Code foi interrompida.".into());
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let State::Loading(receiver) = &self.state {
            match receiver.try_recv() {
                Ok(result) => self.state = State::Ready(result),
                Err(TryRecvError::Disconnected) => {
                    self.state = State::Ready(Err("A busca pelo arquivo foi interrompida.".into()));
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let (path, actual) = match &self.state {
            State::Ready(Ok(Resolved::File(file))) => {
                let light = !ui.visuals().dark_mode;
                if self.syntax_light != light {
                    self.syntax = None;
                    self.syntax_light = light;
                }
                let syntax = self.syntax.get_or_insert_with(|| {
                    let path = file.path.clone();
                    let lines = file.lines.clone();
                    Syntax::Loading(background(ui.ctx(), move || {
                        syntax::highlight(&path, &lines, light)
                    }))
                });
                if let Syntax::Loading(receiver) = syntax {
                    match receiver.try_recv() {
                        Ok(colors) => *syntax = Syntax::Ready(colors),
                        Err(TryRecvError::Disconnected) => {
                            *syntax = Syntax::Ready(syntax::Colors::new())
                        }
                        Err(TryRecvError::Empty) => {}
                    }
                }
                let path = if self.reference.path.is_absolute() {
                    &file.path
                } else {
                    &file.relative
                };
                (path, &file.path)
            }
            _ => (&self.reference.path, &self.reference.path),
        };
        ui.horizontal(|ui| {
            if let Some((first, last)) = self.reference.lines {
                ui.strong(if first == last {
                    format!("Linha {first}")
                } else {
                    format!("Linhas {first}–{last}")
                });
                ui.separator();
            }
            ui.add(
                egui::Label::new(RichText::new(path.display().to_string()).monospace()).truncate(),
            )
            .on_hover_text(actual.display().to_string());
        });
        let mut choice = None;
        match &self.state {
            State::Loading(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Localizando arquivo na tarefa…");
                });
            }
            State::Ready(Ok(Resolved::File(file))) => {
                if self
                    .reference
                    .lines
                    .is_some_and(|(_, last)| last > file.lines.len())
                {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("A versão atual do arquivo tem {} linhas.", file.lines.len()),
                    );
                }
                self.code(ui, file);
                self.jump_to_range = ui.is_sizing_pass();
            }
            State::Ready(Ok(Resolved::Choices {
                root,
                paths,
                related,
            })) => {
                if paths.is_empty() {
                    ui.weak("Arquivo indisponível na worktree da tarefa.");
                } else {
                    ui.label(format!(
                        "{} caminhos correspondem à referência.",
                        paths.len()
                    ));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.file_filter)
                            .desired_width(f32::INFINITY)
                            .hint_text("Filtrar pelo caminho"),
                    );
                    let filter = self.file_filter.to_lowercase();
                    let matches: Vec<_> = paths
                        .iter()
                        .filter(|path| {
                            if filter.trim().is_empty() {
                                return true;
                            }
                            let path = path.to_string_lossy().to_lowercase();
                            filter.split_whitespace().all(|part| path.contains(part))
                        })
                        .collect();
                    if matches.is_empty() {
                        ui.weak("Nenhum caminho corresponde ao filtro.");
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("arquivos-correspondentes")
                        .max_height(210.)
                        .show_rows(ui, 24., matches.len(), |ui, rows| {
                            for index in rows {
                                let path = matches[index];
                                if file_button(ui, path).clicked() {
                                    choice = Some((
                                        root.clone(),
                                        Reference {
                                            path: path.clone(),
                                            lines: self.reference.lines,
                                        },
                                    ));
                                }
                            }
                        });
                }
                if !related.is_empty() {
                    ui.separator();
                    ui.strong("Outros arquivos citados na resposta");
                    for reference in related.iter().take(4) {
                        if file_button(ui, &reference.path).clicked() {
                            choice = Some((root.clone(), reference.clone()));
                        }
                    }
                }
            }
            State::Ready(Err(error)) => {
                ui.add_space(5.);
                ui.colored_label(ui.visuals().warn_fg_color, error);
            }
        }
        if let Some((root, reference)) = choice {
            let path = reference.path.clone();
            self.reference = reference;
            self.jump_to_range = true;
            self.syntax = None;
            self.state = State::Loading(background(ui.ctx(), move || {
                read_candidate(&root, &path)?
                    .map(Resolved::File)
                    .ok_or_else(|| UNAVAILABLE.into())
            }));
        }
        if let Some(error) = &self.editor_error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
        let mut close = false;
        style::dialog_actions(ui, |ui| {
            if let State::Ready(Ok(Resolved::File(file))) = &self.state {
                let waiting = self.editor_pending.is_some();
                let label = if waiting {
                    "Abrindo VS Code…"
                } else {
                    "Abrir no VS Code"
                };
                let open = style::primary(ui, label, !waiting).clicked();
                let new_window = ui
                    .add_enabled(!waiting, style::secondary("Nova janela sem pasta"))
                    .on_hover_text("Abrir somente este arquivo em uma nova janela do VS Code")
                    .clicked();
                if open || new_window {
                    let path = file.path.clone();
                    let line = self.reference.lines.map(|(first, _)| first);
                    self.editor_error = None;
                    self.editor_pending = Some(background(ui.ctx(), move || {
                        launch_vscode(&path, line, new_window)
                    }));
                }
            }
            close = ui.add(style::secondary("Fechar")).clicked();
        });
        close
    }

    fn code(&self, ui: &mut egui::Ui, file: &SourceFile) {
        let light = !ui.visuals().dark_mode;
        let height = (ui.ctx().screen_rect().height() - 215.).min(500.);
        ui.add_space(5.);
        egui::Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .stroke((1., style::line(light)))
            .corner_radius(7)
            .inner_margin(1)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                let code_font = FontId::monospace(12.);
                let number_font = FontId::monospace(11.);
                let glyph_width = ui.fonts(|font| font.glyph_width(&code_font, 'M'));
                let width = ui
                    .available_width()
                    .max(72. + glyph_width * file.longest as f32);
                let mut scroll = egui::ScrollArea::both()
                    .id_salt("fonte")
                    .max_height(height)
                    .min_scrolled_height(height)
                    .auto_shrink([false, true]);
                if self.jump_to_range {
                    let first = self.reference.lines.map_or(1, |(first, _)| first);
                    let near = first.min(file.lines.len()).saturating_sub(5);
                    scroll = scroll
                        .vertical_scroll_offset(ROW_HEIGHT * near as f32)
                        .horizontal_scroll_offset(0.);
                }
                let highlight = ui.visuals().selection.bg_fill.linear_multiply(0.52);
                let marker = ui.visuals().hyperlink_color;
                scroll.show_rows(ui, ROW_HEIGHT, file.lines.len(), |ui, rows| {
                    for index in rows {
                        let number = index + 1;
                        let selected = self
                            .reference
                            .lines
                            .is_some_and(|(first, last)| (first..=last).contains(&number));
                        let (row, _) =
                            ui.allocate_exact_size(vec2(width, ROW_HEIGHT), egui::Sense::hover());
                        let painter = ui.painter();
                        if selected {
                            painter.rect_filled(row, 0., highlight);
                            painter.rect_filled(
                                egui::Rect::from_min_size(row.min, vec2(3., ROW_HEIGHT)),
                                0.,
                                marker,
                            );
                        }
                        let edge = row.left() + 54.;
                        let y = row.center().y;
                        painter.vline(edge, row.y_range(), (1., style::line(light)));
                        painter.text(
                            egui::pos2(edge - 11., y),
                            Align2::RIGHT_CENTER,
                            number,
                            number_font.clone(),
                            if selected {
                                ui.visuals().text_color()
                            } else {
                                style::muted(light)
                            },
                        );
                        let position = egui::pos2(edge + 12., y);
                        let ink = ui.visuals().text_color();
                        let line = &file.lines[index];
                        if let Some(Syntax::Ready(colors)) = &self.syntax
                            && let Some(spans) = colors.get(&index)
                        {
                            let galley =
                                painter.layout_job(syntax::layout(line, &code_font, spans));
                            painter.galley(position - vec2(0., galley.size().y * 0.5), galley, ink);
                        } else {
                            painter.text(
                                position,
                                Align2::LEFT_CENTER,
                                line,
                                code_font.clone(),
                                ink,
                            );
                        }
                    }
                });
            });
    }
}

fn file_button(ui: &mut egui::Ui, path: &Path) -> egui::Response {
    let label = path.display().to_string();
    ui.add(
        egui::Button::new(RichText::new(&label).monospace())
            .truncate()
            .min_size(vec2(0., 24.)),
    )
    .on_hover_text(label)
}

fn background<T: Send + 'static>(
    ctx: &egui::Context,
    job: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (sender, receiver) = mpsc::channel();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let _ = sender.send(job());
        ctx.request_repaint();
    });
    receiver
}

fn vscode_command(executable: &str, path: &Path, line: Option<usize>, new_window: bool) -> Command {
    let mut command = Command::new(executable);
    if new_window {
        command.arg("--new-window");
    }
    let mut target = path.as_os_str().to_owned();
    if let Some(line) = line {
        command.arg("--goto");
        target.push(format!(":{line}:1"));
    }
    command
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

fn launch_vscode(path: &Path, line: Option<usize>, new_window: bool) -> Result<(), String> {
    if !path.is_file() || path.canonicalize().ok().as_deref() != Some(path) {
        return Err("O arquivo mudou de lugar. Abra a referência novamente.".into());
    }
    let status = vscode_command("code", path, line, new_window)
        .status()
        .or_else(|error| {
            if error.kind() == io::ErrorKind::NotFound && Path::new("/snap/bin/code").is_file() {
                vscode_command("/snap/bin/code", path, line, new_window).status()
            } else {
                Err(error)
            }
        })
        .map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                "O comando code do VS Code não foi encontrado.".into()
            } else {
                format!("Não foi possível iniciar o VS Code ({error}).")
            }
        })?;
    if status.success() {
        Ok(())
    } else {
        Err("O VS Code não conseguiu abrir este arquivo.".into())
    }
}

fn resolve(
    path: &Path,
    lines: Option<(usize, usize)>,
    nearby: &[Reference],
    task: TaskScope,
) -> Result<Resolved, String> {
    let (directory, discovery_error) = if task.discover {
        match git::locate_observed_review(
            &task.directory,
            &task.name,
            task.base.as_ref(),
            &task.work,
        )
        .directory
        {
            Ok(directory) => (directory, None),
            Err(error) => (task.directory, Some(error)),
        }
    } else {
        (task.directory, None)
    };
    let root = directory
        .canonicalize()
        .map_err(|_| "A pasta desta tarefa está indisponível.")?;
    let relative = relative_path(path, &directory, &root, &task.project)?;
    if let Some(file) = read_candidate(&root, relative)? {
        return Ok(Resolved::File(file));
    }
    if let Some(error) = discovery_error {
        return Err(error);
    }
    let mut seen = BTreeSet::new();
    let mut nearby = nearby
        .iter()
        .filter_map(|reference| {
            let path = relative_path(&reference.path, &directory, &root, &task.project).ok()?;
            let actual = checked_path(&root, path).ok()??;
            (actual.is_file() && seen.insert(path.to_owned())).then(|| Reference {
                path: path.to_owned(),
                lines: reference.lines,
            })
        })
        .collect::<Vec<_>>();
    let mut qualified = nearby.iter().filter(|item| item.path.ends_with(relative));
    let qualified_path = qualified.next();
    let conflicting_paths = qualified.next().is_some();
    if let Some(reference) = qualified_path
        && !conflicting_paths
    {
        return read_candidate(&root, &reference.path)?
            .map(Resolved::File)
            .ok_or_else(|| UNAVAILABLE.into());
    }
    nearby.retain(|item| !item.path.ends_with(relative));
    let mut paths = matching_files(&root, relative)?;
    if let [path] = paths.as_slice() {
        return read_candidate(&root, path)?
            .map(Resolved::File)
            .ok_or_else(|| UNAVAILABLE.into());
    }
    if !conflicting_paths {
        let mut contextual = paths.iter().filter(|path| {
            nearby.iter().any(|reference| {
                path.extension() == reference.path.extension() && proximity(path, &reference.path).0
            })
        });
        if let Some(path) = contextual.next()
            && contextual.next().is_none()
            && let Ok(Some(file)) = read_candidate(&root, path)
            && lines.is_none_or(|(_, last)| last <= file.lines.len())
        {
            return Ok(Resolved::File(file));
        }
    }
    if paths.is_empty() && nearby.is_empty() {
        Err(UNAVAILABLE.into())
    } else {
        paths.sort_by_cached_key(|path| {
            Reverse(
                nearby
                    .iter()
                    .map(|reference| proximity(path, &reference.path))
                    .max()
                    .unwrap_or_default(),
            )
        });
        Ok(Resolved::Choices {
            root,
            paths,
            related: nearby,
        })
    }
}

fn relative_path<'a>(
    path: &'a Path,
    directory: &Path,
    root: &Path,
    project: &Path,
) -> Result<&'a Path, &'static str> {
    let relative = if path.is_absolute() {
        // An agent can cite the original checkout while the task is on a worktree.
        path.strip_prefix(directory)
            .or_else(|_| path.strip_prefix(root))
            .or_else(|_| path.strip_prefix(project))
            .map_err(|_| OUTSIDE)?
    } else {
        path
    };
    if relative
        .components()
        .any(|part| part == Component::ParentDir)
    {
        return Err(OUTSIDE);
    }
    Ok(relative.strip_prefix(".").unwrap_or(relative))
}

fn proximity(path: &Path, other: &Path) -> (bool, usize, bool) {
    let directory = path.parent().unwrap_or(Path::new(""));
    let other = other.parent().unwrap_or(Path::new(""));
    let shared = directory
        .components()
        .zip(other.components())
        .take_while(|(a, b)| a == b)
        .count();
    let same_folder_name =
        directory.file_name().is_some() && directory.file_name() == other.file_name();
    let same_folder = directory == other;
    // Match a feature's equivalent folder across layers, such as Controller/AbateLote
    // and Model/AbateLote under the same module. A shared module alone is only a ranking hint.
    let sibling_layer = directory.components().count() > shared + 1
        && directory
            .components()
            .skip(shared + 1)
            .eq(other.components().skip(shared + 1));
    (
        shared >= 2 && (same_folder || sibling_layer),
        shared,
        same_folder_name,
    )
}

fn matching_files(root: &Path, suffix: &Path) -> Result<Vec<PathBuf>, String> {
    let mut command = git::command(root);
    command.args([
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
    ]);
    let (status, output) = git::capture(command, MAX_INDEX_BYTES)?;
    if !status.success() {
        return Err(UNAVAILABLE.into());
    }
    let mut matching = BTreeSet::new();
    for path in output
        .split(|&byte| byte == 0)
        .filter(|part| !part.is_empty())
    {
        let path = Path::new(OsStr::from_bytes(path));
        if path.ends_with(suffix)
            && let Some(actual) = checked_path(root, path).ok().flatten()
            && actual.is_file()
        {
            matching.insert(path.to_owned());
        }
    }
    Ok(matching.into_iter().collect())
}

fn checked_path(root: &Path, relative: &Path) -> Result<Option<PathBuf>, &'static str> {
    let path = match root.join(relative).canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(UNAVAILABLE),
    };
    if !path.starts_with(root) {
        return Err(OUTSIDE);
    }
    Ok(Some(path))
}

fn read_candidate(root: &Path, relative: &Path) -> Result<Option<SourceFile>, &'static str> {
    let Some(path) = checked_path(root, relative)? else {
        return Ok(None);
    };
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&path)
        .map_err(|_| UNAVAILABLE)?;
    let meta = file.metadata().map_err(|_| UNAVAILABLE)?;
    if !meta.is_file() {
        return Err(UNAVAILABLE);
    }
    let too_large = "Este arquivo excede o limite de 2 MiB do leitor de código.";
    if meta.len() > MAX_BYTES {
        return Err(too_large);
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNAVAILABLE)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(too_large);
    }
    let encoding = "O leitor de código abre arquivos de texto em UTF-8.";
    if bytes.contains(&0) {
        return Err(encoding);
    }
    let text = String::from_utf8(bytes).map_err(|_| encoding)?;
    let mut longest = 0;
    let lines: Arc<[_]> = text
        .split('\n')
        .map(|line| {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let mut chars = line.chars();
            let line: String = chars.by_ref().take(4096).collect();
            let mut line = line.replace('\t', "    ");
            if chars.next().is_some() {
                line.push('…');
            }
            longest = longest.max(line.chars().count());
            line
        })
        .collect();
    Ok(Some(SourceFile {
        relative: path.strip_prefix(root).unwrap_or(relative).to_path_buf(),
        path,
        lines,
        longest,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::symlink,
        process::Command,
        time::{SystemTime, UNIX_EPOCH},
    };

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir =
                std::env::temp_dir().join(format!("clodagy-code-{}-{stamp}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn git(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .current_dir(dir)
            .args([
                "-c",
                "user.name=Clodagy",
                "-c",
                "user.email=fixture@example.test",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn short_reference_resolves_in_the_observed_worktree_and_preserves_line_numbers() {
        let fixture = Fixture::new();
        let project = fixture.0.canonicalize().unwrap();
        let original = project.join("original");
        fs::create_dir(&original).unwrap();
        git(&original, &["init", "-q"]);
        let short = Path::new("./Model/GtaInterestadualFilhos/Movimentacao/Revenda.php");
        let full = Path::new("module/DefesaSanitariaAnimal").join(short);
        let path = original.join(&full);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "arquivo da pasta principal\n").unwrap();
        git(&original, &["add", "."]);
        git(&original, &["commit", "-qm", "initial"]);
        let tree = project.join("worktrees/GALES-22206");
        git(
            &original,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "GALES-22206",
                tree.to_str().unwrap(),
            ],
        );
        let selected_file = tree.join(&full);
        fs::write(
            &selected_file,
            format!("{}trecho citado\n", "\n".repeat(287)),
        )
        .unwrap();
        let task = || TaskScope {
            project: project.clone(),
            directory: project.clone(),
            name: "GALES-22206".into(),
            work: vec![Location {
                directory: selected_file.parent().unwrap().to_owned(),
                evidence: Evidence::Edit,
            }],
            base: None,
            discover: true,
        };

        let Resolved::File(file) = resolve(short, None, &[], task()).unwrap() else {
            panic!("esperado um arquivo")
        };
        assert_eq!(file.path, selected_file);
        assert_eq!(file.relative, full);
        assert_eq!(file.lines[287], "trecho citado");

        let second = Path::new("module/OutroModulo").join(short);
        let another = tree.join(&second);
        fs::create_dir_all(another.parent().unwrap()).unwrap();
        fs::write(another, "outro arquivo\n").unwrap();
        let Resolved::Choices { root, paths, .. } = resolve(short, None, &[], task()).unwrap()
        else {
            panic!("esperadas duas opções da mesma worktree")
        };
        assert_eq!(root, tree);
        assert_eq!(paths, [full.clone(), second]);
        assert!(
            matches!(resolve(&full, None, &[], task()).unwrap(), Resolved::File(file) if file.path == selected_file)
        );
    }

    #[test]
    fn opens_a_plain_project_path_and_rejects_symlinks_outside_it() {
        let fixture = Fixture::new();
        let project = fixture.0.canonicalize().unwrap().join("project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("local.php"), "conteúdo local").unwrap();
        let external = fixture.0.join("external.php");
        fs::write(&external, "fora do projeto").unwrap();
        symlink(external, project.join("link.php")).unwrap();
        let task = || TaskScope {
            project: project.clone(),
            directory: project.clone(),
            name: "Tarefa".into(),
            work: vec![],
            base: None,
            discover: true,
        };
        assert!(
            matches!(resolve(Path::new("local.php"), None, &[], task()).unwrap(), Resolved::File(file) if file.lines[0] == "conteúdo local")
        );
        assert!(
            matches!(resolve(Path::new("link.php"), None, &[], task()), Err(error) if error == OUTSIDE)
        );
    }

    #[test]
    fn opens_the_only_contextual_match_and_lists_files_when_there_is_doubt() {
        let fixture = Fixture::new();
        let project = fixture.0.canonicalize().unwrap();
        git(&project, &["init", "-q"]);
        for number in 0..80 {
            let dir = project.join(format!("module/Teste{number}/Controller/Acao"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("Action.php"), "outro arquivo").unwrap();
        }
        let controller = PathBuf::from("module/Inspecao/Controller/AbateLote/Action.php");
        let model = PathBuf::from("module/Inspecao/Model/AbateLote/Delete.php");
        for path in [&controller, &model] {
            let path = project.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "código da tarefa\n".repeat(300)).unwrap();
        }
        let task = || TaskScope {
            project: project.clone(),
            directory: project.clone(),
            name: "Cancelar confirmação".into(),
            work: vec![],
            base: None,
            discover: true,
        };
        let path = Path::new("Action.php");
        let related_file = Reference {
            path: model,
            lines: None,
        };
        let context = std::slice::from_ref(&related_file);
        let cited = Some((217, 262));
        assert!(
            matches!(resolve(path, cited, context, task()), Ok(Resolved::File(file)) if file.relative == controller)
        );
        assert!(matches!(
            resolve(path, cited, &[], task()),
            Ok(Resolved::Choices { .. })
        ));
        let Resolved::Choices { paths, related, .. } =
            resolve(path, Some((370, 430)), context, task()).unwrap()
        else {
            panic!("esperadas as opções da worktree")
        };
        assert_eq!(paths.len(), 81);
        assert_eq!(paths[0], controller);
        assert_eq!(related.as_slice(), context);

        let competing = project.join("module/Inspecao/Http/AbateLote/Action.php");
        fs::create_dir_all(competing.parent().unwrap()).unwrap();
        fs::write(competing, "outro caminho plausível\n".repeat(300)).unwrap();
        assert!(matches!(
            resolve(path, cited, context, task()),
            Ok(Resolved::Choices { .. })
        ));
        let qualified = Reference {
            path: controller.clone(),
            lines: None,
        };
        assert!(
            matches!(resolve(path, cited, &[qualified], task()), Ok(Resolved::File(file)) if file.relative == controller)
        );
    }

    #[test]
    fn vscode_receives_the_resolved_file_and_line_as_a_single_target_argument() {
        let path = Path::new("/worktrees/Tarefa com espaços/revisão.php");
        let command = vscode_command("code", path, Some(288), false);
        assert_eq!(command.get_program(), "code");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["--goto", "/worktrees/Tarefa com espaços/revisão.php:288:1"]
        );
        assert_eq!(
            vscode_command("code", path, None, false)
                .get_args()
                .collect::<Vec<_>>(),
            [path.as_os_str()]
        );
        assert_eq!(
            vscode_command("code", path, Some(288), true)
                .get_args()
                .collect::<Vec<_>>(),
            [
                "--new-window",
                "--goto",
                "/worktrees/Tarefa com espaços/revisão.php:288:1"
            ]
        );
    }
}
