//! Typed GitHub REST API v3 client.
//!
//! Authentication tokens stay in OpenIDEA's OS keychain and are injected by the host via
//! `Authorization: Bearer {{secret:...}}`.

use openidea_plugin::HttpRequest;
use openidea_plugin::host;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::accounts::ResolvedServer;
use crate::git;

const API_VERSION: &str = "2022-11-28";
const USER_AGENT: &str = concat!("openidea-github-plus/", env!("CARGO_PKG_VERSION"));

// ─── Data Models ─────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserInfo {
    pub login: String,
    pub name: String,
    pub html_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoInfo {
    pub full_name: String,
    pub default_branch: String,
    pub private: bool,
    pub html_url: String,
    pub open_issues_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelInfo {
    pub name: String,
    pub color: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneInfo {
    pub number: u64,
    pub title: String,
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub number: u64,
    pub title: String,
    pub body: String,
    pub state: String,
    pub state_reason: Option<String>,
    pub author: String,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    pub milestone: Option<String>,
    pub comments_count: u64,
    pub html_url: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueComment {
    pub id: u64,
    pub author: String,
    pub body: String,
    pub created_at: String,
    pub updated_at: String,
    pub html_url: String,
    pub reactions_summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationThread {
    pub id: String,
    pub unread: bool,
    pub reason: String,
    pub updated_at: String,
    pub repo_full_name: String,
    pub subject_type: String,
    pub subject_title: String,
    pub subject_url: String,
    pub subject_number: Option<u64>,
    pub html_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAsset {
    pub id: u64,
    pub name: String,
    pub size: u64,
    pub download_count: u64,
    pub browser_download_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub id: u64,
    pub tag_name: String,
    pub name: String,
    pub body: String,
    pub draft: bool,
    pub prerelease: bool,
    pub target_commitish: String,
    pub author: String,
    pub created_at: String,
    pub published_at: String,
    pub html_url: String,
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflow {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub state: String,
    pub html_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRun {
    pub id: u64,
    pub name: String,
    pub display_title: String,
    pub run_number: u64,
    pub event: String,
    pub status: String,
    pub conclusion: String,
    pub head_branch: String,
    pub head_sha: String,
    pub actor: String,
    pub created_at: String,
    pub html_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowJob {
    pub id: u64,
    pub name: String,
    pub status: String,
    pub conclusion: String,
    pub html_url: String,
    pub failed_steps: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentInfo {
    pub id: u64,
    pub name: String,
    pub html_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionsCache {
    pub id: u64,
    pub key: String,
    pub ref_name: String,
    pub size_in_bytes: u64,
    pub last_accessed_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionsVariable {
    pub name: String,
    pub value: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionsSecretMeta {
    pub name: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestBrief {
    pub number: u64,
    pub title: String,
    pub body: String,
    pub state: String,
    pub draft: bool,
    pub author: String,
    pub head_ref: String,
    pub head_sha: String,
    pub base_ref: String,
    pub mergeable_state: String,
    pub html_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestFile {
    pub filename: String,
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
    pub patch: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestReviewComment {
    pub id: u64,
    pub path: String,
    pub line: Option<u64>,
    pub side: String,
    pub author: String,
    pub body: String,
    pub html_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckRunSummary {
    pub name: String,
    pub status: String,
    pub conclusion: String,
    pub html_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependabotAlert {
    pub number: u64,
    pub state: String,
    pub severity: String,
    pub package_name: String,
    pub ecosystem: String,
    pub summary: String,
    pub manifest_path: String,
    pub html_url: String,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeScanningAlert {
    pub number: u64,
    pub state: String,
    pub severity: String,
    pub rule_id: String,
    pub rule_description: String,
    pub path: String,
    pub start_line: u32,
    pub html_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretScanningAlert {
    pub number: u64,
    pub state: String,
    pub secret_type_display_name: String,
    pub html_url: String,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtectedBranchInfo {
    pub name: String,
    pub required_reviews: Option<u64>,
    pub code_owner_reviews: bool,
    pub required_checks: Vec<String>,
    pub allow_force_pushes: bool,
    pub allow_deletions: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscussionComment {
    pub author: String,
    pub body: String,
    pub is_answer: bool,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discussion {
    pub number: u64,
    pub title: String,
    pub body: String,
    pub category: String,
    pub author: String,
    pub answered: bool,
    pub upvotes: u64,
    pub comments_count: u64,
    pub created_at: String,
    pub updated_at: String,
    pub url: String,
    pub comments: Vec<DiscussionComment>,
}

#[derive(Clone, Debug, Default)]
pub struct CreateIssueRequest<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    pub milestone: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct CreateReleaseRequest<'a> {
    pub tag_name: &'a str,
    pub target_commitish: Option<&'a str>,
    pub name: &'a str,
    pub body: &'a str,
    pub draft: bool,
    pub prerelease: bool,
    pub generate_release_notes: bool,
}

// ─── Low-level HTTP transport ────────────────────────────────────────────────

fn repo_prefix(server: &ResolvedServer) -> Result<String, String> {
    if server.remote.owner.is_empty() || server.remote.repo.is_empty() {
        return Err("No GitHub repository resolved for this project.".into());
    }
    Ok(format!(
        "/repos/{}/{}",
        git::encode_component(&server.remote.owner),
        git::encode_component(&server.remote.repo)
    ))
}

type HttpResult = Result<(u16, Vec<(String, String)>, String), String>;

fn send(
    server: &ResolvedServer,
    method: &str,
    path: &str,
    body: Option<String>,
    require_auth: bool,
    accept: &str,
) -> HttpResult {
    let url = format!("{}{}", server.remote.api_base.trim_end_matches('/'), path);
    let is_https = git::is_https_origin(&server.remote.web) && url.starts_with("https://");
    if !is_https && (require_auth || matches!(server.auth, crate::accounts::ServerAuth::Bound(_))) {
        return Err(format!(
            "Refusing to send a GitHub personal access token over plain HTTP ({}). Configure the HTTPS endpoint (https://...) instead.",
            server.remote.web
        ));
    }
    let auth_header = if is_https {
        server.auth_header_value()
    } else {
        None
    };
    if require_auth && auth_header.is_none() {
        return Err(format!(
            "No GitHub access token configured for {}. Run \"GitHub Plus: Manage Accounts\" or \"GitHub Plus: Import Token from gh CLI\".",
            server.remote.host
        ));
    }
    let mut headers = vec![
        ("Accept".into(), accept.into()),
        ("X-GitHub-Api-Version".into(), API_VERSION.into()),
        ("User-Agent".into(), USER_AGENT.into()),
    ];
    if let Some(auth) = auth_header {
        headers.push(("Authorization".into(), auth));
    }
    if body.is_some() {
        headers.push(("Content-Type".into(), "application/json".into()));
    }
    let req = HttpRequest {
        method: method.into(),
        url,
        headers,
        body: body.map(String::into_bytes),
        timeout_ms: Some(25_000),
    };
    let resp = host::fetch(&req).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&resp.body).into_owned();
    if (200..300).contains(&resp.status) {
        Ok((resp.status, resp.headers, text))
    } else {
        Err(format_api_error(resp.status, &text, &server.remote.host))
    }
}

fn format_api_error(status: u16, body: &str, host: &str) -> String {
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            let msg = v.get("message").and_then(Value::as_str).unwrap_or("");
            let errs = v
                .get("errors")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|e| {
                            e.get("message")
                                .and_then(Value::as_str)
                                .or_else(|| e.get("code").and_then(Value::as_str))
                        })
                        .collect::<Vec<_>>()
                        .join("; ")
                })
                .unwrap_or_default();
            if msg.is_empty() {
                None
            } else if errs.is_empty() {
                Some(msg.to_owned())
            } else {
                Some(format!("{msg} ({errs})"))
            }
        })
        .unwrap_or_else(|| body.lines().next().unwrap_or("").trim().to_owned());

    match status {
        401 => format!("GitHub authentication failed on {host} (HTTP 401): {detail}"),
        403 if detail.to_ascii_lowercase().contains("rate limit") => {
            format!("GitHub API rate limit exceeded on {host}. Configure a personal access token in GitHub Plus: Manage Accounts.")
        }
        403 => format!("GitHub permission denied (HTTP 403): {detail}"),
        404 => format!("GitHub resource not found (HTTP 404): {detail}"),
        422 => format!("GitHub rejected the request (HTTP 422): {detail}"),
        _ => format!("GitHub API error (HTTP {status}): {detail}"),
    }
}

fn get_json(server: &ResolvedServer, path: &str, require_auth: bool) -> Result<Value, String> {
    let (_, _, text) = send(
        server,
        "GET",
        path,
        None,
        require_auth,
        "application/vnd.github+json",
    )?;
    serde_json::from_str(&text).map_err(|e| format!("Invalid JSON from GitHub: {e}"))
}

fn send_json(
    server: &ResolvedServer,
    method: &str,
    path: &str,
    payload: &Value,
) -> Result<Value, String> {
    let (_, _, text) = send(
        server,
        method,
        path,
        Some(payload.to_string()),
        true,
        "application/vnd.github+json",
    )?;
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|e| format!("Invalid JSON from GitHub: {e}"))
}

fn send_empty(server: &ResolvedServer, method: &str, path: &str) -> Result<(), String> {
    let _ = send(
        server,
        method,
        path,
        None,
        true,
        "application/vnd.github+json",
    )?;
    Ok(())
}

fn graphql_endpoint(server: &ResolvedServer) -> String {
    if server.remote.host.eq_ignore_ascii_case("github.com")
        && server.remote.web.eq_ignore_ascii_case("https://github.com")
    {
        "https://api.github.com/graphql".into()
    } else {
        format!("{}/api/graphql", server.remote.web.trim_end_matches('/'))
    }
}

fn send_graphql(server: &ResolvedServer, query: &str, variables: Value) -> Result<Value, String> {
    let url = graphql_endpoint(server);
    if !git::is_https_origin(&server.remote.web) || !url.starts_with("https://") {
        return Err(format!(
            "Refusing to send a GitHub personal access token over plain HTTP ({}). Configure the HTTPS endpoint (https://...) instead.",
            server.remote.web
        ));
    }
    let auth_header = server.auth_header_value().ok_or_else(|| {
        format!(
            "GitHub GraphQL API (Discussions) requires an access token for {}. Run \"GitHub Plus: Manage Accounts\".",
            server.remote.host
        )
    })?;
    let payload = json!({ "query": query, "variables": variables });
    let req = HttpRequest {
        method: "POST".into(),
        url,
        headers: vec![
            ("Accept".into(), "application/vnd.github+json".into()),
            ("Content-Type".into(), "application/json".into()),
            ("User-Agent".into(), USER_AGENT.into()),
            ("Authorization".into(), auth_header),
        ],
        body: Some(payload.to_string().into_bytes()),
        timeout_ms: Some(25_000),
    };
    let resp = host::fetch(&req).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&resp.body).into_owned();
    if !(200..300).contains(&resp.status) {
        return Err(format_api_error(resp.status, &text, &server.remote.host));
    }
    let json: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Invalid GraphQL JSON from GitHub: {e}"))?;
    if let Some(errs) = json.get("errors").and_then(Value::as_array)
        && !errs.is_empty()
    {
        let joined = errs
            .iter()
            .filter_map(|e| e.get("message").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!("GitHub GraphQL error: {joined}"));
    }
    Ok(json.get("data").cloned().unwrap_or(Value::Null))
}

// ─── User & Repository Metadata ──────────────────────────────────────────────

pub fn current_user(server: &ResolvedServer) -> Result<UserInfo, String> {
    let v = get_json(server, "/user", true)?;
    Ok(UserInfo {
        login: str_field(&v, "login"),
        name: str_field(&v, "name"),
        html_url: str_field(&v, "html_url"),
    })
}

pub fn repo_info(server: &ResolvedServer) -> Result<RepoInfo, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &p, false)?;
    Ok(RepoInfo {
        full_name: str_field(&v, "full_name"),
        default_branch: str_field(&v, "default_branch"),
        private: v.get("private").and_then(Value::as_bool).unwrap_or(false),
        html_url: str_field(&v, "html_url"),
        open_issues_count: v
            .get("open_issues_count")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    })
}

pub fn list_labels(server: &ResolvedServer) -> Result<Vec<LabelInfo>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &format!("{p}/labels?per_page=100"), false)?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|item| LabelInfo {
            name: str_field(item, "name"),
            color: str_field(item, "color"),
            description: str_field(item, "description"),
        })
        .collect())
}

pub fn list_assignees(server: &ResolvedServer) -> Result<Vec<String>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &format!("{p}/assignees?per_page=100"), false)?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|item| str_field(item, "login"))
        .filter(|s| !s.is_empty())
        .collect())
}

pub fn list_milestones(server: &ResolvedServer) -> Result<Vec<MilestoneInfo>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(
        server,
        &format!("{p}/milestones?state=open&per_page=100"),
        false,
    )?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|item| MilestoneInfo {
            number: item.get("number").and_then(Value::as_u64).unwrap_or(0),
            title: str_field(item, "title"),
            state: str_field(item, "state"),
        })
        .filter(|m| m.number > 0)
        .collect())
}

