//! Editor-integrated GitHub intelligence:
//! - `.github/workflows/*.yml` structural & security static linter (`diagnostics.publish` + before-commit check)
//! - `workflow_dispatch` input definition parser for dynamic trigger prompts
//! - Context-aware YAML completion (`Providers`), Hover documentation (`HoverProvider`), and
//!   left-edge `HoverActions` (Run Workflow / View Job Log)
//! - `#123` issue reference actionable decorations in open editors
//! - `.github/ISSUE_TEMPLATE/*` workspace template loader

use std::collections::{HashMap, HashSet};

use openidea_plugin::host::Project;
use openidea_plugin::hover::Hover;
use openidea_plugin::providers::{CompletionItem, CompletionKind, Document};
use openidea_plugin::{
    ActionableDecoration, CardAction, Diagnostic, HoverAction, Location, Position, Range, Severity,
};
use serde::{Deserialize, Serialize};

use crate::git::{self, RemoteRepo};

pub const REF_DECORATION_SET: &str = "github-plus-refs";

const VALID_TOP_KEYS: &[&str] = &[
    "name",
    "run-name",
    "on",
    "true", // YAML 1.1 alias sometimes used by parsers for `on`
    "permissions",
    "env",
    "defaults",
    "concurrency",
    "jobs",
];

const UNTRUSTED_EXPR_PREFIXES: &[&str] = &[
    "github.event.issue.title",
    "github.event.issue.body",
    "github.event.pull_request.title",
    "github.event.pull_request.body",
    "github.event.comment.body",
    "github.event.review.body",
    "github.event.review_comment.body",
    "github.event.discussion.title",
    "github.event.discussion.body",
    "github.event.head_commit.message",
    "github.event.head_commit.author.name",
    "github.event.commits",
    "github.head_ref",
];

const OUTDATED_ACTIONS: &[(&str, &str)] = &[
    ("actions/checkout@v1", "actions/checkout@v4"),
    ("actions/checkout@v2", "actions/checkout@v4"),
    ("actions/checkout@v3", "actions/checkout@v4"),
    ("actions/setup-node@v1", "actions/setup-node@v4"),
    ("actions/setup-node@v2", "actions/setup-node@v4"),
    ("actions/setup-node@v3", "actions/setup-node@v4"),
    ("actions/setup-java@v1", "actions/setup-java@v4"),
    ("actions/setup-java@v2", "actions/setup-java@v4"),
    ("actions/setup-java@v3", "actions/setup-java@v4"),
    ("actions/setup-python@v1", "actions/setup-python@v5"),
    ("actions/setup-python@v2", "actions/setup-python@v5"),
    ("actions/setup-python@v3", "actions/setup-python@v5"),
    ("actions/setup-python@v4", "actions/setup-python@v5"),
    ("actions/cache@v1", "actions/cache@v4"),
    ("actions/cache@v2", "actions/cache@v4"),
    ("actions/cache@v3", "actions/cache@v4"),
    ("actions/upload-artifact@v1", "actions/upload-artifact@v4"),
    ("actions/upload-artifact@v2", "actions/upload-artifact@v4"),
    ("actions/upload-artifact@v3", "actions/upload-artifact@v4"),
    ("actions/download-artifact@v1", "actions/download-artifact@v4"),
    ("actions/download-artifact@v2", "actions/download-artifact@v4"),
    ("actions/download-artifact@v3", "actions/download-artifact@v4"),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchInput {
    pub name: String,
    pub description: String,
    pub required: bool,
    pub default: String,
    pub input_type: String,
    pub options: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedJob {
    pub id: String,
    pub start_line: u32,
    pub end_line: u32,
    pub has_runs_on: bool,
    pub has_uses: bool,
    pub has_steps: bool,
    pub needs: Vec<(String, u32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedWorkflow {
    pub name: Option<String>,
    pub has_on: bool,
    pub on_line: Option<u32>,
    pub dispatch_line: Option<u32>,
    pub dispatch_inputs: Vec<DispatchInput>,
    pub has_jobs: bool,
    pub top_keys: Vec<(String, u32)>,
    pub jobs: Vec<ParsedJob>,
}

pub fn is_workflow_path(path: &str) -> bool {
    let norm = path.replace('\\', "/");
    let lower = norm.to_ascii_lowercase();
    (lower.contains("/.github/workflows/") || lower.starts_with(".github/workflows/"))
        && (lower.ends_with(".yml") || lower.ends_with(".yaml"))
}

pub fn workflow_file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

/// Converts a 0-based UTF-16 column offset (OpenIDEA/LSP `Position.character`) into a valid
/// UTF-8 byte offset within `line`, safely clamped to a char boundary (never panics).
fn utf16_col_to_byte(line: &str, utf16_col: u32) -> usize {
    let mut u16_pos = 0u32;
    for (byte_idx, ch) in line.char_indices() {
        let len16 = ch.len_utf16() as u32;
        if u16_pos + len16 > utf16_col {
            return byte_idx;
        }
        u16_pos += len16;
    }
    line.len()
}

/// Converts a UTF-8 byte offset (assumed on or clamped to a char boundary) into a 0-based UTF-16 column.
fn byte_to_utf16_col(line: &str, byte_idx: usize) -> u32 {
    let clamped = byte_idx.min(line.len());
    let mut u16_pos = 0u32;
    for (idx, ch) in line.char_indices() {
        if idx >= clamped {
            break;
        }
        u16_pos += ch.len_utf16() as u32;
    }
    u16_pos
}

fn leading_spaces(line: &str) -> usize {
    line.bytes().take_while(|&b| b == b' ').count()
}

fn strip_yaml_comment(s: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'#' if !in_single && !in_double && (i == 0 || bytes[i - 1].is_ascii_whitespace()) => {
                return &s[..i];
            }
            _ => {}
        }
    }
    s
}

fn unquote_yaml(s: &str) -> String {
    let t = strip_yaml_comment(s).trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].to_owned()
    } else {
        t.to_owned()
    }
}

fn parse_key_val(trimmed: &str) -> Option<(&str, &str)> {
    let trimmed = trimmed.strip_prefix("- ").unwrap_or(trimmed);
    let (k, v) = trimmed.split_once(':')?;
    let key = k.trim().trim_matches('"').trim_matches('\'');
    if key.is_empty() || key.contains(' ') {
        return None;
    }
    Some((key, v.trim()))
}

