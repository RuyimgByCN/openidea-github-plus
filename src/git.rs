//! Git remote URL parsing, GitHub / GitHub Enterprise origin canonicalization,
//! safe git ref validation, and web URL builders.

use openidea_plugin::host::Project;

/// A GitHub (or GitHub Enterprise Server) repository identified from a Git remote or setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteRepo {
    /// Lowercase host name without port, e.g. `github.com` or `ghe.example.com`.
    pub host: String,
    /// Repository owner/org, e.g. `l0ng-ai`. Empty when representing a bare server origin.
    pub owner: String,
    /// Repository name, e.g. `openidea`. Empty when representing a bare server origin.
    pub repo: String,
    /// Canonical web origin (`https://github.com` or `https://ghe.example.com[:port]`), no trailing slash.
    pub web: String,
    /// Canonical REST API base (`https://api.github.com` or `https://ghe.example.com[:port]/api/v3`), no trailing slash.
    pub api_base: String,
}

impl RemoteRepo {
    pub fn full_name(&self) -> String {
        if self.owner.is_empty() || self.repo.is_empty() {
            String::new()
        } else {
            format!("{}/{}", self.owner, self.repo)
        }
    }
}

/// Computes the GitHub REST API base URL from a canonical web origin and lowercase host.
pub fn api_base_for_origin(web: &str, host: &str) -> String {
    if host.eq_ignore_ascii_case("github.com") && web.eq_ignore_ascii_case("https://github.com") {
        "https://api.github.com".into()
    } else {
        format!("{}/api/v3", web.trim_end_matches('/'))
    }
}

/// Normalizes an HTTP(S) origin into `(scheme, lowercase_host, canonical_origin)`.
/// Default ports (`:443` for https, `:80` for http) are omitted.
pub fn normalize_origin(raw: &str) -> Option<(String, String, String)> {
    let trimmed = raw.trim().trim_end_matches('/');
    let (scheme, rest) = trimmed.split_once("://")?;
    let scheme_lower = scheme.to_ascii_lowercase();
    if scheme_lower != "https" && scheme_lower != "http" {
        return None;
    }
    if rest.is_empty()
        || rest.contains('/')
        || rest.contains('\\')
        || rest.contains('@')
        || rest.contains('?')
        || rest.contains('#')
        || rest.chars().any(char::is_whitespace)
    {
        return None;
    }
    let (host_raw, port_opt) = if let Some(idx) = rest.rfind(':') {
        let port_str = &rest[idx + 1..];
        if port_str.is_empty()
            || port_str.starts_with('0')
            || !port_str.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let port: u16 = port_str.parse().ok()?;
        if port == 0 {
            return None;
        }
        (&rest[..idx], Some(port))
    } else {
        (rest, None)
    };
    let host = host_raw.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty()
        || host.len() > 253
        || !host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return None;
    }
    let default_port = if scheme_lower == "https" { 443 } else { 80 };
    let canonical = match port_opt {
        Some(p) if p != default_port => format!("{scheme_lower}://{host}:{p}"),
        _ => format!("{scheme_lower}://{host}"),
    };
    Some((scheme_lower, host, canonical))
}

/// Returns true if `raw` is a valid canonicalizable `https://` origin.
pub fn is_https_origin(raw: &str) -> bool {
    normalize_origin(raw).is_some_and(|(scheme, _, _)| scheme == "https")
}

/// Normalizes a required HTTPS origin into `(lowercase_host, canonical_https_origin)`.
/// Rejects plain HTTP origins with an actionable message prompting the user to configure HTTPS.
pub fn normalize_https_origin(raw: &str) -> Result<(String, String), String> {
    match normalize_origin(raw) {
        Some((scheme, host, canonical)) if scheme == "https" => Ok((host, canonical)),
        Some((scheme, _, _)) if scheme == "http" => Err(
            "Plain HTTP GitHub Enterprise URLs are not supported because personal access tokens require HTTPS. Configure the https:// endpoint instead (e.g. https://github.example.com)."
                .to_owned(),
        ),
        _ => Err(
            "GitHub Enterprise URL must be an https:// origin without a path or credentials (e.g. https://github.example.com)."
                .to_owned(),
        ),
    }
}

/// Returns true if two origin URLs match in scheme, host, and effective port.
pub fn same_origin(a: &str, b: &str) -> bool {
    match (normalize_origin(a), normalize_origin(b)) {
        (Some((_, _, ca)), Some((_, _, cb))) => ca == cb,
        _ => false,
    }
}