pub fn list_branches(server: &ResolvedServer) -> Result<Vec<String>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &format!("{p}/branches?per_page=100"), false)?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|item| str_field(item, "name"))
        .filter(|s| !s.is_empty())
        .collect())
}

// ─── Issues ──────────────────────────────────────────────────────────────────

pub fn list_issues(
    server: &ResolvedServer,
    state: &str,
    label: Option<&str>,
    assignee: Option<&str>,
    creator: Option<&str>,
    mentioned: Option<&str>,
) -> Result<Vec<Issue>, String> {
    let p = repo_prefix(server)?;
    let mut path = format!(
        "{p}/issues?state={}&sort=updated&direction=desc&per_page=50",
        git::encode_component(state)
    );
    if let Some(l) = label.filter(|s| !s.is_empty()) {
        path.push_str("&labels=");
        path.push_str(&git::encode_component(l));
    }
    if let Some(a) = assignee.filter(|s| !s.is_empty()) {
        path.push_str("&assignee=");
        path.push_str(&git::encode_component(a));
    }
    if let Some(c) = creator.filter(|s| !s.is_empty()) {
        path.push_str("&creator=");
        path.push_str(&git::encode_component(c));
    }
    if let Some(m) = mentioned.filter(|s| !s.is_empty()) {
        path.push_str("&mentioned=");
        path.push_str(&git::encode_component(m));
    }
    let v = get_json(server, &path, false)?;
    Ok(parse_issues_array(&v))
}

