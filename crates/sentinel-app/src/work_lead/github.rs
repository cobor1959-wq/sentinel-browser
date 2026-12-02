//! Public GitHub repositories, read as code: a repository's summary, a
//! folder's entries, files found by name and a file's numbered lines.
//!
//! Reads are anonymous GETs to two fixed hosts (`api.github.com` for
//! metadata and listings, `raw.githubusercontent.com` for file text). No
//! account, cookie, token, proxy or redirect is admitted, every resolved
//! address must be public, sizes and times are bounded, and text holding a
//! recognizable credential is withheld. Private repositories are refused:
//! GitHub answers an anonymous read of one as not found. Each read is a
//! settled step on the run, with its address, so the person sees it; the
//! diagnostic log carries the tool, outcome and sizes only.
use std::{
    net::ToSocketAddrs,
    sync::{Arc, OnceLock},
    time::Duration,
};

use reqwest::{redirect::Policy, Client, StatusCode};
use sentinel_core::work::{
    model::{WorkModelTool, WorkModelToolCall},
    parts::WorkHelperV1,
    runtime::{WorkConnectionCallV1, WorkStepKindV1, WorkStepStatus},
};
use serde_json::{json, Value};

use super::tools::{
    LeadRunView, LeadScope, LeadToolContext, LeadToolFuture, LeadToolOutcome, LeadToolSet,
};
use crate::work_commands::runner::worker_slots::{self, Slots};

/// The one identity anonymous Sentinel reads present.
const USER_AGENT: &str = "Sentinel-Agent-Browser/0.1";
const API: &str = "api.github.com";
const RAW: &str = "raw.githubusercontent.com";
const JSON_LIMIT: usize = 1024 * 1024;
const TREE_LIMIT: usize = 6 * 1024 * 1024;
const FILE_LIMIT: usize = 768 * 1024;
const README_CHARS: usize = 6_000;
/// Lines one read returns by default and at most; small local models keep
/// their context for the answer.
const DEFAULT_LINES: usize = 200;
const MAX_LINES: usize = 400;
const MAX_FILE_REPLY: usize = 24 * 1024;
const MAX_LISTED: usize = 200;
const MAX_FOUND: usize = 60;

pub const TOOL_NAMES: [&str; 4] = ["github_repo", "github_files", "github_find", "github_read"];

pub(crate) struct GithubTools;

/// One read for a caller without a Work run (the sidebar assistant): the
/// reply text, or a fault the model can act on.
pub async fn read(tool: &str, args: &Value) -> Result<String, String> {
    let request = Request::parse(tool, args)?;
    let result = request.run(&Live).await;
    crate::work_trace::record(format_args!(
        "work: phase=github caller=assist tool={tool} ok={} bytes={}",
        result.is_ok(),
        result.as_ref().map_or(0, |reply| reply.text.len()),
    ));
    result.map(|reply| reply.text)
}

impl LeadToolSet for GithubTools {
    fn tools(&self, scope: LeadScope, _run: &LeadRunView<'_>) -> Vec<WorkModelTool> {
        if matches!(
            scope,
            LeadScope::Lead | LeadScope::Helper(WorkHelperV1::Computer)
        ) {
            definitions()
        } else {
            Vec::new()
        }
    }

    fn call<'a>(
        &'a self,
        context: LeadToolContext<'a>,
        call: WorkModelToolCall,
    ) -> LeadToolFuture<'a> {
        Box::pin(async move {
            let request = match Request::parse(&call.name, &call.arguments) {
                Ok(request) => request,
                Err(fault) => return LeadToolOutcome::error(fault),
            };
            if context.cancelled().await {
                return LeadToolOutcome::error("The run stopped");
            }
            let result = request.run(&Live).await;
            crate::work_trace::record(format_args!(
                "work: phase=github tool={} ok={} bytes={}",
                call.name,
                result.is_ok(),
                result.as_ref().map_or(0, |reply| reply.text.len()),
            ));
            let (status, note, url, reply) = match result {
                Ok(reply) => (
                    WorkStepStatus::Succeeded,
                    reply.note.clone(),
                    reply.url.clone(),
                    LeadToolOutcome::ok(reply.text),
                ),
                Err(fault) => (
                    WorkStepStatus::Failed,
                    fault.clone(),
                    request.web_url(),
                    LeadToolOutcome::error(fault),
                ),
            };
            let step = WorkConnectionCallV1 {
                service: "github".into(),
                tool: call.name.clone(),
                verb: request.verb().into(),
                target: Some(request.target()),
                title: None,
                count: None,
                url: Some(url).filter(|u| u.starts_with("https://") && u.len() <= 2048),
            };
            let _ = context
                .begin_step(
                    WorkStepKindV1::Call {
                        call: Box::new(step),
                    },
                    status,
                    Some(super::call::clip(&note, 200)),
                    None,
                )
                .await;
            reply
        })
    }
}

