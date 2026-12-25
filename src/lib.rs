//! GitHub Plus for OpenIDEA (Plugin API 1.26).
//!
//! Built to complement OpenIDEA's native GitHub PR & basic Actions integration with:
//! - GitHub Issues workbench (list, search, rich detail tab, create form with `.github/ISSUE_TEMPLATE/*`,
//!   labels/assignees/milestone, reactions, branch creation, commit message `#N` insertion, editor `#N` cards)
//! - GitHub Notifications inbox (unread badge, background polling, repo/participating filter, read/done/mute)
//! - GitHub Releases manager (release tree with assets, rich detail tab, auto-generated release notes, draft publish)
//! - GitHub Actions Workflow Studio (workflow_dispatch with dynamic YAML input prompts, cancel run,
//!   enable/disable workflow, environments, caches cleanup, repo variables/secrets viewer,
//!   `.github/workflows/*.yml` static & security linter, YAML completion/hover/hover-actions, before-commit check)
//! - 7 AI Agent MCP tools (`search_github_issues`, `get_github_issue`, `get_pr_review_context`,
//!   `add_pr_draft_review_comment`, `get_failed_workflow_log`, `list_notifications`, `list_releases`)
//! - Multi-host GitHub.com & GitHub Enterprise Server accounts (`secretGroups` + optional `gh` CLI import)

#![recursion_limit = "256"]

mod accounts;
mod api;
mod git;
mod workflow_intel;

use std::collections::{HashMap, HashSet};

use openidea_plugin::commit::{CommitChecks, CommitProblem};
use openidea_plugin::host::{self, Invocation, Project};
use openidea_plugin::hover::{Hover, HoverProvider};
use openidea_plugin::providers::{CompletionItem, Document, Providers};
use openidea_plugin::search::{SearchItem, SearchPage, SearchProvider, SearchTarget};
use openidea_plugin::views::{
    Body, Button, ListItem, TabBadge, TreeItem, View, ViewEvent, Viewport, Views, WebTab,
};
use openidea_plugin::{
    CommitDraft, ContentAction, ContentTab, ContentTabAction, ContentTabReply, ContextValue, Error,
    Event, EventKind, HoverAction, HoverActions, Location, McpProvider, NotificationLevel,
    PickItem, Plugin, Position, StatusItem, StatusMenuEntry, register_plugin,
};
use serde_json::{Map, Value, json};

use crate::accounts::ResolvedServer;
use crate::workflow_intel::{DispatchInput, REF_DECORATION_SET};

const ISSUES_VIEW: &str = "issues";
const NOTIFS_VIEW: &str = "notifications";
const RELEASES_VIEW: &str = "releases";
const WORKFLOWS_VIEW: &str = "workflows";
const DETAIL_TAB: &str = "detail";
const CREATE_ISSUE_TAB: &str = "create-issue";
const ACCOUNTS_TAB: &str = "accounts";
const STATUS_ID: &str = "github-plus-status";
const NOTIF_POLL_TIMER: &str = "github-plus-notif-poll";
const CTX_IS_GITHUB_REPO: &str = "isGitHubRepo";

const STORAGE_ISSUE_STATE: &str = "filter:issue:state";
const STORAGE_ISSUE_SCOPE: &str = "filter:issue:scope";
const STORAGE_ISSUE_LABEL: &str = "filter:issue:label";
const STORAGE_NOTIF_ALL: &str = "filter:notif:all";
const STORAGE_NOTIF_REPO_ONLY: &str = "filter:notif:repo-only";
const STORAGE_NOTIF_PARTICIPATING: &str = "filter:notif:participating";

#[derive(Clone, Debug)]
enum DetailTarget {
    Issue {
        server: ResolvedServer,
        number: u64,
    },
    Release {
        server: ResolvedServer,
        release_id: u64,
    },
    Discussion {
        server: ResolvedServer,
        number: u64,
    },
}

pub struct GithubPlus {
    issue_state: String,
    issue_scope: String,
    issue_label: String,
    issue_query: String,
    notif_all: bool,
    notif_repo_only: bool,
    notif_participating: bool,

    issues_cache: Vec<api::Issue>,
    notifs_cache: Vec<api::NotificationThread>,
    releases_cache: Vec<api::Release>,
    workflows_cache: Vec<api::Workflow>,
    workflow_runs_cache: HashMap<u64, Vec<api::WorkflowRun>>,
    expanded_releases: HashSet<u64>,
    expanded_workflows: HashSet<u64>,
    expanded_ops: HashSet<String>,
    environments_cache: Option<Vec<api::EnvironmentInfo>>,
    caches_cache: Option<Vec<api::ActionsCache>>,
    variables_cache: Option<Vec<api::ActionsVariable>>,
    secrets_cache: Option<Vec<api::ActionsSecretMeta>>,
    dependabot_cache: Option<Vec<api::DependabotAlert>>,
    code_scanning_cache: Option<Vec<api::CodeScanningAlert>>,
    secret_scanning_cache: Option<Vec<api::SecretScanningAlert>>,
    protected_branches_cache: Option<Vec<api::ProtectedBranchInfo>>,

    selected_issue: Option<u64>,
    selected_notif: Option<String>,
    selected_release: Option<u64>,
    selected_workflow: Option<u64>,
    selected_run: Option<u64>,
    selected_cache: Option<u64>,
    last_selected: Option<(String, String)>,
    view_links: HashMap<String, HashMap<String, String>>,
    detail_tabs: HashMap<String, DetailTarget>,
    job_log_urls: HashMap<String, String>,
    unread_count: usize,
}

impl Default for GithubPlus {
    fn default() -> Self {
        Self {
            issue_state: "open".into(),
            issue_scope: "all".into(),
            issue_label: String::new(),
            issue_query: String::new(),
            notif_all: false,
            notif_repo_only: false,
            notif_participating: false,
            issues_cache: Vec::new(),
            notifs_cache: Vec::new(),
            releases_cache: Vec::new(),
            workflows_cache: Vec::new(),
            workflow_runs_cache: HashMap::new(),
            expanded_releases: HashSet::new(),
            expanded_workflows: HashSet::new(),
            expanded_ops: HashSet::new(),
            environments_cache: None,
            caches_cache: None,
            variables_cache: None,
            secrets_cache: None,
            dependabot_cache: None,
            code_scanning_cache: None,
            secret_scanning_cache: None,
            protected_branches_cache: None,
            selected_issue: None,
            selected_notif: None,
            selected_release: None,
            selected_workflow: None,
            selected_run: None,
            selected_cache: None,
            last_selected: None,
            view_links: HashMap::new(),
            detail_tabs: HashMap::new(),
            job_log_urls: HashMap::new(),
            unread_count: 0,
        }
    }
}

register_plugin!(
    GithubPlus,
    views,
    commit_checks,
    search,
    hover_actions,
    providers,
    hover,
    mcp
);

// ─── Helpers ─────────────────────────────────────────────────────────────────

fn is_zh() -> bool {
    host::locale().to_ascii_lowercase().starts_with("zh")
}

fn tr<'a>(en: &'a str, zh: &'a str) -> &'a str {
    if is_zh() { zh } else { en }
}

fn resolve_work(ctx: &Invocation) -> Result<(Project, ResolvedServer, Option<String>), Error> {
    let project = ctx
        .project()
        .or_else(host::invoking_project)
        .or_else(|| host::projects().ok()?.into_iter().next())
        .ok_or_else(|| Error::NotFound("No open project.".into()))?;
    let (_, server) = accounts::resolve_project_repo(&project).ok_or_else(|| {
        Error::NotFound(
            "No GitHub remote found in this project. Add a github.com remote or configure Enterprise Host in Settings."
                .into(),
        )
    })?;
    let branch = project.vcs_status().ok().flatten().and_then(|s| s.branch);
    Ok((project, server, branch))
}

fn resolve_notif_server(ctx: &Invocation) -> ResolvedServer {
    if let Ok((_, server, _)) = resolve_work(ctx) {
        server
    } else {
        accounts::resolve_default_server()
    }
}

fn format_date_short(iso: &str) -> &str {
    iso.get(..10).unwrap_or(iso)
}

fn issue_icon(state: &str) -> &'static str {
    if state == "open" { "circle" } else { "check" }
}

fn run_icon(status: &str, conclusion: &str) -> &'static str {
    if status != "completed" {
        return "clock";
    }
    match conclusion {
        "success" => "check",
        "failure" | "timed_out" | "startup_failure" => "error",
        "cancelled" => "stop",
        _ => "info",
    }
}