pub fn search_issues(
    server: &ResolvedServer,
    query: &str,
    state: &str,
    label: Option<&str>,
    limit: u32,
) -> Result<Vec<Issue>, String> {
    let full_name = server.remote.full_name();
    if full_name.is_empty() {
        return Err("No GitHub repository resolved.".into());
    }
    let mut q = format!("repo:{full_name} is:issue");
    if state == "open" || state == "closed" {
        q.push_str(&format!(" is:{state}"));
    }
    if let Some(lbl) = label.filter(|s| !s.trim().is_empty()) {
        q.push_str(&format!(" label:\"{}\"", lbl.replace('"', "")));
    }
    if !query.trim().is_empty() {
        q.push(' ');
        q.push_str(query.trim());
    }
    let per_page = limit.clamp(1, 50);
    let path = format!(
        "/search/issues?q={}&sort=updated&order=desc&per_page={per_page}",
        git::encode_component(&q)
    );
    let v = get_json(server, &path, false)?;
    Ok(v.get("items")
        .map(parse_issues_array)
        .unwrap_or_default())
}

pub fn get_issue(server: &ResolvedServer, number: u64) -> Result<Issue, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &format!("{p}/issues/{number}"), false)?;
    parse_issue(&v).ok_or_else(|| format!("Unexpected issue payload for #{number}"))
}

pub fn issue_comments(server: &ResolvedServer, number: u64) -> Result<Vec<IssueComment>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(
        server,
        &format!("{p}/issues/{number}/comments?per_page=100"),
        false,
    )?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(parse_issue_comment)
        .collect())
}

pub fn create_issue(server: &ResolvedServer, req: &CreateIssueRequest<'_>) -> Result<Issue, String> {
    let p = repo_prefix(server)?;
    let mut payload = serde_json::Map::new();
    payload.insert("title".into(), json!(req.title));
    if !req.body.is_empty() {
        payload.insert("body".into(), json!(req.body));
    }
    if !req.labels.is_empty() {
        payload.insert("labels".into(), json!(req.labels));
    }
    if !req.assignees.is_empty() {
        payload.insert("assignees".into(), json!(req.assignees));
    }
    if let Some(m) = req.milestone {
        payload.insert("milestone".into(), json!(m));
    }
    let v = send_json(server, "POST", &format!("{p}/issues"), &Value::Object(payload))?;
    parse_issue(&v).ok_or_else(|| "Unexpected response creating issue".into())
}

pub fn update_issue(server: &ResolvedServer, number: u64, patch: Value) -> Result<Issue, String> {
    let p = repo_prefix(server)?;
    let v = send_json(server, "PATCH", &format!("{p}/issues/{number}"), &patch)?;
    parse_issue(&v).ok_or_else(|| format!("Unexpected response updating issue #{number}"))
}

pub fn create_issue_comment(
    server: &ResolvedServer,
    number: u64,
    body: &str,
) -> Result<IssueComment, String> {
    let p = repo_prefix(server)?;
    let v = send_json(
        server,
        "POST",
        &format!("{p}/issues/{number}/comments"),
        &json!({ "body": body }),
    )?;
    Ok(parse_issue_comment(&v))
}

pub fn update_issue_comment(
    server: &ResolvedServer,
    comment_id: u64,
    body: &str,
) -> Result<IssueComment, String> {
    let p = repo_prefix(server)?;
    let v = send_json(
        server,
        "PATCH",
        &format!("{p}/issues/comments/{comment_id}"),
        &json!({ "body": body }),
    )?;
    Ok(parse_issue_comment(&v))
}

pub fn delete_issue_comment(server: &ResolvedServer, comment_id: u64) -> Result<(), String> {
    let p = repo_prefix(server)?;
    send_empty(server, "DELETE", &format!("{p}/issues/comments/{comment_id}"))
}

pub fn add_issue_reaction(
    server: &ResolvedServer,
    number: u64,
    content: &str,
) -> Result<(), String> {
    let p = repo_prefix(server)?;
    let _ = send_json(
        server,
        "POST",
        &format!("{p}/issues/{number}/reactions"),
        &json!({ "content": content }),
    )?;
    Ok(())
}

pub fn add_comment_reaction(
    server: &ResolvedServer,
    comment_id: u64,
    content: &str,
) -> Result<(), String> {
    let p = repo_prefix(server)?;
    let _ = send_json(
        server,
        "POST",
        &format!("{p}/issues/comments/{comment_id}/reactions"),
        &json!({ "content": content }),
    )?;
    Ok(())
}

// ─── Notifications ───────────────────────────────────────────────────────────

pub fn list_notifications(
    server: &ResolvedServer,
    all: bool,
    participating: bool,
    repo_only: bool,
) -> Result<Vec<NotificationThread>, String> {
    let prefix = if repo_only && !server.remote.owner.is_empty() && !server.remote.repo.is_empty() {
        format!("{}/notifications", repo_prefix(server)?)
    } else {
        "/notifications".into()
    };
    let path = format!("{prefix}?all={all}&participating={participating}&per_page=50");
    let v = get_json(server, &path, true)?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|item| parse_notification(item, &server.remote.web))
        .filter(|n| !n.id.is_empty())
        .collect())
}

pub fn mark_notification_read(server: &ResolvedServer, thread_id: &str) -> Result<(), String> {
    send_empty(
        server,
        "PATCH",
        &format!("/notifications/threads/{}", git::encode_component(thread_id)),
    )
}

pub fn mark_notification_done(server: &ResolvedServer, thread_id: &str) -> Result<(), String> {
    send_empty(
        server,
        "DELETE",
        &format!("/notifications/threads/{}", git::encode_component(thread_id)),
    )
}

