//! Multi-host GitHub.com and GitHub Enterprise Server account management.
//!
//! Non-secret host metadata lives in plugin `storage` (`accounts:list`), while personal access
//! tokens stay inside OpenIDEA's OS keychain (`secrets` / `secretGroups`) and are injected into
//! HTTPS headers by the host via `{{secret:...}}`. Tokens are strictly bound to their canonical
//! origin so credentials are never transmitted to an unintended host.

use openidea_plugin::host::{self, Project};
use serde::{Deserialize, Serialize};

use crate::git::{self, RemoteRepo};

const ACCOUNTS_KEY: &str = "accounts:list";
const LEGACY_TOKEN_ORIGIN_KEY: &str = "legacy:token:origin";
const REMOTE_CHOICE_PREFIX: &str = "remote-choice:";
pub const DEFAULT_TOKEN_PLACEHOLDER: &str = "{{secret:token}}";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub label: String,
    pub host: String,
    /// Canonical origin, e.g. `https://github.com` or `https://ghe.example.com`.
    pub web: String,
}

impl Account {
    pub fn secret_name(&self) -> String {
        format!("accounts/{}", self.id)
    }

    pub fn token_placeholder(&self) -> String {
        format!("{{{{secret:accounts/{}}}}}", self.id)
    }