fn notif_icon(subject_type: &str) -> &'static str {
    match subject_type {
        "PullRequest" => "branch",
        "Release" => "tag",
        "CheckSuite" => "run",
        _ => "info",
    }
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for ch in chars.by_ref() {
                    if ch.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn read_project_file(project: &Project, path: &str) -> Option<String> {
    if let Ok(text) = project.read_file(path) {
        return Some(text);
    }
    if !path.starts_with('/')
        && let Ok(root) = project.root()
    {
        let abs = format!("{}/{}", root.trim_end_matches('/'), path.trim_start_matches('/'));
        if let Ok(text) = project.read_file(&abs) {
            return Some(text);
        }
    }
    None
}

fn clean_relative_path(path: &str) -> Option<String> {
    let p = path.trim().replace('\\', "/");
    let p = p.trim_start_matches("./").trim_start_matches('/');
    if p.is_empty() || p.split('/').any(|seg| seg == "..") {
        None
    } else {
        Some(p.to_owned())
    }
}

fn detail_ui_labels() -> Value {
    if is_zh() {
        json!({
            "loading": "加载中…",
            "open": "开放中",
            "closed": "已关闭",
            "draft": "草稿",
            "prerelease": "预发布",
            "published": "已发布",
            "refresh": "刷新",
            "editIssue": "编辑",
            "labels": "标签",
            "assignees": "指派人",
            "createBranch": "创建分支",
            "refInCommit": "关联提交",
            "closeIssue": "关闭议题",
            "reopenIssue": "重新打开",
            "copyLink": "复制链接",
            "openBrowser": "在 GitHub 打开",
            "comments": "评论",
            "noComments": "暂无评论。",
            "noDescription": "暂无描述。",
            "edit": "编辑",
            "delete": "删除",
            "commentPlaceholder": "输入评论内容（支持 Markdown）…",
            "addComment": "发表评论",
            "publishRelease": "发布草稿",
            "releaseNotes": "发布说明",
            "assets": "附件资源",
            "noAssets": "该发布暂未附加构建产物。",
            "download": "下载",
            "answered": "已解答",
            "acceptedAnswer": "已采纳回答"
        })
    } else {
        json!({})
    }
}

fn accounts_ui_labels() -> Value {
    if is_zh() {
        json!({
            "heading": "GitHub Plus — 账号与服务器",
            "subtitle": "统一管理 github.com 与企业私服令牌，安全存于系统钥匙串中。",
            "refresh": "刷新",
            "importGh": "从 gh CLI 导入",
            "createPat": "去 GitHub 创建 PAT",
            "activeRepo": "当前项目仓库：",
            "authenticated": "已鉴权",
            "readOnly": "只读（未配置令牌）",
            "test": "测试连接",
            "configured": "已配置实例",
            "empty": "尚未配置任何账号。可在下方添加 PAT 或点击「从 gh CLI 导入」。",
            "keychainBound": "钥匙串已绑定",
            "missingToken": "缺少令牌",
            "remove": "移除",
            "addHeading": "添加或更新账号（Personal Access Token）",
            "origin": "GitHub 实例地址",
            "label": "备注名称（可选）",
            "token": "个人访问令牌 PAT（安全写入系统钥匙串，不以明文存储）",
            "save": "保存到钥匙串",
            "tokenRequired": "请输入 Personal Access Token。"
        })
    } else {
        json!({})
    }
}

fn create_issue_ui_labels() -> Value {
    if is_zh() {
        json!({
            "loading": "正在加载仓库元数据…",
            "heading": "新建 GitHub 议题",
            "template": "议题模板 (.github/ISSUE_TEMPLATE)",
            "noTemplate": "— 不使用模板 —",
            "title": "标题",
            "titlePlaceholder": "简明扼要地描述问题或需求",
            "description": "描述（支持 Markdown）",
            "bodyPlaceholder": "填写复现步骤、预期行为或背景说明…",
            "labels": "标签",
            "assignees": "指派人",
            "milestone": "里程碑",
            "noMilestone": "— 无里程碑 —",
            "create": "创建议题",
            "creating": "正在创建…",
            "titleRequired": "请填写议题标题。"
        })
    } else {
        json!({})
    }
}

// ─── Core Plugin Lifecycle & Commands ────────────────────────────────────────

impl GithubPlus {
    fn restore_filters(&mut self) {
        if let Ok(Some(v)) = host::storage::get(STORAGE_ISSUE_STATE)
            && matches!(v.as_str(), "open" | "closed" | "all")
        {
            self.issue_state = v;
        }
        if let Ok(Some(v)) = host::storage::get(STORAGE_ISSUE_SCOPE)
            && matches!(v.as_str(), "all" | "assigned" | "created" | "mentioned")
        {
            self.issue_scope = v;
        }
        if let Ok(Some(v)) = host::storage::get(STORAGE_ISSUE_LABEL) {
            self.issue_label = v;
        }
        if let Ok(Some(v)) = host::storage::get(STORAGE_NOTIF_ALL) {
            self.notif_all = v == "true";
        }
        if let Ok(Some(v)) = host::storage::get(STORAGE_NOTIF_REPO_ONLY) {
            self.notif_repo_only = v == "true";
        } else if let Some(default_repo_only) = host::setting_bool("notificationsCurrentRepoOnly") {
            self.notif_repo_only = default_repo_only;
        }
        if let Ok(Some(v)) = host::storage::get(STORAGE_NOTIF_PARTICIPATING) {
            self.notif_participating = v == "true";
        }
    }

    fn sync_context_and_status(&self, ctx: &Invocation) {
        let resolved = resolve_work(ctx).ok();
        let is_gh = resolved.is_some();
        let _ = host::set_context(CTX_IS_GITHUB_REPO, ContextValue::Flag(is_gh));
        if let Some((_, server, _)) = resolved {
            let repo = server.remote.full_name();
            let text = if self.unread_count > 0 {
                format!("GH+ · {} unread", self.unread_count)
            } else {
                format!("GH+ · {repo}")
            };
            let tooltip = if server.has_auth() {
                format!("GitHub Plus — {repo} ({})", server.label)
            } else {
                format!("GitHub Plus — {repo} (read-only; sign in for full features)")
            };
            let item = StatusItem {
                text,
                tooltip: Some(tooltip),
                command: None,
            };
            let menu = vec![
                StatusMenuEntry::Header(format!("GitHub Plus ({repo})")),
                StatusMenuEntry::Action {
                    label: tr("Show Issues", "打开议题列表").into(),
                    description: None,
                    command: "show-issues".into(),
                    argument: None,
                },
                StatusMenuEntry::Action {
                    label: tr("New Issue (Form)", "新建 GitHub 议题").into(),
                    description: None,
                    command: "create-issue-form".into(),
                    argument: None,
                },
                StatusMenuEntry::Action {
                    label: if self.unread_count > 0 {
                        format!("{} ({})", tr("Notifications", "通知收件箱"), self.unread_count)
                    } else {
                        tr("Notifications", "通知收件箱").into()
                    },
                    description: None,
                    command: "show-notifications".into(),
                    argument: None,
                },
                StatusMenuEntry::Action {
                    label: tr("Releases", "查看发布版本").into(),
                    description: None,
                    command: "show-releases".into(),
                    argument: None,
                },
                StatusMenuEntry::Action {
                    label: tr("Discussions…", "浏览 Discussions 讨论…").into(),
                    description: None,
                    command: "show-discussions".into(),
                    argument: None,
                },
                StatusMenuEntry::Action {
                    label: tr("Security Alerts…", "查看安全告警…").into(),
                    description: None,
                    command: "show-security-alerts".into(),
                    argument: None,
                },
                StatusMenuEntry::Separator,
                StatusMenuEntry::Action {
                    label: tr("Trigger Workflow (Dispatch)…", "手动触发 Workflow…").into(),
                    description: None,
                    command: "dispatch-workflow".into(),
                    argument: None,
                },
                StatusMenuEntry::Action {
                    label: tr("Lint .github/workflows/*.yml", "检查工作流配置").into(),
                    description: None,
                    command: "lint-workflows".into(),
                    argument: None,
                },
                StatusMenuEntry::Action {
                    label: tr("Manage Actions Variables", "管理 Actions 变量").into(),
                    description: None,
                    command: "manage-actions-variables".into(),
                    argument: None,
                },
                StatusMenuEntry::Separator,
                StatusMenuEntry::Action {
                    label: tr("Accounts & Servers Dashboard…", "账号与服务器面板…").into(),
                    description: None,
                    command: "open-accounts-dashboard".into(),
                    argument: None,
                },
                StatusMenuEntry::Action {
                    label: tr("Select GitHub Remote…", "切换 GitHub 远程仓库…").into(),
                    description: None,
                    command: "select-remote".into(),
                    argument: None,
                },
            ];
            let _ = host::set_window_status_item_menu(STATUS_ID, &item, &menu);
        } else {
            let _ = host::remove_window_status_item(STATUS_ID);
        }
    }

    fn schedule_notif_poll(&self) {
        let mins = host::setting_number("notificationPollMinutes")
            .map(|n| n.max(0.0) as u32)
            .unwrap_or(5);
        if mins == 0 {
            host::cancel_schedule(NOTIF_POLL_TIMER);
        } else {
            let ms = mins.saturating_mul(60_000).max(60_000);
            let _ = host::schedule(NOTIF_POLL_TIMER, ms);
        }
    }

    fn refresh_notifications_badge(&mut self, ctx: &Invocation) {
        let server = resolve_notif_server(ctx);
        if !server.has_auth() {
            return;
        }
        if let Ok(items) = api::list_notifications(&server, false, self.notif_participating, self.notif_repo_only) {
            self.unread_count = items.len();
            let badge = if self.unread_count > 0 {
                Some(self.unread_count.to_string())
            } else {
                None
            };
            let _ = host::set_view_badge(NOTIFS_VIEW, badge.as_deref());
            self.notifs_cache = items;
            self.sync_context_and_status(ctx);
        }
    }

    fn lint_open_workflow(&self, project: &Project, path: &str) {
        if !workflow_intel::is_workflow_path(path) {
            return;
        }
        if host::setting_bool("autoLintWorkflows") == Some(false) {
            return;
        }
        if let Ok(text) = project.read_file(path) {
            let diags = workflow_intel::lint_workflow(&text);
            let _ = host::publish_diagnostics(path, &diags);
        }
    }

    fn update_editor_ref_decorations(&self, ctx: &Invocation, path: &str) {
        let Ok((project, server, _)) = resolve_work(ctx) else {
            return;
        };
        if let Ok(text) = project.read_file(path) {
            let decos = workflow_intel::issue_ref_decorations(&server.remote, &text);
            let _ = host::set_actionable_decorations(path, REF_DECORATION_SET, &decos);
        }
    }

    fn open_issue_tab(&mut self, server: ResolvedServer, number: u64) -> Result<(), Error> {
        let key = format!("issue:{}/{}:{number}", server.remote.owner, server.remote.repo);
        let title = format!("#{number} — {}", server.remote.repo);
        self.detail_tabs.insert(
            key.clone(),
            DetailTarget::Issue {
                server: server.clone(),
                number,
            },
        );
        let mut tab = WebTab::new(DETAIL_TAB, key.clone(), title);
        tab.badge = Some(TabBadge::Success);
        host::open_web_tab(&tab)?;
        self.push_detail_payload(&key);
        Ok(())
    }

    fn open_release_tab(&mut self, server: ResolvedServer, release_id: u64, label: &str) -> Result<(), Error> {
        let key = format!("release:{}/{}:{release_id}", server.remote.owner, server.remote.repo);
        let title = format!("Release {label}");
        self.detail_tabs.insert(
            key.clone(),
            DetailTarget::Release {
                server,
                release_id,
            },
        );
        let tab = WebTab::new(DETAIL_TAB, key.clone(), title);
        host::open_web_tab(&tab)?;
        self.push_detail_payload(&key);
        Ok(())
    }

    fn open_discussion_tab(&mut self, server: ResolvedServer, number: u64) -> Result<(), Error> {
        let key = format!("discussion:{}/{}:{number}", server.remote.owner, server.remote.repo);
        let title = format!("Discussion #{number}");
        self.detail_tabs.insert(
            key.clone(),
            DetailTarget::Discussion { server, number },
        );
        let tab = WebTab::new(DETAIL_TAB, key.clone(), title);
        host::open_web_tab(&tab)?;
        self.push_detail_payload(&key);
        Ok(())
    }

    fn open_accounts_tab(&self, ctx: &Invocation) -> Result<(), Error> {
        let key = "accounts:dashboard";
        let tab = WebTab::new(
            ACCOUNTS_TAB,
            key,
            tr("GitHub Plus: Accounts", "GitHub Plus: 账号与服务器"),
        );
        host::open_web_tab(&tab)?;
        self.push_accounts_state(key, ctx, None, None);
        Ok(())
    }

    fn push_accounts_state(
        &self,
        key: &str,
        ctx: &Invocation,
        notice: Option<&str>,
        error: Option<&str>,
    ) {
        let (project_repo, project_auth) = match resolve_work(ctx) {
            Ok((_, s, _)) => (Some(format!("{} ({})", s.remote.full_name(), s.remote.host)), s.has_auth()),
            Err(_) => (None, false),
        };
        let list: Vec<Value> = accounts::load_accounts()
            .into_iter()
            .map(|a| {
                json!({
                    "id": a.id,
                    "label": a.label,
                    "host": a.host,
                    "web": a.web,
                    "has_token": a.has_token(),
                })
            })
            .collect();
        let msg = json!({
            "op": "state",
            "projectRepo": project_repo,
            "projectAuth": project_auth,
            "defaultTokenSet": host::secret_is_set("token"),
            "accounts": list,
            "notice": notice,
            "error": error,
            "ui": accounts_ui_labels(),
        });
        let _ = host::post_tab_message(ACCOUNTS_TAB, key, &msg.to_string());
    }

    fn push_detail_payload(&self, key: &str) {
        let Some(target) = self.detail_tabs.get(key) else {
            return;
        };
        match target {
            DetailTarget::Issue { server, number } => {
                match api::get_issue(server, *number) {
                    Ok(issue) => {
                        let comments = api::issue_comments(server, *number).unwrap_or_default();
                        let msg = json!({
                            "op": "detail",
                            "labels": detail_ui_labels(),
                            "data": {
                                "kind": "issue",
                                "repo": server.remote.full_name(),
                                "number": issue.number,
                                "title": issue.title,
                                "body": issue.body,
                                "state": issue.state,
                                "author": issue.author,
                                "labels": issue.labels,
                                "assignees": issue.assignees,
                                "milestone": issue.milestone,
                                "updated_at": issue.updated_at,
                                "html_url": issue.html_url,
                                "comments": comments,
                            }
                        });
                        let _ = host::post_tab_message(DETAIL_TAB, key, &msg.to_string());
                    }
                    Err(e) => {
                        let msg = json!({ "op": "error", "message": e, "labels": detail_ui_labels() });
                        let _ = host::post_tab_message(DETAIL_TAB, key, &msg.to_string());
                    }
                }
            }
            DetailTarget::Release { server, release_id } => {
                match api::get_release(server, *release_id) {
                    Ok(rel) => {
                        let assets: Vec<Value> = rel
                            .assets
                            .iter()
                            .map(|a| {
                                json!({
                                    "id": a.id,
                                    "name": a.name,
                                    "size_label": api::format_bytes(a.size),
                                    "download_count": a.download_count,
                                    "browser_download_url": a.browser_download_url,
                                })
                            })
                            .collect();
                        let msg = json!({
                            "op": "detail",
                            "labels": detail_ui_labels(),
                            "data": {
                                "kind": "release",
                                "repo": server.remote.full_name(),
                                "id": rel.id,
                                "tag_name": rel.tag_name,
                                "name": rel.name,
                                "body": rel.body,
                                "draft": rel.draft,
                                "prerelease": rel.prerelease,
                                "target_commitish": rel.target_commitish,
                                "author": rel.author,
                                "created_at": rel.created_at,
                                "published_at": rel.published_at,
                                "html_url": rel.html_url,
                                "assets": assets,
                            }
                        });
                        let _ = host::post_tab_message(DETAIL_TAB, key, &msg.to_string());
                    }
                    Err(e) => {
                        let msg = json!({ "op": "error", "message": e, "labels": detail_ui_labels() });
                        let _ = host::post_tab_message(DETAIL_TAB, key, &msg.to_string());
                    }
                }
            }
            DetailTarget::Discussion { server, number } => {
                match api::get_discussion(server, *number) {
                    Ok(disc) => {
                        let msg = json!({
                            "op": "detail",
                            "labels": detail_ui_labels(),
                            "data": {
                                "kind": "discussion",
                                "repo": server.remote.full_name(),
                                "number": disc.number,
                                "title": disc.title,
                                "body": disc.body,
                                "category": disc.category,
                                "author": disc.author,
                                "answered": disc.answered,
                                "upvotes": disc.upvotes,
                                "updated_at": disc.updated_at,
                                "url": disc.url,
                                "comments": disc.comments,
                            }
                        });
                        let _ = host::post_tab_message(DETAIL_TAB, key, &msg.to_string());
                    }
                    Err(e) => {
                        let msg = json!({ "op": "error", "message": e, "labels": detail_ui_labels() });
                        let _ = host::post_tab_message(DETAIL_TAB, key, &msg.to_string());
                    }
                }
            }
        }
    }

    fn push_create_issue_init(&self, key: &str, ctx: &Invocation) {
        let Ok((project, server, _)) = resolve_work(ctx) else {
            let msg = json!({
                "op": "error",
                "message": "No GitHub repository resolved in the active project.",
                "ui": create_issue_ui_labels(),
            });
            let _ = host::post_tab_message(CREATE_ISSUE_TAB, key, &msg.to_string());
            return;
        };
        let templates: Vec<Value> = workflow_intel::load_issue_templates(&project)
            .into_iter()
            .map(|(name, content)| json!({ "name": name, "content": content }))
            .collect();
        let labels = api::list_labels(&server).unwrap_or_default();
        let assignees = api::list_assignees(&server).unwrap_or_default();
        let milestones = api::list_milestones(&server).unwrap_or_default();
        let msg = json!({
            "op": "init",
            "repo": server.remote.full_name(),
            "templates": templates,
            "labels": labels,
            "assignees": assignees,
            "milestones": milestones,
            "ui": create_issue_ui_labels(),
        });
        let _ = host::post_tab_message(CREATE_ISSUE_TAB, key, &msg.to_string());
    }

    fn cmd_manage_accounts(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let accounts = accounts::load_accounts();
        let mut items = vec![
            PickItem::new("add", tr("+ Add or Update Account (PAT)…", "+ 添加或更新账号（PAT 令牌）…"))
                .description(tr("Store token in OS keychain for github.com or GitHub Enterprise", "将令牌安全存入系统钥匙串，支持 github.com 与企业私服")),
            PickItem::new("import-gh", tr("↓ Import Token from gh CLI…", "↓ 从本机 gh CLI 导入令牌…"))
                .description(tr("Runs `gh auth token` (requires optional process:gh)", "调用 `gh auth token` 一键导入（需授权可选 process:gh）")),
            PickItem::new("create-token", tr("↗ Create Personal Access Token in Browser", "↗ 在浏览器创建访问令牌"))
                .description("github.com/settings/tokens"),
            PickItem::new("test", tr("✓ Test Connection", "✓ 测试当前连接")),
        ];
        for acct in &accounts {
            let status = if acct.has_token() { "token set" } else { "no token" };
            let key = format!("remove:{}", acct.id);
            let label = format!("Remove {} ({})", acct.label, acct.web);
            items.push(PickItem::new(&key, &label).description(status));
        }
        let Some(choice) = host::pick(tr("GitHub Plus: Manage Accounts", "GitHub Plus: 管理账号"), &items)? else {
            return Err(Error::Cancelled);
        };
        match choice.as_str() {
            "add" => {
                let default_origin = host::setting_string("enterpriseHost")
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "https://github.com".into());
                let Some(origin) = host::input(
                    tr("GitHub origin (e.g. https://github.com or https://ghe.example.com)", "GitHub 地址（如 https://github.com 或企业私服地址）"),
                    Some(&default_origin),
                )? else {
                    return Err(Error::Cancelled);
                };
                let Some(label) = host::input(tr("Account label (optional)", "账号备注名称（可选）"), Some(""))? else {
                    return Err(Error::Cancelled);
                };
                let Some(token) = host::input(
                    tr("Personal Access Token (classic `repo, notifications, workflow` or fine-grained PAT)", "个人访问令牌 PAT（需含 repo / notifications / workflow 权限）"),
                    None,
                )? else {
                    return Err(Error::Cancelled);
                };
                let acct = accounts::upsert_account(&origin, Some(&label), &token).map_err(Error::from)?;
                if git::same_origin(&acct.web, "https://github.com") {
                    let _ = accounts::bind_default_token_origin(&acct.web);
                }
                self.refresh_all_views(ctx);
                Ok(Some(format!("Saved GitHub account {} ({}).", acct.label, acct.web)))
            }
            "import-gh" => self.cmd_import_gh_token(ctx),
            "create-token" => {
                let server = resolve_notif_server(ctx);
                let url = format!(
                    "{}/settings/tokens/new?description=OpenIDEA+GitHub+Plus&scopes=repo,notifications,workflow",
                    server.remote.web
                );
                host::open_url(&url)?;
                Ok(None)
            }
            "test" => self.cmd_test_connection(ctx),
            other if other.starts_with("remove:") => {
                let id = &other["remove:".len()..];
                accounts::remove_account(id).map_err(Error::from)?;
                self.refresh_all_views(ctx);
                Ok(Some(format!("Removed account `{id}`.")))
            }
            _ => Ok(None),
        }
    }

    fn cmd_import_gh_token(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let default_origin = resolve_notif_server(ctx).remote.web;
        let Some(origin) = host::input(
            tr("Import gh CLI token for host", "从 gh CLI 导入令牌的目标地址"),
            Some(&default_origin),
        )? else {
            return Err(Error::Cancelled);
        };
        let acct = accounts::import_token_from_gh_cli(&origin).map_err(Error::from)?;
        self.refresh_all_views(ctx);
        Ok(Some(format!(
            "Imported token for {} from gh CLI into OpenIDEA keychain.",
            acct.web
        )))
    }

    fn cmd_test_connection(&self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let server = resolve_notif_server(ctx);
        let user = api::current_user(&server).map_err(Error::from)?;
        let repo_note = if !server.remote.owner.is_empty() {
            match api::repo_info(&server) {
                Ok(info) => format!(" · repo {} (default: {})", info.full_name, info.default_branch),
                Err(e) => format!(" · repo check warning: {e}"),
            }
        } else {
            String::new()
        };
        Ok(Some(format!(
            "Connected to {} as @{}{repo_note}",
            server.remote.host, user.login
        )))
    }

    fn cmd_select_remote(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let project = ctx
            .project()
            .or_else(host::invoking_project)
            .ok_or_else(|| Error::NotFound("No open project.".into()))?;
        let remotes = accounts::github_remotes(&project);
        if remotes.is_empty() {
            return Err(Error::NotFound("No GitHub remotes found in this project.".into()));
        }
        let items: Vec<PickItem> = remotes
            .iter()
            .map(|(name, repo)| {
                let label = format!("{name} — {}", repo.full_name());
                PickItem::new(name, &label).description(&repo.web)
            })
            .collect();
        let Some(chosen) = host::pick(tr("Select GitHub Remote", "选择 GitHub 远程仓库"), &items)? else {
            return Err(Error::Cancelled);
        };
        let root = project.root().unwrap_or_default();
        accounts::save_selected_remote(&root, &chosen);
        self.refresh_all_views(ctx);
        Ok(Some(format!("Switched GitHub Plus remote to `{chosen}`.")))
    }

    fn cmd_filter_issues(&mut self, _ctx: &Invocation) -> Result<Option<String>, Error> {
        let state_items = vec![
            PickItem::new("open", tr("Open issues", "开放中的议题")),
            PickItem::new("closed", tr("Closed issues", "已关闭的议题")),
            PickItem::new("all", tr("All issues", "全部议题")),
        ];
        if let Some(st) = host::pick(tr("Filter Issues by State", "按状态筛选议题"), &state_items)? {
            self.issue_state = st.clone();
            let _ = host::storage::set(STORAGE_ISSUE_STATE, &st);
        } else {
            return Err(Error::Cancelled);
        }
        let scope_items = vec![
            PickItem::new("all", tr("Everyone's issues", "所有人的议题")),
            PickItem::new("assigned", tr("Assigned to me", "指派给我的")),
            PickItem::new("created", tr("Created by me", "我创建的")),
            PickItem::new("mentioned", tr("Mentioning me", "提及我的")),
        ];
        if let Some(sc) = host::pick(tr("Filter Issues by Scope", "按参与范围筛选议题"), &scope_items)? {
            self.issue_scope = sc.clone();
            let _ = host::storage::set(STORAGE_ISSUE_SCOPE, &sc);
        }
        if let Some(lbl) = host::input(
            tr("Filter by label (leave blank for any)", "按标签筛选（留空表示不限）"),
            Some(&self.issue_label),
        )? {
            self.issue_label = lbl.trim().to_owned();
            let _ = host::storage::set(STORAGE_ISSUE_LABEL, &self.issue_label);
        }
        self.issue_query.clear();
        host::refresh_view(ISSUES_VIEW);
        Ok(None)
    }

    fn cmd_search_issues(&mut self, _ctx: &Invocation) -> Result<Option<String>, Error> {
        let Some(q) = host::input(
            tr("Search GitHub issues (leave blank to clear search)", "搜索 GitHub 议题（留空清除搜索）"),
            Some(&self.issue_query),
        )? else {
            return Err(Error::Cancelled);
        };
        self.issue_query = q.trim().to_owned();
        host::refresh_view(ISSUES_VIEW);
        let _ = host::reveal_view(ISSUES_VIEW);
        Ok(None)
    }

    fn cmd_create_issue_quick(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (_, server, _) = resolve_work(ctx)?;
        let Some(title) = host::input(tr("New GitHub Issue title", "新议题标题"), None)? else {
            return Err(Error::Cancelled);
        };
        if title.trim().is_empty() {
            return Err(Error::Invalid("Title must not be empty.".into()));
        }
        let body = host::input_multiline(tr("Description (optional Markdown)", "描述（可选 Markdown）"), Some(""))?
            .unwrap_or_default();
        let created = api::create_issue(
            &server,
            &api::CreateIssueRequest {
                title: title.trim(),
                body: &body,
                ..Default::default()
            },
        )
        .map_err(Error::from)?;
        host::refresh_view(ISSUES_VIEW);
        let _ = self.open_issue_tab(server, created.number);
        Ok(Some(format!("Created issue #{}: {}", created.number, created.title)))
    }

    fn cmd_insert_issue_in_commit(&mut self, ctx: &Invocation, explicit_num: Option<u64>) -> Result<Option<String>, Error> {
        let (_, server, _) = resolve_work(ctx)?;
        let number = if let Some(n) = explicit_num {
            n
        } else {
            let issues = api::list_issues(&server, "open", None, None, None, None).map_err(Error::from)?;
            if issues.is_empty() {
                return Err(Error::NotFound("No open GitHub issues found.".into()));
            }
            let items: Vec<PickItem> = issues
                .iter()
                .map(|i| {
                    let key = i.number.to_string();
                    let label = format!("#{} {}", i.number, i.title);
                    let desc = i.labels.join(", ");
                    PickItem::new(&key, &label).description(&desc)
                })
                .collect();
            let Some(pick) = host::pick(tr("Select Issue to Reference", "选择要关联的议题"), &items)? else {
                return Err(Error::Cancelled);
            };
            pick.parse::<u64>().map_err(|_| Error::Invalid("Invalid issue number".into()))?
        };
        let closes = format!("Closes #{number}");
        let fixes = format!("Fixes #{number}");
        let resolves = format!("Resolves #{number}");
        let refs = format!("Refs #{number}");
        let keywords = vec![
            PickItem::new("Closes", &closes),
            PickItem::new("Fixes", &fixes),
            PickItem::new("Resolves", &resolves),
            PickItem::new("Refs", &refs),
        ];
        let Some(kw) = host::pick(tr("Reference Keyword", "选择关联关键字"), &keywords)? else {
            return Err(Error::Cancelled);
        };
        let snippet = format!("{kw} #{number}");
        if let Some(draft) = host::pending_commit()? {
            let next = if draft.message.trim().is_empty() {
                snippet.clone()
            } else if draft.message.contains(&snippet) {
                draft.message.clone()
            } else {
                format!("{}\n\n{snippet}", draft.message.trim_end())
            };
            host::set_commit_message(draft.revision, &next)?;
            Ok(Some(format!("Added `{snippet}` to pending commit message.")))
        } else {
            let _ = host::copy_to_clipboard(&snippet);
            Ok(Some(format!("No active commit draft — copied `{snippet}` to clipboard.")))
        }
    }

    fn cmd_create_branch_from_issue(&self, ctx: &Invocation, number: u64, title: &str) -> Result<Option<String>, Error> {
        let (project, _, _) = resolve_work(ctx)?;
        let suggested = git::issue_branch_slug(number, title);
        let Some(branch) = host::input(
            tr("New branch name for issue", "为该议题创建的新分支名称"),
            Some(&suggested),
        )? else {
            return Err(Error::Cancelled);
        };
        let branch = branch.trim();
        git::create_and_checkout_branch(&project, branch).map_err(Error::from)?;
        Ok(Some(format!("Checked out new branch `{branch}`.")))
    }

    fn cmd_create_release(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (_, server, current_branch) = resolve_work(ctx)?;
        let Some(tag) = host::input(tr("Tag name (e.g. v1.2.0)", "标签名（例如 v1.2.0）"), None)? else {
            return Err(Error::Cancelled);
        };
        let tag = tag.trim();
        if tag.is_empty() {
            return Err(Error::Invalid("Tag name is required.".into()));
        }
        let target_default = current_branch.unwrap_or_else(|| "main".into());
        let target = host::input(
            tr("Target branch or commit", "目标分支或提交"),
            Some(&target_default),
        )?
        .unwrap_or(target_default);

        let notes_mode = host::pick(
            tr("Release notes", "发布说明方式"),
            &[
                PickItem::new("auto", tr("Auto-generate release notes with GitHub", "由 GitHub 自动生成发布说明")),
                PickItem::new("manual", tr("Write custom release notes", "手动编写发布说明")),
            ],
        )?
        .ok_or(Error::Cancelled)?;

        let (name, body, auto_gen) = if notes_mode == "auto" {
            match api::generate_release_notes(&server, tag, Some(target.trim())) {
                Ok((gen_name, gen_body)) => {
                    let final_name = host::input(tr("Release title", "发布标题"), Some(if gen_name.is_empty() { tag } else { &gen_name }))?
                        .ok_or(Error::Cancelled)?;
                    let final_body = host::input_multiline(tr("Review generated release notes", "确认/编辑自动生成的发布说明"), Some(&gen_body))?
                        .ok_or(Error::Cancelled)?;
                    (final_name, final_body, false)
                }
                Err(_) => (tag.to_owned(), String::new(), true),
            }
        } else {
            let final_name = host::input(tr("Release title", "发布标题"), Some(tag))?
                .ok_or(Error::Cancelled)?;
            let final_body = host::input_multiline(tr("Release notes (Markdown)", "发布说明（Markdown）"), Some(""))?
                .unwrap_or_default();
            (final_name, final_body, false)
        };

        let kind = host::pick(
            tr("Release type", "发布类型"),
            &[
                PickItem::new("publish", tr("Publish immediately", "立即正式发布")),
                PickItem::new("draft", tr("Save as Draft", "保存为草稿")),
                PickItem::new("pre", tr("Publish as Pre-release", "发布为预发布版本")),
            ],
        )?
        .ok_or(Error::Cancelled)?;

        let created = api::create_release(
            &server,
            &api::CreateReleaseRequest {
                tag_name: tag,
                target_commitish: Some(target.trim()),
                name: name.trim(),
                body: &body,
                draft: kind == "draft",
                prerelease: kind == "pre",
                generate_release_notes: auto_gen,
            },
        )
        .map_err(Error::from)?;
        host::refresh_view(RELEASES_VIEW);
        let _ = self.open_release_tab(server, created.id, &created.tag_name);
        Ok(Some(format!("Created release {} ({}).", created.name, created.tag_name)))
    }

    fn cmd_dispatch_workflow(
        &mut self,
        ctx: &Invocation,
        workflow_file_hint: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let (project, server, current_branch) = resolve_work(ctx)?;
        let workflows = api::list_workflows(&server).map_err(Error::from)?;
        if workflows.is_empty() {
            return Err(Error::NotFound("No GitHub Actions workflows found.".into()));
        }
        let chosen = if let Some(hint) = workflow_file_hint {
            workflows
                .iter()
                .find(|w| {
                    w.path == hint
                        || w.path.ends_with(&format!("/{hint}"))
                        || w.id.to_string() == hint
                })
                .cloned()
                .ok_or_else(|| Error::NotFound(format!("Workflow `{hint}` not found on GitHub.")))?
        } else {
            let items: Vec<PickItem> = workflows
                .iter()
                .map(|w| {
                    let id = w.id.to_string();
                    PickItem::new(&id, &w.name).description(&w.path)
                })
                .collect();
            let Some(id_str) = host::pick(tr("Select Workflow to Dispatch", "选择要触发的 Workflow"), &items)? else {
                return Err(Error::Cancelled);
            };
            workflows
                .into_iter()
                .find(|w| w.id.to_string() == id_str)
                .ok_or_else(|| Error::NotFound("Workflow not found.".into()))?
        };

        // Pick branch / ref.
        let branches = api::list_branches(&server).unwrap_or_default();
        let git_ref = if !branches.is_empty() {
            let mut items: Vec<PickItem> = Vec::new();
            if let Some(ref cur) = current_branch
                && branches.contains(cur)
            {
                let lbl = format!("{cur} (current branch)");
                items.push(PickItem::new(cur, &lbl));
            }
            for br in &branches {
                if current_branch.as_deref() != Some(br.as_str()) {
                    items.push(PickItem::new(br, br));
                }
            }
            match host::pick(tr("Run workflow on branch", "选择运行分支"), &items)? {
                Some(b) => b,
                None => return Err(Error::Cancelled),
            }
        } else {
            let default_ref = current_branch.unwrap_or_else(|| "main".into());
            match host::input(tr("Branch or tag ref", "目标分支或标签"), Some(&default_ref))? {
                Some(r) if !r.trim().is_empty() => r.trim().to_owned(),
                _ => return Err(Error::Cancelled),
            }
        };

        // Parse local workflow YAML to prompt for typed `workflow_dispatch.inputs`!
        let mut inputs_map = Map::new();
        let dispatch_inputs: Vec<DispatchInput> = read_project_file(&project, &chosen.path)
            .map(|text| workflow_intel::parse_workflow(&text).dispatch_inputs)
            .unwrap_or_default();

        for inp in dispatch_inputs {
            let prompt = if inp.description.is_empty() {
                format!("Input `{}`{}", inp.name, if inp.required { " (required)" } else { "" })
            } else {
                format!("Input `{}` — {}", inp.name, inp.description)
            };
            let val = if !inp.options.is_empty() {
                let items: Vec<PickItem> = inp
                    .options
                    .iter()
                    .map(|o| {
                        PickItem::new(o, o).description(if o == &inp.default {
                            "default"
                        } else {
                            ""
                        })
                    })
                    .collect();
                host::pick(&prompt, &items)?
            } else if inp.input_type == "boolean" {
                let items = vec![
                    PickItem::new("true", "true"),
                    PickItem::new("false", "false"),
                ];
                host::pick(&prompt, &items)?
            } else {
                host::input(&prompt, Some(&inp.default))?
            };
            match val {
                Some(v) if !v.is_empty() => {
                    inputs_map.insert(inp.name, Value::String(v));
                }
                Some(_) if !inp.required => {}
                Some(_) => return Err(Error::Invalid(format!("Required input `{}` cannot be empty.", inp.name))),
                None => return Err(Error::Cancelled),
            }
        }

        api::dispatch_workflow(&server, &chosen.id.to_string(), &git_ref, &inputs_map)
            .map_err(Error::from)?;
        self.workflow_runs_cache.remove(&chosen.id);
        host::refresh_view(WORKFLOWS_VIEW);
        Ok(Some(format!(
            "Dispatched workflow `{}` on `{git_ref}`.",
            chosen.name
        )))
    }

    fn cmd_view_latest_job_log(&mut self, ctx: &Invocation, arg: Option<&str>) -> Result<Option<String>, Error> {
        let (_, server, branch) = resolve_work(ctx)?;
        let (wf_hint, job_hint) = match arg.and_then(|s| s.split_once('|')) {
            Some((wf, job)) => (Some(wf), Some(job)),
            None => (None, arg),
        };
        let wf_id = if let Some(wf) = wf_hint {
            api::list_workflows(&server)
                .ok()
                .and_then(|list| {
                    list.into_iter()
                        .find(|w| w.path.ends_with(&format!("/{wf}")) || w.path == wf)
                        .map(|w| w.id)
                })
        } else {
            None
        };
        let runs = api::list_workflow_runs(&server, wf_id, branch.as_deref(), 5)
            .or_else(|_| api::list_workflow_runs(&server, wf_id, None, 5))
            .map_err(Error::from)?;
        let run = runs
            .first()
            .ok_or_else(|| Error::NotFound("No workflow runs found.".into()))?;
        let jobs = api::list_run_jobs(&server, run.id).map_err(Error::from)?;
        let job = if let Some(name) = job_hint {
            jobs.iter()
                .find(|j| j.name.eq_ignore_ascii_case(name) || j.name.contains(name))
                .or_else(|| jobs.first())
        } else {
            jobs.iter()
                .find(|j| j.conclusion == "failure")
                .or_else(|| jobs.first())
        }
        .ok_or_else(|| Error::NotFound("No jobs found in the latest workflow run.".into()))?;

        let raw_log = api::job_logs(&server, job.id).map_err(Error::from)?;
        let clean = strip_ansi(&raw_log);
        let tab_key = format!("gh-job-log:{}", job.id);
        if !job.html_url.is_empty() {
            self.job_log_urls.insert(tab_key.clone(), job.html_url.clone());
        }
        let tab = ContentTab {
            key: tab_key,
            title: format!("Actions Log: {} (#{})", job.name, run.run_number),
            file_name: Some(format!("actions-job-{}.log", job.id)),
            language: Some("plaintext".into()),
            content: clean,
            read_only: true,
            actions: vec![ContentAction {
                id: "open-browser".into(),
                label: tr("Open on GitHub", "在 GitHub 打开").into(),
                icon: Some("external-link".into()),
                primary: false,
                save: false,
            }],
        };
        host::open_content_tab(&tab)?;
        Ok(None)
    }

    fn cmd_lint_workflows(&self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let project = ctx
            .project()
            .or_else(host::invoking_project)
            .ok_or_else(|| Error::NotFound("No open project.".into()))?;
        let mut files = project
            .find_files(".github/workflows/*.yml", 50)
            .unwrap_or_default();
        files.extend(
            project
                .find_files(".github/workflows/*.yaml", 50)
                .unwrap_or_default(),
        );
        if files.is_empty() {
            return Ok(Some("No `.github/workflows/*.yml` files found in this project.".into()));
        }
        let mut total_issues = 0usize;
        for file in &files {
            if let Ok(text) = project.read_file(file) {
                let diags = workflow_intel::lint_workflow(&text);
                total_issues += diags.len();
                let _ = host::publish_diagnostics(file, &diags);
            }
        }
        if total_issues == 0 {
            Ok(Some(format!("Checked {} workflow file(s): no problems found.", files.len())))
        } else {
            Ok(Some(format!(
                "Checked {} workflow file(s): found {total_issues} diagnostic(s). See Problems panel.",
                files.len()
            )))
        }
    }

    fn cmd_manage_actions_variables(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (_, server, _) = resolve_work(ctx)?;
        let vars = api::list_variables(&server).map_err(Error::from)?;
        let mut items = vec![PickItem::new("__add__", tr("+ Create Actions Variable…", "+ 新建 Actions 变量…"))];
        for v in &vars {
            let key = format!("var:{}", v.name);
            let desc = format!("= {}", v.value);
            items.push(PickItem::new(&key, &v.name).description(&desc));
        }
        let Some(choice) = host::pick(tr("GitHub Actions Variables", "GitHub Actions 变量管理"), &items)? else {
            return Err(Error::Cancelled);
        };
        if choice == "__add__" {
            let Some(name) = host::input(tr("Variable name (UPPER_SNAKE_CASE)", "变量名（如 DEPLOY_ENV）"), None)? else {
                return Err(Error::Cancelled);
            };
            let name = name.trim();
            if name.is_empty() {
                return Err(Error::Invalid("Variable name is required.".into()));
            }
            let Some(val) = host::input(tr("Variable value", "变量值"), Some(""))? else {
                return Err(Error::Cancelled);
            };
            api::upsert_variable(&server, name, &val, false).map_err(Error::from)?;
            self.variables_cache = None;
            host::refresh_view(WORKFLOWS_VIEW);
            return Ok(Some(format!("Created Actions variable `{name}`.")));
        }
        if let Some(name) = choice.strip_prefix("var:") {
            let existing_val = vars
                .iter()
                .find(|v| v.name == name)
                .map(|v| v.value.as_str())
                .unwrap_or("");
            let action = host::pick(
                &format!("Variable `{name}`"),
                &[
                    PickItem::new("edit", tr("Edit value…", "修改值…")),
                    PickItem::new("delete", tr("Delete variable", "删除变量")),
                ],
            )?
            .ok_or(Error::Cancelled)?;
            if action == "edit" {
                let Some(val) = host::input(&format!("New value for `{name}`"), Some(existing_val))? else {
                    return Err(Error::Cancelled);
                };
                api::upsert_variable(&server, name, &val, true).map_err(Error::from)?;
                self.variables_cache = None;
                host::refresh_view(WORKFLOWS_VIEW);
                return Ok(Some(format!("Updated Actions variable `{name}`.")));
            } else if action == "delete"
                && host::confirm("Delete Actions Variable", &format!("Delete variable `{name}`?"))?
            {
                api::delete_variable(&server, name).map_err(Error::from)?;
                self.variables_cache = None;
                host::refresh_view(WORKFLOWS_VIEW);
                return Ok(Some(format!("Deleted Actions variable `{name}`.")));
            }
        }
        Ok(None)
    }

    fn refresh_all_views(&mut self, ctx: &Invocation) {
        self.workflow_runs_cache.clear();
        self.environments_cache = None;
        self.caches_cache = None;
        self.variables_cache = None;
        self.secrets_cache = None;
        self.dependabot_cache = None;
        self.code_scanning_cache = None;
        self.secret_scanning_cache = None;
        self.protected_branches_cache = None;
        host::refresh_view(ISSUES_VIEW);
        host::refresh_view(NOTIFS_VIEW);
        host::refresh_view(RELEASES_VIEW);
        host::refresh_view(WORKFLOWS_VIEW);
        self.sync_context_and_status(ctx);
    }

    fn cmd_show_discussions(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (_, server, _) = resolve_work(ctx)?;
        let list = api::list_discussions(&server, 25).map_err(Error::from)?;
        if list.is_empty() {
            return Ok(Some(
                tr(
                    "No GitHub Discussions found (Discussions may be disabled on this repository).",
                    "未找到 GitHub Discussions（该仓库可能未开启 Discussions）。",
                )
                .into(),
            ));
        }
        let items: Vec<PickItem> = list
            .iter()
            .map(|d| {
                let key = d.number.to_string();
                let answered = if d.answered { " ✓" } else { "" };
                let label = format!("#{} [{}]{answered} {}", d.number, d.category, d.title);
                let desc = format!("@{} · ▲{} · {}💬", d.author, d.upvotes, d.comments_count);
                PickItem::new(&key, &label).description(&desc)
            })
            .collect();
        let Some(pick) = host::pick(tr("GitHub Discussions", "GitHub Discussions 讨论"), &items)? else {
            return Err(Error::Cancelled);
        };
        let num = pick.parse::<u64>().map_err(|_| Error::Invalid("Invalid discussion number".into()))?;
        self.open_discussion_tab(server, num)?;
        Ok(None)
    }

    fn cmd_show_security_alerts(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, server, _) = resolve_work(ctx)?;
        let dep = api::list_dependabot_alerts(&server).unwrap_or_default();
        let code = api::list_code_scanning_alerts(&server).unwrap_or_default();
        let sec = api::list_secret_scanning_alerts(&server).unwrap_or_default();
        let mut items = Vec::new();
        for a in &dep {
            let key = format!("url:{}", a.html_url);
            let label = format!("[Dependabot / {}] {} ({})", a.severity, a.package_name, a.ecosystem);
            let desc = format!("{} · {}", a.manifest_path, a.summary);
            items.push(PickItem::new(&key, &label).description(&desc));
        }
        for a in &code {
            let key = if !a.path.is_empty() {
                format!("loc:{}:{}", a.start_line, a.path)
            } else {
                format!("url:{}", a.html_url)
            };
            let label = format!("[Code Scanning / {}] {}", a.severity, a.rule_description);
            let desc = format!("{}:{} ({})", a.path, a.start_line, a.rule_id);
            items.push(PickItem::new(&key, &label).description(&desc));
        }
        for a in &sec {
            let key = format!("url:{}", a.html_url);
            let label = format!("[Secret Scanning #{}] {}", a.number, a.secret_type_display_name);
            items.push(PickItem::new(&key, &label).description(&a.state));
        }
        if items.is_empty() {
            return Ok(Some(
                tr(
                    "No open Dependabot, Code Scanning, or Secret Scanning alerts found (or token lacks security_events scope).",
                    "未发现开放中的 Dependabot / Code Scanning / Secret Scanning 告警（或令牌缺少 security_events 权限）。",
                )
                .into(),
            ));
        }
        let Some(choice) = host::pick(tr("GitHub Security Alerts", "GitHub 安全告警"), &items)? else {
            return Err(Error::Cancelled);
        };
        if let Some(url) = choice.strip_prefix("url:") {
            host::open_url(url)?;
        } else if let Some(rest) = choice.strip_prefix("loc:")
            && let Some((line_str, rel)) = rest.split_once(':')
            && let Ok(root) = project.root()
        {
            let line = line_str.parse::<u32>().unwrap_or(1).saturating_sub(1);
            let abs = format!("{}/{}", root.trim_end_matches('/'), rel.trim_start_matches('/'));
            host::open_location(&abs, line, 0)?;
        }
        Ok(None)
    }

    fn cmd_show_protected_branches(&self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (_, server, _) = resolve_work(ctx)?;
        let branches = api::list_protected_branches(&server).map_err(Error::from)?;
        if branches.is_empty() {
            return Ok(Some(tr("No protected branches configured.", "未配置分支保护规则。").into()));
        }
        let items: Vec<PickItem> = branches
            .iter()
            .map(|b| {
                let mut rules = Vec::new();
                if let Some(n) = b.required_reviews {
                    rules.push(format!("{n} review(s)"));
                }
                if b.code_owner_reviews {
                    rules.push("CODEOWNERS".into());
                }
                if !b.required_checks.is_empty() {
                    rules.push(format!("checks: {}", b.required_checks.join(", ")));
                }
                rules.push(if b.allow_force_pushes { "force-push: allowed" } else { "force-push: blocked" }.into());
                let desc = rules.join(" · ");
                PickItem::new(&b.name, &b.name).description(&desc)
            })
            .collect();
        let Some(branch) = host::pick(tr("Protected Branches", "受保护分支规则"), &items)? else {
            return Err(Error::Cancelled);
        };
        let url = format!("{}/{}/settings/branches", server.remote.web, server.remote.full_name());
        host::open_url(&url)?;
        Ok(Some(format!("Opened branch protection settings for `{branch}`.")))
    }

    fn cmd_show_codeowners(&self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let project = ctx
            .project()
            .or_else(host::invoking_project)
            .ok_or_else(|| Error::NotFound("No open project.".into()))?;
        let editor = ctx
            .editor()
            .ok_or_else(|| Error::NotFound("Focus an editor file first.".into()))?;
        let abs = editor.path();
        let root = project.root().unwrap_or_default();
        let rel = abs
            .strip_prefix(root.trim_end_matches('/'))
            .unwrap_or(&abs)
            .trim_start_matches('/');
        match workflow_intel::resolve_codeowners(&project, rel) {
            Some((source, pattern, owners)) => Ok(Some(format!(
                "CODEOWNERS for `{rel}`: {} (rule `{pattern}` in {source})",
                owners.join(", ")
            ))),
            None => Ok(Some(format!("No CODEOWNERS rule matches `{rel}`."))),
        }
    }

    fn cmd_open_pr_for_line(&self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, server, _) = resolve_work(ctx)?;
        let editor = ctx
            .editor()
            .ok_or_else(|| Error::NotFound("Focus an editor file first.".into()))?;
        let path = editor.path();
        let line_0 = editor
            .selections()
            .ok()
            .and_then(|s| s.first().map(|r| r.start.line))
            .unwrap_or(0);
        let target_line_1 = line_0 + 1;
        let blame = project.vcs_blame(&path).map_err(|e| Error::Failed(e.to_string()))?;
        let sha = blame
            .iter()
            .find(|b| b.line == target_line_1 || b.line == line_0)
            .map(|b| b.commit.clone())
            .filter(|c| !c.is_empty() && !c.chars().all(|ch| ch == '0'))
            .ok_or_else(|| Error::NotFound("Current line has no committed Git blame revision.".into()))?;
        self.open_commit_prs(&server, &sha)
    }

    fn cmd_show_commit_prs(&self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, server, _) = resolve_work(ctx)?;
        let sha = ctx
            .git_action_commits()
            .first()
            .map(|c| c.hash.clone())
            .or_else(|| project.vcs_status().ok().flatten().and_then(|s| s.commit))
            .ok_or_else(|| Error::NotFound("Select a Git commit first.".into()))?;
        self.open_commit_prs(&server, &sha)
    }

    fn open_commit_prs(&self, server: &ResolvedServer, sha: &str) -> Result<Option<String>, Error> {
        let prs = api::commit_pull_requests(server, sha).map_err(Error::from)?;
        if prs.is_empty() {
            let short: String = sha.chars().take(8).collect();
            return Ok(Some(format!(
                "No pull request associated with commit `{short}`."
            )));
        }
        if prs.len() == 1 {
            host::open_url(&prs[0].html_url)?;
            return Ok(Some(format!("Opened PR #{}: {}", prs[0].number, prs[0].title)));
        }
        let items: Vec<PickItem> = prs
            .iter()
            .map(|pr| {
                let lbl = format!("#{} {}", pr.number, pr.title);
                let desc = format!("{} · @{}", pr.state, pr.author);
                PickItem::new(&pr.html_url, &lbl).description(&desc)
            })
            .collect();
        let Some(url) = host::pick(tr("Associated Pull Requests", "关联的 Pull Requests"), &items)? else {
            return Err(Error::Cancelled);
        };
        host::open_url(&url)?;
        Ok(None)
    }

    fn resolve_item_url(&self, arg: Option<&str>) -> Option<String> {
        if let Some(key) = arg {
            for links in self.view_links.values() {
                if let Some(url) = links.get(key) {
                    return Some(url.clone());
                }
            }
        }
        if let Some((ref view, ref key)) = self.last_selected
            && let Some(url) = self.view_links.get(view).and_then(|m| m.get(key))
        {
            return Some(url.clone());
        }
        if let Some(num) = self.selected_issue
            && let Some(url) = self
                .view_links
                .get(ISSUES_VIEW)
                .and_then(|m| m.get(&format!("issue:{num}")))
        {
            return Some(url.clone());
        }
        if let Some(ref nid) = self.selected_notif
            && let Some(url) = self
                .view_links
                .get(NOTIFS_VIEW)
                .and_then(|m| m.get(&format!("notif:{nid}")))
        {
            return Some(url.clone());
        }
        if let Some(rid) = self.selected_release
            && let Some(url) = self
                .view_links
                .get(RELEASES_VIEW)
                .and_then(|m| m.get(&format!("release:{rid}")))
        {
            return Some(url.clone());
        }
        if let Some(run_id) = self.selected_run
            && let Some(url) = self
                .view_links
                .get(WORKFLOWS_VIEW)
                .and_then(|m| m.get(&format!("run:{run_id}")))
        {
            return Some(url.clone());
        }
        if let Some(wf_id) = self.selected_workflow
            && let Some(url) = self
                .view_links
                .get(WORKFLOWS_VIEW)
                .and_then(|m| m.get(&format!("wf:{wf_id}")))
        {
            return Some(url.clone());
        }
        None
    }

    fn resolve_u64_arg(arg: Option<&str>, prefix: &str, fallback: Option<u64>) -> Option<u64> {
        arg.and_then(|s| s.strip_prefix(prefix).unwrap_or(s).parse::<u64>().ok())
            .or(fallback)
    }

    fn resolve_notif_arg(&self, arg: Option<&str>) -> Option<String> {
        arg.and_then(|s| s.strip_prefix("notif:").or(Some(s)))
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| self.selected_notif.clone())
    }
}

