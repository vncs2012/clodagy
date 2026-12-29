//! Read issue snapshots through the authenticated local CLIs.
mod bugnaldo;
use crate::{
    git, process,
    pull_request::{self, Provider},
    team::board::{MAX_DETAILS, MAX_TITLE},
};
use serde::{Deserialize, Serialize};
use std::{
    env, io,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use url::{Position, Url};

pub(crate) const LIST_LIMIT: usize = 30;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Source {
    url: String,
    pub labels: Vec<String>,
}

impl Source {
    /// Compare the issue to the checkout's effective fetch URLs without network access.
    pub(crate) fn verify_repository(&self, dir: &Path) -> Result<(), String> {
        let link = Link::parse(&self.url, None).ok_or("O link de origem do cartão é inválido.")?;
        let code = bugnaldo::target(&link.project, &self.labels)?;
        let expected = code.as_ref().unwrap_or(&link.project);
        let mut command = git::local_command(dir);
        command.arg("remote");
        let (status, output) = git::capture(command, 64 * 1024)?;
        if !status.success() {
            return Err("Não foi possível consultar os remotos do repositório.".into());
        }
        let remotes =
            std::str::from_utf8(&output).map_err(|_| "A lista de remotos do Git é inválida.")?;
        for name in remotes.lines() {
            // A secondary remote for another project must not authorize a shared-board task.
            if code.is_some() && name != "origin" {
                continue;
            }
            let mut command = git::local_command(dir);
            command.args(["remote", "get-url", "--all", "--", name]);
            let (status, urls) = git::capture(command, 64 * 1024)?;
            if !status.success() {
                return Err("Não foi possível consultar o endereço de um remoto Git.".into());
            }
            let urls =
                std::str::from_utf8(&urls).map_err(|_| "O endereço do remoto Git é inválido.")?;
            if code.is_some() {
                if urls
                    .lines()
                    .next()
                    .is_some_and(|url| remote_matches_project(url, expected))
                {
                    return Ok(());
                }
            } else if urls
                .lines()
                .any(|url| remote_matches_project(url, expected))
            {
                return Ok(());
            }
        }
        if code.is_some() {
            Err(format!(
                "A issue de {} aponta para {}. O remoto origin desta pasta não corresponde ao projeto indicado pelo Seu-Bugnaldo.",
                link.project.path(),
                expected.path()
            ))
        } else {
            Err(format!(
                "Nenhum remoto Git corresponde a {}. Se for um quadro compartilhado, confira o perfil local do Seu-Bugnaldo.",
                link.project.path()
            ))
        }
    }

    pub(crate) fn link(&self) -> Option<(String, String)> {
        let link = Link::parse(&self.url, None)?;
        Some((
            format!(
                "{} · {}#{}",
                link.project.provider.service(),
                link.project.path(),
                link.number
            ),
            link.url().into(),
        ))
    }

    pub(crate) fn matches(&self, other: &Self) -> bool {
        match (Link::parse(&self.url, None), Link::parse(&other.url, None)) {
            (Some(a), Some(b)) => a.number == b.number && a.project.matches(&b.project),
            _ => false,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Issue {
    pub title: String,
    pub details: String,
    pub source: Source,
    pub shortened: bool,
}

#[derive(Clone)]
pub(crate) enum Query {
    Link(String),
    Project {
        provider: Provider,
        url: String,
        labels: String,
    },
}

impl Provider {
    pub(crate) fn service(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::GitLab => "GitLab",
        }
    }
}

struct Project {
    provider: Provider,
    url: Url,
}

impl Project {
    fn parse_listing(input: &str, provider: Provider) -> Option<(Self, Vec<String>)> {
        let url = https_url(input)?;
        let mut path = url.path().trim_end_matches('/');
        let mut assignees = Vec::new();
        if provider == Provider::GitLab
            && let Some((project, board)) = path.split_once("/-/boards")
            && (board.is_empty()
                || board
                    .strip_prefix('/')
                    .and_then(|id| id.parse::<u64>().ok())
                    .is_some_and(|id| id > 0))
        {
            // GitLab gives group boards a different route from project boards.
            if project.starts_with("/groups/") {
                return None;
            }
            path = project;
            assignees.extend(url.query_pairs().filter_map(|(key, value)| {
                (matches!(key.as_ref(), "assignee_username" | "assignee_username[]")
                    && !value.is_empty())
                .then(|| value.into_owned())
            }));
        }
        let path = path.strip_suffix(".git").unwrap_or(path);
        Some((Self::from_path(url.clone(), path, provider)?, assignees))
    }

    fn from_path(mut url: Url, path: &str, provider: Provider) -> Option<Self> {
        let parts: Vec<_> = path.strip_prefix('/')?.split('/').collect();
        if parts.len() < 2
            || (provider == Provider::GitHub && parts.len() != 2)
            || parts.iter().any(|part| {
                matches!(*part, "" | "." | ".." | "-")
                    || !part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
            })
            || matches!(
                (provider, url.host_str()),
                (Provider::GitLab, Some("github.com")) | (Provider::GitHub, Some("gitlab.com"))
            )
        {
            return None;
        }
        url.set_path(path);
        url.set_query(None);
        url.set_fragment(None);
        Some(Self { provider, url })
    }

    fn path(&self) -> &str {
        &self.url.path()[1..]
    }

    fn host(&self) -> &str {
        &self.url[Position::BeforeHost..Position::AfterPort]
    }

    fn matches(&self, other: &Self) -> bool {
        self.provider == other.provider
            && self.host().eq_ignore_ascii_case(other.host())
            && match self.provider {
                Provider::GitHub => self.path().eq_ignore_ascii_case(other.path()),
                Provider::GitLab => self.path() == other.path(),
            }
    }
}

fn remote_matches_project(input: &str, project: &Project) -> bool {
    let url = if input.contains("://") {
        match Url::parse(input) {
            Ok(url) => url,
            Err(_) => return false,
        }
    } else {
        let Some((host, path)) = input.split_once(':') else {
            return false;
        };
        if host.contains('/') || path.starts_with('/') {
            return false;
        }
        match Url::parse(&format!("ssh://{host}/{path}")) {
            Ok(url) => url,
            Err(_) => return false,
        }
    };
    if !matches!(url.scheme(), "https" | "ssh")
        || url.query().is_some()
        || url.fragment().is_some()
        || (url.scheme() == "ssh" && url.password().is_some())
    {
        return false;
    }
    // HTTPS fetch URLs may contain userinfo. Only compare the parsed host,
    // port and repository path. Never display the local URL in diagnostics.
    // SSH's port identifies the transport, not the web service port.
    let same_host = if url.scheme() == "ssh" {
        url.host_str()
            .zip(project.url.host_str())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    } else {
        url[Position::BeforeHost..Position::AfterPort].eq_ignore_ascii_case(project.host())
    };
    let path = url.path().trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let Some(path) = path.strip_prefix('/') else {
        return false;
    };
    same_host
        && match project.provider {
            Provider::GitHub => path.eq_ignore_ascii_case(project.path()),
            Provider::GitLab => path == project.path(),
        }
}

struct Link {
    project: Project,
    number: u64,
    work_item: bool,
}

impl Link {
    fn parse(input: &str, provider: Option<Provider>) -> Option<Self> {
        let markdown = crate::markdown::link_destination(input.trim());
        let url = https_url(markdown.as_deref().unwrap_or(input))?;
        let path = url.path().trim_end_matches('/');
        let (path, number, work_item) =
            if let Some((project, number)) = path.rsplit_once("/-/work_items/") {
                (project, number, true)
            } else {
                let (project, number) = path.rsplit_once("/issues/")?;
                (project, number, false)
            };
        let number = number.parse::<u64>().ok().filter(|number| *number > 0)?;
        let (path, detected) = if work_item {
            (path, Provider::GitLab)
        } else {
            match path.strip_suffix("/-") {
                Some(path) => (path, Provider::GitLab),
                None if provider == Some(Provider::GitLab)
                    || url.host_str() == Some("gitlab.com") =>
                {
                    (path, Provider::GitLab)
                }
                None => (path, Provider::GitHub),
            }
        };
        if provider.is_some_and(|provider| provider != detected) {
            return None;
        }
        Some(Self {
            project: Project::from_path(url.clone(), path, detected)?,
            number,
            work_item,
        })
    }

    fn url(&self) -> Url {
        let mut url = self.project.url.clone();
        let separator = match (self.project.provider, self.work_item) {
            (Provider::GitHub, _) => "/issues/",
            (Provider::GitLab, false) => "/-/issues/",
            (Provider::GitLab, true) => "/-/work_items/",
        };
        url.set_path(&format!("{}{separator}{}", url.path(), self.number));
        url
    }
}

fn https_url(input: &str) -> Option<Url> {
    let url = Url::parse(input.trim()).ok()?;
    if url.scheme() != "https"
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some(url)
}

#[derive(Deserialize)]
struct RemoteIssue {
    #[serde(alias = "iid")]
    number: u64,
    title: String,
    #[serde(alias = "description")]
    body: Option<String>,
    #[serde(alias = "web_url")]
    url: String,
    labels: Vec<Label>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Label {
    Name(String),
    Object { name: String },
}

fn limited(text: &str, limit: usize) -> (String, bool) {
    let text = text.trim();
    if text.chars().count() <= limit {
        return (text.into(), false);
    }
    (text.chars().take(limit - 1).chain(['…']).collect(), true)
}

fn issue(project: &Project, requested: Option<u64>, remote: RemoteIssue) -> Result<Issue, String> {
    let link = Link::parse(&remote.url, Some(project.provider))
        .filter(|link| {
            link.number == remote.number
                && requested.is_none_or(|requested| requested == remote.number)
                && project.matches(&link.project)
        })
        .ok_or("A consulta retornou uma issue de outra origem ou com link inválido.")?;
    let (title, short_title) = limited(&remote.title, MAX_TITLE);
    let (details, short_details) = limited(remote.body.as_deref().unwrap_or_default(), MAX_DETAILS);
    if title.is_empty() {
        return Err("A consulta retornou uma issue sem título.".into());
    }
    let labels = remote
        .labels
        .into_iter()
        .take(64)
        .map(|label| match label {
            Label::Name(name) | Label::Object { name } => name,
        })
        .map(|label| limited(&label, 255).0)
        .filter(|label| !label.is_empty())
        .collect();
    Ok(Issue {
        title,
        details,
        source: Source {
            url: link.url().into(),
            labels,
        },
        shortened: short_title || short_details,
    })
}

pub(crate) fn load(query: Query) -> Result<Vec<Issue>, String> {
    match query {
        Query::Link(url) => {
            let link = Link::parse(&url, None)
                .ok_or("Informe o link HTTPS de uma issue do GitHub ou do GitLab.")?;
            read(&link.project, Some(link.number), "", &[])
        }
        Query::Project {
            provider,
            url,
            labels,
        } => {
            let (project, assignees) =
                Project::parse_listing(&url, provider).ok_or(match provider {
                    Provider::GitHub => "Informe o endereço HTTPS do repositório do GitHub.",
                    Provider::GitLab => {
                        "Informe o endereço HTTPS do projeto ou de um quadro do GitLab."
                    }
                })?;
            let labels = labels
                .split(',')
                .map(str::trim)
                .filter(|label| !label.is_empty())
                .collect::<Vec<_>>()
                .join(",");
            read(&project, None, &labels, &assignees)
        }
    }
}

fn read(
    project: &Project,
    number: Option<u64>,
    labels: &str,
    assignees: &[String],
) -> Result<Vec<Issue>, String> {
    let command = match project.provider {
        Provider::GitHub => github_command(project, number, labels),
        Provider::GitLab => pull_request::gitlab_get(
            project.host(),
            &gitlab_endpoint(project, number, labels, assignees),
        ),
    };
    let rows = request(command, project.provider, number)?;
    rows.into_iter()
        .take(LIST_LIMIT)
        .map(|row| issue(project, number, row))
        .collect()
}

fn github_command(project: &Project, number: Option<u64>, labels: &str) -> Command {
    let mut command = Command::new("gh");
    command.arg("issue");
    if let Some(number) = number {
        command.arg("view").arg(number.to_string());
    } else {
        command
            .args(["list", "--state", "open", "--limit"])
            .arg(LIST_LIMIT.to_string());
        if !labels.is_empty() {
            command.arg(format!("--label={labels}"));
        }
    }
    command
        .args(["--json", "number,title,body,url,labels"])
        .arg(format!("--repo={}/{}", project.host(), project.path()))
        .env_remove("GH_REPO")
        .env("LC_ALL", "C")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .current_dir("/")
        .stdin(Stdio::null())
        .stderr(Stdio::piped());

    // The local CLI can use stored credentials for the requested host. An
    // environment token must stay with its public or explicitly configured host.
    if project.host() != "github.com" {
        command.env_remove("GH_TOKEN").env_remove("GITHUB_TOKEN");
    }
    if !env::var("GH_HOST").is_ok_and(|host| host.trim().eq_ignore_ascii_case(project.host())) {
        command
            .env_remove("GH_ENTERPRISE_TOKEN")
            .env_remove("GITHUB_ENTERPRISE_TOKEN");
    }
    command
}

fn gitlab_endpoint(
    project: &Project,
    number: Option<u64>,
    labels: &str,
    assignees: &[String],
) -> String {
    let path = project.path().replace('/', "%2F");
    if let Some(number) = number {
        return format!("projects/{path}/issues/{number}");
    }
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("state", "opened")
        .append_pair("scope", "all")
        .append_pair("per_page", &LIST_LIMIT.to_string());
    if !labels.is_empty() {
        query.append_pair("labels", labels);
    }
    match assignees {
        [] => {}
        [username] => {
            query.append_pair("assignee_username", username);
        }
        usernames => {
            query.extend_pairs(
                usernames
                    .iter()
                    .map(|username| ("assignee_username[]", username)),
            );
        }
    }
    format!("projects/{path}/issues?{}", query.finish())
}

fn request(
    command: Command,
    provider: Provider,
    number: Option<u64>,
) -> Result<Vec<RemoteIssue>, String> {
    let service = provider.service();
    let cli = if provider == Provider::GitHub {
        "gh"
    } else {
        "glab"
    };
    let output =
        process::collect(command, 8 * 1024 * 1024, Duration::from_secs(20)).map_err(|error| {
            match error.kind() {
            io::ErrorKind::NotFound => {
                format!("Instale o {service} CLI ({cli}) para consultar issues.")
            }
            io::ErrorKind::TimedOut => {
                format!("A consulta ao {service} demorou demais. Tente novamente.")
            }
            io::ErrorKind::FileTooLarge => {
                "A resposta é grande demais. Filtre por etiqueta ou consulte uma issue pelo link."
                    .into()
            }
            _ => format!("Não foi possível executar o {service} CLI."),
        }
        })?;
    if !output.status.success() {
        return Err(format!(
            "O {service} não retornou as issues. Confira o endereço, o acesso ao projeto e a sessão em {cli} auth login."
        ));
    }
    if number.is_some() {
        serde_json::from_slice(&output.stdout).map(|item| vec![item])
    } else {
        serde_json::from_slice(&output.stdout)
    }
    .map_err(|_| format!("O {service} retornou dados de issues inválidos."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{
        Template,
        board::{Board, MAX_CARDS, Status},
    };
    use serde_json::{Value, json};

    #[test]
    fn https_fetch_identity_ignores_userinfo_but_requires_the_expected_project() {
        let project = Link::parse("https://gitlab.example/group/app/-/issues/1", None)
            .unwrap()
            .project;
        assert!(remote_matches_project(
            "https://user:fake%40test@gitlab.example/group/app.git",
            &project
        ));
        for remote in [
            "https://user:example@gitlab.example/group/other.git",
            "https://user:example@gitlab.example:9443/group/app.git",
            "https://gitlab.example:example@other.example/group/app.git",
            "https://user:example@gitlab.example/group/app.git?x=1",
            "https://user:example@gitlab.example/group/app.git#other",
            "http://user:example@gitlab.example/group/app.git",
            "ssh://git:example@gitlab.example/group/app.git",
        ] {
            assert!(!remote_matches_project(remote, &project));
        }
        // The exception is local to Git remotes, not links imported into cards.
        assert!(
            Link::parse(
                "https://user:example@gitlab.example/group/app/-/issues/1",
                None
            )
            .is_none()
        );
    }

    #[test]
    fn source_checks_fetch_remotes_in_the_checkout_without_contacting_them() {
        let folder = std::env::temp_dir().join(format!(
            "clodagy-issue-repository-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&folder).unwrap();
        let run = |args: &[&str]| {
            let mut git = crate::git::local_command(&folder);
            assert!(git.args(args).status().unwrap().success());
        };
        run(&["init", "--quiet"]);
        run(&["remote", "add", "origin", "git@github.com:Org/App.git"]);
        let source = Source {
            url: "https://github.com/org/app/issues/4".into(),
            labels: vec![],
        };
        assert!(source.verify_repository(&folder).is_ok());
        let wrong = Source {
            url: "https://github.com/org/other/issues/4".into(),
            labels: vec![],
        };
        assert!(wrong.verify_repository(&folder).is_err());
        run(&[
            "remote",
            "add",
            "gitlab",
            "ssh://git@gitlab.example:2222/Team/Web/App.git",
        ]);
        let gitlab = Source {
            url: "https://gitlab.example/Team/Web/App/-/issues/5".into(),
            labels: vec![],
        };
        assert!(gitlab.verify_repository(&folder).is_ok());
        let wrong_case = Source {
            url: "https://gitlab.example/team/Web/App/-/issues/5".into(),
            labels: vec![],
        };
        assert!(wrong_case.verify_repository(&folder).is_err());
        run(&[
            "remote",
            "set-url",
            "gitlab",
            "https://tester:fixture-credential@gitlab.example/Team/Web/App.git",
        ]);
        gitlab.verify_repository(&folder).unwrap();
        let diagnostic = wrong_case.verify_repository(&folder).unwrap_err();
        assert!(!diagnostic.contains("fixture-credential") && !diagnostic.contains("tester"));
        assert!(remote_matches_project(
            "https://gitlab.example/Team/Web/App.git",
            &Link::parse(&gitlab.url, None).unwrap().project
        ));
        assert!(!remote_matches_project(
            "https://gitlab.example/Team/Web/App.git?redirect=1",
            &Link::parse(&gitlab.url, None).unwrap().project
        ));
        std::fs::remove_dir_all(folder).unwrap();
    }

    fn fixture(project: &Project, number: Option<u64>, json: Value) -> Vec<Issue> {
        let mut command = Command::new("/usr/bin/printf");
        command.args(["%s", &json.to_string()]);
        request(command, project.provider, number)
            .unwrap()
            .into_iter()
            .map(|row| issue(project, number, row).unwrap())
            .collect()
    }

    #[test]
    fn github_link_and_gitlab_list_keep_their_origins_after_reload() {
        let link = Link::parse(
            "[Issue](https://github.com/org/App/issues/42?x=1#issuecomment-5)",
            None,
        )
        .unwrap();
        let github = fixture(
            &link.project,
            Some(link.number),
            json!({
                "number": 42, "title": "Conferir cadastro",
                "body": "Descrição da issue",
                "url": "https://github.com/ORG/app/issues/42",
                "labels": [{"name": "bug"}],
            }),
        );
        let (gitlab_project, assignees) = Project::parse_listing(
            "https://git.interno.example:8443/time/web/app",
            Provider::GitLab,
        )
        .unwrap();
        assert!(assignees.is_empty());
        let gitlab = fixture(
            &gitlab_project,
            None,
            json!([{
                "iid": 42, "title": "Conferir sessão",
                "description": "🔹".repeat(MAX_DETAILS + 1),
                "web_url": "https://git.interno.example:8443/time/web/app/-/issues/42",
                "labels": ["manutenção"],
            }]),
        );
        let mut board = Board::default();
        let team = Template::default();
        board.import_issues(&team, &github).unwrap();
        board.import_issues(&team, &gitlab).unwrap();
        let mut saved = serde_json::to_value(&board).unwrap();
        saved["cards"][0]["source"]["url"] = json!("https://github.com/org/APP/issues/42");
        let mut board: Board = serde_json::from_value(saved).unwrap();
        assert!(board.import_issues(&team, &github).is_err());
        assert_eq!(board.cards.len(), 2);
        assert_eq!(board.cards[0].details, "Descrição da issue");
        assert_eq!(board.cards[1].status, Status::Todo);
        assert!(gitlab[0].shortened);
        assert_eq!(board.cards[1].details.chars().count(), MAX_DETAILS);
        let source = board.cards[1].source.as_ref().unwrap();
        assert_eq!(source.labels, ["manutenção"]);
        assert_eq!(source.link().unwrap().0, "GitLab · time/web/app#42");

        board.update(&team, 2, "Título local", "", None).unwrap();
        assert!(board.contains_issue(&gitlab[0].source));
        assert_eq!(
            board.cards[1].source.as_ref().unwrap().labels,
            ["manutenção"]
        );
    }

    #[test]
    fn invalid_links_and_cross_project_results_are_rejected() {
        for url in [
            "http://github.com/a/b/issues/1",
            "https://user:password@github.com/a/b/issues/1",
            "https://github.com/a/b/pull/1",
            "https://github.com/a/b/issues/1/edit",
            "https://github.com/a/b/issues/0",
            "https://gitlab.com/a/b/-/merge_requests/1",
        ] {
            assert!(Link::parse(url, None).is_none());
        }
        let (project, _) =
            Project::parse_listing("https://github.com/a/b", Provider::GitHub).unwrap();
        let remote = serde_json::from_value(json!({
            "number": 1, "title": "Outra issue",
            "url": "https://github.com/c/b/issues/1",
            "labels": [],
        }))
        .unwrap();
        assert!(issue(&project, Some(1), remote).is_err());
    }

    #[test]
    fn gitlab_work_item_urls_keep_their_origin_and_match_legacy_issue_urls() {
        let url = "https://gitlab.example.test/ip/board/-/work_items/42";
        let direct = Link::parse(url, None).unwrap();
        let item = |web_url, iid| {
            serde_json::from_value(json!({
                "iid": iid, "title": "Conferir cadastro", "web_url": web_url,
                "labels": ["Para Desenvolvimento"],
            }))
            .unwrap()
        };
        let imported = issue(&direct.project, Some(direct.number), item(url, 42)).unwrap();
        assert_eq!(imported.source.link().unwrap().1, url);
        assert!(imported.source.matches(&Source {
            url: "https://gitlab.example.test/ip/board/-/issues/42".into(),
            labels: vec![],
        }));
        assert!(issue(&direct.project, None, item(url, 43)).is_err());
        for other in [
            "https://gitlab.example.test/ip/other/-/work_items/42",
            "https://other.example.test/ip/board/-/work_items/42",
            "https://github.com/ip/board/-/work_items/42",
        ] {
            assert!(issue(&direct.project, None, item(other, 42)).is_err());
        }
    }

    #[test]
    fn gitlab_project_board_link_keeps_assignee_and_combines_it_with_form_labels() {
        let (project, assignees) = Project::parse_listing(
            "https://gitlab.example.test:8443/time/web/app/-/boards/18?assignee_username=dev.exemplo&state=closed#board",
            Provider::GitLab,
        )
        .unwrap();
        assert_eq!(project.host(), "gitlab.example.test:8443");
        assert_eq!(
            project.url.as_str(),
            "https://gitlab.example.test:8443/time/web/app"
        );
        assert_eq!(
            gitlab_endpoint(&project, None, "Para Desenvolvimento,Com erro", &assignees),
            "projects/time%2Fweb%2Fapp/issues?state=opened&scope=all&per_page=30&labels=Para+Desenvolvimento%2CCom+erro&assignee_username=dev.exemplo"
        );
        assert_eq!(
            gitlab_endpoint(&project, Some(42), "", &[]),
            "projects/time%2Fweb%2Fapp/issues/42"
        );
    }

    #[test]
    fn gitlab_board_routes_validate_the_project_and_support_assignee_arrays() {
        let (project, assignees) = Project::parse_listing(
            "https://gitlab.com/time/app/-/boards/?assignee_username%5B%5D=dev.one&assignee_username%5B%5D=dev.two",
            Provider::GitLab,
        )
        .unwrap();
        assert_eq!(
            gitlab_endpoint(&project, None, "", &assignees),
            "projects/time%2Fapp/issues?state=opened&scope=all&per_page=30&assignee_username%5B%5D=dev.one&assignee_username%5B%5D=dev.two"
        );
        for url in [
            "http://gitlab.com/time/app/-/boards/18",
            "https://user:password@gitlab.com/time/app/-/boards/18",
            "https://github.com/time/app/-/boards/18",
            "https://gitlab.com/groups/time/-/boards/18",
            "https://gitlab.com/time/app/-/boards/0",
            "https://gitlab.com/time/app/-/boards/18/other",
            "https://gitlab.com/time/app/-/boards/other",
        ] {
            assert!(
                Project::parse_listing(url, Provider::GitLab).is_none(),
                "{url}"
            );
        }
    }

    #[test]
    fn over_capacity_selection_does_not_create_partial_import() {
        let (project, _) =
            Project::parse_listing("https://gitlab.com/org/proj", Provider::GitLab).unwrap();
        let items = fixture(
            &project,
            None,
            json!([
                { "iid": 1, "title": "Uma", "web_url": "https://gitlab.com/org/proj/-/issues/1", "labels": [] },
                { "iid": 2, "title": "Duas", "web_url": "https://gitlab.com/org/proj/-/issues/2", "labels": [] }
            ]),
        );
        let team = Template::default();
        let mut board = Board::default();
        for _ in 1..MAX_CARDS {
            board.create(&team, "Manual", "", None).unwrap();
        }
        assert!(board.import_issues(&team, &items).is_err());
        assert_eq!(board.cards.len(), MAX_CARDS - 1);
        assert!(!board.contains_issue(&items[0].source));
        board.import_issues(&team, &items[..1]).unwrap();
        assert_eq!(board.cards[MAX_CARDS - 1].id, MAX_CARDS as u64);
    }
}