pub fn unsubscribe_notification(server: &ResolvedServer, thread_id: &str) -> Result<(), String> {
    let _ = send_json(
        server,
        "PUT",
        &format!(
            "/notifications/threads/{}/subscription",
            git::encode_component(thread_id)
        ),
        &json!({ "ignored": true }),
    )?;
    Ok(())
}

pub fn mark_all_notifications_read(server: &ResolvedServer, repo_only: bool) -> Result<(), String> {
    let path = if repo_only && !server.remote.owner.is_empty() && !server.remote.repo.is_empty() {
        format!("{}/notifications", repo_prefix(server)?)
    } else {
        "/notifications".into()
    };
    let _ = send_json(server, "PUT", &path, &json!({ "read": true }))?;
    Ok(())
}

// ─── Releases ────────────────────────────────────────────────────────────────

pub fn list_releases(server: &ResolvedServer) -> Result<Vec<Release>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &format!("{p}/releases?per_page=30"), false)?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(parse_release)
        .filter(|r| r.id > 0)
        .collect())
}

pub fn get_release(server: &ResolvedServer, release_id: u64) -> Result<Release, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &format!("{p}/releases/{release_id}"), false)?;
    Ok(parse_release(&v))
}

pub fn generate_release_notes(
    server: &ResolvedServer,
    tag_name: &str,
    target_commitish: Option<&str>,
) -> Result<(String, String), String> {
    let p = repo_prefix(server)?;
    let mut payload = serde_json::Map::new();
    payload.insert("tag_name".into(), json!(tag_name));
    if let Some(target) = target_commitish.filter(|s| !s.trim().is_empty()) {
        payload.insert("target_commitish".into(), json!(target));
    }
    let v = send_json(
        server,
        "POST",
        &format!("{p}/releases/generate-notes"),
        &Value::Object(payload),
    )?;
    Ok((str_field(&v, "name"), str_field(&v, "body")))
}

pub fn create_release(
    server: &ResolvedServer,
    req: &CreateReleaseRequest<'_>,
) -> Result<Release, String> {
    let p = repo_prefix(server)?;
    let mut payload = serde_json::Map::new();
    payload.insert("tag_name".into(), json!(req.tag_name));
    if let Some(target) = req.target_commitish.filter(|s| !s.trim().is_empty()) {
        payload.insert("target_commitish".into(), json!(target));
    }
    if !req.name.trim().is_empty() {
        payload.insert("name".into(), json!(req.name));
    }
    if !req.body.trim().is_empty() {
        payload.insert("body".into(), json!(req.body));
    }
    payload.insert("draft".into(), json!(req.draft));
    payload.insert("prerelease".into(), json!(req.prerelease));
    payload.insert(
        "generate_release_notes".into(),
        json!(req.generate_release_notes),
    );
    let v = send_json(server, "POST", &format!("{p}/releases"), &Value::Object(payload))?;
    Ok(parse_release(&v))
}

pub fn update_release(
    server: &ResolvedServer,
    release_id: u64,
    patch: Value,
) -> Result<Release, String> {
    let p = repo_prefix(server)?;
    let v = send_json(server, "PATCH", &format!("{p}/releases/{release_id}"), &patch)?;
    Ok(parse_release(&v))
}

pub fn delete_release(server: &ResolvedServer, release_id: u64) -> Result<(), String> {
    let p = repo_prefix(server)?;
    send_empty(server, "DELETE", &format!("{p}/releases/{release_id}"))
}

// ─── Workflows & Actions Ops ─────────────────────────────────────────────────

pub fn list_workflows(server: &ResolvedServer) -> Result<Vec<Workflow>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &format!("{p}/actions/workflows?per_page=100"), false)?;
    Ok(v.get("workflows")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|w| Workflow {
            id: w.get("id").and_then(Value::as_u64).unwrap_or(0),
            name: str_field(w, "name"),
            path: str_field(w, "path"),
            state: str_field(w, "state"),
            html_url: str_field(w, "html_url"),
        })
        .filter(|w| w.id > 0)
        .collect())
}

pub fn list_workflow_runs(
    server: &ResolvedServer,
    workflow_id: Option<u64>,
    branch: Option<&str>,
    per_page: u32,
) -> Result<Vec<WorkflowRun>, String> {
    let p = repo_prefix(server)?;
    let mut path = match workflow_id {
        Some(id) => format!("{p}/actions/workflows/{id}/runs?per_page={per_page}"),
        None => format!("{p}/actions/runs?per_page={per_page}"),
    };
    if let Some(br) = branch.filter(|s| !s.is_empty()) {
        path.push_str("&branch=");
        path.push_str(&git::encode_component(br));
    }
    let v = get_json(server, &path, false)?;
    Ok(v.get("workflow_runs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(parse_workflow_run)
        .filter(|r| r.id > 0)
        .collect())
}

pub fn list_run_jobs(server: &ResolvedServer, run_id: u64) -> Result<Vec<WorkflowJob>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(
        server,
        &format!("{p}/actions/runs/{run_id}/jobs?per_page=100"),
        false,
    )?;
    Ok(v.get("jobs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|j| {
            let failed_steps = j
                .get("steps")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|s| s.get("conclusion").and_then(Value::as_str) == Some("failure"))
                .map(|s| str_field(s, "name"))
                .filter(|s| !s.is_empty())
                .collect();
            WorkflowJob {
                id: j.get("id").and_then(Value::as_u64).unwrap_or(0),
                name: str_field(j, "name"),
                status: str_field(j, "status"),
                conclusion: str_field(j, "conclusion"),
                html_url: str_field(j, "html_url"),
                failed_steps,
            }
        })
        .filter(|j| j.id > 0)
        .collect())
}

pub fn dispatch_workflow(
    server: &ResolvedServer,
    workflow_id_or_file: &str,
    git_ref: &str,
    inputs: &serde_json::Map<String, Value>,
) -> Result<(), String> {
    let p = repo_prefix(server)?;
    let mut payload = serde_json::Map::new();
    payload.insert("ref".into(), json!(git_ref));
    if !inputs.is_empty() {
        payload.insert("inputs".into(), Value::Object(inputs.clone()));
    }
    let _ = send_json(
        server,
        "POST",
        &format!(
            "{p}/actions/workflows/{}/dispatches",
            git::encode_component(workflow_id_or_file)
        ),
        &Value::Object(payload),
    )?;
    Ok(())
}

pub fn cancel_workflow_run(server: &ResolvedServer, run_id: u64) -> Result<(), String> {
    let p = repo_prefix(server)?;
    send_empty(server, "POST", &format!("{p}/actions/runs/{run_id}/cancel"))
}

pub fn rerun_failed_jobs(server: &ResolvedServer, run_id: u64) -> Result<(), String> {
    let p = repo_prefix(server)?;
    send_empty(
        server,
        "POST",
        &format!("{p}/actions/runs/{run_id}/rerun-failed-jobs"),
    )
}