/// Parses a GitHub or GitHub Enterprise git remote URL:
/// - `https://github.com/owner/repo.git`
/// - `http://ghe.local:8080/owner/repo`
/// - `git@github.com:owner/repo.git`
/// - `ssh://git@ghe.example.com:2222/owner/repo.git`
pub fn parse_remote(url: &str) -> Option<RemoteRepo> {
    let trimmed = url.trim().trim_end_matches('/');
    let trimmed = trimmed.strip_suffix(".git").unwrap_or(trimmed);

    // SCP-like SSH: git@github.com:owner/repo
    if !trimmed.contains("://")
        && let Some((user, rest)) = trimmed.split_once('@')
        && !user.is_empty()
        && !user.contains('/')
        && !user.chars().any(char::is_whitespace)
        && let Some((host, path)) = rest.split_once(':')
    {
        return build_repo(host, path, "https", None);
    }

    let (scheme, rest) = trimmed.split_once("://")?;
    let scheme_lower = scheme.to_ascii_lowercase();
    if scheme_lower != "https" && scheme_lower != "http" && scheme_lower != "ssh" {
        return None;
    }
    let rest = rest.split('@').next_back()?;
    let (hostport, path) = rest.split_once('/')?;
    if scheme_lower == "ssh" {
        let host = hostport.split(':').next()?;
        return build_repo(host, path, "https", None);
    }
    let (_, host, web) = normalize_origin(&format!("{scheme_lower}://{hostport}"))?;
    let (owner, repo) = split_owner_repo(path)?;
    let api_base = api_base_for_origin(&web, &host);
    Some(RemoteRepo {
        host,
        owner,
        repo,
        web,
        api_base,
    })
}

fn build_repo(host: &str, path: &str, scheme: &str, port: Option<u16>) -> Option<RemoteRepo> {
    let origin_raw = match port {
        Some(p) => format!("{scheme}://{host}:{p}"),
        None => format!("{scheme}://{host}"),
    };
    let (_, clean_host, web) = normalize_origin(&origin_raw)?;
    let (owner, repo) = split_owner_repo(path)?;
    let api_base = api_base_for_origin(&web, &clean_host);
    Some(RemoteRepo {
        host: clean_host,
        owner,
        repo,
        web,
        api_base,
    })
}

fn split_owner_repo(path: &str) -> Option<(String, String)> {
    let clean = path.trim().trim_matches('/');
    if clean.is_empty() || clean.chars().any(char::is_whitespace) {
        return None;
    }
    let mut parts = clean.split('/');
    let owner = parts.next()?.trim();
    let repo = parts.next()?.trim();
    // GitHub repositories always have exactly two path components: owner/repo.
    if owner.is_empty() || repo.is_empty() || parts.next().is_some() {
        return None;
    }
    Some((owner.to_owned(), repo.to_owned()))
}

/// Parses an enterprise host setting into a bare `RemoteRepo` server descriptor.
/// Empty input resolves to `https://github.com` (`https://api.github.com`).
pub fn server_from_setting(raw: Option<&str>) -> Result<RemoteRepo, String> {
    let raw = raw.unwrap_or("").trim().trim_end_matches('/');
    if raw.is_empty() {
        return Ok(RemoteRepo {
            host: "github.com".into(),
            owner: String::new(),
            repo: String::new(),
            web: "https://github.com".into(),
            api_base: "https://api.github.com".into(),
        });
    }
    let (host, web) = normalize_https_origin(raw)?;
    let api_base = api_base_for_origin(&web, &host);
    Ok(RemoteRepo {
        host,
        owner: String::new(),
        repo: String::new(),
        web,
        api_base,
    })
}

/// Parses a GitHub issue or pull request URL such as `https://github.com/owner/repo/issues/42`.
pub fn parse_issue_url(url: &str) -> Option<(RemoteRepo, u64)> {
    let trimmed = url.trim().split(['#', '?']).next()?;
    let (scheme, rest) = trimmed.split_once("://")?;
    let (hostport, path) = rest.split_once('/')?;
    let (_, host, web) = normalize_origin(&format!("{scheme}://{hostport}"))?;
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    if parts.len() < 4 {
        return None;
    }
    let kind = parts[2];
    if kind != "issues" && kind != "pull" {
        return None;
    }
    let number = parts[3].parse::<u64>().ok()?;
    if number == 0 || parts[0].is_empty() || parts[1].is_empty() {
        return None;
    }
    let api_base = api_base_for_origin(&web, &host);
    Some((
        RemoteRepo {
            host,
            owner: parts[0].to_owned(),
            repo: parts[1].to_owned(),
            web,
            api_base,
        },
        number,
    ))
}

/// Validates a git branch or tag name so it is safe to pass as a single argument to `git`.
pub fn safe_ref(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('-')
        && !name.starts_with('/')
        && !name.ends_with('/')
        && !name.ends_with(".lock")
        && !name.contains("//")
        && !name.contains("..")
        && !name.contains("@{")
        && !name.contains('\\')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
}

/// Generates a clean, valid branch name from an issue number and title, e.g. `issue-42-fix-login`.
pub fn issue_branch_slug(number: u64, title: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 40 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        format!("issue-{number}")
    } else {
        format!("issue-{number}-{slug}")
    }
}

/// Percent-encodes a single URL path or query component (RFC 3986 unreserved characters kept raw).
pub fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

pub fn issue_url(remote: &RemoteRepo, number: u64) -> String {
    format!("{}/{}/{}/issues/{number}", remote.web, remote.owner, remote.repo)
}

pub fn workflow_url(remote: &RemoteRepo, workflow_file: &str) -> String {
    let file = workflow_file.rsplit('/').next().unwrap_or(workflow_file);
    format!(
        "{}/{}/{}/actions/workflows/{}",
        remote.web,
        remote.owner,
        remote.repo,
        encode_component(file)
    )
}

