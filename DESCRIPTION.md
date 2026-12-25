# GitHub Plus

Complements OpenIDEA's built-in GitHub Pull Requests integration with the workflows GitHub developers use every day — zero feature overlap, zero `gh` CLI requirement (optional 1-click import if you already have `gh` signed in).

## Highlights

- **GitHub Issues Workbench**: Browse, filter (`open`/`closed`/`all`, assigned/created/mentioned, label), and search issues in the sidebar with open-count badge; open rich Markdown **Issue Detail** editor tabs with reactions, comments CRUD, inline labels/assignees editing, **Create Branch from Issue**, **Reference in Commit Message** (`Closes #N` / `Fixes #N`), and clickable `#N` editor hover cards. Create issues with a full form that auto-loads `.github/ISSUE_TEMPLATE/*`.
- **Notifications Inbox**: Live unread count badge, background polling, filters (unread/all, current repo/all repos, participating), mark read/done, mute/unsubscribe, and direct jump into Issue Detail tabs.
- **Releases & Discussions**: Expandable `Release → Assets` tree with download stats, rich Release Notes detail tab, **Create Release** with GitHub auto-generated release notes, draft publish/delete; plus **GitHub Discussions** browser with category, answered badge, upvotes, and rich Discussion Detail tab (with accepted answers).
- **Security Alerts & Branch Protection**: Inspect open **Dependabot**, **Code Scanning** (click to jump straight to the exact local file & line!), and **Secret Scanning** alerts, plus **Protected Branches** rules directly in the Workflows & Ops tree or via quick pick.
- **Actions Workflow Studio & YAML Intelligence**:
  - Manually trigger `workflow_dispatch` with **typed input prompts parsed directly from `.github/workflows/*.yml`** (`choice`, `boolean`, defaults, required checks).
  - Cancel running workflow runs, re-run failed jobs, enable/disable workflows, inspect **Environments**, clean up stale **Actions Caches**, manage **Actions Variables** (CRUD), and view **Secrets** names.
  - Static & security linter + **Before-Commit Check** for `.github/workflows/*.yml` (detects shell script injection via untrusted `${{ github.event.* }}` in `run:`, outdated v1–v3 actions, unpinned `@main`/`@master` refs, broken `needs:` dependencies, missing `runs-on:`, and YAML tabs), plus context-aware YAML completion (including dynamic `needs:` job IDs and `inputs.*`), **Go-to-Definition** (jump to upstream jobs & local `./.github/...` workflows/actions), hover docs, and left-edge **Dispatch / View Log** hover actions.
- **Editor & Git Log Productivity**: **Open Pull Request for Current Line** (editor Git blame → commit → PR), **Show Associated Pull Requests** in Git Log context menu, and **Show Code Owners for Current File** (`CODEOWNERS` rule lookup).
- **9 AI Agent MCP Tools**: `search_github_issues`, `get_github_issue`, `get_pr_review_context`, `add_pr_draft_review_comment` (saves AI review comments as unpublished Pending Draft Reviews), `get_failed_workflow_log`, `list_notifications`, `list_releases`, `list_security_alerts`, and `list_discussions`.
- **Accounts Dashboard, Search Everywhere & GitHub Enterprise**: Live **Accounts & Servers Dashboard** tab for unlimited GitHub.com & GitHub Enterprise Server hosts with origin-bound OS keychain tokens, plus Search Everywhere across Issues, Releases, and Discussions.