pub fn set_workflow_enabled(
    server: &ResolvedServer,
    workflow_id: u64,
    enabled: bool,
) -> Result<(), String> {
    let p = repo_prefix(server)?;
    let action = if enabled { "enable" } else { "disable" };
    send_empty(
        server,
        "PUT",
        &format!("{p}/actions/workflows/{workflow_id}/{action}"),
    )
}

pub fn job_logs(server: &ResolvedServer, job_id: u64) -> Result<String, String> {
    let p = repo_prefix(server)?;
    let (_, _, text) = send(
        server,
        "GET",
        &format!("{p}/actions/jobs/{job_id}/logs"),
        None,
        true,
        "application/vnd.github+json",
    )?;
    Ok(text)
}

pub fn list_environments(server: &ResolvedServer) -> Result<Vec<EnvironmentInfo>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &format!("{p}/environments?per_page=100"), true)?;
    Ok(v.get("environments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|e| EnvironmentInfo {
            id: e.get("id").and_then(Value::as_u64).unwrap_or(0),
            name: str_field(e, "name"),
            html_url: str_field(e, "html_url"),
        })
        .filter(|e| !e.name.is_empty())
        .collect())
}

pub fn list_caches(server: &ResolvedServer) -> Result<Vec<ActionsCache>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(
        server,
        &format!("{p}/actions/caches?per_page=50&sort=last_accessed_at&direction=desc"),
        true,
    )?;
    Ok(v.get("actions_caches")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| ActionsCache {
            id: c.get("id").and_then(Value::as_u64).unwrap_or(0),
            key: str_field(c, "key"),
            ref_name: str_field(c, "ref"),
            size_in_bytes: c
                .get("size_in_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            last_accessed_at: str_field(c, "last_accessed_at"),
        })
        .filter(|c| c.id > 0)
        .collect())
}

pub fn delete_cache(server: &ResolvedServer, cache_id: u64) -> Result<(), String> {
    let p = repo_prefix(server)?;
    send_empty(server, "DELETE", &format!("{p}/actions/caches/{cache_id}"))
}

pub fn list_variables(server: &ResolvedServer) -> Result<Vec<ActionsVariable>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &format!("{p}/actions/variables?per_page=100"), true)?;
    Ok(v.get("variables")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|x| ActionsVariable {
            name: str_field(x, "name"),
            value: str_field(x, "value"),
            updated_at: str_field(x, "updated_at"),
        })
        .filter(|x| !x.name.is_empty())
        .collect())
}

pub fn upsert_variable(
    server: &ResolvedServer,
    name: &str,
    value: &str,
    exists: bool,
) -> Result<(), String> {
    let p = repo_prefix(server)?;
    if exists {
        let _ = send_json(
            server,
            "PATCH",
            &format!("{p}/actions/variables/{}", git::encode_component(name)),
            &json!({ "name": name, "value": value }),
        )?;
    } else {
        let _ = send_json(
            server,
            "POST",
            &format!("{p}/actions/variables"),
            &json!({ "name": name, "value": value }),
        )?;
    }
    Ok(())
}

pub fn delete_variable(server: &ResolvedServer, name: &str) -> Result<(), String> {
    let p = repo_prefix(server)?;
    send_empty(
        server,
        "DELETE",
        &format!("{p}/actions/variables/{}", git::encode_component(name)),
    )
}

pub fn list_secret_names(server: &ResolvedServer) -> Result<Vec<ActionsSecretMeta>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &format!("{p}/actions/secrets?per_page=100"), true)?;
    Ok(v.get("secrets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|x| ActionsSecretMeta {
            name: str_field(x, "name"),
            updated_at: str_field(x, "updated_at"),
        })
        .filter(|x| !x.name.is_empty())
        .collect())
}

// ─── Pull Request Review Context & Pending Draft Comments (MCP) ──────────────

pub fn find_pr_for_branch(
    server: &ResolvedServer,
    branch: &str,
) -> Result<Option<PullRequestBrief>, String> {
    let p = repo_prefix(server)?;
    let head = format!("{}:{branch}", server.remote.owner);
    let v = get_json(
        server,
        &format!(
            "{p}/pulls?state=open&head={}&per_page=5",
            git::encode_component(&head)
        ),
        false,
    )?;
    Ok(v.as_array()
        .and_then(|arr| arr.first())
        .map(parse_pr_brief))
}

pub fn get_pr(server: &ResolvedServer, number: u64) -> Result<PullRequestBrief, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &format!("{p}/pulls/{number}"), false)?;
    Ok(parse_pr_brief(&v))
}

pub fn list_pr_files(server: &ResolvedServer, number: u64) -> Result<Vec<PullRequestFile>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(
        server,
        &format!("{p}/pulls/{number}/files?per_page=100"),
        false,
    )?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|f| PullRequestFile {
            filename: str_field(f, "filename"),
            status: str_field(f, "status"),
            additions: f.get("additions").and_then(Value::as_u64).unwrap_or(0),
            deletions: f.get("deletions").and_then(Value::as_u64).unwrap_or(0),
            patch: str_field(f, "patch"),
        })
        .collect())
}

pub fn list_pr_review_comments(
    server: &ResolvedServer,
    number: u64,
) -> Result<Vec<PullRequestReviewComment>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(
        server,
        &format!("{p}/pulls/{number}/comments?per_page=100"),
        false,
    )?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|c| PullRequestReviewComment {
            id: c.get("id").and_then(Value::as_u64).unwrap_or(0),
            path: str_field(c, "path"),
            line: c
                .get("line")
                .and_then(Value::as_u64)
                .or_else(|| c.get("original_line").and_then(Value::as_u64)),
            side: c
                .get("side")
                .and_then(Value::as_str)
                .unwrap_or("RIGHT")
                .to_owned(),
            author: nested_str(c, "user", "login"),
            body: str_field(c, "body"),
            html_url: str_field(c, "html_url"),
        })
        .collect())
}

pub fn list_check_runs(
    server: &ResolvedServer,
    commit_sha: &str,
) -> Result<Vec<CheckRunSummary>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(
        server,
        &format!(
            "{p}/commits/{}/check-runs?per_page=50",
            git::encode_component(commit_sha)
        ),
        false,
    )?;
    Ok(v.get("check_runs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| CheckRunSummary {
            name: str_field(c, "name"),
            status: str_field(c, "status"),
            conclusion: str_field(c, "conclusion"),
            html_url: str_field(c, "html_url"),
        })
        .collect())
}