/// Runs `git checkout -b <branch>` in the project using the optional `process:git` capability.
pub fn create_and_checkout_branch(project: &Project, branch: &str) -> Result<(), String> {
    if !safe_ref(branch) {
        return Err(format!("Invalid Git branch name: {branch}"));
    }
    let args = vec!["checkout".into(), "-b".into(), branch.to_owned()];
    let out = project.run_process("git", &args, None).map_err(|e| e.to_string())?;
    if out.status == Some(0) {
        Ok(())
    } else {
        let msg = if out.stderr.trim().is_empty() {
            out.stdout.trim()
        } else {
            out.stderr.trim()
        };
        Err(if msg.is_empty() {
            format!("git checkout -b {branch} exited with status {:?}", out.status)
        } else {
            msg.to_owned()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_and_enterprise_remotes() {
        let https = parse_remote("https://github.com/l0ng-ai/openidea.git").unwrap();
        assert_eq!(https.host, "github.com");
        assert_eq!(https.owner, "l0ng-ai");
        assert_eq!(https.repo, "openidea");
        assert_eq!(https.web, "https://github.com");
        assert_eq!(https.api_base, "https://api.github.com");

        let scp = parse_remote("git@github.com:RuyimgByCN/openidea-gitlab.git").unwrap();
        assert_eq!(scp.full_name(), "RuyimgByCN/openidea-gitlab");
        assert_eq!(scp.api_base, "https://api.github.com");

        let ghe_ssh = parse_remote("ssh://git@ghe.corp.internal:2222/team/service.git").unwrap();
        assert_eq!(ghe_ssh.host, "ghe.corp.internal");
        assert_eq!(ghe_ssh.web, "https://ghe.corp.internal");
        assert_eq!(ghe_ssh.api_base, "https://ghe.corp.internal/api/v3");

        let ghe_port = parse_remote("https://ghe.local:8443/org/app/").unwrap();
        assert_eq!(ghe_port.web, "https://ghe.local:8443");
        assert_eq!(ghe_port.api_base, "https://ghe.local:8443/api/v3");

        // Rejects nested GitLab-style subgroups (> 2 segments) or bare hosts.
        assert!(parse_remote("https://gitlab.com/group/sub/repo.git").is_none());
        assert!(parse_remote("https://github.com/only-owner").is_none());
        assert!(parse_remote("https://github.com").is_none());
    }

    #[test]
    fn validates_origins_refs_and_slugs() {
        assert!(same_origin("https://github.com:443", "https://GITHUB.COM/"));
        assert!(same_origin("http://ghe.local:80", "http://ghe.local"));
        assert!(!same_origin("http://github.com", "https://github.com"));
        assert!(!same_origin("https://ghe.local:8443", "https://ghe.local"));
        assert!(normalize_origin("https://--evil.example.com").is_none());
        assert!(normalize_origin("https://bad-.example.com").is_none());
        assert!(normalize_origin("https://ghe.local\\@evil.com").is_none());
        assert!(normalize_origin("https://ghe.local:0443").is_none());
        assert!(is_https_origin("https://github.com"));
        assert!(!is_https_origin("http://github.com"));
        assert!(server_from_setting(Some("http://ghe.local")).is_err());
        assert!(server_from_setting(Some("http://ghe.local:8080")).is_err());
        assert_eq!(
            server_from_setting(Some("https://ghe.local:443/")).unwrap().web,
            "https://ghe.local"
        );
        assert_eq!(
            server_from_setting(Some("https://ghe.local:8443")).unwrap().web,
            "https://ghe.local:8443"
        );

        assert!(safe_ref("issue-42-fix-timeout"));
        assert!(!safe_ref("-bad") && !safe_ref("a..b") && !safe_ref("a b") && !safe_ref("x.lock"));

        assert_eq!(
            issue_branch_slug(42, "Fix: Login Timeout (v2)!"),
            "issue-42-fix-login-timeout-v2"
        );
        assert_eq!(issue_branch_slug(7, "中文标题"), "issue-7");
    }

    #[test]
    fn parses_issue_and_pr_urls() {
        let (repo, num) = parse_issue_url("https://github.com/acme/demo/issues/123#issuecomment-1").unwrap();
        assert_eq!(repo.full_name(), "acme/demo");
        assert_eq!(num, 123);

        let (repo2, num2) = parse_issue_url("https://ghe.example.com/org/app/pull/88?w=1").unwrap();
        assert_eq!(repo2.api_base, "https://ghe.example.com/api/v3");
        assert_eq!(num2, 88);
    }

    #[test]
    fn builds_urls_and_encodes_components() {
        let r = parse_remote("https://github.com/acme/demo.git").unwrap();
        assert_eq!(issue_url(&r, 5), "https://github.com/acme/demo/issues/5");
        assert_eq!(
            workflow_url(&r, ".github/workflows/ci.yml"),
            "https://github.com/acme/demo/actions/workflows/ci.yml"
        );
        assert_eq!(encode_component("v1.0.0+build 1"), "v1.0.0%2Bbuild%201");
    }
}
