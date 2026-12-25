# Changelog

## 0.1.3

- **Preserve credential origin during `gh` CLI import**: Restricted **Import Token from `gh` CLI** (`import_token_from_gh_cli`) to the exact default HTTPS origin (`https://<host>`, port 443) represented by `gh auth token --hostname <host>`. Non-default ports (e.g. `https://ghe.example.com:8443`) are rejected before invoking `gh` and require a separately supplied Personal Access Token.
- **Require HTTPS for all PAT-authenticated requests**: Rejected plain HTTP origins in account setup, `enterpriseHost` parsing, Test Connection, REST (`api::send`), GraphQL (`api::send_graphql`), and legacy stored account resolution; removed the `net.http:setting:enterpriseHost` capability from `plugin.toml`; scoped `graphql_endpoint` strictly to `https://github.com`.

## 0.1.2

- **UTF-8 / UTF-16 editor safety**: Convert OpenIDEA UTF-16 `Position.character` columns safely to UTF-8 byte indices (and back) across workflow completion, hover, Go-to-Definition, diagnostics, and `#N` reference decorations, eliminating potential panics and column misalignment on lines with Chinese characters or emoji.
- **Expression completion accuracy**: Scope `${{ ... }}` context completions (`github.`, `inputs.`, `needs.`, `runner.`) to the trailing token so compound expressions like `${{ github.event_name == 'push' && inputs. }}` suggest the right context.
- **WebTab state reliability**: Reset the New Issue submit button and surface an error banner if repository resolution fails on submit; fix configured instance count and stale banner clearing in the Accounts & Servers dashboard.

## 0.1.1

- **Security hardening**: Reject RFC 1123-invalid host labels starting/ending with `-` (preventing flag injection into `gh --hostname`), require strict canonical origin match (`https://github.com` only) for the default Settings token, and only map `https://github.com` to `https://api.github.com`.
- **Context menu & selection fixes**: Honor right-clicked `viewItem.context` item keys (`arg`) across Issues, Notifications, Releases, Workflows, Runs, and Caches; track the most recently selected item across views so **Open in Browser** / **Copy Link** always target the active item; scope Releases & Workflows context menus with `viewItemKind` `when` clauses.
- **UX & resilience**: Surface API error banners for reaction/label/assignee/edit actions in the Detail tab; open Discussion notifications directly inside the Discussion Detail tab; cap per-branch protection detail requests to avoid timeouts on repos with many protected branches; stop matching URL fragments (`https://.../#123`) as `#N` issue decorations.

## 0.1.0

- Initial release of **GitHub Plus** (`ruyimg.github-plus`) for OpenIDEA (Plugin API 1.26).
- **Issues Workbench**: List, filter, search, rich Issue Detail tab, New Issue form with `.github/ISSUE_TEMPLATE/*`, reactions, branch creation, commit message `#N` insertion, and `#N` editor reference decorations.
- **Notifications Inbox**: Unread badge, background polling, repository/participating filters, mark read/done, and mute actions.
- **Releases & Discussions**: Expandable Release assets tree, Release Detail tab, auto-generated release notes, draft publish/delete, plus GitHub Discussions browser and rich Discussion Detail tab (highlighting accepted answers).
- **Security Alerts & Governance**: Open Dependabot, Code Scanning (click to open exact file & line), and Secret Scanning alerts, plus Protected Branches rule viewer.
- **Actions Workflow Studio & YAML Intelligence**: `workflow_dispatch` with dynamic YAML input prompts, cancel run, re-run failed jobs, enable/disable workflow, environments, caches cleanup, Actions variables CRUD, secret names listing, static & security linter (open/save + before-commit check), dynamic `needs:`/`inputs.` YAML completion, Go-to-Definition for job refs & local `./.github/...` workflows/actions, hover docs, and left-edge HoverActions.
- **Editor & Git Log Productivity**: Open Pull Request for Current Line (Git blame → PR), Git Log commit associated PRs, and `CODEOWNERS` lookup for the current file.
- **9 AI Agent MCP Tools** & **Search Everywhere** integration (Issues, Releases, Discussions).
- **Accounts & Servers Dashboard**: Live WebTab for GitHub.com & GitHub Enterprise Server keychain credentials + optional `gh` CLI token import, with full English & Simplified Chinese (`zh-CN`) localization.