/// Creates a **PENDING** (unpublished draft) PR review with an optional inline comment.
/// Omitting `event` causes GitHub to save the review as a draft that only the author can see
/// until they explicitly submit it on GitHub or in OpenIDEA's built-in Pull Requests view.
pub fn create_pending_pr_review(
    server: &ResolvedServer,
    number: u64,
    commit_sha: &str,
    body: &str,
    path: Option<&str>,
    line: Option<u32>,
    side: Option<&str>,
) -> Result<Value, String> {
    let p = repo_prefix(server)?;
    let mut payload = serde_json::Map::new();
    payload.insert("commit_id".into(), json!(commit_sha));
    if let (Some(file_path), Some(line_no)) = (path, line) {
        payload.insert(
            "comments".into(),
            json!([{
                "path": file_path,
                "line": line_no,
                "side": side.unwrap_or("RIGHT"),
                "body": body,
            }]),
        );
    } else {
        payload.insert("body".into(), json!(body));
    }
    send_json(
        server,
        "POST",
        &format!("{p}/pulls/{number}/reviews"),
        &Value::Object(payload),
    )
}

/// Lists pull requests associated with a specific commit SHA (`GET /repos/{o}/{r}/commits/{sha}/pulls`).
pub fn commit_pull_requests(
    server: &ResolvedServer,
    sha: &str,
) -> Result<Vec<PullRequestBrief>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(
        server,
        &format!("{p}/commits/{}/pulls?per_page=10", git::encode_component(sha)),
        false,
    )?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(parse_pr_brief)
        .filter(|pr| pr.number > 0)
        .collect())
}

// ─── Security Alerts & Branch Protection ─────────────────────────────────────

pub fn list_dependabot_alerts(server: &ResolvedServer) -> Result<Vec<DependabotAlert>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(
        server,
        &format!("{p}/dependabot/alerts?state=open&per_page=30"),
        true,
    )?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(parse_dependabot_alert)
        .filter(|a| a.number > 0)
        .collect())
}

pub fn list_code_scanning_alerts(server: &ResolvedServer) -> Result<Vec<CodeScanningAlert>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(
        server,
        &format!("{p}/code-scanning/alerts?state=open&per_page=30"),
        true,
    )?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(parse_code_scanning_alert)
        .filter(|a| a.number > 0)
        .collect())
}

pub fn list_secret_scanning_alerts(
    server: &ResolvedServer,
) -> Result<Vec<SecretScanningAlert>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(
        server,
        &format!("{p}/secret-scanning/alerts?state=open&per_page=30"),
        true,
    )?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|item| SecretScanningAlert {
            number: item.get("number").and_then(Value::as_u64).unwrap_or(0),
            state: str_field(item, "state"),
            secret_type_display_name: {
                let d = str_field(item, "secret_type_display_name");
                if d.is_empty() {
                    str_field(item, "secret_type")
                } else {
                    d
                }
            },
            html_url: str_field(item, "html_url"),
            created_at: str_field(item, "created_at"),
        })
        .filter(|a| a.number > 0)
        .collect())
}

pub fn list_protected_branches(
    server: &ResolvedServer,
) -> Result<Vec<ProtectedBranchInfo>, String> {
    let p = repo_prefix(server)?;
    let v = get_json(server, &format!("{p}/branches?protected=true&per_page=50"), false)?;
    let names: Vec<String> = v
        .as_array()
        .into_iter()
        .flatten()
        .map(|b| str_field(b, "name"))
        .filter(|n| !n.is_empty())
        .collect();
    let mut out = Vec::with_capacity(names.len());
    // Cap detailed protection fetches to avoid hitting plugin call timeouts on repos with many protected branches.
    for (idx, name) in names.into_iter().enumerate() {
        let prot = if idx < 10 {
            get_json(
                server,
                &format!("{p}/branches/{}/protection", git::encode_component(&name)),
                true,
            )
            .ok()
        } else {
            None
        };
        out.push(parse_protected_branch(&name, prot.as_ref()));
    }
    Ok(out)
}

// ─── GitHub Discussions (GraphQL) ────────────────────────────────────────────

const LIST_DISCUSSIONS_QUERY: &str = r#"
query($owner: String!, $repo: String!, $first: Int!) {
  repository(owner: $owner, name: $repo) {
    discussions(first: $first, orderBy: {field: UPDATED_AT, direction: DESC}) {
      nodes {
        number
        title
        body
        url
        createdAt
        updatedAt
        upvoteCount
        isAnswered
        author { login }
        category { name }
        comments { totalCount }
      }
    }
  }
}
"#;

const GET_DISCUSSION_QUERY: &str = r#"
query($owner: String!, $repo: String!, $number: Int!) {
  repository(owner: $owner, name: $repo) {
    discussion(number: $number) {
      number
      title
      body
      url
      createdAt
      updatedAt
      upvoteCount
      isAnswered
      author { login }
      category { name }
      comments(first: 30) {
        totalCount
        nodes {
          body
          isAnswer
          createdAt
          author { login }
        }
      }
    }
  }
}
"#;