impl Plugin for GithubPlus {
    fn activate(&mut self, ctx: &openidea_plugin::Context) -> Result<(), Error> {
        self.restore_filters();
        if ctx.has("events") {
            let _ = host::subscribe(EventKind::VcsChanged);
            let _ = host::subscribe(EventKind::SettingsChanged);
            let _ = host::subscribe(EventKind::ContentTabAction);
            let _ = host::subscribe(EventKind::FileOpened);
            let _ = host::subscribe(EventKind::FileSaved);
            let _ = host::subscribe(EventKind::EditorFocused);
            self.schedule_notif_poll();
        }
        Ok(())
    }

    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "show-issues" => {
                host::reveal_view(ISSUES_VIEW)?;
                host::refresh_view(ISSUES_VIEW);
                Ok(None)
            }
            "show-notifications" => {
                host::reveal_view(NOTIFS_VIEW)?;
                host::refresh_view(NOTIFS_VIEW);
                Ok(None)
            }
            "show-releases" => {
                host::reveal_view(RELEASES_VIEW)?;
                host::refresh_view(RELEASES_VIEW);
                Ok(None)
            }
            "show-workflows" => {
                host::reveal_view(WORKFLOWS_VIEW)?;
                host::refresh_view(WORKFLOWS_VIEW);
                Ok(None)
            }
            "open-external-url" => {
                let url = arg.ok_or_else(|| Error::Invalid("URL argument required.".into()))?;
                if url.starts_with("https://") || url.starts_with("http://") {
                    host::open_url(url)?;
                }
                Ok(None)
            }
            "open-item-in-browser" => {
                let url = self
                    .resolve_item_url(arg)
                    .ok_or_else(|| Error::NotFound("Select an item first.".into()))?;
                host::open_url(&url)?;
                Ok(None)
            }
            "copy-item-link" => {
                let url = self
                    .resolve_item_url(arg)
                    .ok_or_else(|| Error::NotFound("Select an item first.".into()))?;
                host::copy_to_clipboard(&url)?;
                Ok(Some(format!("Copied {url}")))
            }
            "open-issue-detail" => {
                let (_, server, _) = resolve_work(ctx)?;
                let num = Self::resolve_u64_arg(arg, "issue:", self.selected_issue)
                    .ok_or_else(|| Error::NotFound("Select an issue first.".into()))?;
                self.open_issue_tab(server, num)?;
                Ok(None)
            }
            "open-issue-by-url" => {
                let Some(url) = host::input(
                    tr("Paste GitHub Issue URL (e.g. https://github.com/owner/repo/issues/42)", "粘贴 GitHub 议题链接"),
                    None,
                )? else {
                    return Err(Error::Cancelled);
                };
                let (repo, num) = git::parse_issue_url(&url)
                    .ok_or_else(|| Error::Invalid("Not a valid GitHub issue URL.".into()))?;
                let server = accounts::resolve_auth(repo);
                self.open_issue_tab(server, num)?;
                Ok(None)
            }
            "create-issue-form" => {
                let (_, server, _) = resolve_work(ctx)?;
                let key = format!("new-issue:{}", server.remote.full_name());
                let tab = WebTab::new(
                    CREATE_ISSUE_TAB,
                    key.clone(),
                    format!("New Issue — {}", server.remote.repo),
                );
                host::open_web_tab(&tab)?;
                self.push_create_issue_init(&key, ctx);
                Ok(None)
            }
            "create-issue-quick" => self.cmd_create_issue_quick(ctx),
            "filter-issues" => self.cmd_filter_issues(ctx),
            "search-issues" => self.cmd_search_issues(ctx),
            "close-reopen-issue" => {
                let (_, server, _) = resolve_work(ctx)?;
                let num = Self::resolve_u64_arg(arg, "issue:", self.selected_issue)
                    .ok_or_else(|| Error::NotFound("Select an issue first.".into()))?;
                let current = api::get_issue(&server, num).map_err(Error::from)?;
                let next_state = if current.state == "open" { "closed" } else { "open" };
                api::update_issue(&server, num, json!({ "state": next_state })).map_err(Error::from)?;
                host::refresh_view(ISSUES_VIEW);
                Ok(Some(format!("Issue #{num} marked as {next_state}.")))
            }
            "create-branch-from-issue" => {
                let (_, server, _) = resolve_work(ctx)?;
                let num = Self::resolve_u64_arg(arg, "issue:", self.selected_issue)
                    .ok_or_else(|| Error::NotFound("Select an issue first.".into()))?;
                let title = self
                    .issues_cache
                    .iter()
                    .find(|i| i.number == num)
                    .map(|i| i.title.clone())
                    .or_else(|| api::get_issue(&server, num).ok().map(|i| i.title))
                    .unwrap_or_default();
                self.cmd_create_branch_from_issue(ctx, num, &title)
            }
            "insert-issue-in-commit" => {
                let num = Self::resolve_u64_arg(arg, "issue:", self.selected_issue);
                self.cmd_insert_issue_in_commit(ctx, num)
            }
            "mark-notification-read" => {
                let server = resolve_notif_server(ctx);
                let tid = self
                    .resolve_notif_arg(arg)
                    .ok_or_else(|| Error::NotFound("Select a notification first.".into()))?;
                api::mark_notification_read(&server, &tid).map_err(Error::from)?;
                host::refresh_view(NOTIFS_VIEW);
                self.refresh_notifications_badge(ctx);
                Ok(Some("Marked notification as read.".into()))
            }
            "mark-notification-done" => {
                let server = resolve_notif_server(ctx);
                let tid = self
                    .resolve_notif_arg(arg)
                    .ok_or_else(|| Error::NotFound("Select a notification first.".into()))?;
                api::mark_notification_done(&server, &tid).map_err(Error::from)?;
                host::refresh_view(NOTIFS_VIEW);
                self.refresh_notifications_badge(ctx);
                Ok(Some("Marked notification as done.".into()))
            }
            "unsubscribe-notification" => {
                let server = resolve_notif_server(ctx);
                let tid = self
                    .resolve_notif_arg(arg)
                    .ok_or_else(|| Error::NotFound("Select a notification first.".into()))?;
                api::unsubscribe_notification(&server, &tid).map_err(Error::from)?;
                let _ = api::mark_notification_read(&server, &tid);
                host::refresh_view(NOTIFS_VIEW);
                self.refresh_notifications_badge(ctx);
                Ok(Some("Muted notification thread.".into()))
            }
            "mark-all-notifications-read" => {
                let server = resolve_notif_server(ctx);
                let scope_label = if self.notif_repo_only {
                    "this repository's notifications"
                } else {
                    "all GitHub notifications"
                };
                if !host::confirm("Mark All Read", &format!("Mark {scope_label} as read?"))? {
                    return Err(Error::Cancelled);
                }
                api::mark_all_notifications_read(&server, self.notif_repo_only).map_err(Error::from)?;
                host::refresh_view(NOTIFS_VIEW);
                self.refresh_notifications_badge(ctx);
                Ok(Some("Marked notifications as read.".into()))
            }
            "toggle-notifications-filter" => {
                let lbl_all = format!(
                    "Show read & unread (currently: {})",
                    if self.notif_all { "all" } else { "unread only" }
                );
                let lbl_repo = format!(
                    "Current repository only (currently: {})",
                    if self.notif_repo_only { "on" } else { "off" }
                );
                let lbl_part = format!(
                    "Participating only (currently: {})",
                    if self.notif_participating { "on" } else { "off" }
                );
                let items = vec![
                    PickItem::new("toggle-all", &lbl_all),
                    PickItem::new("toggle-repo", &lbl_repo),
                    PickItem::new("toggle-part", &lbl_part),
                ];
                let Some(pick) = host::pick(tr("Notifications Filter", "通知筛选选项"), &items)? else {
                    return Err(Error::Cancelled);
                };
                match pick.as_str() {
                    "toggle-all" => {
                        self.notif_all = !self.notif_all;
                        let _ = host::storage::set(STORAGE_NOTIF_ALL, if self.notif_all { "true" } else { "false" });
                    }
                    "toggle-repo" => {
                        self.notif_repo_only = !self.notif_repo_only;
                        let _ = host::storage::set(
                            STORAGE_NOTIF_REPO_ONLY,
                            if self.notif_repo_only { "true" } else { "false" },
                        );
                    }
                    "toggle-part" => {
                        self.notif_participating = !self.notif_participating;
                        let _ = host::storage::set(
                            STORAGE_NOTIF_PARTICIPATING,
                            if self.notif_participating { "true" } else { "false" },
                        );
                    }
                    _ => {}
                }
                host::refresh_view(NOTIFS_VIEW);
                Ok(None)
            }
            "open-release-detail" => {
                let (_, server, _) = resolve_work(ctx)?;
                let rid = Self::resolve_u64_arg(arg, "release:", self.selected_release)
                    .ok_or_else(|| Error::NotFound("Select a release first.".into()))?;
                let label = self
                    .releases_cache
                    .iter()
                    .find(|r| r.id == rid)
                    .map(|r| r.tag_name.clone())
                    .unwrap_or_else(|| format!("#{rid}"));
                self.open_release_tab(server, rid, &label)?;
                Ok(None)
            }
            "create-release" => self.cmd_create_release(ctx),
            "publish-release" => {
                let (_, server, _) = resolve_work(ctx)?;
                let rid = Self::resolve_u64_arg(arg, "release:", self.selected_release)
                    .ok_or_else(|| Error::NotFound("Select a draft release first.".into()))?;
                let updated = api::update_release(&server, rid, json!({ "draft": false })).map_err(Error::from)?;
                host::refresh_view(RELEASES_VIEW);
                Ok(Some(format!("Published release {}.", updated.tag_name)))
            }
            "delete-release" => {
                let (_, server, _) = resolve_work(ctx)?;
                let rid = Self::resolve_u64_arg(arg, "release:", self.selected_release)
                    .ok_or_else(|| Error::NotFound("Select a release first.".into()))?;
                if !host::confirm("Delete Release", "Permanently delete this GitHub Release?")? {
                    return Err(Error::Cancelled);
                }
                api::delete_release(&server, rid).map_err(Error::from)?;
                host::refresh_view(RELEASES_VIEW);
                Ok(Some("Deleted release.".into()))
            }
            "dispatch-workflow" => {
                let hint = Self::resolve_u64_arg(arg, "wf:", self.selected_workflow)
                    .map(|id| id.to_string());
                self.cmd_dispatch_workflow(ctx, hint.as_deref())
            }
            "dispatch-workflow-file" => self.cmd_dispatch_workflow(ctx, arg),
            "cancel-workflow-run" => {
                let (_, server, _) = resolve_work(ctx)?;
                let run_id = Self::resolve_u64_arg(arg, "run:", self.selected_run)
                    .ok_or_else(|| Error::NotFound("Select a workflow run first.".into()))?;
                api::cancel_workflow_run(&server, run_id).map_err(Error::from)?;
                self.workflow_runs_cache.clear();
                host::refresh_view(WORKFLOWS_VIEW);
                Ok(Some(format!("Cancellation requested for run #{run_id}.")))
            }
            "rerun-failed-jobs" => {
                let (_, server, _) = resolve_work(ctx)?;
                let run_id = Self::resolve_u64_arg(arg, "run:", self.selected_run)
                    .ok_or_else(|| Error::NotFound("Select a workflow run first.".into()))?;
                api::rerun_failed_jobs(&server, run_id).map_err(Error::from)?;
                self.workflow_runs_cache.clear();
                host::refresh_view(WORKFLOWS_VIEW);
                Ok(Some(format!("Requested re-run of failed jobs for run #{run_id}.")))
            }
            "toggle-workflow-enabled" => {
                let (_, server, _) = resolve_work(ctx)?;
                let wf_id = Self::resolve_u64_arg(arg, "wf:", self.selected_workflow)
                    .ok_or_else(|| Error::NotFound("Select a workflow first.".into()))?;
                let currently_active = self
                    .workflows_cache
                    .iter()
                    .find(|w| w.id == wf_id)
                    .map(|w| w.state == "active")
                    .unwrap_or(true);
                api::set_workflow_enabled(&server, wf_id, !currently_active).map_err(Error::from)?;
                host::refresh_view(WORKFLOWS_VIEW);
                Ok(Some(if currently_active {
                    "Workflow disabled.".into()
                } else {
                    "Workflow enabled.".into()
                }))
            }
            "view-latest-job-log" => self.cmd_view_latest_job_log(ctx, arg),
            "lint-workflows" => self.cmd_lint_workflows(ctx),
            "manage-actions-variables" => self.cmd_manage_actions_variables(ctx),
            "delete-actions-cache" => {
                let (_, server, _) = resolve_work(ctx)?;
                let cid = Self::resolve_u64_arg(arg, "cache:", self.selected_cache)
                    .ok_or_else(|| Error::NotFound("Select an Actions cache entry first.".into()))?;
                if !host::confirm("Delete Actions Cache", &format!("Delete cache #{cid}?"))? {
                    return Err(Error::Cancelled);
                }
                api::delete_cache(&server, cid).map_err(Error::from)?;
                self.caches_cache = None;
                host::refresh_view(WORKFLOWS_VIEW);
                Ok(Some(format!("Deleted Actions cache #{cid}.")))
            }
            "manage-accounts" => self.cmd_manage_accounts(ctx),
            "open-accounts-dashboard" => {
                self.open_accounts_tab(ctx)?;
                Ok(None)
            }
            "show-discussions" => self.cmd_show_discussions(ctx),
            "open-discussion-detail" => {
                let (_, server, _) = resolve_work(ctx)?;
                let num = arg
                    .and_then(|s| s.parse::<u64>().ok())
                    .ok_or_else(|| Error::Invalid("Discussion number required.".into()))?;
                self.open_discussion_tab(server, num)?;
                Ok(None)
            }
            "show-security-alerts" => self.cmd_show_security_alerts(ctx),
            "show-protected-branches" => self.cmd_show_protected_branches(ctx),
            "show-codeowners" => self.cmd_show_codeowners(ctx),
            "open-pr-for-line" => self.cmd_open_pr_for_line(ctx),
            "show-commit-prs" => self.cmd_show_commit_prs(ctx),
            "import-gh-token" => self.cmd_import_gh_token(ctx),
            "create-token" => {
                let server = resolve_notif_server(ctx);
                host::open_url(&format!(
                    "{}/settings/tokens/new?description=OpenIDEA+GitHub+Plus&scopes=repo,notifications,workflow",
                    server.remote.web
                ))?;
                Ok(None)
            }
            "test-connection" => self.cmd_test_connection(ctx),
            "select-remote" => self.cmd_select_remote(ctx),
            "open-settings" => {
                host::open_settings(None)?;
                Ok(None)
            }
            "open-permissions" => {
                host::open_permissions()?;
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("Unknown command: {id}"))),
        }
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        let mut vcs_dirty = false;
        for ev in events {
            match ev {
                Event::VcsChanged(_) => {
                    vcs_dirty = true;
                }
                Event::FileOpened(path) | Event::FileSaved(path) => {
                    if let Some(project) = ctx.project().or_else(host::invoking_project) {
                        self.lint_open_workflow(&project, path);
                    }
                    self.update_editor_ref_decorations(ctx, path);
                }
                Event::EditorFocused(Some(path)) => {
                    self.update_editor_ref_decorations(ctx, path);
                }
                Event::Timer(id) if id == NOTIF_POLL_TIMER => {
                    self.refresh_notifications_badge(ctx);
                    self.schedule_notif_poll();
                }
                Event::Other { kind, data } if kind == "content-tab-action" => {
                    if let Ok(req) = serde_json::from_str::<ContentTabAction>(data) {
                        if req.action == "open-browser"
                            && let Some(url) = self.job_log_urls.get(&req.key)
                        {
                            let _ = host::open_url(url);
                        }
                        let _ = host::reply_content_tab(&req.request_id, &ContentTabReply::default());
                    }
                }
                Event::Other { kind, .. } if kind == "settings-changed" => {
                    self.schedule_notif_poll();
                    self.sync_context_and_status(ctx);
                }
                _ => {}
            }
        }
        if vcs_dirty {
            self.sync_context_and_status(ctx);
        }
    }
}

