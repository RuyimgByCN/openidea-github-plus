# GitHub Plus for OpenIDEA

**GitHub Plus** (`ruyimg.github-plus`, OpenIDEA Plugin API 1.26) complements OpenIDEA's built-in GitHub Pull Requests integration with **Issues**, **Notifications**, **Releases**, **Discussions**, **Security Alerts**, **Branch Protection**, **Actions Workflow Studio** (`workflow_dispatch`, caches/variables/environments, static & security YAML linter, completion, Go-to-Definition), **CODEOWNERS & blame-to-PR**, a live **Accounts & Servers Dashboard**, and **9 AI Agent MCP tools**.

## Why GitHub Plus?

OpenIDEA already provides native GitHub Pull Request review, cloning, gist creation, and basic Actions run viewing. **GitHub Plus** intentionally avoids duplicating those features and focuses strictly on the missing daily workflows:

1. **Issues Workbench**:
   - Filterable Issues sidebar (`open` / `closed` / `all`, `assigned` / `created` / `mentioned`, labels, keyword search) with live open badge.
   - Rich **Issue Detail** editor tab (`webTabs`) with safe DOM-based Markdown rendering, Emoji reactions, comments create/edit/delete, label & assignee pickers, close reason (`completed` / `not_planned`), **Create Branch from Issue**, and **Reference in Commit Message** (`Closes #N` / `Fixes #N` / `Resolves #N` / `Refs #N`).
   - Full **New Issue** form (`webTabs`) that automatically loads `.github/ISSUE_TEMPLATE/*.md` and `*.yml`.
   - Clickable `#123` reference cards inside open editors.
2. **Notifications Inbox**:
   - Unread count badge and status bar indicator (`GH+ · N unread`), optional background polling, filters (unread vs all, current repo vs all repos, participating), mark read/done, mute thread, and mark all read.
3. **Releases & Discussions**:
   - Expandable `Release → Assets` tree with formatted asset sizes and download counts, rich Release Detail tab, **Create Release** with GitHub's `POST /releases/generate-notes` auto-generation, draft publish, and delete.
   - **GitHub Discussions** browser (GraphQL) with category, upvote count, answered indicator, and rich Discussion Detail tab highlighting accepted answers.
4. **Security Alerts & Governance**:
   - View open **Dependabot**, **Code Scanning** (click any alert to open the exact file and line in OpenIDEA), and **Secret Scanning** alerts inside **Workflows & Ops** or via `GitHub Plus: Show Security Alerts`.
   - Inspect **Protected Branches** rules (required approvals, CODEOWNERS enforcement, status checks, force-push policy).
5. **Actions Workflow Studio & `.github/workflows/*.yml` Intelligence**:
   - **Dispatch workflows** (`workflow_dispatch`) with automatic prompts for every input declared in `.github/workflows/*.yml` (including `choice` pickers, `boolean` toggles, descriptions, and defaults).
   - **Cancel** active workflow runs, re-run failed jobs, enable/disable workflows, view latest job logs, inspect **Environments**, delete stale **Actions Caches**, CRUD **Actions Variables**, and list **Secret** names.
   - **Static & Security Linter** (`diagnostics.publish` on open/save + **Before-Commit Check** `github-workflow-lint`): catches untrusted `${{ github.event.* }}` script injection in `run:`, outdated official actions (`@v1`–`@v3`), unpinned `@main`/`@master` refs, invalid `needs:` targets, missing `runs-on:`, and YAML tabs.
   - **YAML Completion, Go-to-Definition, Hover Docs & Left-Edge Hover Actions**: completes workflow keys, triggers, runners, popular actions, dynamic `needs:` job IDs, dynamic `${{ inputs.* }}`, `${{ github.* }}` / `${{ runner.* }}` contexts, and expression functions; `Cmd/Ctrl+Click` jumps from `needs:` to job definitions and from local `uses: ./.github/...` to local reusable workflows/composite actions.