pub fn definitions() -> Vec<WorkModelTool> {
    let repo = json!({"type": "string", "description": "owner/name, or any github.com address in the repository (the person's pasted link works as is)."});
    let reference = json!({"type": "string", "description": "Branch, tag or commit; the default branch when omitted."});
    let tool = |name: &str, description: &str, schema: Value| WorkModelTool {
        name: name.into(),
        description: description.into(),
        schema,
        strict: false,
    };
    vec![
        tool(
            "github_repo",
            "Reads a public GitHub repository: what it is, its language, default branch, top-level files and folders, and its README. Call it first when the person pastes a github.com link or names owner/name and asks about the code. Then use github_find, github_files and github_read to read the code itself.",
            json!({"type": "object", "properties": {"repo": repo}, "required": ["repo"], "additionalProperties": false}),
        ),
        tool(
            "github_files",
            "Lists one folder of a public GitHub repository: each entry's name, whether it is a folder, and its size. The root when path is omitted.",
            json!({"type": "object", "properties": {"repo": repo, "path": {"type": "string", "description": "Folder path inside the repository, such as src/app."}, "ref": reference}, "required": ["repo"], "additionalProperties": false}),
        ),
        tool(
            "github_find",
            "Finds files in a public GitHub repository whose path contains a word, such as a module, type or feature name (auth, router, main.rs). Returns matching paths to read with github_read. Matches names, not file contents.",
            json!({"type": "object", "properties": {"repo": repo, "name": {"type": "string", "description": "Part of a file or folder name, such as login or config."}, "ref": reference}, "required": ["repo", "name"], "additionalProperties": false}),
        ),
        tool(
            "github_read",
            "Reads a file of a public GitHub repository as numbered lines, 200 at a time. A github.com/owner/name/blob/... link works as repo alone. Read the next lines with from_line. Quote the code you explain exactly, with its path and line numbers.",
            json!({"type": "object", "properties": {"repo": repo, "path": {"type": "string", "description": "File path inside the repository, such as src/main.rs."}, "ref": reference, "from_line": {"type": "integer", "minimum": 1}, "lines": {"type": "integer", "minimum": 1, "maximum": MAX_LINES}}, "required": ["repo"], "additionalProperties": false}),
        ),
    ]
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Kind {
    Repo,
    Files {
        path: String,
    },
    Find {
        name: String,
    },
    Read {
        path: String,
        from: usize,
        lines: usize,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Request {
    owner: String,
    name: String,
    reference: Option<String>,
    kind: Kind,
}

/// A repository named by `owner/name` or a github.com address, with the
/// branch and path a `/blob/` or `/tree/` address carries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Named {
    pub owner: String,
    pub name: String,
    pub reference: Option<String>,
    pub path: Option<String>,
    /// `blob` (a file) or `tree` (a folder), when the address said.
    pub view: Option<&'static str>,
}

fn segment_ok(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= 100
        && !part.starts_with(['.', '-'])
        && part
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}

fn reference_ok(reference: &str) -> bool {
    !reference.is_empty()
        && reference.len() <= 128
        && !reference.starts_with(['-', '.', '/'])
        && !reference.contains("..")
        && reference
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_./".contains(&c))
}

/// A path inside the repository: relative, no `..`, no control or odd bytes.
fn path_ok(path: &str) -> bool {
    path.len() <= 1024
        && !path.starts_with('/')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
        && !path
            .chars()
            .any(|c| c.is_control() || matches!(c, '?' | '#' | '\\' | '%'))
}

/// Owners GitHub uses for its own pages, never a repository's.
const NOT_OWNERS: [&str; 14] = [
    "settings",
    "orgs",
    "notifications",
    "search",
    "marketplace",
    "explore",
    "topics",
    "trending",
    "login",
    "logout",
    "sponsors",
    "features",
    "pulls",
    "issues",
];

/// Reads `owner/name` or a GitHub address (github.com, www.github.com,
/// raw.githubusercontent.com), with or without scheme, `.git` or a fragment.
pub(crate) fn name(text: &str) -> Option<Named> {
    let text = text
        .trim()
        .trim_matches(|c| matches!(c, '<' | '>' | '"' | '\'' | '`'));
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
        .unwrap_or(text);
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (host, rest) = match rest.split_once('/') {
        Some((host, rest)) if host.contains('.') => (Some(host.to_ascii_lowercase()), rest),
        _ => (None, rest),
    };
    let raw = match host.as_deref() {
        None | Some("github.com" | "www.github.com") => false,
        Some(RAW) => true,
        Some(_) => return None,
    };
    let mut parts = rest.split('/').filter(|part| !part.is_empty());
    let owner = parts.next()?;
    let name = parts.next()?.trim_end_matches(".git");
    if !segment_ok(owner)
        || !segment_ok(name)
        || NOT_OWNERS.contains(&owner.to_ascii_lowercase().as_str())
    {
        return None;
    }
    if host.is_none() && parts.clone().next().is_some() {
        // Bare `a/b/c` is a path, not a repository.
        return None;
    }
    let rest: Vec<&str> = parts.collect();
    let (view, reference, path) = if raw {
        match rest.split_first() {
            Some((reference, path)) => (Some("blob"), Some(*reference), path.to_vec()),
            None => (None, None, Vec::new()),
        }
    } else {
        match rest.as_slice() {
            [view @ ("blob" | "tree"), reference, path @ ..] => (
                Some(if *view == "blob" { "blob" } else { "tree" }),
                Some(*reference),
                path.to_vec(),
            ),
            _ => (None, None, Vec::new()),
        }
    };
    let reference = reference.filter(|r| reference_ok(r)).map(str::to_owned);
    let path = (!path.is_empty())
        .then(|| path.join("/"))
        .filter(|p| path_ok(p));
    Some(Named {
        owner: owner.to_owned(),
        name: name.to_owned(),
        reference,
        path,
        view,
    })
}

impl Request {
    pub(crate) fn parse(tool: &str, args: &Value) -> Result<Self, String> {
        if sentinel_agentic::contains_recognized_secret(&args.to_string()) {
            return Err("Recognizable credential content was withheld".into());
        }
        let text = |key: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
        };
        let named = text("repo")
            .and_then(name)
            .ok_or("Give a public GitHub repository as owner/name or its github.com address")?;
        let reference = match text("ref") {
            Some(reference) if reference_ok(reference) => Some(reference.to_owned()),
            Some(_) => return Err("ref must be a branch, tag or commit name".into()),
            None => named.reference.clone(),
        };
        let path = match text("path") {
            Some(path) => {
                let path = path.trim_matches('/');
                if path.is_empty() {
                    None
                } else if path_ok(path) {
                    Some(path.to_owned())
                } else {
                    return Err(
                        "path must be a path inside the repository, such as src/main.rs".into(),
                    );
                }
            }
            None => named.path.clone(),
        };
        let number = |key: &str| args.get(key).and_then(Value::as_u64);
        let kind = match tool {
            "github_repo" => Kind::Repo,
            "github_files" => Kind::Files {
                path: path.unwrap_or_default(),
            },
            "github_find" => {
                let word = text("name").ok_or("Give a word of the file name to find")?;
                if word.len() > 100 || word.chars().any(char::is_control) {
                    return Err("name must be a short word of a file name".into());
                }
                Kind::Find {
                    name: word.to_lowercase(),
                }
            }
            "github_read" => Kind::Read {
                path: path.ok_or("Give the file's path, such as src/main.rs")?,
                from: number("from_line")
                    .filter(|n| *n >= 1)
                    .map_or(1, |n| n.min(10_000_000) as usize),
                lines: number("lines")
                    .filter(|n| *n >= 1)
                    .map_or(DEFAULT_LINES, |n| (n as usize).min(MAX_LINES)),
            },
            _ => return Err("This GitHub tool is not supported".into()),
        };
        Ok(Self {
            owner: named.owner,
            name: named.name,
            reference,
            kind,
        })
    }

    /// A `web_fetch` of a github.com address read as code instead of as a
    /// page: a file address reads the file, any other repository address
    /// summarises the repository.
    pub(crate) fn from_address(url: &str) -> Option<(&'static str, Value)> {
        let named = name(url)?;
        if !url.contains("github.com") && !url.contains(RAW) {
            return None;
        }
        let repo = format!("{}/{}", named.owner, named.name);
        let mut args = json!({"repo": repo});
        if let Some(reference) = &named.reference {
            args["ref"] = json!(reference);
        }
        match (named.view, named.path) {
            (Some("blob"), Some(path)) => {
                args["path"] = json!(path);
                Some(("github_read", args))
            }
            (Some("tree"), path) => {
                if let Some(path) = path {
                    args["path"] = json!(path);
                }
                Some(("github_files", args))
            }
            _ => {
                // Issues, pulls and other repository pages stay pages.
                let rest = url
                    .split(&format!("{}/{}", named.owner, named.name))
                    .nth(1)?;
                let rest = rest.trim_start_matches(".git");
                (rest.is_empty()
                    || rest.starts_with(['/', '?', '#'])
                        && rest
                            .trim_start_matches('/')
                            .split(['?', '#'])
                            .next()
                            .unwrap_or_default()
                            .is_empty())
                .then_some(("github_repo", json!({"repo": repo})))
            }
        }
    }

    fn repo(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
    fn verb(&self) -> &'static str {
        match self.kind {
            Kind::Repo => "repository",
            Kind::Files { .. } => "list",
            Kind::Find { .. } => "find",
            Kind::Read { .. } => "read",
        }
    }
    fn target(&self) -> String {
        match &self.kind {
            Kind::Repo => self.repo(),
            Kind::Files { path } if path.is_empty() => self.repo(),
            Kind::Files { path } | Kind::Read { path, .. } => format!("{}:{path}", self.repo()),
            Kind::Find { name } => format!("{} \u{2192} {name}", self.repo()),
        }
    }
    fn web_url(&self) -> String {
        let reference = self.reference.as_deref().unwrap_or("HEAD");
        match &self.kind {
            Kind::Files { path } if !path.is_empty() => format!(
                "https://github.com/{}/tree/{reference}/{}",
                self.repo(),
                encode_path(path)
            ),
            Kind::Read { path, .. } => format!(
                "https://github.com/{}/blob/{reference}/{}",
                self.repo(),
                encode_path(path)
            ),
            _ => format!("https://github.com/{}", self.repo()),
        }
    }
    fn query(&self) -> String {
        self.reference
            .as_deref()
            .map(|r| format!("?ref={}", encode_path(r)))
            .unwrap_or_default()
    }

    async fn run(&self, net: &dyn Net) -> Result<Reply, String> {
        let repo = self.repo();
        match &self.kind {
            Kind::Repo => {
                let meta = net.json(&format!("/repos/{repo}"), JSON_LIMIT).await?;
                let meta = public(&meta, &repo)?;
                let branch = self
                    .reference
                    .clone()
                    .or_else(|| meta["default_branch"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| "HEAD".into());
                let listing = net
                    .json(
                        &format!("/repos/{repo}/contents?ref={}", encode_path(&branch)),
                        JSON_LIMIT,
                    )
                    .await
                    .ok();
                let entries = listing.as_ref().map(entries).unwrap_or_default();
                let readme = entries
                    .iter()
                    .filter(|entry| !entry.folder)
                    .find(|entry| entry.name.to_ascii_lowercase().starts_with("readme"))
                    .map(|entry| entry.name.clone());
                let readme = match readme {
                    Some(file) => net
                        .raw(
                            &format!("/{repo}/{}/{}", encode_path(&branch), encode_path(&file)),
                            FILE_LIMIT,
                        )
                        .await
                        .ok()
                        .and_then(|bytes| text_of(&bytes).ok()),
                    None => None,
                };
                Ok(repo_reply(
                    &repo,
                    meta,
                    &branch,
                    &entries,
                    readme.as_deref(),
                ))
            }
            Kind::Files { path } => {
                let listing = net
                    .json(&contents(&repo, path, &self.query()), JSON_LIMIT)
                    .await?;
                if listing.is_object() {
                    return Err(format!("{path} is a file: read it with github_read"));
                }
                let entries = entries(&listing);
                let shown = if path.is_empty() { "/" } else { path };
                let mut text = format!("{repo} · {shown} · {} entries\n", entries.len());
                for entry in entries.iter().take(MAX_LISTED) {
                    text.push_str(&entry.line());
                }
                if entries.len() > MAX_LISTED {
                    text.push_str(&format!(
                        "… {} more not shown\n",
                        entries.len() - MAX_LISTED
                    ));
                }
                Ok(Reply {
                    note: format!("Listed {shown} in {repo}"),
                    url: self.web_url(),
                    text,
                })
            }
            Kind::Find { name } => {
                let branch = match &self.reference {
                    Some(reference) => reference.clone(),
                    None => {
                        let meta = net.json(&format!("/repos/{repo}"), JSON_LIMIT).await?;
                        public(&meta, &repo)?["default_branch"]
                            .as_str()
                            .unwrap_or("HEAD")
                            .to_owned()
                    }
                };
                let tree = net
                    .json(
                        &format!("/repos/{repo}/git/trees/{}?recursive=1", encode_path(&branch)),
                        TREE_LIMIT,
                    )
                    .await
                    .map_err(|fault| {
                        if fault.contains("larger") {
                            "The repository is too large to search by name: browse it with github_files".into()
                        } else {
                            fault
                        }
                    })?;
                let mut found: Vec<(String, bool)> = tree["tree"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| {
                        let path = entry["path"].as_str()?;
                        path.to_lowercase()
                            .contains(name.as_str())
                            .then(|| (path.to_owned(), entry["type"] == "tree"))
                    })
                    .collect();
                // Shallow, short paths first: the module before its tests.
                found.sort_by_key(|(path, _)| (path.matches('/').count(), path.len()));
                let total = found.len();
                let mut text = format!("{repo} · {total} paths contain \"{name}\"\n");
                for (path, folder) in found.iter().take(MAX_FOUND) {
                    text.push_str(path);
                    text.push_str(if *folder { "/\n" } else { "\n" });
                }
                if total > MAX_FOUND {
                    text.push_str(&format!(
                        "… {} more; use a longer word\n",
                        total - MAX_FOUND
                    ));
                }
                if tree["truncated"] == true {
                    text.push_str("GitHub listed only part of this large repository.\n");
                }
                if total == 0 {
                    text.push_str(
                        "No file or folder name matches: try another word, or github_files.\n",
                    );
                }
                Ok(Reply {
                    note: format!("Found {total} paths for \"{name}\" in {repo}"),
                    url: self.web_url(),
                    text,
                })
            }
            Kind::Read { path, from, lines } => {
                let reference = self.reference.as_deref().unwrap_or("HEAD");
                let bytes = net
                    .raw(
                        &format!("/{repo}/{}/{}", encode_path(reference), encode_path(path)),
                        FILE_LIMIT,
                    )
                    .await
                    .map_err(|fault| {
                        if fault.starts_with("Not found") {
                            format!("{path} was not found in {repo}: find it with github_find or github_files")
                        } else {
                            fault
                        }
                    })?;
                let text = text_of(&bytes)?;
                Ok(read_reply(
                    &repo,
                    path,
                    &text,
                    *from,
                    *lines,
                    self.web_url(),
                ))
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct Reply {
    pub text: String,
    pub note: String,
    pub url: String,
}

struct Entry {
    name: String,
    folder: bool,
    size: u64,
}
impl Entry {
    fn line(&self) -> String {
        if self.folder {
            format!("{}/\n", self.name)
        } else {
            format!("{} ({})\n", self.name, size(self.size))
        }
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes} B"),
        1024..=1_048_575 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

fn entries(listing: &Value) -> Vec<Entry> {
    let mut entries: Vec<Entry> = listing
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let name = entry["name"].as_str()?.replace(['\n', '\r'], " ");
            Some(Entry {
                folder: matches!(entry["type"].as_str(), Some("dir" | "submodule")),
                size: entry["size"].as_u64().unwrap_or(0),
                name,
            })
        })
        .collect();
    entries.sort_by(|a, b| b.folder.cmp(&a.folder).then(a.name.cmp(&b.name)));
    entries
}

fn public<'v>(meta: &'v Value, repo: &str) -> Result<&'v Value, String> {
    if meta["private"] != false
        || !meta["full_name"]
            .as_str()
            .is_some_and(|name| name.eq_ignore_ascii_case(repo))
    {
        return Err(format!(
            "{repo} is not a public repository Sentinel can read"
        ));
    }
    Ok(meta)
}

fn clip_chars(text: &str, max: usize) -> (String, bool) {
    match text.char_indices().nth(max) {
        Some((end, _)) => (text[..end].to_owned(), true),
        None => (text.to_owned(), false),
    }
}

fn repo_reply(
    repo: &str,
    meta: &Value,
    branch: &str,
    entries: &[Entry],
    readme: Option<&str>,
) -> Reply {
    let field = |key: &str| {
        meta[key]
            .as_str()
            .map(|text| clip_chars(&text.replace(['\n', '\r'], " "), 400).0)
            .unwrap_or_default()
    };
    let mut text = format!("Public repository {repo} · https://github.com/{repo}\n");
    let description = field("description");
    if !description.is_empty() {
        text.push_str(&format!("Description: {description}\n"));
    }
    let language = field("language");
    text.push_str(&format!(
        "Language: {} · Branch: {branch} · Stars: {} · Updated: {}\n",
        if language.is_empty() {
            "unknown"
        } else {
            &language
        },
        meta["stargazers_count"].as_u64().unwrap_or(0),
        field("pushed_at").get(..10).unwrap_or_default(),
    ));
    if meta["archived"] == true {
        text.push_str("Archived (read-only).\n");
    }
    if !entries.is_empty() {
        text.push_str("Top level:\n");
        for entry in entries.iter().take(MAX_LISTED) {
            text.push_str(&entry.line());
        }
    }
    match readme {
        Some(readme) => {
            let (readme, cut) = clip_chars(readme, README_CHARS);
            text.push_str("README:\n");
            text.push_str(&readme);
            if cut {
                text.push_str("\n… README continues; read it with github_read.");
            }
            text.push('\n');
        }
        None => text.push_str("No README at the top level.\n"),
    }
    text.push_str("Next: github_find a name or github_read a path to read the code.");
    Reply {
        note: format!("Read the repository {repo}"),
        url: format!("https://github.com/{repo}"),
        text,
    }
}

fn read_reply(repo: &str, path: &str, text: &str, from: usize, lines: usize, url: String) -> Reply {
    let all: Vec<&str> = text.lines().collect();
    let total = all.len();
    if total == 0 {
        return Reply {
            note: format!("Read {path} in {repo}"),
            url,
            text: format!("{repo}:{path} is empty."),
        };
    }
    if from > total {
        return Reply {
            note: format!("Read {path} in {repo}"),
            url,
            text: format!("{repo}:{path} has {total} lines; from_line {from} is past its end."),
        };
    }
    let mut out = String::new();
    let mut last = from - 1;
    for (index, line) in all.iter().enumerate().skip(from - 1).take(lines) {
        let (line, _) = clip_chars(line, 400);
        let numbered = format!("{:>5}  {line}\n", index + 1);
        if out.len() + numbered.len() > MAX_FILE_REPLY {
            break;
        }
        out.push_str(&numbered);
        last = index + 1;
    }
    let mut head = format!("{repo}:{path} · lines {from}-{last} of {total} · {url}\n");
    if last < total {
        out.push_str(&format!(
            "… {} more lines: github_read with from_line {} for the next part.\n",
            total - last,
            last + 1
        ));
    }
    head.push_str(&out);
    Reply {
        note: format!("Read {path} lines {from}-{last} in {repo}"),
        url,
        text: head,
    }
}

/// File bytes as text: binary files, invalid text and text holding a
/// recognizable credential are refused.
fn text_of(bytes: &[u8]) -> Result<String, String> {
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return Err("That file is binary, not text".into());
    }
    let text = String::from_utf8_lossy(bytes).into_owned();
    if sentinel_agentic::contains_recognized_secret(&text) {
        return Err("That file holds what looks like a credential, so it was withheld".into());
    }
    Ok(text)
}

/// The contents address of a folder; the root has no trailing slash, which
/// GitHub refuses.
fn contents(repo: &str, path: &str, query: &str) -> String {
    if path.is_empty() {
        format!("/repos/{repo}/contents{query}")
    } else {
        format!("/repos/{repo}/contents/{}{query}", encode_path(path))
    }
}

fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_./~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

type NetFuture<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, String>> + Send + 'a>>;

/// The two fixed reads; a fake stands in for it in tests.
trait Net: Send + Sync {
    /// GET `https://api.github.com{path}` as JSON.
    fn json<'a>(&'a self, path: &'a str, limit: usize) -> NetFuture<'a, Value>;
    /// GET `https://raw.githubusercontent.com{path}` as bytes.
    fn raw<'a>(&'a self, path: &'a str, limit: usize) -> NetFuture<'a, Vec<u8>>;
}

struct Live;

impl Net for Live {
    fn json<'a>(&'a self, path: &'a str, limit: usize) -> NetFuture<'a, Value> {
        Box::pin(async move {
            let bytes = get(API, path, limit, true).await?;
            let value: Value =
                serde_json::from_slice(&bytes).map_err(|_| "GitHub's answer could not be read")?;
            let normalized = serde_json::to_string(&value).unwrap_or_default();
            if sentinel_agentic::contains_recognized_secret(&normalized) {
                return Err(
                    "GitHub's answer held what looks like a credential, so it was withheld".into(),
                );
            }
            Ok(value)
        })
    }
    fn raw<'a>(&'a self, path: &'a str, limit: usize) -> NetFuture<'a, Vec<u8>> {
        Box::pin(get(RAW, path, limit, false))
    }
}

struct Resolver;
impl reqwest::dns::Resolve for Resolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            if host != API && host != RAW {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "unexpected GitHub reader host",
                )
                .into());
            }
            let permit = slots().reserve().map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::WouldBlock,
                    "resolution capacity occupied",
                )
            })?;
            worker_slots::launch(
                permit,
                move || checked((host.as_str(), 0).to_socket_addrs()?),
                |_| true,
            )
            .await
            .map_err(|_| std::io::Error::other("resolution did not settle"))?
            .map_err(Into::into)
        })
    }
}