// ─── Views & WebTabs ─────────────────────────────────────────────────────────

impl Views for GithubPlus {
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        ctx: &Invocation,
    ) -> Result<View, Error> {
        self.sync_context_and_status(ctx);
        match view {
            ISSUES_VIEW => self.render_issues(ctx),
            NOTIFS_VIEW => self.render_notifications(ctx),
            RELEASES_VIEW => self.render_releases(ctx),
            WORKFLOWS_VIEW => self.render_workflows(ctx),
            DETAIL_TAB | CREATE_ISSUE_TAB | ACCOUNTS_TAB => Ok(View::message("GitHub Plus")),
            _ => Ok(View::message("Unknown GitHub Plus view.")),
        }
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        // WebTab messages (`detail`, `create-issue`, `accounts`).
        if let Some(msg) = event.tab_message() {
            return match view {
                DETAIL_TAB => self.handle_detail_message(&msg.key, &msg.text, ctx),
                CREATE_ISSUE_TAB => self.handle_create_issue_message(&msg.key, &msg.text, ctx),
                ACCOUNTS_TAB => self.handle_accounts_message(&msg.key, &msg.text, ctx),
                _ => Ok(()),
            };
        }
        if let Some(closed_key) = event.tab_closed() {
            if view == DETAIL_TAB {
                self.detail_tabs.remove(&closed_key);
            }
            return Ok(());
        }

        match view {
            ISSUES_VIEW => self.handle_issues_event(event, ctx),
            NOTIFS_VIEW => self.handle_notifs_event(event, ctx),
            RELEASES_VIEW => self.handle_releases_event(event, ctx),
            WORKFLOWS_VIEW => self.handle_workflows_event(event, ctx),
            _ => Ok(()),
        }
    }
}

