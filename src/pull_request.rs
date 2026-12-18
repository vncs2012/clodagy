use crate::{git, process};
use serde::Deserialize;
use std::{
    env, io,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use url::{Position, Url};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Provider {
    #[default]
    GitHub,
    GitLab,
}

impl Provider {
    pub fn title(self) -> &'static str {
        match self {
            Self::GitHub => "Pull request",
            Self::GitLab => "Merge request",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::GitHub => "PR",
            Self::GitLab => "MR",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    pub provider: Provider,
    pub branch: String,
    pub name: String,
    pub oid: String,
    pub url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequest {
    #[serde(skip)]
    pub provider: Provider,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: State,
    pub is_draft: bool,
    base_ref_name: String,
    base_ref_oid: String,
    head_ref_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum State {
    Open,
    Closed,
    Merged,
    Locked,
    #[serde(other)]
    Unknown,
}

impl PullRequest {
    pub fn label(&self) -> &'static str {
        match self.state {
            State::Open if self.is_draft => "Rascunho",
            State::Open => "Aberto",
            State::Merged => "Mesclado",
            State::Closed => "Fechado",
            State::Locked => "Bloqueado",
            State::Unknown => "Estado desconhecido",
        }
    }

    pub fn base(&self) -> Base {
        Base {
            provider: self.provider,
            branch: self.head_ref_name.clone(),
            name: self.base_ref_name.clone(),
            oid: self.base_ref_oid.clone(),
            url: self.url.clone(),
        }
    }

    pub fn reference(&self) -> String {
        let marker = if self.provider == Provider::GitLab {
            '!'
        } else {
            '#'
        };
        format!("{} {marker}{}", self.provider.short(), self.number)
    }
}

struct ReviewLink {
    url: Url,
    provider: Provider,
    project: String,
    number: u64,
}

impl ReviewLink {
    fn parse(input: &str) -> Option<Self> {
        let input = input.trim();
        let markdown = crate::markdown::link_destination(input);
        let mut url = Url::parse(markdown.as_deref().unwrap_or(input)).ok()?;
        if url.scheme() != "https"
            || !url.has_host()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        let parts = url.path_segments()?.collect::<Vec<_>>();
        let (provider, project, number, canonical) = if let Some(index) = parts
            .windows(2)
            .position(|pair| pair == ["-", "merge_requests"])
        {
            let project = &parts[..index];
            if project.len() < 2 || project.contains(&"") {
                return None;
            }
            let number = parts.get(index + 2)?.parse::<u64>().ok()?;
            (
                Provider::GitLab,
                project.join("%2F"),
                number,
                format!("/{}/-/merge_requests/{number}", project.join("/")),
            )
        } else {
            let [owner, repo, "pull", number, ..] = parts.as_slice() else {
                return None;
            };
            if owner.is_empty() || repo.is_empty() {
                return None;
            }
            let number = number.parse::<u64>().ok()?;
            (
                Provider::GitHub,
                format!("{owner}%2F{repo}"),
                number,
                format!("/{owner}/{repo}/pull/{number}"),
            )
        };
        if number == 0 {
            return None;
        }
        url.set_path(&canonical);
        url.set_query(None);
        url.set_fragment(None);
        Some(Self {
            url,
            provider,
            project,
            number,
        })
    }

    fn host(&self) -> &str {
        &self.url[Position::BeforeHost..Position::AfterPort]
    }
}

pub fn normalized_url(input: &str) -> Option<String> {
    ReviewLink::parse(input).map(|link| link.url.into())
}

pub fn provider_for_url(input: &str) -> Option<Provider> {
    ReviewLink::parse(input).map(|link| link.provider)
}

pub struct Lookup {
    pub provider: Option<Provider>,
    pub result: Result<Option<PullRequest>, String>,
}

pub fn lookup(dir: &Path, url: Option<&str>) -> Lookup {
    let (provider, result) = if let Some(url) = url {
        match ReviewLink::parse(url) {
            Some(link) if link.provider == Provider::GitLab => (
                Some(Provider::GitLab),
                gitlab_detail(link.host(), &link.project, link.number).map(Some),
            ),
            Some(link) => (Some(Provider::GitHub), github(dir, Some(link.url.as_str()))),
            None => (
                None,
                Err("Informe um link HTTPS de pull request ou merge request.".into()),
            ),
        }
    } else {
        match git_remote(dir) {
            Ok(Some((branch, remote))) if is_gitlab_host(&remote.host) => (
                Some(Provider::GitLab),
                gitlab_branch(&remote.host, &remote.project, &branch),
            ),
            Ok(Some(_)) => (Some(Provider::GitHub), github(dir, None)),
            Ok(None) => (None, Ok(None)),
            Err(error) => (None, Err(error)),
        }
    };
    Lookup { provider, result }
}

fn github(dir: &Path, url: Option<&str>) -> Result<Option<PullRequest>, String> {
    let mut gh = Command::new("gh");
    gh.env("LC_ALL", "C")
        .env_remove("GH_REPO")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .args([
            "pr",
            "view",
            "--json",
            "number,title,url,state,isDraft,baseRefName,baseRefOid,headRefName",
        ]);
    if let Some(url) = url {
        gh.arg("--").arg(url);
    } else {
        gh.current_dir(dir);
    }
    let output = process::collect(gh, 64 * 1024, Duration::from_secs(10)).map_err(|error| {
        match error.kind() {
            io::ErrorKind::NotFound => {
                "Instale o GitHub CLI (gh) para consultar o status.".to_owned()
            }
            io::ErrorKind::TimedOut => {
                "A consulta ao GitHub demorou demais. Tente atualizar.".to_owned()
            }
            _ => "Não foi possível executar o GitHub CLI.".to_owned(),
        }
    })?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        if url.is_none()
            && (message.contains("no pull requests found") || message.contains("not on any branch"))
        {
            return Ok(None);
        }
        if message.contains("gh auth login") || message.contains("HTTP 401") {
            return Err("Entre no GitHub CLI com gh auth login e atualize o status.".into());
        }
        return Err(
            "O GitHub CLI não conseguiu consultar este PR. Confira o link, o acesso e a conexão."
                .into(),
        );
    }
    let mut pr: PullRequest = serde_json::from_slice(&output.stdout)
        .map_err(|_| "O GitHub CLI retornou dados de PR inválidos.")?;
    let link = ReviewLink::parse(&pr.url)
        .filter(|link| link.provider == Provider::GitHub)
        .ok_or("O GitHub CLI retornou um link de PR inválido.")?;
    pr.url = link.url.into();
    Ok(Some(pr))
}

struct Remote {
    host: String,
    project: String,
}

impl Remote {
    fn parse(input: &str) -> Option<Self> {
        let url = if input.contains("://") {
            Url::parse(input).ok()?
        } else {
            let (host, path) = input.split_once(':')?;
            Url::parse(&format!("ssh://{host}/{}", path.trim_start_matches('/'))).ok()?
        };
        let host = url.host_str()?;
        let host = match url.scheme() {
            "http" | "https" => &url[Position::BeforeHost..Position::AfterPort],
            "ssh" | "git" => host,
            _ => return None,
        };
        let path = url.path().trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        let parts = path.split('/').collect::<Vec<_>>();
        if parts.len() < 2 || parts.contains(&"") {
            return None;
        }
        Some(Self {
            host: host.to_owned(),
            project: parts.join("%2F"),
        })
    }
}

pub(crate) fn remote_matches_review(remote: &str, review: &str) -> bool {
    let (Some(remote), Some(review)) = (Remote::parse(remote), ReviewLink::parse(review)) else {
        return false;
    };
    remote.host.eq_ignore_ascii_case(review.host())
        && match review.provider {
            Provider::GitHub => remote.project.eq_ignore_ascii_case(&review.project),
            Provider::GitLab => remote.project == review.project,
        }
}

fn git_remote(dir: &Path) -> Result<Option<(String, Remote)>, String> {
    let read = |args: &[&str]| {
        let mut command = git::command(dir);
        command.args(args);
        git::capture(command, 16 * 1024).map(|(status, bytes)| {
            status
                .success()
                .then(|| String::from_utf8_lossy(&bytes).trim_end().to_owned())
        })
    };
    let Some(branch) = read(&["symbolic-ref", "--quiet", "--short", "HEAD"])? else {
        return Ok(None);
    };
    let upstream = read(&["config", "--get", &format!("branch.{branch}.remote")])?;
    let remotes = read(&["remote"])?.unwrap_or_default();
    let mut names: Vec<_> = remotes.lines().collect();
    names.sort_by_key(|remote| {
        (
            *remote != upstream.as_deref().unwrap_or("origin"),
            *remote != "origin",
        )
    });
    for name in names.into_iter().take(16) {
        if let Some(remote) =
            read(&["remote", "get-url", "--", name])?.and_then(|url| Remote::parse(&url))
        {
            return Ok(Some((branch, remote)));
        }
    }
    Ok(None)
}

fn configured_gitlab_host() -> Option<String> {
    ["GITLAB_HOST", "GITLAB_URI", "GITLAB_URL"]
        .into_iter()
        .find_map(|key| {
            let value = env::var(key).ok()?;
            let url = Url::parse(&value)
                .ok()
                .filter(Url::has_host)
                .or_else(|| Url::parse(&format!("https://{value}")).ok())?;
            url.has_host()
                .then(|| url[Position::BeforeHost..Position::AfterPort].to_owned())
        })
}

fn is_gitlab_host(host: &str) -> bool {
    host.split('.')
        .any(|label| label.eq_ignore_ascii_case("gitlab"))
        || configured_gitlab_host().is_some_and(|configured| configured.eq_ignore_ascii_case(host))
}

#[derive(Deserialize)]
struct GitLabRequest {
    iid: u64,
    title: String,
    web_url: String,
    state: String,
    source_branch: String,
    target_branch: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    work_in_progress: bool,
    diff_refs: Option<DiffRefs>,
}

#[derive(Deserialize)]
struct DiffRefs {
    base_sha: Option<String>,
}

impl GitLabRequest {
    fn review(self) -> Result<PullRequest, String> {
        let link = ReviewLink::parse(&self.web_url)
            .filter(|link| link.provider == Provider::GitLab && link.number == self.iid)
            .ok_or("O GitLab retornou um link de MR inválido.")?;
        Ok(PullRequest {
            provider: Provider::GitLab,
            number: self.iid,
            title: self.title,
            url: link.url.into(),
            state: match self.state.as_str() {
                "opened" => State::Open,
                "merged" => State::Merged,
                "closed" => State::Closed,
                "locked" => State::Locked,
                _ => State::Unknown,
            },
            is_draft: self.draft || self.work_in_progress,
            base_ref_name: self.target_branch,
            base_ref_oid: self
                .diff_refs
                .and_then(|refs| refs.base_sha)
                .unwrap_or_default(),
            head_ref_name: self.source_branch,
        })
    }
}

pub(crate) fn gitlab_get(host: &str, endpoint: &str) -> Command {
    let mut command = Command::new("glab");
    command
        .args(["api", "--method", "GET", "--hostname", host, endpoint])
        .env("LC_ALL", "C")
        .env("NO_PROMPT", "1")
        .current_dir("/")
        .stdin(Stdio::null())
        .stderr(Stdio::piped());
    // A token supplied for the default host must not follow a pasted link to another server.
    if !configured_gitlab_host()
        .as_deref()
        .unwrap_or("gitlab.com")
        .eq_ignore_ascii_case(host)
    {
        for key in [
            "GITLAB_TOKEN",
            "GITLAB_ACCESS_TOKEN",
            "OAUTH_TOKEN",
            "GLAB_TOKEN",
            "CI_JOB_TOKEN",
            "GITLAB_API_HOST",
        ] {
            command.env_remove(key);
        }
    }
    command
}

fn gitlab_api<T: serde::de::DeserializeOwned>(host: &str, endpoint: &str) -> Result<T, String> {
    let output = process::collect(
        gitlab_get(host, endpoint),
        2 * 1024 * 1024,
        Duration::from_secs(10),
    )
    .map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => {
            "Instale o GitLab CLI (glab) para consultar o status.".to_owned()
        }
        io::ErrorKind::TimedOut => {
            "A consulta ao GitLab demorou demais. Tente atualizar.".to_owned()
        }
        _ => "Não foi possível executar o GitLab CLI.".to_owned(),
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let error = format!("{stderr}\n{stdout}").to_ascii_lowercase();
        if ["401", "403", "auth login", "not authenticated"]
            .iter()
            .any(|part| error.contains(part))
        {
            return Err(format!(
                "Confira o acesso ao projeto e a autenticação com glab auth login --hostname {host}."
            ));
        }
        if error.contains("404") {
            return Err(format!(
                "O GitLab não encontrou o MR ou o projeto. Confira o acesso com glab auth login --hostname {host}."
            ));
        }
        return Err(
            "O GitLab CLI não conseguiu consultar o MR. Confira o acesso e a conexão.".into(),
        );
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|_| "O GitLab CLI retornou dados de MR inválidos.".into())
}

fn gitlab_detail(host: &str, project: &str, number: u64) -> Result<PullRequest, String> {
    gitlab_api::<GitLabRequest>(host, &format!("projects/{project}/merge_requests/{number}"))?
        .review()
}

fn gitlab_branch(host: &str, project: &str, branch: &str) -> Result<Option<PullRequest>, String> {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("scope", "all")
        .append_pair("source_branch", branch)
        .append_pair("order_by", "updated_at")
        .append_pair("sort", "desc")
        .append_pair("per_page", "10")
        .finish();
    let requests: Vec<GitLabRequest> =
        gitlab_api(host, &format!("projects/{project}/merge_requests?{query}"))?;
    let selected = requests
        .into_iter()
        .enumerate()
        .filter(|(_, mr)| mr.source_branch == branch)
        .min_by_key(|(index, mr)| (mr.state != "opened", *index))
        .map(|(_, mr)| mr);
    let Some(selected) = selected else {
        return Ok(None);
    };
    gitlab_detail(host, project, selected.iid)
        .or_else(|_| selected.review())
        .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_manual_links_and_labels_draft_status() {
        assert_eq!(
            normalized_url(" https://git.example.com/org/projeto/pull/42/files ").as_deref(),
            Some("https://git.example.com/org/projeto/pull/42")
        );
        assert!(normalized_url("https://alice@git.example.com/org/projeto/pull/42").is_none());
        assert_eq!(
            normalized_url("https://git.example.com/org/projeto/pull/42/?tab=checks#top")
                .as_deref(),
            Some("https://git.example.com/org/projeto/pull/42")
        );
        let pr: PullRequest = serde_json::from_str(r#"{"number":42,"title":"Checkout","url":"https://github.com/org/repo/pull/42","state":"OPEN","isDraft":true,"baseRefName":"main","baseRefOid":"base","headRefName":"feature"}"#).unwrap();
        assert_eq!(pr.label(), "Rascunho");
        assert_eq!(pr.base().branch, "feature");
        assert!(remote_matches_review(
            "git@github.com:Org/Repo.git",
            &pr.url
        ));
        assert!(!remote_matches_review(
            "git@github.com:outro/repo.git",
            &pr.url
        ));
    }

    #[test]
    fn normalizes_self_managed_gitlab_links_and_nested_projects() {
        let input = "https://gitlab.example.com:8443/org/subgrupo/projeto/-/merge_requests/3266/diffs?view=parallel#note_42";
        let link = ReviewLink::parse(input).unwrap();
        assert_eq!(link.provider, Provider::GitLab);
        assert_eq!(link.host(), "gitlab.example.com:8443");
        assert_eq!(link.project, "org%2Fsubgrupo%2Fprojeto");
        assert_eq!(link.number, 3266);
        assert_eq!(
            normalized_url(input).as_deref(),
            Some("https://gitlab.example.com:8443/org/subgrupo/projeto/-/merge_requests/3266")
        );
        assert!(
            normalized_url("http://gitlab.example.com/org/projeto/-/merge_requests/5").is_none()
        );
        assert!(
            normalized_url("https://alice@gitlab.example.com/org/projeto/-/merge_requests/5")
                .is_none()
        );
    }

    #[test]
    fn accepts_a_copied_markdown_link_and_validates_its_actual_destination() {
        let mr = "https://gitlab.ipeweb.tech/siagro/siagro/-/merge_requests/1636";
        for copied in [
            format!("  [{mr}]({mr})\n"),
            format!("[MR !1636]({mr}/diffs?view=parallel)"),
            format!("<{mr}>"),
        ] {
            assert_eq!(normalized_url(&copied).as_deref(), Some(mr));
        }
        for invalid in [
            format!("[{mr}](http://gitlab.ipeweb.tech/siagro/siagro/-/merge_requests/1636)"),
            format!("[{mr}](https://gitlab.ipeweb.tech/siagro/siagro)"),
            format!("Acesse [MR !1636]({mr})"),
            format!("[MR !1636]({mr}) [outro MR]({mr})"),
        ] {
            assert!(normalized_url(&invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn gitlab_ssh_ports_are_separate_from_https_and_mrs_use_the_project_number() {
        for input in [
            "ssh://gitlab.example.com:322/org/subgrupo/projeto.git",
            "git@gitlab.example.com:org/subgrupo/projeto.git",
        ] {
            let remote = Remote::parse(input).unwrap();
            assert_eq!(remote.host, "gitlab.example.com");
            assert_eq!(remote.project, "org%2Fsubgrupo%2Fprojeto");
            assert!(is_gitlab_host(&remote.host));
        }
        let mr: GitLabRequest = serde_json::from_value(serde_json::json!({
            "id":1003266, "iid":3266, "title":"Revisar validação", "state":"opened",
            "web_url":"https://gitlab.example.com/org/subgrupo/projeto/-/merge_requests/3266",
            "work_in_progress":true, "source_branch":"revisao", "target_branch":"master",
            "diff_refs":{"base_sha":"base"}
        }))
        .unwrap();
        let mr = mr.review().unwrap();
        assert_eq!(mr.reference(), "MR !3266");
        assert_eq!(mr.label(), "Rascunho");
        let base = mr.base();
        assert_eq!(base.provider, Provider::GitLab);
        assert_eq!(
            (base.branch.as_str(), base.name.as_str(), base.oid.as_str()),
            ("revisao", "master", "base")
        );
    }
}