pub fn list_discussions(server: &ResolvedServer, limit: u32) -> Result<Vec<Discussion>, String> {
    if server.remote.owner.is_empty() || server.remote.repo.is_empty() {
        return Err("No GitHub repository resolved.".into());
    }
    let data = send_graphql(
        server,
        LIST_DISCUSSIONS_QUERY,
        json!({
            "owner": server.remote.owner,
            "repo": server.remote.repo,
            "first": limit.clamp(1, 50),
        }),
    )?;
    let nodes = data
        .get("repository")
        .and_then(|r| r.get("discussions"))
        .and_then(|d| d.get("nodes"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(nodes
        .iter()
        .map(parse_discussion)
        .filter(|d| d.number > 0)
        .collect())
}

pub fn get_discussion(server: &ResolvedServer, number: u64) -> Result<Discussion, String> {
    if server.remote.owner.is_empty() || server.remote.repo.is_empty() {
        return Err("No GitHub repository resolved.".into());
    }
    let data = send_graphql(
        server,
        GET_DISCUSSION_QUERY,
        json!({
            "owner": server.remote.owner,
            "repo": server.remote.repo,
            "number": number,
        }),
    )?;
    let node = data
        .get("repository")
        .and_then(|r| r.get("discussion"))
        .filter(|v| !v.is_null())
        .ok_or_else(|| format!("Discussion #{number} not found."))?;
    Ok(parse_discussion(node))
}

// ─── JSON Parsing Helpers ────────────────────────────────────────────────────

fn str_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn nested_str(v: &Value, obj: &str, key: &str) -> String {
    v.get(obj)
        .and_then(|o| o.get(key))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn parse_issues_array(v: &Value) -> Vec<Issue> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter(|item| item.get("pull_request").is_none())
        .filter_map(parse_issue)
        .collect()
}

fn parse_issue(v: &Value) -> Option<Issue> {
    let number = v.get("number").and_then(Value::as_u64)?;
    if number == 0 {
        return None;
    }
    let labels = v
        .get("labels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|l| l.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let assignees = v
        .get("assignees")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|a| a.get("login").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let milestone = v
        .get("milestone")
        .and_then(|m| m.get("title"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some(Issue {
        number,
        title: str_field(v, "title"),
        body: str_field(v, "body"),
        state: str_field(v, "state"),
        state_reason: v
            .get("state_reason")
            .and_then(Value::as_str)
            .map(str::to_owned),
        author: nested_str(v, "user", "login"),
        labels,
        assignees,
        milestone,
        comments_count: v.get("comments").and_then(Value::as_u64).unwrap_or(0),
        html_url: str_field(v, "html_url"),
        created_at: str_field(v, "created_at"),
        updated_at: str_field(v, "updated_at"),
    })
}

fn parse_issue_comment(v: &Value) -> IssueComment {
    let reactions_summary = v
        .get("reactions")
        .map(format_reactions)
        .unwrap_or_default();
    IssueComment {
        id: v.get("id").and_then(Value::as_u64).unwrap_or(0),
        author: nested_str(v, "user", "login"),
        body: str_field(v, "body"),
        created_at: str_field(v, "created_at"),
        updated_at: str_field(v, "updated_at"),
        html_url: str_field(v, "html_url"),
        reactions_summary,
    }
}

fn format_reactions(r: &Value) -> String {
    const MAP: &[(&str, &str)] = &[
        ("+1", "👍"),
        ("-1", "👎"),
        ("laugh", "😄"),
        ("hooray", "🎉"),
        ("confused", "😕"),
        ("heart", "❤️"),
        ("rocket", "🚀"),
        ("eyes", "👀"),
    ];
    let mut parts = Vec::new();
    for (k, emoji) in MAP {
        if let Some(count) = r.get(*k).and_then(Value::as_u64)
            && count > 0
        {
            parts.push(format!("{emoji} {count}"));
        }
    }
    parts.join("  ")
}

fn parse_notification(v: &Value, web_base: &str) -> NotificationThread {
    let repo_full_name = nested_str(v, "repository", "full_name");
    let subject_type = nested_str(v, "subject", "type");
    let subject_title = nested_str(v, "subject", "title");
    let subject_url = nested_str(v, "subject", "url");
    let subject_number = subject_url
        .rsplit('/')
        .next()
        .and_then(|seg| seg.parse::<u64>().ok());
    let html_url = notification_web_url(
        web_base,
        &repo_full_name,
        &subject_type,
        subject_number,
        &nested_str(v, "repository", "html_url"),
    );
    NotificationThread {
        id: str_field(v, "id"),
        unread: v.get("unread").and_then(Value::as_bool).unwrap_or(false),
        reason: str_field(v, "reason"),
        updated_at: str_field(v, "updated_at"),
        repo_full_name,
        subject_type,
        subject_title,
        subject_url,
        subject_number,
        html_url,
    }
}

pub fn notification_web_url(
    web_base: &str,
    repo_full_name: &str,
    subject_type: &str,
    number: Option<u64>,
    repo_html_url: &str,
) -> String {
    let base = if !repo_html_url.is_empty() {
        repo_html_url.trim_end_matches('/').to_owned()
    } else if !repo_full_name.is_empty() {
        format!("{}/{}", web_base.trim_end_matches('/'), repo_full_name)
    } else {
        format!("{}/notifications", web_base.trim_end_matches('/'))
    };
    match (subject_type, number) {
        ("Issue", Some(n)) => format!("{base}/issues/{n}"),
        ("PullRequest", Some(n)) => format!("{base}/pull/{n}"),
        ("Discussion", Some(n)) => format!("{base}/discussions/{n}"),
        ("Release", _) => format!("{base}/releases"),
        ("CheckSuite", _) => format!("{base}/actions"),
        _ => base,
    }
}

fn parse_release(v: &Value) -> Release {
    let assets = v
        .get("assets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|a| ReleaseAsset {
            id: a.get("id").and_then(Value::as_u64).unwrap_or(0),
            name: str_field(a, "name"),
            size: a.get("size").and_then(Value::as_u64).unwrap_or(0),
            download_count: a.get("download_count").and_then(Value::as_u64).unwrap_or(0),
            browser_download_url: str_field(a, "browser_download_url"),
        })
        .collect();
    let tag_name = str_field(v, "tag_name");
    let raw_name = str_field(v, "name");
    Release {
        id: v.get("id").and_then(Value::as_u64).unwrap_or(0),
        name: if raw_name.is_empty() {
            tag_name.clone()
        } else {
            raw_name
        },
        tag_name,
        body: str_field(v, "body"),
        draft: v.get("draft").and_then(Value::as_bool).unwrap_or(false),
        prerelease: v.get("prerelease").and_then(Value::as_bool).unwrap_or(false),
        target_commitish: str_field(v, "target_commitish"),
        author: nested_str(v, "author", "login"),
        created_at: str_field(v, "created_at"),
        published_at: str_field(v, "published_at"),
        html_url: str_field(v, "html_url"),
        assets,
    }
}

fn parse_workflow_run(v: &Value) -> WorkflowRun {
    let name = str_field(v, "name");
    let display_title = str_field(v, "display_title");
    WorkflowRun {
        id: v.get("id").and_then(Value::as_u64).unwrap_or(0),
        display_title: if display_title.is_empty() {
            name.clone()
        } else {
            display_title
        },
        name,
        run_number: v.get("run_number").and_then(Value::as_u64).unwrap_or(0),
        event: str_field(v, "event"),
        status: str_field(v, "status"),
        conclusion: str_field(v, "conclusion"),
        head_branch: str_field(v, "head_branch"),
        head_sha: str_field(v, "head_sha"),
        actor: nested_str(v, "actor", "login"),
        created_at: str_field(v, "created_at"),
        html_url: str_field(v, "html_url"),
    }
}

fn parse_pr_brief(v: &Value) -> PullRequestBrief {
    PullRequestBrief {
        number: v.get("number").and_then(Value::as_u64).unwrap_or(0),
        title: str_field(v, "title"),
        body: str_field(v, "body"),
        state: str_field(v, "state"),
        draft: v.get("draft").and_then(Value::as_bool).unwrap_or(false),
        author: nested_str(v, "user", "login"),
        head_ref: nested_str(v, "head", "ref"),
        head_sha: nested_str(v, "head", "sha"),
        base_ref: nested_str(v, "base", "ref"),
        mergeable_state: str_field(v, "mergeable_state"),
        html_url: str_field(v, "html_url"),
    }
}

fn parse_dependabot_alert(v: &Value) -> DependabotAlert {
    let dep = v.get("dependency");
    let pkg = dep.and_then(|d| d.get("package"));
    let adv = v.get("security_advisory");
    DependabotAlert {
        number: v.get("number").and_then(Value::as_u64).unwrap_or(0),
        state: str_field(v, "state"),
        severity: adv
            .map(|a| str_field(a, "severity"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".into()),
        package_name: pkg.map(|p| str_field(p, "name")).unwrap_or_default(),
        ecosystem: pkg.map(|p| str_field(p, "ecosystem")).unwrap_or_default(),
        summary: adv.map(|a| str_field(a, "summary")).unwrap_or_default(),
        manifest_path: dep.map(|d| str_field(d, "manifest_path")).unwrap_or_default(),
        html_url: str_field(v, "html_url"),
        created_at: str_field(v, "created_at"),
    }
}

fn parse_code_scanning_alert(v: &Value) -> CodeScanningAlert {
    let rule = v.get("rule");
    let loc = v
        .get("most_recent_instance")
        .and_then(|m| m.get("location"));
    CodeScanningAlert {
        number: v.get("number").and_then(Value::as_u64).unwrap_or(0),
        state: str_field(v, "state"),
        severity: rule
            .map(|r| {
                let s = str_field(r, "security_severity_level");
                if s.is_empty() { str_field(r, "severity") } else { s }
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "warning".into()),
        rule_id: rule.map(|r| str_field(r, "id")).unwrap_or_default(),
        rule_description: rule.map(|r| str_field(r, "description")).unwrap_or_default(),
        path: loc.map(|l| str_field(l, "path")).unwrap_or_default(),
        start_line: loc
            .and_then(|l| l.get("start_line"))
            .and_then(Value::as_u64)
            .unwrap_or(1) as u32,
        html_url: str_field(v, "html_url"),
    }
}

fn parse_protected_branch(name: &str, prot: Option<&Value>) -> ProtectedBranchInfo {
    let Some(p) = prot else {
        return ProtectedBranchInfo {
            name: name.to_owned(),
            required_reviews: None,
            code_owner_reviews: false,
            required_checks: Vec::new(),
            allow_force_pushes: false,
            allow_deletions: false,
        };
    };
    let reviews = p.get("required_pull_request_reviews");
    let checks = p
        .get("required_status_checks")
        .and_then(|c| c.get("contexts"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_owned))
        .collect();
    ProtectedBranchInfo {
        name: name.to_owned(),
        required_reviews: reviews
            .and_then(|r| r.get("required_approving_review_count"))
            .and_then(Value::as_u64),
        code_owner_reviews: reviews
            .and_then(|r| r.get("require_code_owner_reviews"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        required_checks: checks,
        allow_force_pushes: p
            .get("allow_force_pushes")
            .and_then(|f| f.get("enabled"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        allow_deletions: p
            .get("allow_deletions")
            .and_then(|f| f.get("enabled"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

fn parse_discussion(v: &Value) -> Discussion {
    let comments_obj = v.get("comments");
    let comments_count = comments_obj
        .and_then(|c| c.get("totalCount"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let comments = comments_obj
        .and_then(|c| c.get("nodes"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|n| DiscussionComment {
            author: nested_str(n, "author", "login"),
            body: str_field(n, "body"),
            is_answer: n.get("isAnswer").and_then(Value::as_bool).unwrap_or(false),
            created_at: str_field(n, "createdAt"),
        })
        .collect();
    Discussion {
        number: v.get("number").and_then(Value::as_u64).unwrap_or(0),
        title: str_field(v, "title"),
        body: str_field(v, "body"),
        category: nested_str(v, "category", "name"),
        author: nested_str(v, "author", "login"),
        answered: v.get("isAnswered").and_then(Value::as_bool).unwrap_or(false),
        upvotes: v.get("upvoteCount").and_then(Value::as_u64).unwrap_or(0),
        comments_count,
        created_at: str_field(v, "createdAt"),
        updated_at: str_field(v, "updatedAt"),
        url: str_field(v, "url"),
        comments,
    }
}

/// Formats byte counts cleanly for release assets and Actions caches.
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GiB", b / GB)
    } else if b >= MB {
        format!("{:.1} MiB", b / MB)
    } else if b >= KB {
        format!("{:.1} KiB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_pull_requests_from_issues_endpoint() {
        let payload = json!([
            {
                "number": 10,
                "title": "Real bug",
                "state": "open",
                "user": { "login": "alice" },
                "labels": [{ "name": "bug" }],
                "assignees": [{ "login": "bob" }],
                "comments": 2,
                "html_url": "https://github.com/acme/demo/issues/10"
            },
            {
                "number": 11,
                "title": "A PR masquerading as an issue",
                "state": "open",
                "pull_request": { "url": "https://api.github.com/repos/acme/demo/pulls/11" }
            }
        ]);
        let issues = parse_issues_array(&payload);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].number, 10);
        assert_eq!(issues[0].labels, vec!["bug"]);
        assert_eq!(issues[0].assignees, vec!["bob"]);
    }

    #[test]
    fn builds_notification_web_urls() {
        assert_eq!(
            notification_web_url(
                "https://github.com",
                "acme/demo",
                "Issue",
                Some(42),
                "https://github.com/acme/demo"
            ),
            "https://github.com/acme/demo/issues/42"
        );
        assert_eq!(
            notification_web_url(
                "https://github.com",
                "acme/demo",
                "PullRequest",
                Some(7),
                "https://github.com/acme/demo"
            ),
            "https://github.com/acme/demo/pull/7"
        );
    }

    #[test]
    fn formats_byte_sizes() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KiB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MiB");
    }

    #[test]
    fn refuses_pat_over_plain_http_and_scopes_graphql_origin() {
        let host = openidea_plugin::mock::MockHost::install().with_capabilities(&[
            "secrets",
            "storage",
            "net:ghe.local",
        ]);
        host.set_secret("accounts/ghe-local", "ghp_secret");
        host.on_fetch(|req| panic!("must not issue HTTP request to {}", req.url));

        let http_remote = git::parse_remote("http://ghe.local/org/repo.git").unwrap();
        let http_server = ResolvedServer {
            remote: http_remote,
            auth: crate::accounts::ServerAuth::Bound(crate::accounts::TokenBinding {
                origin: "http://ghe.local".into(),
                secret_name: "accounts/ghe-local".into(),
                placeholder: "{{secret:accounts/ghe-local}}".into(),
            }),
            label: "http-ghe".into(),
        };

        let rest_err = current_user(&http_server).unwrap_err();
        assert!(rest_err.contains("HTTPS"));
        let gql_err = list_discussions(&http_server, 5).unwrap_err();
        assert!(gql_err.contains("HTTPS"));
        assert_eq!(host.requests().len(), 0);

        let alt_port_github = ResolvedServer {
            remote: git::parse_remote("https://github.com:8443/org/repo.git").unwrap(),
            auth: crate::accounts::ServerAuth::Missing,
            label: "alt".into(),
        };
        assert_eq!(
            graphql_endpoint(&alt_port_github),
            "https://github.com:8443/api/graphql"
        );
    }
}