fn slots() -> &'static Arc<Slots> {
    static SLOTS: OnceLock<Arc<Slots>> = OnceLock::new();
    SLOTS.get_or_init(|| Arc::new(Slots::new(4)))
}

/// Every resolved address must be public, at most 32 of them.
fn checked(
    addresses: impl Iterator<Item = std::net::SocketAddr>,
) -> Result<reqwest::dns::Addrs, std::io::Error> {
    let mut kept = Vec::new();
    for address in addresses.take(33) {
        if kept.len() == 32 || !sentinel_agentic::public_asset::public_address(address.ip()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "non-public address or resolution limit",
            ));
        }
        kept.push(address);
    }
    if kept.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "empty resolution",
        ));
    }
    Ok(Box::new(kept.into_iter()))
}

fn client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Option<Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .no_proxy()
                .redirect(Policy::none())
                .dns_resolver(Arc::new(Resolver))
                .https_only(true)
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(20))
                .user_agent(USER_AGENT)
                .build()
                .ok()
        })
        .as_ref()
        .ok_or_else(|| "The GitHub reader could not start".into())
}

async fn get(host: &str, path: &str, limit: usize, api: bool) -> Result<Vec<u8>, String> {
    let mut request = client()?.get(format!("https://{host}{path}"));
    if api {
        request = request
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
    }
    let mut response = request.send().await.map_err(|_| {
        "GitHub could not be reached; check the connection and try again".to_owned()
    })?;
    status(&response)?;
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(larger(limit));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "GitHub's answer was cut off; try again".to_owned())?
    {
        if bytes.len() + chunk.len() > limit {
            return Err(larger(limit));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn larger(limit: usize) -> String {
    format!(
        "That is larger than the {} the reader takes",
        size(limit as u64)
    )
}

fn status(response: &reqwest::Response) -> Result<(), String> {
    let code = response.status();
    if code == StatusCode::OK {
        return Ok(());
    }
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    Err(match code.as_u16() {
        404 => "Not found: the repository, branch or path does not exist, or the repository is private (Sentinel reads only public repositories)".into(),
        403 | 429 if header("x-ratelimit-remaining").as_deref() == Some("0") => {
            let wait = header("x-ratelimit-reset")
                .and_then(|reset| reset.parse::<u64>().ok())
                .and_then(|reset| {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()?
                        .as_secs();
                    Some(reset.saturating_sub(now).div_ceil(60).max(1))
                });
            match wait {
                Some(minutes) => format!("GitHub's limit for anonymous reads (60 an hour) is used up; it resets in about {minutes} minutes. Files already listed can still be read with github_read."),
                None => "GitHub's limit for anonymous reads (60 an hour) is used up; try again later. Files already listed can still be read with github_read.".into(),
            }
        }
        301 | 302 | 307 | 308 => "The repository moved: ask the person for its new address".into(),
        451 => "GitHub blocks this repository".into(),
        _ => format!("GitHub refused the read ({})", code.as_u16()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn names_come_from_pasted_links_and_owner_name() {
        let named = name("https://github.com/cobor1959-wq/sentinel-browser").unwrap();
        assert_eq!(
            (named.owner.as_str(), named.name.as_str()),
            ("cobor1959-wq", "sentinel-browser")
        );
        assert_eq!(named.path, None);
        let named = name("github.com/tokio-rs/axum/blob/main/axum/src/routing/mod.rs#L10").unwrap();
        assert_eq!(named.view, Some("blob"));
        assert_eq!(named.reference.as_deref(), Some("main"));
        assert_eq!(named.path.as_deref(), Some("axum/src/routing/mod.rs"));
        let named = name("<https://www.github.com/a/b.git>").unwrap();
        assert_eq!(named.name, "b");
        let named = name("https://raw.githubusercontent.com/a/b/dev/src/x.py").unwrap();
        assert_eq!(
            (named.reference.as_deref(), named.path.as_deref()),
            (Some("dev"), Some("src/x.py"))
        );
        assert!(name("tokio-rs/axum").is_some());
        for bad in [
            "https://gitlab.com/a/b",
            "https://evil.example/github.com/a/b",
            "https://github.com/settings/tokens",
            "https://github.com/a",
            "a/b/c",
            "../b",
            "https://github.com/a/b/blob/main/../../etc/passwd",
        ] {
            let parsed = name(bad);
            assert!(
                parsed.is_none() || parsed.as_ref().unwrap().path.is_none(),
                "{bad}: {parsed:?}"
            );
        }
        assert!(name("https://github.com/a/b/blob/main/../../etc/passwd")
            .unwrap()
            .path
            .is_none());
    }

    #[test]
    fn calls_outside_their_shape_are_refused() {
        assert!(Request::parse("github_read", &json!({"repo": "a/b"})).is_err());
        assert!(Request::parse("github_read", &json!({"repo": "a/b", "path": "../x"})).is_err());
        assert!(Request::parse(
            "github_files",
            &json!({"repo": "a/b", "ref": "--upload-pack"})
        )
        .is_err());
        assert!(Request::parse("github_repo", &json!({"repo": "nope"})).is_err());
        assert!(Request::parse("github_find", &json!({"repo": "a/b"})).is_err());
        assert!(Request::parse("github_push", &json!({"repo": "a/b"})).is_err());
        let read = Request::parse(
            "github_read",
            &json!({"repo": "https://github.com/a/b/blob/v1/src/lib.rs", "lines": 9999}),
        )
        .unwrap();
        assert_eq!(read.reference.as_deref(), Some("v1"));
        assert_eq!(
            read.kind,
            Kind::Read {
                path: "src/lib.rs".into(),
                from: 1,
                lines: MAX_LINES
            }
        );
    }

    #[test]
    fn web_fetch_of_a_repository_address_reads_code() {
        let (tool, args) = Request::from_address("https://github.com/a/b").unwrap();
        assert_eq!((tool, args), ("github_repo", json!({"repo": "a/b"})));
        let (tool, args) =
            Request::from_address("https://github.com/a/b/blob/main/src/x.rs").unwrap();
        assert_eq!(tool, "github_read");
        assert_eq!(
            args,
            json!({"repo": "a/b", "ref": "main", "path": "src/x.rs"})
        );
        let (tool, _) = Request::from_address("https://github.com/a/b/tree/main/src").unwrap();
        assert_eq!(tool, "github_files");
        assert!(Request::from_address("https://github.com/a/b/issues/3").is_none());
        assert!(Request::from_address("https://github.com/a/b/pull/3").is_none());
        assert!(Request::from_address("https://example.com/a/b").is_none());
        assert!(Request::from_address("a/b").is_none());
    }

    struct Fake {
        json: HashMap<String, Value>,
        raw: HashMap<String, Vec<u8>>,
    }
    impl Net for Fake {
        fn json<'a>(&'a self, path: &'a str, _: usize) -> NetFuture<'a, Value> {
            let found = self.json.get(path).cloned();
            Box::pin(async move { found.ok_or_else(|| format!("Not found: {path}")) })
        }
        fn raw<'a>(&'a self, path: &'a str, _: usize) -> NetFuture<'a, Vec<u8>> {
            let found = self.raw.get(path).cloned();
            Box::pin(async move { found.ok_or_else(|| format!("Not found: {path}")) })
        }
    }

    fn fake() -> Fake {
        let mut json = HashMap::new();
        json.insert(
            "/repos/a/b".into(),
            json!({"full_name": "a/b", "private": false, "default_branch": "main", "description": "A demo", "language": "Rust", "stargazers_count": 3, "pushed_at": "2026-11-30T10:00:00Z"}),
        );
        json.insert(
            "/repos/a/b/contents?ref=main".into(),
            json!([{"name": "src", "type": "dir"}, {"name": "README.md", "type": "file", "size": 20}]),
        );
        json.insert(
            "/repos/a/b/git/trees/main?recursive=1".into(),
            json!({"tree": [{"path": "src", "type": "tree"}, {"path": "src/auth/login.rs", "type": "blob"}, {"path": "tests/login_test.rs", "type": "blob"}], "truncated": false}),
        );
        json.insert(
            "/repos/a/p".into(),
            json!({"full_name": "a/p", "private": true}),
        );
        let mut raw = HashMap::new();
        raw.insert("/a/b/main/README.md".into(), b"# Demo\nHello".to_vec());
        let code: String = (1..=250).map(|n| format!("line {n}\n")).collect();
        raw.insert("/a/b/HEAD/src/lib.rs".into(), code.into_bytes());
        raw.insert(
            "/a/b/HEAD/key.txt".into(),
            b"token ghp_abcdefghijklmnopqrstuvwxyz0123456789".to_vec(),
        );
        raw.insert("/a/b/HEAD/logo.png".into(), vec![0x89, b'P', 0, 0]);
        Fake { json, raw }
    }

    fn run(tool: &str, args: Value) -> Result<Reply, String> {
        let request = Request::parse(tool, &args).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(request.run(&fake()))
    }

    #[test]
    fn a_repository_reads_as_summary_listing_and_readme() {
        let reply = run("github_repo", json!({"repo": "https://github.com/a/b"})).unwrap();
        assert!(
            reply.text.contains("Language: Rust · Branch: main"),
            "{}",
            reply.text
        );
        assert!(
            reply.text.contains("src/\nREADME.md (20 B)"),
            "{}",
            reply.text
        );
        assert!(reply.text.contains("# Demo\nHello"));
        assert!(run("github_repo", json!({"repo": "a/p"}))
            .unwrap_err()
            .contains("not a public"));
    }

    #[test]
    fn files_read_as_numbered_lines_in_bounded_parts() {
        let reply = run("github_read", json!({"repo": "a/b", "path": "src/lib.rs"})).unwrap();
        assert!(reply.text.contains("lines 1-200 of 250"));
        assert!(reply.text.contains("  200  line 200\n"));
        assert!(!reply.text.contains("line 201\n"));
        assert!(reply.text.contains("from_line 201"));
        let next = run(
            "github_read",
            json!({"repo": "a/b", "path": "src/lib.rs", "from_line": 201}),
        )
        .unwrap();
        assert!(next.text.contains("lines 201-250 of 250"));
        assert!(
            run("github_read", json!({"repo": "a/b", "path": "key.txt"}))
                .unwrap_err()
                .contains("credential")
        );
        assert!(
            run("github_read", json!({"repo": "a/b", "path": "logo.png"}))
                .unwrap_err()
                .contains("binary")
        );
        assert!(
            run("github_read", json!({"repo": "a/b", "path": "gone.rs"}))
                .unwrap_err()
                .contains("github_find")
        );
    }

    #[test]
    fn find_lists_matching_paths_shallow_first() {
        let reply = run("github_find", json!({"repo": "a/b", "name": "Login"})).unwrap();
        assert!(
            reply.text.contains("2 paths contain \"login\""),
            "{}",
            reply.text
        );
        let tests = reply.text.find("tests/login_test.rs").unwrap();
        let module = reply.text.find("src/auth/login.rs").unwrap();
        assert!(tests < module);
    }

    #[test]
    fn only_public_addresses_are_admitted() {
        use std::net::{IpAddr, SocketAddr};
        let addr = |text: &str| SocketAddr::new(text.parse::<IpAddr>().unwrap(), 0);
        assert!(checked(vec![addr("127.0.0.1")].into_iter()).is_err());
        assert!(checked(vec![addr("140.82.112.6"), addr("10.0.0.1")].into_iter()).is_err());
        assert!(checked(Vec::new().into_iter()).is_err());
        assert!(checked(vec![addr("140.82.112.6")].into_iter()).is_ok());
    }
}