6. **Editor & Git Log Productivity**:
   - **Open Pull Request for Current Line** (editor context menu): runs Git blame on the active line and opens the PR(s) associated with that commit.
   - **Show Associated Pull Requests for Commit** (`git.log.context` menu).
   - **Show Code Owners for Current File** (`editor.context` menu): evaluates `.github/CODEOWNERS`, `CODEOWNERS`, or `docs/CODEOWNERS` using GitHub's last-matching-rule semantics.
7. **9 AI Agent MCP Tools**:
   - `search_github_issues` (read-only)
   - `get_github_issue` (read-only)
   - `get_pr_review_context` (read-only)
   - `add_pr_draft_review_comment` (saves AI review feedback as an unpublished **Pending** PR review draft)
   - `get_failed_workflow_log` (read-only)
   - `list_notifications` (read-only)
   - `list_releases` (read-only)
   - `list_security_alerts` (read-only)
   - `list_discussions` (read-only)
8. **Accounts & Servers Dashboard & Search Everywhere**:
   - Interactive **Accounts & Servers Dashboard** (`webTabs`) managing `github.com` and GitHub Enterprise Server instances via OS keychain (`secretGroups`) with strict origin binding — no `gh` CLI required, plus an optional 1-click **Import Token from `gh` CLI** helper.
   - Search Issues, Releases, and Discussions directly from OpenIDEA's **Search Everywhere**.

## Permissions & Capabilities

### Required

- `net:api.github.com`: Calls GitHub REST & GraphQL APIs for issues, notifications, releases, discussions, security alerts, workflows, environments, caches, variables, and MCP tools.
- `secrets`: Stores personal access tokens securely in the OS keychain and injects them into `Authorization: Bearer {{secret:...}}` headers. The plugin never reads secrets back and strictly binds each token to its canonical origin.
- `storage`: Stores non-secret account metadata (host/label), remote choices, and view filter state.
- `vcs.read`: Reads Git remotes, current branch, line blame, Git Log commit context, and pending commit drafts.
- `project.read`: Reads `.github/workflows/*.yml` (linting, Go-to-Definition, `workflow_dispatch` inputs), `.github/ISSUE_TEMPLATE/*`, and `CODEOWNERS`.
- `editor.read`: Reads the focused editor to decorate `#N` issue references, provide workflow YAML completions/definitions, and look up blame/CODEOWNERS for the active line/file.

### Optional

- `net:*.githubusercontent.com`: Follows GitHub Actions job log download redirects served from `actions.githubusercontent.com`.
- `net:*.blob.core.windows.net`: Follows GitHub Actions job log download redirects served from Azure Blob Storage.
- `net:ask`: Connects to additional GitHub Enterprise Server hosts added via **Accounts & Servers Dashboard** / **Manage Accounts** (OpenIDEA prompts once per host).
- `net:setting:enterpriseHost`: Connects over HTTPS to the GitHub Enterprise Server URL configured in **Settings › Plugins › GitHub Plus** (plain HTTP is rejected for credentialed requests).
- `process:gh`: Runs `gh auth token --hostname <host>` only when you explicitly invoke **Import Token from gh CLI** for the default HTTPS origin (`https://<host>` without custom ports); the token is saved straight into OpenIDEA's OS keychain. Everything works without `gh` if declined.
- `process:git`: Runs `git checkout -b <branch>` (with validated branch names) only when you invoke **Create Branch from Issue**.
- `vcs.write`: Appends selected issue references (`Closes #N`, `Fixes #N`, `Refs #N`) to the pending commit message.
- `clipboard`: Copies links for issues, notifications, releases, discussions, and workflow runs.
- `events`: Runs automatic workflow YAML diagnostics on open/save, updates `#N` editor reference cards, handles log tab actions, refreshes the status bar menu, and polls unread notifications.

## Build & Test

```sh
cargo test
./build.sh
openidea-plugin check .
```

The vendored SDK in `vendor/openidea-plugin` targets OpenIDEA Plugin API 1.26.0.