/// Parses a GitHub Actions workflow YAML file for jobs, `needs`, and `workflow_dispatch.inputs`.
pub fn parse_workflow(text: &str) -> ParsedWorkflow {
    let lines: Vec<&str> = text.lines().collect();
    let mut wf = ParsedWorkflow::default();

    // First pass: collect top-level sections.
    let mut top_sections: Vec<(String, u32, usize)> = Vec::new();
    for (idx, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" || trimmed == "..." {
            continue;
        }
        if raw.starts_with(' ') || raw.starts_with('\t') {
            continue;
        }
        if let Some((key, val)) = parse_key_val(trimmed) {
            wf.top_keys.push((key.to_owned(), idx as u32));
            top_sections.push((key.to_owned(), idx as u32, idx));
            match key {
                "name" if wf.name.is_none() => {
                    let v = unquote_yaml(val);
                    if !v.is_empty() {
                        wf.name = Some(v);
                    }
                }
                "on" | "true" => {
                    wf.has_on = true;
                    wf.on_line = Some(idx as u32);
                    if val.contains("workflow_dispatch") {
                        wf.dispatch_line = Some(idx as u32);
                    }
                }
                "jobs" => {
                    wf.has_jobs = true;
                }
                _ => {}
            }
        }
    }

    // Parse `on:` block for `workflow_dispatch` and its `inputs`.
    if let Some(pos) = top_sections.iter().position(|(k, _, _)| k == "on" || k == "true") {
        let start = top_sections[pos].2 + 1;
        let end = top_sections
            .get(pos + 1)
            .map(|(_, _, idx)| *idx)
            .unwrap_or(lines.len());
        parse_on_section(&lines, start, end, &mut wf);
    }

    // Parse `jobs:` block.
    if let Some(pos) = top_sections.iter().position(|(k, _, _)| k == "jobs") {
        let start = top_sections[pos].2 + 1;
        let end = top_sections
            .get(pos + 1)
            .map(|(_, _, idx)| *idx)
            .unwrap_or(lines.len());
        parse_jobs_section(&lines, start, end, &mut wf);
    }

    wf
}