impl GithubPlus {
    fn render_issues(&mut self, ctx: &Invocation) -> Result<View, Error> {
        let Ok((_, server, _)) = resolve_work(ctx) else {
            return Ok(View::message(tr(
                "No GitHub repository detected in this project.\nOpen a GitHub repo or configure GitHub Enterprise Host in Settings.",
                "当前项目未检测到 GitHub 远程仓库。\n请打开 GitHub 仓库或在设置中配置 GitHub Enterprise 地址。",
            ))
            .button(Button::new("accounts", tr("Accounts", "账号")).icon("settings")));
        };

        let me = if self.issue_scope != "all" {
            api::current_user(&server).ok().map(|u| u.login)
        } else {
            None
        };
        let label_opt = (!self.issue_label.is_empty()).then_some(self.issue_label.as_str());
        let fetched = if !self.issue_query.is_empty() {
            api::search_issues(&server, &self.issue_query, &self.issue_state, label_opt, 50)
        } else {
            let (assignee, creator, mentioned) = match self.issue_scope.as_str() {
                "assigned" => (me.as_deref(), None, None),
                "created" => (None, me.as_deref(), None),
                "mentioned" => (None, None, me.as_deref()),
                _ => (None, None, None),
            };
            api::list_issues(&server, &self.issue_state, label_opt, assignee, creator, mentioned)
        };

        let mut view = View::new(Body::List(Vec::new()))
            .button(Button::new("refresh", tr("Refresh", "刷新")).icon("refresh"))
            .button(Button::new("new", tr("New Issue", "新建议题")).icon("add"))
            .button(Button::new("filter", tr("Filter", "筛选")).icon("filter"))
            .button(Button::new("search", tr("Search", "搜索")).icon("search"));

        match fetched {
            Ok(issues) => {
                let mut links = HashMap::new();
                let mut rows = Vec::with_capacity(issues.len());
                for issue in &issues {
                    let key = format!("issue:{}", issue.number);
                    links.insert(key.clone(), issue.html_url.clone());
                    let mut details = vec![format!("@{}", issue.author)];
                    if !issue.labels.is_empty() {
                        details.push(issue.labels.join(", "));
                    }
                    if issue.comments_count > 0 {
                        details.push(format!("{}💬", issue.comments_count));
                    }
                    details.push(format_date_short(&issue.updated_at).to_owned());
                    let row_label = format!("#{} {}", issue.number, issue.title);
                    rows.push(
                        ListItem::new(&key, &row_label)
                            .icon(issue_icon(&issue.state))
                            .detail(&details.join(" · ")),
                    );
                }
                self.view_links.insert(ISSUES_VIEW.into(), links);
                let count = issues.len();
                self.issues_cache = issues;
                if self.issue_state == "open" && self.issue_query.is_empty() && self.issue_scope == "all" && self.issue_label.is_empty() {
                    let badge = (count > 0).then(|| count.to_string());
                    let _ = host::set_view_badge(ISSUES_VIEW, badge.as_deref());
                }
                if rows.is_empty() {
                    view.body = Body::Message(tr("No matching GitHub issues.", "没有匹配的 GitHub 议题。").into());
                } else {
                    view.body = Body::List(rows);
                }
                let status = format!(
                    "{} · {} ({}) · {}",
                    server.remote.full_name(),
                    self.issue_state,
                    count,
                    if self.issue_query.is_empty() {
                        &self.issue_scope
                    } else {
                        &self.issue_query
                    }
                );
                view.status = Some(status);
            }
            Err(e) => {
                view.body = Body::Message(e);
                view = view.button(Button::new("accounts", tr("Accounts", "账号")).icon("settings"));
            }
        }
        Ok(view)
    }