    pub fn has_token(&self) -> bool {
        host::secret_is_set(&self.secret_name())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenBinding {
    pub origin: String,
    pub secret_name: String,
    pub placeholder: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerAuth {
    /// Credential bound strictly to `binding.origin`.
    Bound(TokenBinding),
    /// No credential configured for this host; read-only public requests may still succeed on
    /// `github.com`, while write requests and private endpoints require signing in.
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedServer {
    pub remote: RemoteRepo,
    pub auth: ServerAuth,
    pub label: String,
}

impl ResolvedServer {
    pub fn has_auth(&self) -> bool {
        match &self.auth {
            ServerAuth::Bound(b) => {
                git::is_https_origin(&self.remote.web)
                    && git::is_https_origin(&b.origin)
                    && git::same_origin(&b.origin, &self.remote.web)
                    && host::secret_is_set(&b.secret_name)
            }
            ServerAuth::Missing => false,
        }
    }

    pub fn auth_header_value(&self) -> Option<String> {
        match &self.auth {
            ServerAuth::Bound(b)
                if git::is_https_origin(&self.remote.web)
                    && git::is_https_origin(&b.origin)
                    && git::same_origin(&b.origin, &self.remote.web)
                    && host::secret_is_set(&b.secret_name) =>
            {
                Some(format!("Bearer {}", b.placeholder))
            }
            _ => None,
        }
    }

    pub fn with_repo(&self, owner: String, repo: String) -> Self {
        let mut copy = self.clone();
        copy.remote.owner = owner;
        copy.remote.repo = repo;
        copy
    }
}

pub fn load_accounts() -> Vec<Account> {
    let Ok(Some(raw)) = host::storage::get(ACCOUNTS_KEY) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_accounts(accounts: &[Account]) -> Result<(), String> {
    let raw = serde_json::to_string(accounts).map_err(|e| e.to_string())?;
    host::storage::set(ACCOUNTS_KEY, &raw).map_err(|e| e.to_string())
}

pub fn make_account_id(host: &str) -> String {
    let mut id: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while id.contains("--") {
        id = id.replace("--", "-");
    }
    let id = id.trim_matches('-').to_owned();
    if id.is_empty() {
        "github".into()
    } else {
        id
    }
}

/// Registers or updates an account and stores its PAT securely in the OS keychain (`accounts/<id>`).
pub fn upsert_account(origin: &str, label: Option<&str>, token: &str) -> Result<Account, String> {
    let server = git::server_from_setting(Some(origin))?;
    let clean_token = token.trim();
    if clean_token.is_empty() {
        return Err("Token must not be empty.".into());
    }
    let mut accounts = load_accounts();
    let existing = accounts
        .iter_mut()
        .find(|a| git::same_origin(&a.web, &server.web));
    let account = if let Some(acct) = existing {
        if let Some(lbl) = label.filter(|s| !s.trim().is_empty()) {
            acct.label = lbl.trim().to_owned();
        }
        acct.web = server.web.clone();
        acct.host = server.host.clone();
        acct.clone()
    } else {
        let base_id = make_account_id(&server.host);
        let mut id = base_id.clone();
        let mut idx = 2u32;
        while accounts.iter().any(|a| a.id == id) {
            id = format!("{base_id}-{idx}");
            idx += 1;
        }
        let acct = Account {
            id,
            label: label
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&server.host)
                .to_owned(),
            host: server.host.clone(),
            web: server.web.clone(),
        };
        accounts.push(acct.clone());
        acct
    };
    host::secret_set(&account.secret_name(), clean_token).map_err(|e| e.to_string())?;
    save_accounts(&accounts)?;
    Ok(account)
}

pub fn remove_account(id: &str) -> Result<(), String> {
    let mut accounts = load_accounts();
    if let Some(pos) = accounts.iter().position(|a| a.id == id) {
        let removed = accounts.remove(pos);
        let _ = host::secret_delete(&removed.secret_name());
        save_accounts(&accounts)?;
    }
    Ok(())
}

/// Binds the Settings › Secrets `token` entry to a canonical origin (defaults to `https://github.com`).
pub fn bind_default_token_origin(origin: &str) -> Result<String, String> {
    let server = git::server_from_setting(Some(origin))?;
    host::storage::set(LEGACY_TOKEN_ORIGIN_KEY, &server.web).map_err(|e| e.to_string())?;
    Ok(server.web)
}

fn default_token_binding_for(origin: &str) -> ServerAuth {
    let Ok((_, canonical)) = git::normalize_https_origin(origin) else {
        return ServerAuth::Missing;
    };
    if !host::secret_is_set("token") {
        return ServerAuth::Missing;
    }
    // If an explicit HTTPS origin was recorded for the default `token`, enforce it strictly.
    // Otherwise, default `token` from Settings is scoped strictly to `https://github.com`
    // (never sent to plain HTTP or enterprise hosts without explicit binding).
    let bound = match host::storage::get(LEGACY_TOKEN_ORIGIN_KEY).ok().flatten() {
        Some(v) => match git::normalize_https_origin(&v) {
            Ok((_, c)) => c,
            Err(_) => return ServerAuth::Missing,
        },
        None => "https://github.com".into(),
    };
    if git::same_origin(&bound, &canonical) {
        ServerAuth::Bound(TokenBinding {
            origin: canonical,
            secret_name: "token".into(),
            placeholder: DEFAULT_TOKEN_PLACEHOLDER.into(),
        })
    } else {
        ServerAuth::Missing
    }
}

/// Resolves authentication for a `RemoteRepo` using origin-bound HTTPS keychain accounts first,
/// then the Settings default `token` (only for its bound HTTPS origin).
pub fn resolve_auth(remote: RemoteRepo) -> ResolvedServer {
    if !git::is_https_origin(&remote.web) {
        return ResolvedServer {
            label: remote.host.clone(),
            auth: ServerAuth::Missing,
            remote,
        };
    }
    let accounts = load_accounts();
    if let Some(acct) = accounts.iter().find(|a| {
        git::is_https_origin(&a.web) && git::same_origin(&a.web, &remote.web) && a.has_token()
    }) {
        return ResolvedServer {
            label: acct.label.clone(),
            auth: ServerAuth::Bound(TokenBinding {
                origin: remote.web.clone(),
                secret_name: acct.secret_name(),
                placeholder: acct.token_placeholder(),
            }),
            remote,
        };
    }
    let auth = default_token_binding_for(&remote.web);
    ResolvedServer {
        label: remote.host.clone(),
        auth,
        remote,
    }
}

/// Lists all GitHub-compatible remotes of `project` (`github.com`, configured `enterpriseHost`,
/// and any host configured in `accounts:list`).
pub fn github_remotes(project: &Project) -> Vec<(String, RemoteRepo)> {
    let Ok(remotes) = project.vcs_remotes() else {
        return Vec::new();
    };
    let mut allowed_hosts: Vec<String> = vec!["github.com".into()];
    if let Some(ent) = host::setting_string("enterpriseHost")
        && let Ok(srv) = git::server_from_setting(Some(&ent))
        && !allowed_hosts
            .iter()
            .any(|h| h.eq_ignore_ascii_case(&srv.host))
    {
        allowed_hosts.push(srv.host);
    }
    for acct in load_accounts() {
        if !allowed_hosts
            .iter()
            .any(|h| h.eq_ignore_ascii_case(&acct.host))
        {
            allowed_hosts.push(acct.host);
        }
    }
    let mut found = Vec::new();
    for (name, url) in remotes {
        if let Some(parsed) = git::parse_remote(&url)
            && allowed_hosts
                .iter()
                .any(|h| h.eq_ignore_ascii_case(&parsed.host))
        {
            found.push((name, parsed));
        }
    }
    found
}

pub fn save_selected_remote(project_root: &str, remote_name: &str) {
    let key = format!("{REMOTE_CHOICE_PREFIX}{project_root}");
    let _ = host::storage::set(&key, remote_name);
}

pub fn load_selected_remote(project_root: &str) -> Option<String> {
    let key = format!("{REMOTE_CHOICE_PREFIX}{project_root}");
    host::storage::get(&key).ok().flatten()
}

/// Resolves the active GitHub repository for `project`, honoring the user's saved remote choice,
/// then preferring `origin`, then `upstream`, then the first matching GitHub remote.
pub fn resolve_project_repo(project: &Project) -> Option<(String, ResolvedServer)> {
    let remotes = github_remotes(project);
    if remotes.is_empty() {
        return None;
    }
    let root = project.root().unwrap_or_default();
    if let Some(saved) = load_selected_remote(&root)
        && let Some((name, repo)) = remotes.iter().find(|(n, _)| n == &saved)
    {
        return Some((name.clone(), resolve_auth(repo.clone())));
    }
    let chosen = remotes
        .iter()
        .find(|(n, _)| n == "origin")
        .or_else(|| remotes.iter().find(|(n, _)| n == "upstream"))
        .or_else(|| remotes.first())?;
    Some((chosen.0.clone(), resolve_auth(chosen.1.clone())))
}

/// Resolves a bare server (for notifications or account commands outside a GitHub repo).
pub fn resolve_default_server() -> ResolvedServer {
    if let Some(ent) = host::setting_string("enterpriseHost")
        && !ent.trim().is_empty()
        && let Ok(srv) = git::server_from_setting(Some(&ent))
    {
        return resolve_auth(srv);
    }
    let fallback = git::server_from_setting(None).expect("default github.com server");
    resolve_auth(fallback)
}

/// Optional one-click import from the locally installed `gh` CLI (`gh auth token --hostname <host>`).
/// Requires optional `process:gh`. Because `gh` CLI identifies accounts strictly by hostname for
/// the default HTTPS origin (`https://<host>`, port 443), custom ports and plain HTTP origins are
/// rejected so CLI credentials are never rebound to a different service.
pub fn import_token_from_gh_cli(origin: &str) -> Result<Account, String> {
    let srv = git::server_from_setting(Some(origin))?;
    let gh_origin = format!("https://{}", srv.host);
    if srv.web != gh_origin {
        return Err(format!(
            "gh CLI credentials represent only the default HTTPS origin ({gh_origin}) without custom ports and cannot be imported for {}. Add a separately supplied Personal Access Token manually for custom-port endpoints.",
            srv.web
        ));
    }
    let args = vec![
        "auth".into(),
        "token".into(),
        "--hostname".into(),
        srv.host.clone(),
    ];
    let out = host::run_process("gh", &args, None).map_err(|e| e.to_string())?;
    if out.status != Some(0) {
        let msg = out.stderr.trim();
        return Err(if msg.is_empty() {
            format!("gh auth token failed for {} (not signed in?)", srv.host)
        } else {
            msg.to_owned()
        });
    }
    let token = out.stdout.trim();
    if token.is_empty() {
        return Err(format!("gh returned an empty token for {}", srv.host));
    }
    upsert_account(&gh_origin, Some(&format!("{} (gh)", srv.host)), token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn binds_tokens_strictly_by_origin() {
        let host = MockHost::install().with_capabilities(&["secrets", "storage"]);
        host.declare_secret("accounts/github-com");
        let acct = upsert_account("https://github.com", Some("Personal"), "ghp_test123").unwrap();
        assert_eq!(acct.id, "github-com");
        assert!(acct.has_token());

        let gh = git::parse_remote("https://github.com/acme/demo.git").unwrap();
        let resolved = resolve_auth(gh);
        assert!(resolved.has_auth());
        assert_eq!(
            resolved.auth_header_value().as_deref(),
            Some("Bearer {{secret:accounts/github-com}}")
        );

        // A different enterprise host must NOT receive the github.com token.
        let ghe = git::parse_remote("https://ghe.corp.example/acme/demo.git").unwrap();
        let ghe_resolved = resolve_auth(ghe);
        assert!(!ghe_resolved.has_auth());
        assert_eq!(ghe_resolved.auth_header_value(), None);
    }

    #[test]
    fn default_settings_token_only_binds_to_github_com() {
        let host = MockHost::install().with_capabilities(&["secrets", "storage"]);
        host.set_secret("token", "ghp_default");

        let gh = git::parse_remote("https://github.com/acme/demo.git").unwrap();
        assert_eq!(
            resolve_auth(gh).auth_header_value().as_deref(),
            Some("Bearer {{secret:token}}")
        );

        let ghe = git::parse_remote("https://ghe.example.com/acme/demo.git").unwrap();
        assert_eq!(resolve_auth(ghe).auth_header_value(), None);

        // Plain HTTP github.com must NEVER receive the https://github.com token.
        let plain_http = git::parse_remote("http://github.com/acme/demo.git").unwrap();
        assert_eq!(resolve_auth(plain_http).auth_header_value(), None);
    }

    #[test]
    fn gh_cli_import_preserves_exact_default_https_origin() {
        let host = MockHost::install().with_capabilities(&["secrets", "storage", "process:gh"]);
        host.declare_secret("accounts/ghe-example-com");
        let gh_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_ref = gh_calls.clone();
        host.on_process("gh", move |args, _| {
            calls_ref.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            assert_eq!(args, &["auth", "token", "--hostname", "ghe.example.com"]);
            Ok(openidea_plugin::ProcessOutput {
                status: Some(0),
                stdout: "ghp_enterprise_default_443\n".into(),
                stderr: String::new(),
            })
        });

        // Custom ports and plain HTTP must be rejected BEFORE invoking `gh`.
        for bad in [
            "https://ghe.example.com:8443",
            "https://github.com:8443",
            "http://ghe.example.com",
            "http://ghe.example.com:8080",
        ] {
            let err = import_token_from_gh_cli(bad).unwrap_err();
            assert!(
                !err.is_empty(),
                "expected rejection for gh CLI import on {bad}"
            );
        }
        assert_eq!(
            gh_calls.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "gh CLI must not be invoked for non-default ports or plain HTTP"
        );

        // Default HTTPS origin (explicit :443 canonicalizes to default) succeeds and binds strictly.
        let acct = import_token_from_gh_cli("https://ghe.example.com:443").unwrap();
        assert_eq!(acct.web, "https://ghe.example.com");
        assert_eq!(gh_calls.load(std::sync::atomic::Ordering::SeqCst), 1);

        let default_repo = git::parse_remote("https://ghe.example.com/acme/app.git").unwrap();
        assert_eq!(
            resolve_auth(default_repo).auth_header_value().as_deref(),
            Some("Bearer {{secret:accounts/ghe-example-com}}")
        );

        let alt_port_repo = git::parse_remote("https://ghe.example.com:8443/acme/app.git").unwrap();
        assert_eq!(
            resolve_auth(alt_port_repo).auth_header_value(),
            None,
            "token imported from gh CLI for default port must not authorize custom port 8443"
        );
    }

    #[test]
    fn rejects_plain_http_setup_and_ignores_legacy_http_accounts() {
        let host = MockHost::install().with_capabilities(&["secrets", "storage"]);
        host.declare_secret("accounts/ghe-local");
        let err = upsert_account("http://ghe.local:8080", Some("Insecure"), "ghp_secret").unwrap_err();
        assert!(err.contains("HTTPS"));

        // Even if a legacy plain-HTTP account exists in storage from an older release,
        // resolve_auth and auth_header_value must never emit a credential over HTTP.
        host.set_secret("accounts/ghe-local", "ghp_legacy_http");
        save_accounts(&[Account {
            id: "ghe-local".into(),
            label: "Legacy HTTP".into(),
            host: "ghe.local".into(),
            web: "http://ghe.local".into(),
        }])
        .unwrap();
        let http_remote = git::parse_remote("http://ghe.local/org/repo.git").unwrap();
        let resolved = resolve_auth(http_remote.clone());
        assert!(!resolved.has_auth());
        assert_eq!(resolved.auth_header_value(), None);

        // Even a manually forged Bound auth on an HTTP remote refuses to emit a header.
        let forged = ResolvedServer {
            remote: http_remote,
            auth: ServerAuth::Bound(TokenBinding {
                origin: "http://ghe.local".into(),
                secret_name: "accounts/ghe-local".into(),
                placeholder: "{{secret:accounts/ghe-local}}".into(),
            }),
            label: "forged".into(),
        };
        assert!(!forged.has_auth());
        assert_eq!(forged.auth_header_value(), None);
    }
}