fn parse_on_section(lines: &[&str], start: usize, end: usize, wf: &mut ParsedWorkflow) {
    let mut dispatch_indent: Option<usize> = None;
    let mut inputs_indent: Option<usize> = None;
    let mut current_input_indent: Option<usize> = None;
    let mut in_options = false;
    let mut options_indent: usize = 0;

    for (offset, raw) in lines[start..end].iter().enumerate() {
        let line_no = (start + offset) as u32;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = leading_spaces(raw);

        // Single-line list item `- workflow_dispatch` under `on:`
        if trimmed == "- workflow_dispatch" || trimmed == "workflow_dispatch:" {
            wf.dispatch_line = Some(line_no);
            dispatch_indent = Some(indent);
            inputs_indent = None;
            current_input_indent = None;
            in_options = false;
            continue;
        }

        if let Some(d_indent) = dispatch_indent {
            if indent <= d_indent {
                dispatch_indent = None;
                inputs_indent = None;
                current_input_indent = None;
                in_options = false;
                continue;
            }
            if in_options {
                if indent > options_indent && trimmed.starts_with("- ") {
                    let opt = unquote_yaml(trimmed.trim_start_matches("- "));
                    if let Some(inp) = wf.dispatch_inputs.last_mut()
                        && !opt.is_empty()
                    {
                        inp.options.push(opt);
                    }
                    continue;
                } else if indent <= options_indent {
                    in_options = false;
                }
            }
            if let Some((k, v)) = parse_key_val(trimmed) {
                if inputs_indent.is_none() && k == "inputs" {
                    inputs_indent = Some(indent);
                    current_input_indent = None;
                    continue;
                }
                if let Some(i_indent) = inputs_indent {
                    if indent <= i_indent {
                        inputs_indent = None;
                        current_input_indent = None;
                        continue;
                    }
                    if current_input_indent.is_none() || Some(indent) == current_input_indent {
                        current_input_indent = Some(indent);
                        wf.dispatch_inputs.push(DispatchInput {
                            name: k.to_owned(),
                            description: String::new(),
                            required: false,
                            default: String::new(),
                            input_type: "string".into(),
                            options: Vec::new(),
                        });
                    } else if let Some(inp) = wf.dispatch_inputs.last_mut() {
                        match k {
                            "description" => inp.description = unquote_yaml(v),
                            "required" => inp.required = unquote_yaml(v).eq_ignore_ascii_case("true"),
                            "default" => inp.default = unquote_yaml(v),
                            "type" => inp.input_type = unquote_yaml(v),
                            "options" => {
                                if v.starts_with('[') && v.ends_with(']') {
                                    for part in v[1..v.len() - 1].split(',') {
                                        let o = unquote_yaml(part);
                                        if !o.is_empty() {
                                            inp.options.push(o);
                                        }
                                    }
                                } else {
                                    in_options = true;
                                    options_indent = indent;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        } else if let Some((k, _)) = parse_key_val(trimmed)
            && k == "workflow_dispatch"
        {
            wf.dispatch_line = Some(line_no);
            dispatch_indent = Some(indent);
        }
    }
}

fn parse_jobs_section(lines: &[&str], start: usize, end: usize, wf: &mut ParsedWorkflow) {
    // Detect job indentation from the first non-empty key line under `jobs:`.
    let mut job_indent: Option<usize> = None;
    let mut job_starts: Vec<(String, usize)> = Vec::new();
    for (offset, raw) in lines[start..end].iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = leading_spaces(raw);
        if indent == 0 {
            break;
        }
        if job_indent.is_none() {
            job_indent = Some(indent);
        }
        if Some(indent) == job_indent
            && let Some((key, _)) = parse_key_val(trimmed)
        {
            job_starts.push((key.to_owned(), start + offset));
        }
    }

    let Some(j_indent) = job_indent else {
        return;
    };

    for (i, (job_id, j_start)) in job_starts.iter().enumerate() {
        let j_end_exclusive = job_starts
            .get(i + 1)
            .map(|(_, s)| *s)
            .unwrap_or(end);
        let mut job = ParsedJob {
            id: job_id.clone(),
            start_line: *j_start as u32,
            end_line: j_end_exclusive.saturating_sub(1).max(*j_start) as u32,
            has_runs_on: false,
            has_uses: false,
            has_steps: false,
            needs: Vec::new(),
        };
        let mut in_needs_list = false;
        let mut needs_indent: usize = 0;

        for (offset, raw) in lines[*j_start + 1..j_end_exclusive].iter().enumerate() {
            let line_no = (*j_start + 1 + offset) as u32;
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let indent = leading_spaces(raw);
            if in_needs_list {
                if indent > needs_indent && trimmed.starts_with("- ") {
                    let dep = unquote_yaml(trimmed.trim_start_matches("- "));
                    if !dep.is_empty() {
                        job.needs.push((dep, line_no));
                    }
                    continue;
                } else if indent <= needs_indent {
                    in_needs_list = false;
                }
            }
            // Direct child properties of the job (indent strictly greater than job_indent,
            // usually job_indent + 2).
            if indent > j_indent && indent <= j_indent + 4
                && !trimmed.starts_with("- ")
                && let Some((k, v)) = parse_key_val(trimmed)
            {
                match k {
                    "runs-on" => job.has_runs_on = true,
                    "uses" => job.has_uses = true,
                    "steps" => job.has_steps = true,
                    "needs" => {
                        let v_clean = strip_yaml_comment(v).trim();
                        if v_clean.starts_with('[') && v_clean.ends_with(']') {
                            for part in v_clean[1..v_clean.len() - 1].split(',') {
                                let dep = unquote_yaml(part);
                                if !dep.is_empty() {
                                    job.needs.push((dep, line_no));
                                }
                            }
                        } else if !v_clean.is_empty() {
                            let dep = unquote_yaml(v_clean);
                            if !dep.is_empty() {
                                job.needs.push((dep, line_no));
                            }
                        } else {
                            in_needs_list = true;
                            needs_indent = indent;
                        }
                    }
                    _ => {}
                }
            }
        }
        wf.jobs.push(job);
    }
}

/// Runs static structural, security, and best-practice diagnostics on a GitHub Actions workflow.
pub fn lint_workflow(text: &str) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let lines: Vec<&str> = text.lines().collect();

    // 1. Tab indentation check.
    for (idx, raw) in lines.iter().enumerate() {
        let leading: String = raw.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        if leading.contains('\t') {
            diags.push(make_diag(
                idx as u32,
                0,
                leading.len() as u32,
                Severity::Error,
                "yaml-tabs",
                "YAML indentation cannot use tabs; replace leading tabs with spaces.",
            ));
        }
    }

    let wf = parse_workflow(text);

    // 2. Top-level structural checks.
    if !text.trim().is_empty() {
        if !wf.has_on {
            diags.push(make_diag(
                0,
                0,
                1,
                Severity::Error,
                "missing-on",
                "Workflow is missing required top-level `on:` trigger definition.",
            ));
        }
        if !wf.has_jobs {
            diags.push(make_diag(
                0,
                0,
                1,
                Severity::Error,
                "missing-jobs",
                "Workflow is missing required top-level `jobs:` section.",
            ));
        }
    }

    for (key, line) in &wf.top_keys {
        if !VALID_TOP_KEYS.contains(&key.as_str()) {
            diags.push(make_diag(
                *line,
                0,
                key.len() as u32,
                Severity::Warning,
                "unknown-top-key",
                format!("Unknown top-level workflow key `{key}`."),
            ));
        }
    }

    // 3. Job checks: duplicate IDs, missing runs-on/steps, broken `needs:` references.
    let mut seen_jobs: HashSet<&str> = HashSet::new();
    let all_job_ids: HashSet<&str> = wf.jobs.iter().map(|j| j.id.as_str()).collect();
    for job in &wf.jobs {
        if !seen_jobs.insert(job.id.as_str()) {
            diags.push(make_diag(
                job.start_line,
                0,
                80,
                Severity::Error,
                "duplicate-job",
                format!("Duplicate job id `{}` under `jobs:`.", job.id),
            ));
        }
        if !job.has_runs_on && !job.has_uses {
            diags.push(make_diag(
                job.start_line,
                0,
                80,
                Severity::Error,
                "missing-runs-on",
                format!("Job `{}` must specify either `runs-on:` or reusable `uses:`.", job.id),
            ));
        }
        if job.has_runs_on && !job.has_uses && !job.has_steps {
            diags.push(make_diag(
                job.start_line,
                0,
                80,
                Severity::Warning,
                "missing-steps",
                format!("Job `{}` has `runs-on:` but defines no `steps:`.", job.id),
            ));
        }
        for (dep, line) in &job.needs {
            if !all_job_ids.contains(dep.as_str()) {
                diags.push(make_diag(
                    *line,
                    0,
                    80,
                    Severity::Error,
                    "unknown-needs-job",
                    format!("`needs:` references undefined job `{dep}`."),
                ));
            } else if dep == &job.id {
                diags.push(make_diag(
                    *line,
                    0,
                    80,
                    Severity::Error,
                    "self-needs-job",
                    format!("Job `{}` cannot depend on itself in `needs:`.", job.id),
                ));
            }
        }
    }

    // 4. Line-level checks: outdated/unpinned `uses:` and script injection in `run:`.
    let mut in_run_block = false;
    let mut run_block_indent: usize = 0;

    for (idx, raw) in lines.iter().enumerate() {
        let line_no = idx as u32;
        let trimmed = raw.trim();
        let indent = leading_spaces(raw);

        if in_run_block {
            if !trimmed.is_empty() && indent <= run_block_indent {
                in_run_block = false;
            } else if !trimmed.is_empty() {
                check_script_injection(raw, line_no, &mut diags);
                continue;
            }
        }

        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        if let Some((k, v)) = parse_key_val(trimmed) {
            if k == "run" {
                let v_clean = strip_yaml_comment(v).trim();
                if matches!(v_clean, "|" | "|-" | "|+" | ">" | ">-" | ">+") {
                    in_run_block = true;
                    run_block_indent = indent;
                } else {
                    check_script_injection(raw, line_no, &mut diags);
                }
            } else if k == "uses" {
                let action = unquote_yaml(v);
                check_action_ref(&action, raw, line_no, &mut diags);
            }
        }
    }

    diags
}

fn check_script_injection(raw: &str, line: u32, out: &mut Vec<Diagnostic>) {
    let mut cursor = 0;
    while let Some(rel_start) = raw[cursor..].find("${{") {
        let start = cursor + rel_start;
        let Some(rel_end) = raw[start + 3..].find("}}") else {
            break;
        };
        let end = start + 3 + rel_end + 2;
        let expr = raw[start + 3..start + 3 + rel_end].trim();
        for bad in UNTRUSTED_EXPR_PREFIXES {
            if expr.contains(bad) {
                let start_col = byte_to_utf16_col(raw, start);
                let end_col = byte_to_utf16_col(raw, end);
                out.push(make_diag(
                    line,
                    start_col,
                    end_col,
                    Severity::Warning,
                    "script-injection",
                    format!(
                        "Potential shell injection: `${{{{ {expr} }}}}` is untrusted input interpolated directly in `run:`. Pass it via a step `env:` variable instead."
                    ),
                ));
                break;
            }
        }
        cursor = end;
    }
}

fn check_action_ref(action: &str, raw: &str, line: u32, out: &mut Vec<Diagnostic>) {
    if action.is_empty() || action.starts_with("./") || action.starts_with("docker://") {
        return;
    }
    let byte_col = raw.find(action).unwrap_or(0);
    let col = byte_to_utf16_col(raw, byte_col);
    let end = byte_to_utf16_col(raw, byte_col + action.len());
    for &(old, recommended) in OUTDATED_ACTIONS {
        if action.eq_ignore_ascii_case(old) {
            out.push(make_diag(
                line,
                col,
                end,
                Severity::Warning,
                "outdated-action",
                format!("`{action}` uses an older action release; upgrade to `{recommended}`."),
            ));
            return;
        }
    }
    if let Some((_, git_ref)) = action.rsplit_once('@')
        && matches!(git_ref, "main" | "master" | "HEAD")
    {
        out.push(make_diag(
            line,
            col,
            end,
            Severity::Warning,
            "unpinned-action",
            format!("Action `{action}` tracks mutable branch `{git_ref}`; pin to a version tag (e.g. `@v4`) or full commit SHA."),
        ));
    }
}

fn make_diag(
    line: u32,
    start_col: u32,
    end_col: u32,
    severity: Severity,
    code: &str,
    message: impl Into<String>,
) -> Diagnostic {
    Diagnostic {
        range: Range::new(Position::new(line, start_col), Position::new(line, end_col.max(start_col + 1))),
        severity,
        message: message.into(),
        code: Some(code.into()),
        source: Some("GitHub Actions Lint".into()),
        unnecessary: false,
        deprecated: false,
        related: Vec::new(),
    }
}

/// Builds clickable left-edge `HoverAction` buttons in `.github/workflows/*.yml`:
/// - `Run Workflow` on `workflow_dispatch:`
/// - `Latest Log` on every job definition under `jobs:`
pub fn workflow_hover_actions(path: &str, text: &str) -> Vec<HoverAction> {
    if !is_workflow_path(path) {
        return Vec::new();
    }
    let file = workflow_file_name(path);
    let wf = parse_workflow(text);
    let mut actions = Vec::new();

    if let Some(d_line) = wf.dispatch_line {
        actions.push(HoverAction {
            line: d_line,
            start_line: d_line,
            end_line: d_line,
            icon: Some("run".into()),
            label: "Dispatch Workflow".into(),
            tooltip: Some(format!("Trigger `{file}` via workflow_dispatch on GitHub")),
            command: "dispatch-workflow-file".into(),
            argument: Some(file.clone()),
        });
    }

    for job in wf.jobs {
        actions.push(HoverAction {
            line: job.start_line,
            start_line: job.start_line,
            end_line: job.end_line,
            icon: Some("terminal".into()),
            label: format!("Log: {}", job.id),
            tooltip: Some(format!("View latest GitHub Actions log for job `{}`", job.id)),
            command: "view-latest-job-log".into(),
            argument: Some(format!("{file}|{}", job.id)),
        });
    }

    actions
}

/// Context-aware completions inside `.github/workflows/*.yml`.
pub fn workflow_completions(doc: &Document, at: Position) -> Vec<CompletionItem> {
    if !is_workflow_path(&doc.path) {
        return Vec::new();
    }
    let Some(line) = doc.text.lines().nth(at.line as usize) else {
        return Vec::new();
    };
    let col_byte = utf16_col_to_byte(line, at.character);
    let prefix = &line[..col_byte];

    // 1. Inside `${{ ... }}` expression context.
    if let Some(open_idx) = prefix.rfind("${{")
        && !prefix[open_idx..].contains("}}")
    {
        let expr_prefix = prefix[open_idx + 3..].trim_start();
        let token = expr_prefix
            .rsplit(|c: char| {
                c.is_whitespace() || matches!(c, '(' | ')' | ',' | '!' | '&' | '|' | '=' | '<' | '>')
            })
            .next()
            .unwrap_or("");
        if token.starts_with("github.") {
            return [
                ("ref", "Full git ref (e.g. refs/heads/main)"),
                ("ref_name", "Short branch or tag name"),
                ("sha", "Commit SHA that triggered the workflow"),
                ("repository", "Owner and repository name (owner/repo)"),
                ("actor", "Login of user that initiated the workflow"),
                ("event_name", "Name of the triggering event"),
                ("workspace", "Default working directory on the runner"),
                ("run_id", "Unique number for each workflow run"),
                ("run_number", "Sequential run number for this workflow"),
                ("token", "Automatic GITHUB_TOKEN secret"),
                ("base_ref", "Target branch of a pull request"),
                ("head_ref", "Source branch of a pull request"),
            ]
            .into_iter()
            .map(|(k, d)| comp(k, d, CompletionKind::Property, k, false))
            .collect();
        }
        if token.starts_with("inputs.") {
            let wf = parse_workflow(&doc.text);
            if !wf.dispatch_inputs.is_empty() {
                return wf
                    .dispatch_inputs
                    .into_iter()
                    .map(|inp| {
                        let detail = if inp.description.is_empty() {
                            format!("workflow_dispatch input (default: {})", inp.default)
                        } else {
                            inp.description
                        };
                        comp(&inp.name, &detail, CompletionKind::Property, &inp.name, false)
                    })
                    .collect();
            }
        }
        if token.starts_with("needs.") {
            let wf = parse_workflow(&doc.text);
            return wf
                .jobs
                .into_iter()
                .map(|j| comp(&j.id, "Upstream workflow job", CompletionKind::Reference, &j.id, false))
                .collect();
        }
        if token.starts_with("runner.") {
            return [
                ("os", "Operating system of the runner (Linux, Windows, macOS)"),
                ("arch", "Architecture of the runner (X86, X64, ARM, ARM64)"),
                ("temp", "Path to temporary directory on the runner"),
                ("tool_cache", "Path to preinstalled tool cache directory"),
                ("name", "Name of the runner executing the job"),
                ("debug", "Set to '1' when debug logging is enabled"),
            ]
            .into_iter()
            .map(|(k, d)| comp(k, d, CompletionKind::Property, k, false))
            .collect();
        }
        let mut out: Vec<CompletionItem> = [
            ("github", "Workflow run metadata context"),
            ("secrets", "Encrypted repository/environment secrets"),
            ("vars", "Configuration variables context"),
            ("inputs", "workflow_dispatch / workflow_call inputs"),
            ("matrix", "Current strategy.matrix values"),
            ("needs", "Outputs and results of upstream jobs"),
            ("runner", "Runner environment properties"),
            ("env", "Environment variables"),
            ("steps", "Step outputs and outcomes"),
            ("job", "Current job status and container info"),
            ("strategy", "Matrix strategy status"),
        ]
        .into_iter()
        .map(|(k, d)| comp(k, d, CompletionKind::Variable, k, false))
        .collect();
        for (func, snippet, desc) in [
            ("contains()", "contains(${1:search}, ${2:item})", "Returns true if search contains item"),
            ("startsWith()", "startsWith(${1:search}, ${2:prefix})", "Returns true if search starts with prefix"),
            ("endsWith()", "endsWith(${1:search}, ${2:suffix})", "Returns true if search ends with suffix"),
            ("format()", "format('${1:Hello {0}}', ${2:arg})", "Replaces placeholders with values"),
            ("join()", "join(${1:array}, '${2:, }')", "Concatenates array elements"),
            ("toJSON()", "toJSON(${1:value})", "Pretty-prints JSON representation"),
            ("fromJSON()", "fromJSON(${1:value})", "Parses a JSON string"),
            ("hashFiles()", "hashFiles('${1:**/Cargo.lock}')", "SHA-256 hash of matched files"),
            ("success()", "success()", "True when none of previous steps failed"),
            ("failure()", "failure()", "True when any previous step failed"),
            ("always()", "always()", "Always evaluate to true, even when cancelled"),
            ("cancelled()", "cancelled()", "True if the workflow was cancelled"),
        ] {
            out.push(comp(func, desc, CompletionKind::Function, snippet, true));
        }
        return out;
    }

    let trimmed = prefix.trim_start();

    // 2. Value completion for `uses:`.
    if trimmed.starts_with("uses:") || trimmed.starts_with("- uses:") {
        return [
            ("actions/checkout@v4", "Check out repository code"),
            ("actions/setup-node@v4", "Set up Node.js environment"),
            ("actions/setup-java@v4", "Set up JDK environment"),
            ("actions/setup-python@v5", "Set up Python environment"),
            ("actions/setup-go@v5", "Set up Go environment"),
            ("actions/cache@v4", "Cache dependencies and build outputs"),
            ("actions/upload-artifact@v4", "Upload build artifacts"),
            ("actions/download-artifact@v4", "Download build artifacts"),
            ("dtolnay/rust-toolchain@stable", "Install Rust toolchain"),
            ("Swatinem/rust-cache@v2", "Smart Cargo build cache"),
            ("docker/setup-buildx-action@v3", "Set up Docker Buildx"),
            ("docker/build-push-action@v6", "Build and push Docker images"),
            ("softprops/action-gh-release@v2", "Create GitHub Releases with assets"),
        ]
        .into_iter()
        .map(|(a, d)| comp(a, d, CompletionKind::Module, a, false))
        .collect();
    }

    // 3. Value completion for `runs-on:`.
    if trimmed.starts_with("runs-on:") {
        return [
            ("ubuntu-latest", "Latest GitHub-hosted Ubuntu runner"),
            ("ubuntu-24.04", "Ubuntu 24.04 LTS runner"),
            ("ubuntu-22.04", "Ubuntu 22.04 LTS runner"),
            ("macos-latest", "Latest GitHub-hosted macOS runner"),
            ("macos-15", "macOS 15 Apple Silicon runner"),
            ("macos-14", "macOS 14 Apple Silicon runner"),
            ("windows-latest", "Latest GitHub-hosted Windows runner"),
            ("self-hosted", "Self-hosted runner"),
        ]
        .into_iter()
        .map(|(r, d)| comp(r, d, CompletionKind::EnumMember, r, false))
        .collect();
    }

    // 3b. Dynamic job ID completion after `needs:`.
    if trimmed.starts_with("needs:") {
        let wf = parse_workflow(&doc.text);
        let current_job = wf
            .jobs
            .iter()
            .find(|j| at.line >= j.start_line && at.line <= j.end_line)
            .map(|j| j.id.as_str());
        let items: Vec<CompletionItem> = wf
            .jobs
            .iter()
            .filter(|j| Some(j.id.as_str()) != current_job)
            .map(|j| comp(&j.id, "Job defined in this workflow", CompletionKind::Reference, &j.id, false))
            .collect();
        if !items.is_empty() {
            return items;
        }
    }

    // 4. Key completion by indentation / enclosing section.
    let indent = leading_spaces(line);
    if indent == 0 {
        return [
            ("name", "name: ${1:CI}", "Display name of the workflow"),
            ("run-name", "run-name: ${1:Run by @${{ github.actor }}}", "Dynamic name for workflow runs"),
            ("on", "on:\n  push:\n    branches: [main]\n  pull_request:", "Events that trigger the workflow"),
            ("permissions", "permissions:\n  contents: read", "Default GITHUB_TOKEN permissions"),
            ("concurrency", "concurrency:\n  group: ${{ github.workflow }}-${{ github.ref }}\n  cancel-in-progress: true", "Concurrency group to cancel redundant runs"),
            ("env", "env:\n  ${1:KEY}: ${2:value}", "Workflow-wide environment variables"),
            ("defaults", "defaults:\n  run:\n    shell: bash", "Default settings for all jobs"),
            ("jobs", "jobs:\n  ${1:build}:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4", "Jobs to run in this workflow"),
        ]
        .into_iter()
        .map(|(k, snip, desc)| comp(k, desc, CompletionKind::Property, snip, true))
        .collect();
    }

    if indent == 2 && enclosing_top_key(&doc.text, at.line).as_deref() == Some("on") {
        return [
            ("push", "push:\n    branches: [main]", "Trigger on git push"),
            ("pull_request", "pull_request:\n    branches: [main]", "Trigger on pull request activity"),
            ("workflow_dispatch", "workflow_dispatch:\n    inputs:\n      ${1:environment}:\n        description: '${2:Target environment}'\n        required: true\n        default: '${3:staging}'", "Allow manual triggering with optional inputs"),
            ("schedule", "schedule:\n    - cron: '${1:0 2 * * *}'", "Trigger on a POSIX cron schedule (UTC)"),
            ("release", "release:\n    types: [published]", "Trigger on GitHub Release events"),
            ("workflow_call", "workflow_call:", "Make this workflow reusable by other workflows"),
            ("issues", "issues:\n    types: [opened, labeled]", "Trigger on issue events"),
        ]
        .into_iter()
        .map(|(k, snip, desc)| comp(k, desc, CompletionKind::Event, snip, true))
        .collect();
    }

    if indent == 4 && enclosing_top_key(&doc.text, at.line).as_deref() == Some("jobs") {
        return [
            ("name", "name: ${1:Job Name}", "Human-readable job name"),
            ("runs-on", "runs-on: ${1:ubuntu-latest}", "Runner environment"),
            ("needs", "needs: [${1:build}]", "Jobs that must complete before this job"),
            ("if", "if: ${1:github.event_name == 'push'}", "Conditional expression to run this job"),
            ("permissions", "permissions:\n      contents: read", "Job-scoped GITHUB_TOKEN permissions"),
            ("environment", "environment: ${1:production}", "Target deployment environment"),
            ("timeout-minutes", "timeout-minutes: ${1:30}", "Maximum minutes before auto-cancelling"),
            ("strategy", "strategy:\n      fail-fast: false\n      matrix:\n        os: [ubuntu-latest, macos-latest]", "Build matrix strategy"),
            ("outputs", "outputs:\n      ${1:key}: ${{ steps.${2:id}.outputs.${3:val} }}", "Job outputs passed to dependent jobs"),
            ("steps", "steps:\n      - uses: actions/checkout@v4", "Sequence of tasks in the job"),
            ("uses", "uses: ${1:./.github/workflows/reusable.yml}", "Call a reusable workflow"),
        ]
        .into_iter()
        .map(|(k, snip, desc)| comp(k, desc, CompletionKind::Property, snip, true))
        .collect();
    }

    Vec::new()
}

fn enclosing_top_key(text: &str, line_idx: u32) -> Option<String> {
    let mut current = None;
    for (idx, raw) in text.lines().enumerate() {
        if idx as u32 > line_idx {
            break;
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !raw.starts_with(' ') && !raw.starts_with('\t')
            && let Some((k, _)) = parse_key_val(trimmed)
        {
            current = Some(k.to_owned());
        }
    }
    current
}

fn comp(
    label: &str,
    detail: &str,
    kind: CompletionKind,
    insert_text: &str,
    snippet: bool,
) -> CompletionItem {
    let mut item = CompletionItem::new(label, kind);
    item.detail = Some(detail.into());
    item.insert_text = insert_text.into();
    item.snippet = snippet;
    item
}

/// Hover documentation for `.github/workflows/*.yml` keywords, contexts, and runners.
pub fn workflow_hover(doc: &Document, at: Position) -> Option<Hover> {
    if !is_workflow_path(&doc.path) {
        return None;
    }
    let line = doc.text.lines().nth(at.line as usize)?;
    let (word, start_u16, end_u16) = word_at_utf16(line, at.character)?;
    let md = hover_docs_map().get(word).copied()?;
    Some(Hover::new(md).range(Range::new(
        Position::new(at.line, start_u16),
        Position::new(at.line, end_u16),
    )))
}

fn word_at_utf16(line: &str, utf16_col: u32) -> Option<(&str, u32, u32)> {
    let bytes = line.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let raw_idx = utf16_col_to_byte(line, utf16_col);
    let idx = if raw_idx >= bytes.len() {
        bytes.len() - 1
    } else {
        raw_idx
    };
    let is_word = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
    if !is_word(bytes[idx]) {
        return None;
    }
    let mut start = idx;
    while start > 0 && is_word(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = idx + 1;
    while end < bytes.len() && is_word(bytes[end]) {
        end += 1;
    }
    Some((
        &line[start..end],
        byte_to_utf16_col(line, start),
        byte_to_utf16_col(line, end),
    ))
}

fn hover_docs_map() -> HashMap<&'static str, &'static str> {
    HashMap::from([
        ("on", "**`on`** — Events that trigger this GitHub Actions workflow (e.g. `push`, `pull_request`, `workflow_dispatch`, `schedule`)."),
        ("workflow_dispatch", "**`workflow_dispatch`** — Enables manual triggering of this workflow from GitHub UI, API, or **GitHub Plus: Trigger Workflow** with typed `inputs`."),
        ("permissions", "**`permissions`** — Modifies default permissions granted to `GITHUB_TOKEN` (`contents`, `issues`, `pull-requests`, `packages`, `id-token`, `actions`, etc.). Follow least privilege."),
        ("concurrency", "**`concurrency`** — Ensures only one job or workflow in the same `group` runs at a time; set `cancel-in-progress: true` to cancel superseded runs."),
        ("runs-on", "**`runs-on`** — Defines the GitHub-hosted or self-hosted runner machine for this job (e.g. `ubuntu-latest`, `macos-15`, `windows-latest`)."),
        ("needs", "**`needs`** — Identifies upstream job IDs that must complete successfully before this job starts."),
        ("strategy", "**`strategy`** — Creates a build `matrix` for running the job across multiple OS/runtime/version combinations."),
        ("timeout-minutes", "**`timeout-minutes`** — Maximum minutes a job may run before GitHub cancels it (default: 360 minutes)."),
        ("continue-on-error", "**`continue-on-error`** — Prevents a failing job or step from failing the workflow run."),
        ("github", "**`github` context** — Information about the workflow run (`github.ref`, `github.sha`, `github.repository`, `github.actor`, `github.event`, `github.token`)."),
        ("secrets", "**`secrets` context** — Encrypted secrets configured in repository, organization, or deployment environment settings."),
        ("vars", "**`vars` context** — Plaintext configuration variables defined at repository, organization, or environment level."),
        ("inputs", "**`inputs` context** — Input values supplied to `workflow_dispatch` or `workflow_call`."),
        ("runner", "**`runner` context** — Information about the runner executing the current job (`runner.os`, `runner.arch`, `runner.temp`, `runner.tool_cache`)."),
        ("matrix", "**`matrix` context** — Matrix properties configured under `strategy.matrix` for the current job."),
        ("hashFiles", "**`hashFiles(path...)`** — Returns a single SHA-256 hash for the set of files matching the glob patterns; commonly used as a cache key."),
    ])
}

/// Finds `#123` GitHub issue references in editor text (ignoring hex color codes and URL fragments).
pub fn find_issue_refs(text: &str, limit: usize) -> Vec<(u64, Range)> {
    let mut out = Vec::new();
    for (line_idx, line) in text.lines().enumerate() {
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'#' {
                let prev_ok = i == 0
                    || matches!(
                        bytes[i - 1],
                        b' ' | b'\t' | b'(' | b'[' | b'{' | b':' | b',' | b';'
                    );
                if prev_ok {
                    let start_digits = i + 1;
                    let mut j = start_digits;
                    while j < bytes.len() && bytes[j].is_ascii_digit() {
                        j += 1;
                    }
                    let digits_len = j - start_digits;
                    // Reject hex colors like `#123abc`, `#fff`, or CSS 6/8-digit color values like `color: #123456;`.
                    let looks_like_hex_color = matches!(digits_len, 6 | 8)
                        && (bytes.get(j) == Some(&b';')
                            || line[..i].to_ascii_lowercase().contains("color")
                            || line[..i].to_ascii_lowercase().contains("fill")
                            || line[..i].to_ascii_lowercase().contains("stroke")
                            || line[..i].to_ascii_lowercase().contains("background"));
                    let next_ok = digits_len > 0
                        && !looks_like_hex_color
                        && (j == bytes.len() || !bytes[j].is_ascii_alphanumeric());
                    if next_ok
                        && let Ok(num) = line[start_digits..j].parse::<u64>()
                        && num > 0
                        && num < 10_000_000
                    {
                        out.push((
                            num,
                            Range::new(
                                Position::new(line_idx as u32, byte_to_utf16_col(line, i)),
                                Position::new(line_idx as u32, byte_to_utf16_col(line, j)),
                            ),
                        ));
                        i = j;
                        if out.len() >= limit {
                            return out;
                        }
                        continue;
                    }
                }
            }
            i += 1;
        }
    }
    out
}

/// Builds clickable hover card decorations for `#123` GitHub references in an open editor.
pub fn issue_ref_decorations(remote: &RemoteRepo, text: &str) -> Vec<ActionableDecoration> {
    if remote.owner.is_empty() || remote.repo.is_empty() {
        return Vec::new();
    }
    let full = remote.full_name();
    find_issue_refs(text, 40)
        .into_iter()
        .map(|(num, range)| {
            let url = git::issue_url(remote, num);
            let label = format!("GitHub #{num}");
            ActionableDecoration {
                range,
                style: "underline".into(),
                hover: Some(label.clone()),
                after: None,
                markdown_hover: Some(format!("**{label}**\n\n`{full}`")),
                colors: None,
                actions: vec![
                    CardAction {
                        icon: None,
                        label: "Open Issue Detail".into(),
                        tooltip: Some(format!("Open GitHub Issue #{num} inside OpenIDEA")),
                        command: "open-issue-detail".into(),
                        argument: Some(format!("issue:{num}")),
                    },
                    CardAction {
                        icon: None,
                        label: "Open on GitHub".into(),
                        tooltip: Some(url.clone()),
                        command: "open-external-url".into(),
                        argument: Some(url),
                    },
                ],
            }
        })
        .collect()
}

/// Go-to-Definition inside `.github/workflows/*.yml`:
/// - `needs: build` / `needs: [build, lint]` / `needs.build.outputs.x` -> jumps to job definition
/// - `uses: ./.github/workflows/reusable.yml` or `./.github/actions/my-action` -> jumps to local file
pub fn workflow_definition(doc: &Document, at: Position, project: Option<&Project>) -> Vec<Location> {
    if !is_workflow_path(&doc.path) {
        return Vec::new();
    }
    let Some(line) = doc.text.lines().nth(at.line as usize) else {
        return Vec::new();
    };
    let trimmed = line.trim();

    // 1. Local reusable workflow or composite action in `uses: ./.github/...`
    if let Some((_, val)) = parse_key_val(trimmed)
        && (trimmed.starts_with("uses:") || trimmed.starts_with("- uses:"))
    {
        let raw_ref = unquote_yaml(val);
        if let Some(rel) = raw_ref.strip_prefix("./")
            && let Some(proj) = project
            && let Ok(root) = proj.root()
        {
            let root = root.trim_end_matches('/');
            let clean = rel.trim_matches('/');
            let candidates = [
                clean.to_owned(),
                format!("{clean}/action.yml"),
                format!("{clean}/action.yaml"),
            ];
            for cand in candidates {
                let abs = format!("{root}/{cand}");
                if proj.exists(&cand).unwrap_or(false) || proj.exists(&abs).unwrap_or(false) {
                    return vec![Location {
                        path: abs,
                        range: Range::new(Position::new(0, 0), Position::new(0, 0)),
                    }];
                }
            }
        }
    }

    // 2. Job reference in `needs:` or `needs.<job_id>` expression -> jump to job line.
    let Some((word, _, _)) = word_at_utf16(line, at.character) else {
        return Vec::new();
    };
    let candidate_job = if let Some(rest) = word.strip_prefix("needs.") {
        rest.split('.').next()
    } else if trimmed.starts_with("needs:") || trimmed.starts_with("- ") {
        Some(word)
    } else {
        None
    };
    let Some(job_id) = candidate_job.filter(|s| !s.is_empty() && *s != "needs") else {
        return Vec::new();
    };
    let wf = parse_workflow(&doc.text);
    if let Some(job) = wf.jobs.iter().find(|j| j.id == job_id) {
        return vec![Location {
            path: doc.path.clone(),
            range: Range::new(Position::new(job.start_line, 0), Position::new(job.start_line, 0)),
        }];
    }
    Vec::new()
}

/// Resolves matching GitHub CODEOWNERS entries for a project-relative file path.
/// Follows GitHub's semantics: searches `.github/CODEOWNERS`, `CODEOWNERS`, `docs/CODEOWNERS`
/// and returns the source file plus owners from the **last** matching rule.
pub fn resolve_codeowners(project: &Project, rel_path: &str) -> Option<(String, String, Vec<String>)> {
    let norm_rel = rel_path.trim().replace('\\', "/").trim_start_matches('/').to_owned();
    if norm_rel.is_empty() {
        return None;
    }
    let root = project.root().ok()?;
    let root = root.trim_end_matches('/');
    for candidate in [".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS"] {
        let abs = format!("{root}/{candidate}");
        let content = project
            .read_file(candidate)
            .or_else(|_| project.read_file(&abs))
            .ok();
        if let Some(text) = content {
            let (pattern, owners) = match_codeowners_text(&text, &norm_rel)?;
            return Some((candidate.to_owned(), pattern, owners));
        }
    }
    None
}

/// Evaluates CODEOWNERS text against a normalized repository-relative path (last match wins).
pub fn match_codeowners_text(text: &str, rel_path: &str) -> Option<(String, Vec<String>)> {
    let path = rel_path.trim_start_matches('/');
    let mut matched: Option<(String, Vec<String>)> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(pattern) = parts.next() else {
            continue;
        };
        let owners: Vec<String> = parts
            .take_while(|p| !p.starts_with('#'))
            .map(str::to_owned)
            .collect();
        if codeowners_pattern_matches(pattern, path) {
            if owners.is_empty() {
                matched = None; // Unowned override rule
            } else {
                matched = Some((pattern.to_owned(), owners));
            }
        }
    }
    matched
}

fn codeowners_pattern_matches(pattern: &str, rel_path: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    let anchored = pattern.starts_with('/');
    let dir_only = pattern.ends_with('/');
    let pat = pattern.trim_matches('/');
    if pat.is_empty() {
        return false;
    }
    if dir_only {
        if anchored {
            return rel_path.starts_with(&format!("{pat}/"));
        }
        return rel_path.starts_with(&format!("{pat}/"))
            || rel_path.contains(&format!("/{pat}/"));
    }
    if anchored || pat.contains('/') {
        return glob_match(pat, rel_path);
    }
    // Unanchored filename/extension pattern matches basename or any path segment.
    let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    glob_match(pat, file_name) || glob_match(pat, rel_path)
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            // Collapse `**` the same as `*` for path matching.
            while pi + 1 < p.len() && p[pi + 1] == '*' {
                pi += 1;
            }
            star_p = Some(pi);
            star_t = ti;
            pi += 1;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Loads `.github/ISSUE_TEMPLATE/*.md` and `*.yml` templates from the workspace.
pub fn load_issue_templates(project: &Project) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for glob in [".github/ISSUE_TEMPLATE/*.md", ".github/ISSUE_TEMPLATE/*.yml"] {
        if let Ok(files) = project.find_files(glob, 20) {
            for path in files {
                if let Ok(content) = project.read_file(&path) {
                    let name = path
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or(&path)
                        .to_owned();
                    out.push((name, content));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_WORKFLOW: &str = r#"name: Release
on:
  push:
    branches: [main]
  workflow_dispatch:
    inputs:
      environment:
        description: 'Target deployment environment'
        required: true
        default: 'staging'
        type: choice
        options:
          - staging
          - production
      dry_run:
        description: 'Skip publish step'
        required: false
        default: 'false'
        type: boolean

jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - run: cargo test
  deploy:
    needs: [build]
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
"#;

    #[test]
    fn parses_workflow_dispatch_inputs_and_jobs() {
        let wf = parse_workflow(SAMPLE_WORKFLOW);
        assert_eq!(wf.name.as_deref(), Some("Release"));
        assert!(wf.has_on && wf.has_jobs);
        assert_eq!(wf.dispatch_line, Some(4));
        assert_eq!(wf.dispatch_inputs.len(), 2);
        assert_eq!(wf.dispatch_inputs[0].name, "environment");
        assert!(wf.dispatch_inputs[0].required);
        assert_eq!(wf.dispatch_inputs[0].default, "staging");
        assert_eq!(wf.dispatch_inputs[0].options, vec!["staging", "production"]);
        assert_eq!(wf.jobs.len(), 2);
        assert_eq!(wf.jobs[0].id, "build");
        assert_eq!(wf.jobs[1].id, "deploy");
        assert_eq!(wf.jobs[1].needs[0].0, "build");
        assert!(lint_workflow(SAMPLE_WORKFLOW).is_empty());
    }

    #[test]
    fn detects_security_outdated_and_structural_errors() {
        let bad = r#"name: Bad
unknown_top: true
on: [issues]
jobs:
  test:
    needs: [nonexistent]
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v2
      - uses: someone/tool@main
      - run: |
          echo "Issue title: ${{ github.event.issue.title }}"
  broken:
    steps:
      - run: echo hi
"#;
        let diags = lint_workflow(bad);
        let codes: Vec<&str> = diags
            .iter()
            .filter_map(|d| d.code.as_deref())
            .collect();
        assert!(codes.contains(&"unknown-top-key"), "{codes:?}");
        assert!(codes.contains(&"unknown-needs-job"), "{codes:?}");
        assert!(codes.contains(&"outdated-action"), "{codes:?}");
        assert!(codes.contains(&"unpinned-action"), "{codes:?}");
        assert!(codes.contains(&"script-injection"), "{codes:?}");
        assert!(codes.contains(&"missing-runs-on"), "{codes:?}");
    }

    #[test]
    fn provides_yaml_completions_hover_and_hover_actions() {
        let doc = Document {
            path: "/repo/.github/workflows/ci.yml".into(),
            language: "yaml".into(),
            version: 1,
            text: "      - uses: ".into(),
        };
        let items = workflow_completions(&doc, Position::new(0, 14));
        assert!(items.iter().any(|i| i.label == "actions/checkout@v4"));

        let expr_doc = Document {
            path: "/repo/.github/workflows/ci.yml".into(),
            language: "yaml".into(),
            version: 1,
            text: "        if: ${{ github. }}".into(),
        };
        let expr_items = workflow_completions(&expr_doc, Position::new(0, 23));
        assert!(expr_items.iter().any(|i| i.label == "ref_name"));

        let hdoc = Document {
            path: "/repo/.github/workflows/ci.yml".into(),
            language: "yaml".into(),
            version: 1,
            text: "  workflow_dispatch:".into(),
        };
        let hover = workflow_hover(&hdoc, Position::new(0, 5)).unwrap();
        assert!(hover.markdown.contains("workflow_dispatch"));

        let acts = workflow_hover_actions(".github/workflows/release.yml", SAMPLE_WORKFLOW);
        assert!(acts.iter().any(|a| a.command == "dispatch-workflow-file"));
        assert!(acts.iter().any(|a| a.command == "view-latest-job-log"));
    }

    #[test]
    fn finds_issue_refs_without_matching_hex_colors() {
        let text = "// Fix #42 and (#108)\ncolor: #123456; short: #fff; url: https://example.com/#99";
        let refs = find_issue_refs(text, 20);
        let nums: Vec<u64> = refs.into_iter().map(|(n, _)| n).collect();
        assert_eq!(nums, vec![42, 108]);
    }

    #[test]
    fn resolves_workflow_goto_definition_and_codeowners() {
        let doc = Document {
            path: "/repo/.github/workflows/release.yml".into(),
            language: "yaml".into(),
            version: 1,
            text: SAMPLE_WORKFLOW.into(),
        };
        // `needs: [build]` is on line 25 (0-based) in SAMPLE_WORKFLOW.
        let needs_line = SAMPLE_WORKFLOW
            .lines()
            .position(|l| l.contains("needs: [build]"))
            .unwrap() as u32;
        let col = SAMPLE_WORKFLOW
            .lines()
            .nth(needs_line as usize)
            .unwrap()
            .find("build")
            .unwrap() as u32;
        let defs = workflow_definition(&doc, Position::new(needs_line, col), None);
        assert_eq!(defs.len(), 1);
        assert_eq!(
            defs[0].range.start.line,
            SAMPLE_WORKFLOW.lines().position(|l| l.trim() == "build:").unwrap() as u32
        );

        let owners_txt = "* @default-team\n*.rs @rust-team\n/docs/ @docs-team\nsrc/api.rs @alice @bob\n";
        let (pat, owners) = match_codeowners_text(owners_txt, "src/api.rs").unwrap();
        assert_eq!(pat, "src/api.rs");
        assert_eq!(owners, vec!["@alice", "@bob"]);
        let (_, doc_owners) = match_codeowners_text(owners_txt, "docs/guide/intro.md").unwrap();
        assert_eq!(doc_owners, vec!["@docs-team"]);
        let (_, rs_owners) = match_codeowners_text(owners_txt, "src/lib.rs").unwrap();
        assert_eq!(rs_owners, vec!["@rust-team"]);
    }

    #[test]
    fn handles_multibyte_utf8_and_utf16_positions_without_panicking() {
        // Line with Chinese characters & 4-byte emoji (2 UTF-16 code units) before expression/ref.
        let line = "  # 构建 🚀 ${{ github.event_name == 'push' && inputs. }}";
        let utf16_after_inputs = byte_to_utf16_col(line, line.find("inputs.").unwrap() + "inputs.".len());
        let doc = Document {
            path: "/repo/.github/workflows/deploy.yml".into(),
            language: "yaml".into(),
            version: 1,
            text: format!(
                "{line}\non:\n  workflow_dispatch:\n    inputs:\n      target_env:\n        default: prod\n"
            ),
        };
        let items = workflow_completions(&doc, Position::new(0, utf16_after_inputs));
        assert!(
            items.iter().any(|i| i.label == "target_env"),
            "compound expression should complete `inputs.` instead of earlier `github.`: {items:?}"
        );

        // Hover on Chinese line never panics even when caret lands inside multi-byte text.
        assert!(workflow_hover(&doc, Position::new(0, 5)).is_none());

        // `#42` after Chinese text computes exact UTF-16 column (not UTF-8 byte offset).
        let comment = "// 修复 #42";
        let refs = find_issue_refs(comment, 10);
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].0, 42);
        // `// 修复 ` = 6 UTF-16 code units (`/` `/` ` ` `修` `复` ` `).
        assert_eq!(refs[0].1.start.character, 6);
        assert_eq!(refs[0].1.end.character, 9);
    }
}