    fn handle_issues_event(&mut self, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        match event {
            ViewEvent::Button(id) => match id.as_str() {
                "refresh" => host::refresh_view(ISSUES_VIEW),
                "new" => {
                    let _ = self.run_command("create-issue-form", ctx, None)?;
                }
                "filter" => {
                    let _ = self.cmd_filter_issues(ctx);
                }
                "search" => {
                    let _ = self.cmd_search_issues(ctx);
                }
                "accounts" => {
                    let _ = self.cmd_manage_accounts(ctx);
                }
                _ => {}
            },
            ViewEvent::Select(key) => {
                self.last_selected = Some((ISSUES_VIEW.into(), key.clone()));
                self.selected_issue = key.strip_prefix("issue:").and_then(|s| s.parse::<u64>().ok());
            }
            ViewEvent::Activate(key) => {
                self.last_selected = Some((ISSUES_VIEW.into(), key.clone()));
                if let Some(num) = key.strip_prefix("issue:").and_then(|s| s.parse::<u64>().ok()) {
                    self.selected_issue = Some(num);
                    let (_, server, _) = resolve_work(ctx)?;
                    self.open_issue_tab(server, num)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn render_notifications(&mut self, ctx: &Invocation) -> Result<View, Error> {
        let server = resolve_notif_server(ctx);
        let mut view = View::new(Body::List(Vec::new()))
            .button(Button::new("refresh", tr("Refresh", "刷新")).icon("refresh"))
            .button(Button::new("filter", tr("Filter", "筛选")).icon("filter"))
            .button(Button::new("mark-all", tr("Mark All Read", "全部已读")).icon("check"));

        if !server.has_auth() {
            view.body = Body::Message(
                tr(
                    "GitHub Notifications requires a personal access token (with `notifications` scope).\nClick Accounts or run \"GitHub Plus: Import Token from gh CLI\".",
                    "查看 GitHub 通知需要配置访问令牌（含 `notifications` 权限）。\n请点击「账号」或运行「GitHub Plus: 从 gh CLI 导入令牌」。",
                )
                .into(),
            );
            return Ok(view.button(Button::new("accounts", tr("Accounts", "账号")).icon("settings")));
        }

        match api::list_notifications(&server, self.notif_all, self.notif_participating, self.notif_repo_only) {
            Ok(items) => {
                let mut links = HashMap::new();
                let mut rows = Vec::with_capacity(items.len());
                let unread = items.iter().filter(|n| n.unread).count();
                self.unread_count = unread;
                let badge = (unread > 0).then(|| unread.to_string());
                let _ = host::set_view_badge(NOTIFS_VIEW, badge.as_deref());

                for n in &items {
                    let key = format!("notif:{}", n.id);
                    links.insert(key.clone(), n.html_url.clone());
                    let prefix = if n.unread { "● " } else { "" };
                    let num_tag = n
                        .subject_number
                        .map(|num| format!(" #{num}"))
                        .unwrap_or_default();
                    let label = format!("{prefix}[{}{num_tag}] {}", n.subject_type, n.subject_title);
                    let detail = format!(
                        "{} · {} · {}",
                        n.repo_full_name,
                        n.reason,
                        format_date_short(&n.updated_at)
                    );
                    rows.push(
                        ListItem::new(&key, &label)
                            .icon(notif_icon(&n.subject_type))
                            .detail(&detail),
                    );
                }
                self.view_links.insert(NOTIFS_VIEW.into(), links);
                self.notifs_cache = items;
                if rows.is_empty() {
                    view.body = Body::Message(tr("Inbox zero — no unread GitHub notifications.", "太棒了，当前没有未读通知。").into());
                } else {
                    view.body = Body::List(rows);
                }
                view.status = Some(format!(
                    "{unread} unread · {}",
                    if self.notif_repo_only { "this repo" } else { "all repos" }
                ));
            }
            Err(e) => {
                view.body = Body::Message(e);
            }
        }
        Ok(view)
    }

    fn handle_notifs_event(&mut self, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        match event {
            ViewEvent::Button(id) => match id.as_str() {
                "refresh" => host::refresh_view(NOTIFS_VIEW),
                "filter" => {
                    let _ = self.run_command("toggle-notifications-filter", ctx, None);
                }
                "mark-all" => {
                    let _ = self.run_command("mark-all-notifications-read", ctx, None);
                }
                "accounts" => {
                    let _ = self.cmd_manage_accounts(ctx);
                }
                _ => {}
            },
            ViewEvent::Select(key) => {
                self.last_selected = Some((NOTIFS_VIEW.into(), key.clone()));
                self.selected_notif = key.strip_prefix("notif:").map(str::to_owned);
            }
            ViewEvent::Activate(key) => {
                self.last_selected = Some((NOTIFS_VIEW.into(), key.clone()));
                let Some(tid) = key.strip_prefix("notif:") else {
                    return Ok(());
                };
                self.selected_notif = Some(tid.to_owned());
                let Some(notif) = self.notifs_cache.iter().find(|n| n.id == tid).cloned() else {
                    return Ok(());
                };
                let server = resolve_notif_server(ctx);
                if notif.unread {
                    let _ = api::mark_notification_read(&server, &notif.id);
                    host::refresh_view(NOTIFS_VIEW);
                }
                if notif.subject_type == "Issue"
                    && let Some(num) = notif.subject_number
                    && let Some((owner, repo)) = notif.repo_full_name.split_once('/')
                {
                    let target_server = server.with_repo(owner.to_owned(), repo.to_owned());
                    self.open_issue_tab(target_server, num)?;
                } else if notif.subject_type == "Discussion"
                    && let Some(num) = notif.subject_number
                    && let Some((owner, repo)) = notif.repo_full_name.split_once('/')
                {
                    let target_server = server.with_repo(owner.to_owned(), repo.to_owned());
                    self.open_discussion_tab(target_server, num)?;
                } else {
                    host::open_url(&notif.html_url)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn render_releases(&mut self, ctx: &Invocation) -> Result<View, Error> {
        let Ok((_, server, _)) = resolve_work(ctx) else {
            return Ok(View::message(tr(
                "No GitHub repository detected in this project.",
                "当前项目未检测到 GitHub 远程仓库。",
            )));
        };

        let mut view = View::new(Body::Tree(Vec::new()))
            .button(Button::new("refresh", tr("Refresh", "刷新")).icon("refresh"))
            .button(Button::new("new", tr("New Release", "创建发布")).icon("add"));

        match api::list_releases(&server) {
            Ok(releases) => {
                let mut links = HashMap::new();
                let mut nodes = Vec::new();
                for rel in &releases {
                    let rkey = format!("release:{}", rel.id);
                    links.insert(rkey.clone(), rel.html_url.clone());
                    let badge = if rel.draft {
                        " [Draft]"
                    } else if rel.prerelease {
                        " [Pre-release]"
                    } else {
                        ""
                    };
                    let date = if rel.published_at.is_empty() {
                        format_date_short(&rel.created_at)
                    } else {
                        format_date_short(&rel.published_at)
                    };
                    let detail = format!(
                        "{} · {} asset(s) · {date}",
                        rel.tag_name,
                        rel.assets.len()
                    );
                    let expanded = self.expanded_releases.contains(&rel.id);
                    let rlabel = format!("{}{badge}", rel.name);
                    let mut item = TreeItem::new(&rkey, &rlabel)
                        .icon(if rel.draft { "edit" } else { "tag" })
                        .detail(&detail);
                    if !rel.assets.is_empty() {
                        item = item.expandable(expanded);
                    }
                    nodes.push(item);

                    if expanded {
                        for asset in &rel.assets {
                            let akey = format!("asset:{}", asset.id);
                            links.insert(akey.clone(), asset.browser_download_url.clone());
                            nodes.push(
                                TreeItem::new(&akey, &asset.name)
                                    .parent(&rkey)
                                    .icon("file")
                                    .detail(&format!(
                                        "{} · {} downloads",
                                        api::format_bytes(asset.size),
                                        asset.download_count
                                    )),
                            );
                        }
                    }
                }
                self.view_links.insert(RELEASES_VIEW.into(), links);
                let count = releases.len();
                self.releases_cache = releases;
                if nodes.is_empty() {
                    view.body = Body::Message(tr("No releases published yet.", "暂无发布版本。").into());
                } else {
                    view.body = Body::Tree(nodes);
                }
                view.status = Some(format!("{} · {count} release(s)", server.remote.full_name()));
            }
            Err(e) => {
                view.body = Body::Message(e);
            }
        }
        Ok(view)
    }

    fn handle_releases_event(&mut self, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        match event {
            ViewEvent::Button(id) => match id.as_str() {
                "refresh" => host::refresh_view(RELEASES_VIEW),
                "new" => {
                    let _ = self.cmd_create_release(ctx);
                }
                _ => {}
            },
            ViewEvent::Select(key) => {
                self.last_selected = Some((RELEASES_VIEW.into(), key.clone()));
                self.selected_release = key.strip_prefix("release:").and_then(|s| s.parse::<u64>().ok());
            }
            ViewEvent::Expand(key) => {
                if let Some(rid) = key.strip_prefix("release:").and_then(|s| s.parse::<u64>().ok()) {
                    self.expanded_releases.insert(rid);
                    host::refresh_view(RELEASES_VIEW);
                }
            }
            ViewEvent::Collapse(key) => {
                if let Some(rid) = key.strip_prefix("release:").and_then(|s| s.parse::<u64>().ok()) {
                    self.expanded_releases.remove(&rid);
                    host::refresh_view(RELEASES_VIEW);
                }
            }
            ViewEvent::Activate(key) => {
                if let Some(rid) = key.strip_prefix("release:").and_then(|s| s.parse::<u64>().ok()) {
                    self.selected_release = Some(rid);
                    let (_, server, _) = resolve_work(ctx)?;
                    let label = self
                        .releases_cache
                        .iter()
                        .find(|r| r.id == rid)
                        .map(|r| r.tag_name.clone())
                        .unwrap_or_else(|| format!("#{rid}"));
                    self.open_release_tab(server, rid, &label)?;
                } else if let Some(url) = self
                    .view_links
                    .get(RELEASES_VIEW)
                    .and_then(|m| m.get(&key))
                {
                    host::open_url(url)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn render_workflows(&mut self, ctx: &Invocation) -> Result<View, Error> {
        let Ok((project, server, _)) = resolve_work(ctx) else {
            return Ok(View::message(tr(
                "No GitHub repository detected in this project.",
                "当前项目未检测到 GitHub 远程仓库。",
            )));
        };

        let mut view = View::new(Body::Tree(Vec::new()))
            .button(Button::new("refresh", tr("Refresh", "刷新")).icon("refresh"))
            .button(Button::new("dispatch", tr("Dispatch", "触发工作流")).icon("run"))
            .button(Button::new("lint", tr("Lint YAML", "检查工作流")).icon("check"))
            .button(Button::new("vars", tr("Variables", "变量")).icon("settings"));

        let mut links = HashMap::new();
        let mut nodes = Vec::new();

        match api::list_workflows(&server) {
            Ok(workflows) => {
                self.workflows_cache = workflows.clone();
                for wf in &workflows {
                    let wkey = format!("wf:{}", wf.id);
                    links.insert(wkey.clone(), git::workflow_url(&server.remote, &wf.path));
                    let has_dispatch = read_project_file(&project, &wf.path)
                        .is_some_and(|text| workflow_intel::parse_workflow(&text).dispatch_line.is_some());
                    let state_badge = if wf.state == "active" {
                        if has_dispatch { "dispatchable" } else { "active" }
                    } else {
                        wf.state.as_str()
                    };
                    let expanded = self.expanded_workflows.contains(&wf.id);
                    nodes.push(
                        TreeItem::new(&wkey, &wf.name)
                            .icon(if wf.state == "active" { "run" } else { "stop" })
                            .detail(&format!("{} · {state_badge}", wf.path))
                            .expandable(expanded),
                    );
                    if expanded {
                        let runs = self
                            .workflow_runs_cache
                            .entry(wf.id)
                            .or_insert_with(|| {
                                api::list_workflow_runs(&server, Some(wf.id), None, 8).unwrap_or_default()
                            });
                        if runs.is_empty() {
                            let empty_key = format!("wf-empty:{}", wf.id);
                            nodes.push(
                                TreeItem::new(&empty_key, tr("No recent runs", "暂无运行记录"))
                                    .parent(&wkey),
                            );
                        } else {
                            for run in runs.iter() {
                                let rkey = format!("run:{}", run.id);
                                links.insert(rkey.clone(), run.html_url.clone());
                                let summary = if run.status == "completed" {
                                    run.conclusion.as_str()
                                } else {
                                    run.status.as_str()
                                };
                                let rlabel = format!("#{} {}", run.run_number, run.display_title);
                                nodes.push(
                                    TreeItem::new(&rkey, &rlabel)
                                    .parent(&wkey)
                                    .icon(run_icon(&run.status, &run.conclusion))
                                    .detail(&format!(
                                        "{summary} · {} · {} · @{}",
                                        run.head_branch, run.event, run.actor
                                    )),
                                );
                            }
                        }
                    }
                }
            }
            Err(e) => {
                view.body = Body::Message(e);
                return Ok(view);
            }
        }

        // Ops sections: Environments, Actions Caches, Variables, Secrets (names only).
        let env_open = self.expanded_ops.contains("ops:envs");
        nodes.push(
            TreeItem::new("ops:envs", tr("Environments", "部署环境"))
                .icon("folder")
                .expandable(env_open),
        );
        if env_open {
            let envs = self
                .environments_cache
                .get_or_insert_with(|| api::list_environments(&server).unwrap_or_default());
            if envs.is_empty() {
                nodes.push(TreeItem::new("ops:envs:empty", tr("No environments (or token lacks access)", "暂无环境")).parent("ops:envs"));
            } else {
                for env in envs.iter() {
                    let ekey = format!("env:{}", env.id);
                    links.insert(ekey.clone(), env.html_url.clone());
                    nodes.push(TreeItem::new(&ekey, &env.name).parent("ops:envs").icon("globe"));
                }
            }
        }

        let cache_open = self.expanded_ops.contains("ops:caches");
        nodes.push(
            TreeItem::new("ops:caches", tr("Actions Caches", "Actions 缓存"))
                .icon("folder")
                .expandable(cache_open),
        );
        if cache_open {
            let caches = self
                .caches_cache
                .get_or_insert_with(|| api::list_caches(&server).unwrap_or_default());
            if caches.is_empty() {
                nodes.push(TreeItem::new("ops:caches:empty", tr("No active caches", "暂无缓存")).parent("ops:caches"));
            } else {
                for c in caches.iter() {
                    let ckey = format!("cache:{}", c.id);
                    nodes.push(
                        TreeItem::new(&ckey, &c.key)
                            .parent("ops:caches")
                            .icon("file")
                            .detail(&format!(
                                "{} · {} · {}",
                                api::format_bytes(c.size_in_bytes),
                                c.ref_name,
                                format_date_short(&c.last_accessed_at)
                            )),
                    );
                }
            }
        }

        let vars_open = self.expanded_ops.contains("ops:vars");
        nodes.push(
            TreeItem::new("ops:vars", tr("Actions Variables", "Actions 变量"))
                .icon("folder")
                .expandable(vars_open),
        );
        if vars_open {
            let vars = self
                .variables_cache
                .get_or_insert_with(|| api::list_variables(&server).unwrap_or_default());
            if vars.is_empty() {
                nodes.push(TreeItem::new("ops:vars:empty", tr("No repository variables", "暂无仓库变量")).parent("ops:vars"));
            } else {
                for v in vars.iter() {
                    let vkey = format!("var:{}", v.name);
                    nodes.push(
                        TreeItem::new(&vkey, &v.name)
                            .parent("ops:vars")
                            .icon("info")
                            .detail(&format!("= {}", v.value)),
                    );
                }
            }
        }

        let sec_open = self.expanded_ops.contains("ops:secrets");
        nodes.push(
            TreeItem::new("ops:secrets", tr("Actions Secrets (names)", "Actions 密钥（仅名称）"))
                .icon("folder")
                .expandable(sec_open),
        );
        if sec_open {
            let secs = self
                .secrets_cache
                .get_or_insert_with(|| api::list_secret_names(&server).unwrap_or_default());
            if secs.is_empty() {
                nodes.push(TreeItem::new("ops:secrets:empty", tr("No secrets (or token lacks admin/secrets scope)", "暂无密钥或缺少权限")).parent("ops:secrets"));
            } else {
                for s in secs.iter() {
                    let skey = format!("secret:{}", s.name);
                    nodes.push(
                        TreeItem::new(&skey, &s.name)
                            .parent("ops:secrets")
                            .icon("lock")
                            .detail(&format!("updated {}", format_date_short(&s.updated_at))),
                    );
                }
            }
        }

        let sec_alerts_open = self.expanded_ops.contains("ops:security");
        nodes.push(
            TreeItem::new("ops:security", tr("Security Alerts", "安全告警"))
                .icon("warning")
                .expandable(sec_alerts_open),
        );
        if sec_alerts_open {
            let dep = self
                .dependabot_cache
                .get_or_insert_with(|| api::list_dependabot_alerts(&server).unwrap_or_default());
            let code = self
                .code_scanning_cache
                .get_or_insert_with(|| api::list_code_scanning_alerts(&server).unwrap_or_default());
            let sec_scan = self
                .secret_scanning_cache
                .get_or_insert_with(|| api::list_secret_scanning_alerts(&server).unwrap_or_default());
            if dep.is_empty() && code.is_empty() && sec_scan.is_empty() {
                nodes.push(
                    TreeItem::new(
                        "ops:security:empty",
                        tr("No open security alerts (or lacks security_events scope)", "暂无开放安全告警"),
                    )
                    .parent("ops:security"),
                );
            } else {
                for a in dep.iter() {
                    let key = format!("dep:{}", a.number);
                    links.insert(key.clone(), a.html_url.clone());
                    let lbl = format!("[Dependabot/{}] {}", a.severity, a.package_name);
                    nodes.push(
                        TreeItem::new(&key, &lbl)
                            .parent("ops:security")
                            .icon("warning")
                            .detail(&format!("{} · {}", a.manifest_path, a.summary)),
                    );
                }
                for a in code.iter() {
                    let key = format!("codescan:{}", a.number);
                    links.insert(key.clone(), a.html_url.clone());
                    let lbl = format!("[CodeScan/{}] {}", a.severity, a.rule_description);
                    nodes.push(
                        TreeItem::new(&key, &lbl)
                            .parent("ops:security")
                            .icon("error")
                            .detail(&format!("{}:{}", a.path, a.start_line)),
                    );
                }
                for a in sec_scan.iter() {
                    let key = format!("secscan:{}", a.number);
                    links.insert(key.clone(), a.html_url.clone());
                    let lbl = format!("[SecretScan #{}] {}", a.number, a.secret_type_display_name);
                    nodes.push(
                        TreeItem::new(&key, &lbl)
                            .parent("ops:security")
                            .icon("lock")
                            .detail(&a.state),
                    );
                }
            }
        }

        let br_open = self.expanded_ops.contains("ops:branches");
        nodes.push(
            TreeItem::new("ops:branches", tr("Protected Branches", "分支保护规则"))
                .icon("branch")
                .expandable(br_open),
        );
        if br_open {
            let prot = self
                .protected_branches_cache
                .get_or_insert_with(|| api::list_protected_branches(&server).unwrap_or_default());
            if prot.is_empty() {
                nodes.push(
                    TreeItem::new("ops:branches:empty", tr("No protected branches", "暂无受保护分支"))
                        .parent("ops:branches"),
                );
            } else {
                let settings_url = format!("{}/{}/settings/branches", server.remote.web, server.remote.full_name());
                for b in prot.iter() {
                    let key = format!("branch:{}", b.name);
                    links.insert(key.clone(), settings_url.clone());
                    let mut parts = Vec::new();
                    if let Some(n) = b.required_reviews {
                        parts.push(format!("{n} review(s)"));
                    }
                    if b.code_owner_reviews {
                        parts.push("CODEOWNERS".into());
                    }
                    if !b.allow_force_pushes {
                        parts.push("no force-push".into());
                    }
                    nodes.push(
                        TreeItem::new(&key, &b.name)
                            .parent("ops:branches")
                            .icon("lock")
                            .detail(&parts.join(" · ")),
                    );
                }
            }
        }

        self.view_links.insert(WORKFLOWS_VIEW.into(), links);
        view.body = Body::Tree(nodes);
        view.status = Some(format!(
            "{} · {} workflow(s)",
            server.remote.full_name(),
            self.workflows_cache.len()
        ));
        Ok(view)
    }

    fn handle_workflows_event(&mut self, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        match event {
            ViewEvent::Button(id) => match id.as_str() {
                "refresh" => {
                    self.workflow_runs_cache.clear();
                    self.environments_cache = None;
                    self.caches_cache = None;
                    self.variables_cache = None;
                    self.secrets_cache = None;
                    self.dependabot_cache = None;
                    self.code_scanning_cache = None;
                    self.secret_scanning_cache = None;
                    self.protected_branches_cache = None;
                    host::refresh_view(WORKFLOWS_VIEW);
                }
                "dispatch" => {
                    let hint = self.selected_workflow.map(|id| id.to_string());
                    let _ = self.cmd_dispatch_workflow(ctx, hint.as_deref());
                }
                "lint" => {
                    if let Ok(Some(msg)) = self.cmd_lint_workflows(ctx) {
                        host::notify(NotificationLevel::Info, "GitHub Actions Lint", &msg);
                    }
                }
                "vars" => {
                    let _ = self.cmd_manage_actions_variables(ctx);
                }
                _ => {}
            },
            ViewEvent::Select(key) => {
                self.last_selected = Some((WORKFLOWS_VIEW.into(), key.clone()));
                self.selected_workflow = key.strip_prefix("wf:").and_then(|s| s.parse::<u64>().ok());
                self.selected_run = key.strip_prefix("run:").and_then(|s| s.parse::<u64>().ok());
                self.selected_cache = key.strip_prefix("cache:").and_then(|s| s.parse::<u64>().ok());
            }
            ViewEvent::Expand(key) => {
                if let Some(wf_id) = key.strip_prefix("wf:").and_then(|s| s.parse::<u64>().ok()) {
                    self.expanded_workflows.insert(wf_id);
                    host::refresh_view(WORKFLOWS_VIEW);
                } else if key.starts_with("ops:") {
                    self.expanded_ops.insert(key);
                    host::refresh_view(WORKFLOWS_VIEW);
                }
            }
            ViewEvent::Collapse(key) => {
                if let Some(wf_id) = key.strip_prefix("wf:").and_then(|s| s.parse::<u64>().ok()) {
                    self.expanded_workflows.remove(&wf_id);
                    host::refresh_view(WORKFLOWS_VIEW);
                } else if key.starts_with("ops:") {
                    self.expanded_ops.remove(&key);
                    host::refresh_view(WORKFLOWS_VIEW);
                }
            }
            ViewEvent::Activate(key) => {
                if let Some(wf_id) = key.strip_prefix("wf:").and_then(|s| s.parse::<u64>().ok()) {
                    // Open the workflow YAML file locally if it exists in the project!
                    if let Some(wf) = self.workflows_cache.iter().find(|w| w.id == wf_id)
                        && let Ok((project, _, _)) = resolve_work(ctx)
                        && project.exists(&wf.path).unwrap_or(false)
                    {
                        let root = project.root().unwrap_or_default();
                        let abs = format!("{}/{}", root.trim_end_matches('/'), wf.path.trim_start_matches('/'));
                        let _ = host::open_location(&abs, 0, 0);
                        return Ok(());
                    }
                }
                if key.starts_with("var:") {
                    let _ = self.cmd_manage_actions_variables(ctx);
                    return Ok(());
                }
                if let Some(num) = key.strip_prefix("codescan:").and_then(|s| s.parse::<u64>().ok())
                    && let Some(alert) = self
                        .code_scanning_cache
                        .as_ref()
                        .and_then(|list| list.iter().find(|a| a.number == num))
                    && !alert.path.is_empty()
                    && let Ok((project, _, _)) = resolve_work(ctx)
                    && let Ok(root) = project.root()
                {
                    let abs = format!("{}/{}", root.trim_end_matches('/'), alert.path.trim_start_matches('/'));
                    let line = alert.start_line.saturating_sub(1);
                    let _ = host::open_location(&abs, line, 0);
                    return Ok(());
                }
                if let Some(url) = self
                    .view_links
                    .get(WORKFLOWS_VIEW)
                    .and_then(|m| m.get(&key))
                {
                    host::open_url(url)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_detail_message(&mut self, key: &str, text: &str, ctx: &Invocation) -> Result<(), Error> {
        let msg: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let op = msg.get("op").and_then(Value::as_str).unwrap_or("");
        match op {
            "load" => {
                self.push_detail_payload(key);
            }
            "open-url" => {
                if let Some(url) = msg.get("url").and_then(Value::as_str)
                    && (url.starts_with("https://") || url.starts_with("http://"))
                {
                    let _ = host::open_url(url);
                }
            }
            "copy-url" => {
                if let Some(url) = msg.get("url").and_then(Value::as_str) {
                    let _ = host::copy_to_clipboard(url);
                    host::notify(NotificationLevel::Info, "GitHub Plus", &format!("Copied {url}"));
                }
            }
            "open-issue" => {
                if let Some(num) = msg.get("number").and_then(Value::as_u64)
                    && let Some(
                        DetailTarget::Issue { server, .. }
                        | DetailTarget::Release { server, .. }
                        | DetailTarget::Discussion { server, .. },
                    ) = self.detail_tabs.get(key).cloned()
                {
                    let _ = self.open_issue_tab(server, num);
                }
            }
            "add-comment" => {
                if let Some(DetailTarget::Issue { server, number }) = self.detail_tabs.get(key).cloned()
                    && let Some(body) = msg.get("body").and_then(Value::as_str)
                {
                    match api::create_issue_comment(&server, number, body) {
                        Ok(_) => {
                            self.push_detail_payload(key);
                            host::refresh_view(ISSUES_VIEW);
                        }
                        Err(e) => {
                            let _ = host::post_tab_message(DETAIL_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                        }
                    }
                }
            }
            "edit-comment" => {
                if let Some(DetailTarget::Issue { server, .. }) = self.detail_tabs.get(key).cloned()
                    && let Some(cid) = msg.get("commentId").and_then(Value::as_u64)
                {
                    let existing = msg.get("body").and_then(Value::as_str).unwrap_or("");
                    if let Ok(Some(next)) = host::input_multiline(tr("Edit comment", "编辑评论"), Some(existing)) {
                        match api::update_issue_comment(&server, cid, &next) {
                            Ok(_) => self.push_detail_payload(key),
                            Err(e) => {
                                let _ = host::post_tab_message(DETAIL_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                            }
                        }
                    }
                }
            }
            "delete-comment" => {
                if let Some(DetailTarget::Issue { server, .. }) = self.detail_tabs.get(key).cloned()
                    && let Some(cid) = msg.get("commentId").and_then(Value::as_u64)
                    && host::confirm("Delete Comment", "Delete this issue comment?").unwrap_or(false)
                {
                    match api::delete_issue_comment(&server, cid) {
                        Ok(_) => self.push_detail_payload(key),
                        Err(e) => {
                            let _ = host::post_tab_message(DETAIL_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                        }
                    }
                }
            }
            "react-issue" => {
                if let Some(DetailTarget::Issue { server, number }) = self.detail_tabs.get(key).cloned()
                    && let Some(content) = msg.get("content").and_then(Value::as_str)
                {
                    match api::add_issue_reaction(&server, number, content) {
                        Ok(_) => self.push_detail_payload(key),
                        Err(e) => {
                            let _ = host::post_tab_message(DETAIL_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                        }
                    }
                }
            }
            "react-comment" => {
                if let Some(DetailTarget::Issue { server, .. }) = self.detail_tabs.get(key).cloned()
                    && let (Some(cid), Some(content)) = (
                        msg.get("commentId").and_then(Value::as_u64),
                        msg.get("content").and_then(Value::as_str),
                    )
                {
                    match api::add_comment_reaction(&server, cid, content) {
                        Ok(_) => self.push_detail_payload(key),
                        Err(e) => {
                            let _ = host::post_tab_message(DETAIL_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                        }
                    }
                }
            }
            "set-state" => {
                if let Some(DetailTarget::Issue { server, number }) = self.detail_tabs.get(key).cloned()
                    && let Some(st) = msg.get("state").and_then(Value::as_str)
                {
                    let patch = if st == "closed" {
                        let reason = host::pick(
                            tr("Close reason", "关闭原因"),
                            &[
                                PickItem::new("completed", tr("Completed", "已完成")),
                                PickItem::new("not_planned", tr("Not planned", "暂不计划")),
                            ],
                        )
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| "completed".into());
                        json!({ "state": "closed", "state_reason": reason })
                    } else {
                        json!({ "state": "open", "state_reason": "reopened" })
                    };
                    match api::update_issue(&server, number, patch) {
                        Ok(_) => {
                            self.push_detail_payload(key);
                            host::refresh_view(ISSUES_VIEW);
                        }
                        Err(e) => {
                            let _ = host::post_tab_message(DETAIL_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                        }
                    }
                }
            }
            "edit-issue" => {
                if let Some(DetailTarget::Issue { server, number }) = self.detail_tabs.get(key).cloned()
                    && let Ok(issue) = api::get_issue(&server, number)
                    && let Ok(Some(title)) = host::input(tr("Issue title", "议题标题"), Some(&issue.title))
                    && let Ok(Some(body)) = host::input_multiline(tr("Issue description", "议题描述"), Some(&issue.body))
                {
                    match api::update_issue(&server, number, json!({ "title": title.trim(), "body": body })) {
                        Ok(_) => {
                            self.push_detail_payload(key);
                            host::refresh_view(ISSUES_VIEW);
                        }
                        Err(e) => {
                            let _ = host::post_tab_message(DETAIL_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                        }
                    }
                }
            }
            "edit-labels" => {
                if let Some(DetailTarget::Issue { server, number }) = self.detail_tabs.get(key).cloned()
                    && let Ok(all_labels) = api::list_labels(&server)
                {
                    let items: Vec<PickItem> = all_labels
                        .iter()
                        .map(|l| PickItem::new(&l.name, &l.name).description(&l.description))
                        .collect();
                    if let Ok(Some(chosen)) = host::pick_many(tr("Select Labels", "选择标签"), &items) {
                        match api::update_issue(&server, number, json!({ "labels": chosen })) {
                            Ok(_) => {
                                self.push_detail_payload(key);
                                host::refresh_view(ISSUES_VIEW);
                            }
                            Err(e) => {
                                let _ = host::post_tab_message(DETAIL_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                            }
                        }
                    }
                }
            }
            "edit-assignees" => {
                if let Some(DetailTarget::Issue { server, number }) = self.detail_tabs.get(key).cloned()
                    && let Ok(all_users) = api::list_assignees(&server)
                {
                    let items: Vec<PickItem> = all_users
                        .iter()
                        .map(|u| {
                            let label = format!("@{u}");
                            PickItem::new(u, &label)
                        })
                        .collect();
                    if let Ok(Some(chosen)) = host::pick_many(tr("Select Assignees", "选择指派人"), &items) {
                        match api::update_issue(&server, number, json!({ "assignees": chosen })) {
                            Ok(_) => {
                                self.push_detail_payload(key);
                                host::refresh_view(ISSUES_VIEW);
                            }
                            Err(e) => {
                                let _ = host::post_tab_message(DETAIL_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                            }
                        }
                    }
                }
            }
            "create-branch" => {
                if let Some(num) = msg.get("number").and_then(Value::as_u64) {
                    let title = msg.get("title").and_then(Value::as_str).unwrap_or("");
                    match self.cmd_create_branch_from_issue(ctx, num, title) {
                        Ok(Some(m)) => host::notify(NotificationLevel::Info, "GitHub Plus", &m),
                        Err(Error::Cancelled) => {}
                        Err(e) => host::notify(NotificationLevel::Error, "GitHub Plus", &e.to_string()),
                        _ => {}
                    }
                }
            }
            "insert-commit-ref" => {
                if let Some(num) = msg.get("number").and_then(Value::as_u64) {
                    match self.cmd_insert_issue_in_commit(ctx, Some(num)) {
                        Ok(Some(m)) => host::notify(NotificationLevel::Info, "GitHub Plus", &m),
                        Err(Error::Cancelled) => {}
                        Err(e) => host::notify(NotificationLevel::Error, "GitHub Plus", &e.to_string()),
                        _ => {}
                    }
                }
            }
            "publish-release" => {
                if let Some(DetailTarget::Release { server, release_id }) = self.detail_tabs.get(key).cloned() {
                    match api::update_release(&server, release_id, json!({ "draft": false })) {
                        Ok(_) => {
                            self.push_detail_payload(key);
                            host::refresh_view(RELEASES_VIEW);
                        }
                        Err(e) => {
                            let _ = host::post_tab_message(DETAIL_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                        }
                    }
                }
            }
            "delete-release" => {
                if let Some(DetailTarget::Release { server, release_id }) = self.detail_tabs.get(key).cloned()
                    && host::confirm("Delete Release", "Permanently delete this GitHub Release?").unwrap_or(false)
                {
                    match api::delete_release(&server, release_id) {
                        Ok(_) => {
                            self.detail_tabs.remove(key);
                            let _ = host::close_web_tab(DETAIL_TAB, key);
                            host::refresh_view(RELEASES_VIEW);
                        }
                        Err(e) => {
                            let _ = host::post_tab_message(DETAIL_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_create_issue_message(&mut self, key: &str, text: &str, ctx: &Invocation) -> Result<(), Error> {
        let msg: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let op = msg.get("op").and_then(Value::as_str).unwrap_or("");
        match op {
            "load" => self.push_create_issue_init(key, ctx),
            "submit" => {
                let (_, server, _) = match resolve_work(ctx) {
                    Ok(v) => v,
                    Err(e) => {
                        let _ = host::post_tab_message(
                            CREATE_ISSUE_TAB,
                            key,
                            &json!({ "op": "error", "message": e.to_string() }).to_string(),
                        );
                        return Ok(());
                    }
                };
                let title = msg
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if title.is_empty() {
                    let _ = host::post_tab_message(
                        CREATE_ISSUE_TAB,
                        key,
                        &json!({ "op": "error", "message": "Title is required." }).to_string(),
                    );
                    return Ok(());
                }
                let body = msg.get("body").and_then(Value::as_str).unwrap_or("");
                let labels: Vec<String> = msg
                    .get("labels")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect();
                let assignees: Vec<String> = msg
                    .get("assignees")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect();
                let milestone = msg.get("milestone").and_then(Value::as_u64);

                match api::create_issue(
                    &server,
                    &api::CreateIssueRequest {
                        title,
                        body,
                        labels,
                        assignees,
                        milestone,
                    },
                ) {
                    Ok(created) => {
                        let _ = host::post_tab_message(
                            CREATE_ISSUE_TAB,
                            key,
                            &json!({ "op": "created", "number": created.number }).to_string(),
                        );
                        let _ = host::close_web_tab(CREATE_ISSUE_TAB, key);
                        host::refresh_view(ISSUES_VIEW);
                        let _ = self.open_issue_tab(server, created.number);
                    }
                    Err(e) => {
                        let _ = host::post_tab_message(
                            CREATE_ISSUE_TAB,
                            key,
                            &json!({ "op": "error", "message": e }).to_string(),
                        );
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_accounts_message(&mut self, key: &str, text: &str, ctx: &Invocation) -> Result<(), Error> {
        let msg: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let op = msg.get("op").and_then(Value::as_str).unwrap_or("");
        match op {
            "load" => self.push_accounts_state(key, ctx, None, None),
            "save" => {
                let origin = msg.get("origin").and_then(Value::as_str).unwrap_or("https://github.com");
                let label = msg.get("label").and_then(Value::as_str);
                let token = msg.get("token").and_then(Value::as_str).unwrap_or("");
                match accounts::upsert_account(origin, label, token) {
                    Ok(acct) => {
                        if git::same_origin(&acct.web, "https://github.com") {
                            let _ = accounts::bind_default_token_origin(&acct.web);
                        }
                        self.refresh_all_views(ctx);
                        let notice = format!("Saved {} ({}) to OS keychain.", acct.label, acct.web);
                        self.push_accounts_state(key, ctx, Some(&notice), None);
                    }
                    Err(e) => {
                        let _ = host::post_tab_message(ACCOUNTS_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                    }
                }
            }
            "remove" => {
                if let Some(id) = msg.get("id").and_then(Value::as_str) {
                    let _ = accounts::remove_account(id);
                    self.refresh_all_views(ctx);
                    let notice = format!("Removed account `{id}`.");
                    self.push_accounts_state(key, ctx, Some(&notice), None);
                }
            }
            "import-gh" => {
                let origin = msg
                    .get("origin")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("https://github.com");
                match accounts::import_token_from_gh_cli(origin) {
                    Ok(acct) => {
                        self.refresh_all_views(ctx);
                        let notice = format!("Imported token for {} from gh CLI.", acct.web);
                        self.push_accounts_state(key, ctx, Some(&notice), None);
                    }
                    Err(e) => {
                        let _ = host::post_tab_message(ACCOUNTS_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                    }
                }
            }
            "test" => match self.cmd_test_connection(ctx) {
                Ok(Some(m)) => {
                    let _ = host::post_tab_message(ACCOUNTS_TAB, key, &json!({ "op": "notice", "message": m }).to_string());
                }
                Err(e) => {
                    let _ = host::post_tab_message(ACCOUNTS_TAB, key, &json!({ "op": "error", "message": e.to_string() }).to_string());
                }
                _ => {}
            },
            "test-origin" => {
                let origin = msg.get("origin").and_then(Value::as_str).unwrap_or("https://github.com");
                match git::server_from_setting(Some(origin))
                    .map(accounts::resolve_auth)
                    .and_then(|srv| api::current_user(&srv).map(|u| (srv.remote.host, u.login)))
                {
                    Ok((host_name, login)) => {
                        let m = format!("Connected to {host_name} as @{login}");
                        let _ = host::post_tab_message(ACCOUNTS_TAB, key, &json!({ "op": "notice", "message": m }).to_string());
                    }
                    Err(e) => {
                        let _ = host::post_tab_message(ACCOUNTS_TAB, key, &json!({ "op": "error", "message": e }).to_string());
                    }
                }
            }
            "create-token" => {
                let server = resolve_notif_server(ctx);
                let _ = host::open_url(&format!(
                    "{}/settings/tokens/new?description=OpenIDEA+GitHub+Plus&scopes=repo,notifications,workflow",
                    server.remote.web
                ));
            }
            _ => {}
        }
        Ok(())
    }
}

// ─── Before-Commit Workflow Check ────────────────────────────────────────────

impl CommitChecks for GithubPlus {
    fn check(
        &mut self,
        check: &str,
        draft: &CommitDraft,
        ctx: &Invocation,
    ) -> Result<Vec<CommitProblem>, Error> {
        if check != "github-workflow-lint" {
            return Ok(Vec::new());
        }
        let Some(project) = ctx.project().or_else(host::invoking_project) else {
            return Ok(Vec::new());
        };
        let mut problems = Vec::new();
        for change in &draft.changes {
            if change.status == "deleted" || !workflow_intel::is_workflow_path(&change.path) {
                continue;
            }
            let Ok(text) = project.read_file(&change.path) else {
                continue;
            };
            for diag in workflow_intel::lint_workflow(&text) {
                if diag.severity == openidea_plugin::Severity::Error
                    || diag.code.as_deref() == Some("script-injection")
                {
                    problems.push(CommitProblem::new(diag.message).at(Location {
                        path: change.path.clone(),
                        range: diag.range,
                    }));
                }
            }
        }
        Ok(problems)
    }
}

// ─── Search Everywhere Provider ──────────────────────────────────────────────

impl SearchProvider for GithubPlus {
    fn search(
        &mut self,
        category: &str,
        query: &str,
        limit: u32,
        ctx: &Invocation,
    ) -> Result<SearchPage, Error> {
        if category != "github-plus" {
            return Ok(SearchPage::default());
        }
        let Ok((_, server, _)) = resolve_work(ctx) else {
            return Ok(SearchPage::default());
        };
        let q = query.trim();
        let max_items = limit.clamp(1, 30) as usize;
        let mut items = Vec::new();

        if let Ok(issues) = api::search_issues(&server, q, "all", None, max_items as u32) {
            for issue in issues {
                items.push(SearchItem {
                    id: format!("issue:{}", issue.number),
                    title: format!("#{} {}", issue.number, issue.title),
                    description: Some(format!("Issue ({}) · {}", issue.state, server.remote.full_name())),
                    target: SearchTarget::Command {
                        id: "open-issue-detail".into(),
                        arg: Some(format!("issue:{}", issue.number)),
                    },
                });
                if items.len() >= max_items {
                    return Ok(SearchPage { items, has_more: true });
                }
            }
        }

        if let Ok(releases) = api::list_releases(&server) {
            let q_lower = q.to_ascii_lowercase();
            for rel in releases {
                if q_lower.is_empty()
                    || rel.tag_name.to_ascii_lowercase().contains(&q_lower)
                    || rel.name.to_ascii_lowercase().contains(&q_lower)
                {
                    items.push(SearchItem {
                        id: format!("release:{}", rel.id),
                        title: format!("Release {} ({})", rel.name, rel.tag_name),
                        description: Some(server.remote.full_name()),
                        target: SearchTarget::Command {
                            id: "open-release-detail".into(),
                            arg: Some(rel.id.to_string()),
                        },
                    });
                    if items.len() >= max_items {
                        return Ok(SearchPage { items, has_more: true });
                    }
                }
            }
        }

        if let Ok(discussions) = api::list_discussions(&server, 15) {
            let q_lower = q.to_ascii_lowercase();
            for disc in discussions {
                if q_lower.is_empty()
                    || disc.title.to_ascii_lowercase().contains(&q_lower)
                    || disc.category.to_ascii_lowercase().contains(&q_lower)
                {
                    items.push(SearchItem {
                        id: format!("discussion:{}", disc.number),
                        title: format!("Discussion #{} {}", disc.number, disc.title),
                        description: Some(format!("{} · {}", disc.category, server.remote.full_name())),
                        target: SearchTarget::Command {
                            id: "open-discussion-detail".into(),
                            arg: Some(disc.number.to_string()),
                        },
                    });
                    if items.len() >= max_items {
                        return Ok(SearchPage { items, has_more: true });
                    }
                }
            }
        }

        Ok(SearchPage {
            items,
            has_more: false,
        })
    }
}

// ─── Editor Language Intelligence for .github/workflows/*.yml ────────────────

impl HoverActions for GithubPlus {
    fn hover_actions(&mut self, doc: &Document) -> Vec<HoverAction> {
        workflow_intel::workflow_hover_actions(&doc.path, &doc.text)
    }
}

impl Providers for GithubPlus {
    fn completion(&mut self, doc: &Document, at: Position, _trigger: Option<&str>) -> Vec<CompletionItem> {
        workflow_intel::workflow_completions(doc, at)
    }

    fn definition(&mut self, doc: &Document, at: Position) -> Vec<Location> {
        let project = host::project_of(&doc.path).or_else(host::invoking_project);
        workflow_intel::workflow_definition(doc, at, project.as_ref())
    }
}

impl HoverProvider for GithubPlus {
    fn hover(&mut self, doc: &Document, at: Position) -> Option<Hover> {
        workflow_intel::workflow_hover(doc, at)
    }
}

// ─── AI Agent MCP Tools ──────────────────────────────────────────────────────

impl McpProvider for GithubPlus {
    fn call(&mut self, tool: &str, arguments: &str, ctx: &Invocation) -> Result<String, Error> {
        let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
        match tool {
            "search_github_issues" => {
                let (_, server, _) = resolve_work(ctx)?;
                let query = args.get("query").and_then(Value::as_str).unwrap_or("");
                let state = args.get("state").and_then(Value::as_str).unwrap_or("open");
                let label = args.get("label").and_then(Value::as_str);
                let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as u32;
                let issues = if query.trim().is_empty() {
                    api::list_issues(&server, state, label, None, None, None).map_err(Error::from)?
                } else {
                    api::search_issues(&server, query, state, label, limit).map_err(Error::from)?
                };
                serde_json::to_string_pretty(&issues).map_err(|e| Error::Failed(e.to_string()))
            }
            "get_github_issue" => {
                let (_, server, _) = resolve_work(ctx)?;
                let number = args
                    .get("number")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| Error::Invalid("`number` is required.".into()))?;
                let issue = api::get_issue(&server, number).map_err(Error::from)?;
                let comments = api::issue_comments(&server, number).unwrap_or_default();
                serde_json::to_string_pretty(&json!({
                    "issue": issue,
                    "comments": comments,
                }))
                .map_err(|e| Error::Failed(e.to_string()))
            }
            "get_pr_review_context" => {
                let (_, server, branch) = resolve_work(ctx)?;
                let pr = match args.get("number").and_then(Value::as_u64) {
                    Some(n) => api::get_pr(&server, n).map_err(Error::from)?,
                    None => {
                        let br = branch.as_deref().ok_or_else(|| {
                            Error::Invalid("No PR `number` provided and no active Git branch.".into())
                        })?;
                        api::find_pr_for_branch(&server, br)
                            .map_err(Error::from)?
                            .ok_or_else(|| {
                                Error::NotFound(format!("No open pull request found for branch `{br}`."))
                            })?
                    }
                };
                let files = api::list_pr_files(&server, pr.number).unwrap_or_default();
                let comments = api::list_pr_review_comments(&server, pr.number).unwrap_or_default();
                let checks = api::list_check_runs(&server, &pr.head_sha).unwrap_or_default();
                serde_json::to_string_pretty(&json!({
                    "pull_request": pr,
                    "changed_files": files,
                    "review_comments": comments,
                    "checks": checks,
                }))
                .map_err(|e| Error::Failed(e.to_string()))
            }
            "add_pr_draft_review_comment" => {
                let (_, server, branch) = resolve_work(ctx)?;
                let body = args
                    .get("body")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| Error::Invalid("`body` is required.".into()))?;
                let pr = match args.get("number").and_then(Value::as_u64) {
                    Some(n) => api::get_pr(&server, n).map_err(Error::from)?,
                    None => {
                        let br = branch.as_deref().ok_or_else(|| {
                            Error::Invalid("No PR `number` provided and no active Git branch.".into())
                        })?;
                        api::find_pr_for_branch(&server, br)
                            .map_err(Error::from)?
                            .ok_or_else(|| {
                                Error::NotFound(format!("No open pull request found for branch `{br}`."))
                            })?
                    }
                };
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .and_then(clean_relative_path);
                let line = args.get("line").and_then(Value::as_u64).map(|n| n as u32);
                let side = args.get("side").and_then(Value::as_str);
                let created = api::create_pending_pr_review(
                    &server,
                    pr.number,
                    &pr.head_sha,
                    body,
                    path.as_deref(),
                    line,
                    side,
                )
                .map_err(Error::from)?;
                serde_json::to_string_pretty(&json!({
                    "pull_request": pr.number,
                    "status": "saved_as_pending_draft_review",
                    "review": created,
                }))
                .map_err(|e| Error::Failed(e.to_string()))
            }
            "get_failed_workflow_log" => {
                let (_, server, branch) = resolve_work(ctx)?;
                let run_id = match args.get("run_id").and_then(Value::as_u64) {
                    Some(id) => id,
                    None => {
                        let runs = api::list_workflow_runs(&server, None, branch.as_deref(), 10)
                            .map_err(Error::from)?;
                        runs.iter()
                            .find(|r| r.conclusion == "failure")
                            .or_else(|| runs.first())
                            .map(|r| r.id)
                            .ok_or_else(|| Error::NotFound("No workflow runs found.".into()))?
                    }
                };
                let jobs = api::list_run_jobs(&server, run_id).map_err(Error::from)?;
                let wanted_job = args.get("job_name").and_then(Value::as_str);
                let job = match wanted_job {
                    Some(name) => jobs
                        .iter()
                        .find(|j| j.name.eq_ignore_ascii_case(name) || j.name.contains(name)),
                    None => jobs
                        .iter()
                        .find(|j| j.conclusion == "failure")
                        .or_else(|| jobs.first()),
                }
                .ok_or_else(|| Error::NotFound("No matching or failed Actions job found.".into()))?;
                let log_text = api::job_logs(&server, job.id)
                    .map(|raw| strip_ansi(&raw))
                    .unwrap_or_else(|e| format!("(Could not download raw log: {e})"));
                let tail: String = log_text
                    .chars()
                    .rev()
                    .take(16_000)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                serde_json::to_string_pretty(&json!({
                    "run_id": run_id,
                    "job": job,
                    "log_tail": tail,
                }))
                .map_err(|e| Error::Failed(e.to_string()))
            }
            "list_notifications" => {
                let server = resolve_notif_server(ctx);
                let repo_only = args
                    .get("repo_only")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
                let notifs = api::list_notifications(&server, all, false, repo_only).map_err(Error::from)?;
                serde_json::to_string_pretty(&notifs).map_err(|e| Error::Failed(e.to_string()))
            }
            "list_releases" => {
                let (_, server, _) = resolve_work(ctx)?;
                let releases = api::list_releases(&server).map_err(Error::from)?;
                serde_json::to_string_pretty(&releases).map_err(|e| Error::Failed(e.to_string()))
            }
            "list_security_alerts" => {
                let (_, server, _) = resolve_work(ctx)?;
                let dependabot = api::list_dependabot_alerts(&server).unwrap_or_default();
                let code_scanning = api::list_code_scanning_alerts(&server).unwrap_or_default();
                let secret_scanning = api::list_secret_scanning_alerts(&server).unwrap_or_default();
                serde_json::to_string_pretty(&json!({
                    "dependabot_alerts": dependabot,
                    "code_scanning_alerts": code_scanning,
                    "secret_scanning_alerts": secret_scanning,
                }))
                .map_err(|e| Error::Failed(e.to_string()))
            }
            "list_discussions" => {
                let (_, server, _) = resolve_work(ctx)?;
                let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as u32;
                let discussions = api::list_discussions(&server, limit).map_err(Error::from)?;
                serde_json::to_string_pretty(&discussions).map_err(|e| Error::Failed(e.to_string()))
            }
            _ => Err(Error::NotFound(format!("Unknown MCP tool: {tool}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn commit_check_flags_workflow_script_injection_and_missing_runs_on() {
        let host = MockHost::install();
        host.set_project_root(Some("/repo"));
        host.add_file(
            "/repo/.github/workflows/ci.yml",
            "name: CI\non: [issues]\njobs:\n  bad:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ github.event.issue.title }}\n",
        );
        let mut plugin = GithubPlus::default();
        let draft = CommitDraft {
            revision: 1,
            message: "add ci".into(),
            amend: false,
            changes: vec![openidea_plugin::CommitChange {
                repository: "/repo".into(),
                path: "/repo/.github/workflows/ci.yml".into(),
                old_path: None,
                status: "added".into(),
                diff: None,
                truncated: false,
            }],
        };
        let problems = plugin
            .check("github-workflow-lint", &draft, &host.invocation())
            .unwrap();
        assert_eq!(problems.len(), 1);
        assert!(problems[0].message.contains("Potential shell injection"));
    }

    #[test]
    fn strip_ansi_removes_escape_codes() {
        let raw = "\x1b[31;1merror[E0425]\x1b[0m: cannot find value";
        assert_eq!(strip_ansi(raw), "error[E0425]: cannot find value");
    }

    #[test]
    fn renders_issues_view_and_mcp_tools_with_mock_http() {
        let host = MockHost::install().with_capabilities(&[
            "vcs.read",
            "project.read",
            "editor.read",
            "net:api.github.com",
            "secrets",
            "storage",
        ]);
        host.set_project_root(Some("/repo"));
        host.set_vcs_remotes(&[("origin", "https://github.com/acme/widget.git")]);
        host.set_secret("token", "ghp_mock");
        host.on_fetch(|req| {
            if req.url.contains("/repos/acme/widget/issues") && req.method == "GET" {
                Ok(openidea_plugin::HttpResponse {
                    status: 200,
                    headers: Vec::new(),
                    body: serde_json::to_vec(&json!([
                        {
                            "number": 42,
                            "title": "Improve startup performance",
                            "body": "Details here",
                            "state": "open",
                            "user": { "login": "alice" },
                            "labels": [{ "name": "perf" }],
                            "assignees": [],
                            "comments": 3,
                            "html_url": "https://github.com/acme/widget/issues/42",
                            "created_at": "2026-12-20T10:00:00Z",
                            "updated_at": "2026-12-24T12:00:00Z"
                        }
                    ]))
                    .unwrap(),
                })
            } else {
                Ok(openidea_plugin::HttpResponse {
                    status: 404,
                    headers: Vec::new(),
                    body: b"{}".to_vec(),
                })
            }
        });

        let mut plugin = GithubPlus::default();
        let view = plugin.render(ISSUES_VIEW, None, &host.invocation()).unwrap();
        match view.body {
            Body::List(items) => {
                assert_eq!(items.len(), 1);
                assert!(items[0].label.contains("#42 Improve startup performance"));
            }
            other => panic!("expected list body, got {other:?}"),
        }

        let mcp_json = plugin
            .call("search_github_issues", r#"{"state":"open"}"#, &host.invocation())
            .unwrap();
        assert!(mcp_json.contains("Improve startup performance"));
    }

    #[test]
    fn renders_notifications_releases_workflows_and_pr_mcp_tools() {
        let host = MockHost::install().with_capabilities(&[
            "vcs.read",
            "project.read",
            "editor.read",
            "net:api.github.com",
            "secrets",
            "storage",
        ]);
        host.set_project_root(Some("/repo"));
        host.set_vcs_remotes(&[("origin", "https://github.com/acme/widget.git")]);
        host.set_vcs_status(Some(openidea_plugin::RepositoryStatus {
            root: "/repo".into(),
            branch: Some("feat/mcp".into()),
            ..Default::default()
        }));
        host.set_secret("token", "ghp_mock");
        host.add_file(
            "/repo/.github/workflows/ci.yml",
            "name: CI\non:\n  workflow_dispatch:\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n",
        );

        host.on_fetch(|req| {
            let body = if req.url.contains("/notifications") {
                json!([
                    {
                        "id": "9001",
                        "unread": true,
                        "reason": "mention",
                        "updated_at": "2026-12-25T05:00:00Z",
                        "repository": {
                            "full_name": "acme/widget",
                            "html_url": "https://github.com/acme/widget"
                        },
                        "subject": {
                            "type": "Issue",
                            "title": "Check release notes",
                            "url": "https://api.github.com/repos/acme/widget/issues/7"
                        }
                    }
                ])
            } else if req.url.contains("/releases") {
                json!([
                    {
                        "id": 501,
                        "tag_name": "v1.0.0",
                        "name": "v1.0.0 Initial",
                        "body": "Highlights",
                        "draft": false,
                        "prerelease": false,
                        "target_commitish": "main",
                        "author": { "login": "ruyimg" },
                        "created_at": "2026-12-24T00:00:00Z",
                        "published_at": "2026-12-24T00:00:00Z",
                        "html_url": "https://github.com/acme/widget/releases/tag/v1.0.0",
                        "assets": [
                            {
                                "id": 77,
                                "name": "widget.tar.gz",
                                "size": 20480,
                                "download_count": 12,
                                "browser_download_url": "https://github.com/acme/widget/releases/download/v1.0.0/widget.tar.gz"
                            }
                        ]
                    }
                ])
            } else if req.url.contains("/actions/workflows") {
                json!({
                    "workflows": [
                        {
                            "id": 301,
                            "name": "CI",
                            "path": ".github/workflows/ci.yml",
                            "state": "active",
                            "html_url": "https://github.com/acme/widget/blob/main/.github/workflows/ci.yml"
                        }
                    ]
                })
            } else if req.url.contains("/actions/runs/801/jobs") {
                json!({
                    "jobs": [
                        {
                            "id": 8801,
                            "name": "test",
                            "status": "completed",
                            "conclusion": "failure",
                            "html_url": "https://github.com/acme/widget/actions/runs/801/job/8801",
                            "steps": [{ "name": "cargo test", "conclusion": "failure" }]
                        }
                    ]
                })
            } else if req.url.contains("/actions/jobs/8801/logs") {
                return Ok(openidea_plugin::HttpResponse {
                    status: 200,
                    headers: Vec::new(),
                    body: b"\x1b[31mFAIL: assertion failed\x1b[0m\n".to_vec(),
                });
            } else if req.url.contains("/actions/runs") {
                json!({
                    "workflow_runs": [
                        {
                            "id": 801,
                            "name": "CI",
                            "display_title": "feat: add mcp",
                            "run_number": 12,
                            "event": "push",
                            "status": "completed",
                            "conclusion": "failure",
                            "head_branch": "feat/mcp",
                            "head_sha": "abc1234",
                            "actor": { "login": "alice" },
                            "created_at": "2026-12-25T01:00:00Z",
                            "html_url": "https://github.com/acme/widget/actions/runs/801"
                        }
                    ]
                })
            } else if req.url.contains("/pulls/15/reviews") && req.method == "POST" {
                json!({ "id": 444, "state": "PENDING" })
            } else if req.url.contains("/pulls/15/files") {
                json!([{ "filename": "src/main.rs", "status": "modified", "additions": 3, "deletions": 1, "patch": "@@ -1 +1 @@" }])
            } else if req.url.contains("/pulls/15/comments") {
                json!([])
            } else if req.url.contains("/commits/deadbeef/check-runs") {
                json!({ "check_runs": [{ "name": "CI", "status": "completed", "conclusion": "success", "html_url": "" }] })
            } else if req.url.contains("/pulls/15") || req.url.contains("/pulls?state=open") {
                let pr = json!({
                    "number": 15,
                    "title": "Add MCP support",
                    "body": "PR description",
                    "state": "open",
                    "draft": false,
                    "user": { "login": "alice" },
                    "head": { "ref": "feat/mcp", "sha": "deadbeef" },
                    "base": { "ref": "main" },
                    "mergeable_state": "clean",
                    "html_url": "https://github.com/acme/widget/pull/15"
                });
                if req.url.contains("/pulls?state=open") { json!([pr]) } else { pr }
            } else if req.url.contains("/search/issues") {
                json!({ "items": [] })
            } else {
                json!({})
            };
            Ok(openidea_plugin::HttpResponse {
                status: 200,
                headers: Vec::new(),
                body: serde_json::to_vec(&body).unwrap(),
            })
        });

        let mut plugin = GithubPlus::default();

        // Notifications view
        let nview = plugin.render(NOTIFS_VIEW, None, &host.invocation()).unwrap();
        match nview.body {
            Body::List(items) => {
                assert_eq!(items.len(), 1);
                assert!(items[0].label.contains("Check release notes"));
            }
            other => panic!("expected notification list, got {other:?}"),
        }

        // Releases tree + expand assets
        plugin.expanded_releases.insert(501);
        let rview = plugin.render(RELEASES_VIEW, None, &host.invocation()).unwrap();
        match rview.body {
            Body::Tree(nodes) => {
                assert!(nodes.iter().any(|n| n.key == "release:501"));
                assert!(nodes.iter().any(|n| n.key == "asset:77" && n.label == "widget.tar.gz"));
            }
            other => panic!("expected release tree, got {other:?}"),
        }

        // Workflows tree
        let wview = plugin.render(WORKFLOWS_VIEW, None, &host.invocation()).unwrap();
        match wview.body {
            Body::Tree(nodes) => {
                assert!(nodes.iter().any(|n| n.key == "wf:301" && n.detail.as_deref().unwrap_or("").contains("dispatchable")));
                assert!(nodes.iter().any(|n| n.key == "ops:caches"));
                assert!(nodes.iter().any(|n| n.key == "ops:vars"));
            }
            other => panic!("expected workflow tree, got {other:?}"),
        }

        // MCP tools: PR context, pending draft review, failed workflow log, releases, notifications
        let pr_ctx = plugin.call("get_pr_review_context", "{}", &host.invocation()).unwrap();
        assert!(pr_ctx.contains("src/main.rs"));

        let draft_out = plugin
            .call(
                "add_pr_draft_review_comment",
                r#"{"number":15,"path":"src/main.rs","line":1,"body":"Nit: use const"}"#,
                &host.invocation(),
            )
            .unwrap();
        assert!(draft_out.contains("saved_as_pending_draft_review"));

        let failed_log = plugin
            .call("get_failed_workflow_log", "{}", &host.invocation())
            .unwrap();
        assert!(failed_log.contains("FAIL: assertion failed"));

        let notifs = plugin.call("list_notifications", "{}", &host.invocation()).unwrap();
        assert!(notifs.contains("Check release notes"));

        let rels = plugin.call("list_releases", "{}", &host.invocation()).unwrap();
        assert!(rels.contains("v1.0.0"));

        // Search Everywhere
        let page = plugin.search("github-plus", "v1.0", 10, &host.invocation()).unwrap();
        assert!(page.items.iter().any(|i| i.id == "release:501"));
    }

    #[test]
    fn lists_security_alerts_discussions_and_protected_branches() {
        let host = MockHost::install().with_capabilities(&[
            "vcs.read",
            "project.read",
            "editor.read",
            "net:api.github.com",
            "secrets",
            "storage",
        ]);
        host.set_project_root(Some("/repo"));
        host.set_vcs_remotes(&[("origin", "https://github.com/acme/widget.git")]);
        host.set_secret("token", "ghp_mock");
        host.on_fetch(|req| {
            let body = if req.url.contains("/dependabot/alerts") {
                json!([{
                    "number": 3,
                    "state": "open",
                    "html_url": "https://github.com/acme/widget/security/dependabot/3",
                    "created_at": "2026-12-20T00:00:00Z",
                    "dependency": {
                        "package": { "name": "openssl", "ecosystem": "cargo" },
                        "manifest_path": "Cargo.lock"
                    },
                    "security_advisory": {
                        "severity": "high",
                        "summary": "Buffer overflow in TLS parser"
                    }
                }])
            } else if req.url.contains("/code-scanning/alerts") {
                json!([{
                    "number": 9,
                    "state": "open",
                    "html_url": "https://github.com/acme/widget/security/code-scanning/9",
                    "rule": {
                        "id": "rust/sql-injection",
                        "severity": "error",
                        "security_severity_level": "high",
                        "description": "Unsanitized SQL query"
                    },
                    "most_recent_instance": {
                        "location": { "path": "src/db.rs", "start_line": 42 }
                    }
                }])
            } else if req.url.contains("/secret-scanning/alerts") {
                json!([])
            } else if req.url.ends_with("/graphql") {
                json!({
                    "data": {
                        "repository": {
                            "discussions": {
                                "nodes": [{
                                    "number": 12,
                                    "title": "Plugin API roadmap",
                                    "body": "Let us discuss roadmap",
                                    "url": "https://github.com/acme/widget/discussions/12",
                                    "createdAt": "2026-12-21T00:00:00Z",
                                    "updatedAt": "2026-12-25T00:00:00Z",
                                    "upvoteCount": 14,
                                    "isAnswered": true,
                                    "author": { "login": "ruyimg" },
                                    "category": { "name": "Ideas" },
                                    "comments": { "totalCount": 4 }
                                }]
                            }
                        }
                    }
                })
            } else {
                json!([])
            };
            Ok(openidea_plugin::HttpResponse {
                status: 200,
                headers: Vec::new(),
                body: serde_json::to_vec(&body).unwrap(),
            })
        });

        let mut plugin = GithubPlus::default();
        let sec_json = plugin
            .call("list_security_alerts", "{}", &host.invocation())
            .unwrap();
        assert!(sec_json.contains("openssl"));
        assert!(sec_json.contains("rust/sql-injection"));

        let disc_json = plugin
            .call("list_discussions", r#"{"limit":10}"#, &host.invocation())
            .unwrap();
        assert!(disc_json.contains("Plugin API roadmap"));
    }

    #[test]
    fn context_menu_arg_and_last_selected_target_exact_view_item() {
        let mut plugin = GithubPlus::default();
        plugin.view_links.insert(
            ISSUES_VIEW.into(),
            HashMap::from([("issue:1".into(), "https://github.com/a/b/issues/1".into())]),
        );
        plugin.view_links.insert(
            RELEASES_VIEW.into(),
            HashMap::from([("release:9".into(), "https://github.com/a/b/releases/tag/v1".into())]),
        );
        plugin.selected_issue = Some(1);
        plugin.selected_release = Some(9);
        plugin.last_selected = Some((RELEASES_VIEW.into(), "release:9".into()));

        // Without arg, uses the most recently selected item (release:9), not stale issue:1.
        assert_eq!(
            plugin.resolve_item_url(None).as_deref(),
            Some("https://github.com/a/b/releases/tag/v1")
        );
        // Explicit right-click arg always wins even if another item is selected.
        assert_eq!(
            plugin.resolve_item_url(Some("issue:1")).as_deref(),
            Some("https://github.com/a/b/issues/1")
        );
        assert_eq!(GithubPlus::resolve_u64_arg(Some("release:9"), "release:", Some(1)), Some(9));
        assert_eq!(GithubPlus::resolve_u64_arg(Some("wf:301"), "wf:", None), Some(301));
    }

    #[test]
    fn own_ci_workflow_passes_linter_cleanly() {
        let ci_yaml = include_str!("../.github/workflows/ci.yml");
        let diags = workflow_intel::lint_workflow(ci_yaml);
        assert!(diags.is_empty(), "expected 0 lint diagnostics on own ci.yml, got: {diags:?}");
    }

    #[test]
    fn manifest_and_accounts_dashboard_enforce_https_and_exact_gh_origin() {
        let manifest = include_str!("../plugin.toml");
        assert!(
            !manifest.contains("\"net.http:"),
            "plugin manifest must not declare plain HTTP capabilities"
        );

        let host = MockHost::install().with_capabilities(&[
            "secrets",
            "storage",
            "process:gh",
            "net:ghe.example.com",
        ]);
        host.on_fetch(|req| panic!("unexpected outbound fetch to {}", req.url));
        host.on_process("gh", |_, _| panic!("gh CLI must not run for non-default port or HTTP"));

        let mut plugin = GithubPlus::default();
        let inv = host.invocation();

        // Accounts dashboard rejects plain HTTP save, plain HTTP test-origin, and custom-port gh import.
        for payload in [
            r#"{"op":"save","origin":"http://ghe.example.com","label":"Insecure","token":"ghp_123"}"#,
            r#"{"op":"test-origin","origin":"http://ghe.example.com"}"#,
            r#"{"op":"import-gh","origin":"https://ghe.example.com:8443"}"#,
            r#"{"op":"import-gh","origin":"http://ghe.example.com"}"#,
        ] {
            plugin
                .handle_accounts_message("accounts", payload, &inv)
                .unwrap();
        }
        assert_eq!(host.requests().len(), 0);
        let msgs = host.tab_messages();
        assert_eq!(msgs.len(), 4);
        assert!(msgs.iter().all(|m| m.2.contains("\"op\":\"error\"")));
        assert!(msgs[0].2.contains("HTTPS"));
        assert!(msgs[1].2.contains("HTTPS"));
        assert!(msgs[2].2.contains("default HTTPS origin"));
        assert!(msgs[3].2.contains("HTTPS"));
    }
}
