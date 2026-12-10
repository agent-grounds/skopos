//! Repository, worktree and revision from `git` in a session's directory. §FS-praktor.2
//!
//! Only git's own metadata is read; no file a call names is opened, and the
//! origin URL is reduced to its last two path components before it is kept.

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path, process::Command};

/// What a session is attributed to, as stored on each of its events.
#[derive(Clone, Debug)]
pub struct Attribution {
    pub repository: String,
    pub worktree: String,
    pub revision: Option<String>,
    pub revision_source: RevisionSource,
}

/// Where a revision came from: the source's record, today's checkout, or nowhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RevisionSource {
    Recorded,
    Checkout,
    Unknown,
}

/// Facts git states for one directory, cached because sessions share checkouts.
#[derive(Clone)]
struct Facts {
    prefix: String,
    origin: Option<String>,
    head: Option<String>,
}

pub struct Resolver {
    moved: Vec<(String, String)>,
    repository: Option<String>,
    cache: BTreeMap<String, Result<Facts, &'static str>>,
}

fn normalized(path: &str) -> Option<String> {
    let parts = crate::validation::lexical_absolute(path)?;
    Some(format!("/{}", parts.join("/")))
}

/// `FROM=TO`, both absolute: a checkout recorded under FROM now lives under TO.
fn moved(spec: &str) -> Result<(String, String)> {
    let (from, to) = spec.split_once('=').context("--moved takes FROM=TO")?;
    let from = normalized(from).context("--moved FROM must be an absolute path")?;
    let to = normalized(to).context("--moved TO must be an absolute path")?;
    Ok((from, to))
}

/// The last two path components of a remote URL; host, user and credential dropped.
pub fn repository_of(url: &str) -> Option<String> {
    let url = url.trim();
    let path = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/').map_or("", |(_, path)| path),
        None => match url.split_once(':') {
            Some((host, path)) if !host.contains('/') => path,
            _ => url,
        },
    };
    let parts: Vec<_> = path
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let keep = parts.len().min(2);
    (keep > 0).then(|| parts[parts.len() - keep..].join("/"))
}

fn git(dir: &str, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

impl Resolver {
    pub fn new(moved_specs: &[String], repository: Option<String>) -> Result<Self> {
        if let Some(repository) = &repository {
            ensure!(!repository.trim().is_empty(), "--repository is empty");
        }
        let mut moved = moved_specs
            .iter()
            .map(|spec| moved(spec))
            .collect::<Result<Vec<_>>>()?;
        // The longest FROM wins, so a nested move overrides its parent's.
        moved.sort_by_key(|(from, _)| std::cmp::Reverse(from.len()));
        Ok(Self {
            moved,
            repository,
            cache: BTreeMap::new(),
        })
    }

    fn located(&self, dir: &str) -> String {
        for (from, to) in &self.moved {
            if dir == from {
                return to.clone();
            }
            let rest = dir
                .strip_prefix(from.as_str())
                .filter(|rest| rest.starts_with('/'));
            if let Some(rest) = rest {
                return format!("{}{rest}", to.trim_end_matches('/'));
            }
        }
        dir.to_string()
    }

    fn facts(&mut self, located: &str) -> Result<Facts, &'static str> {
        if let Some(cached) = self.cache.get(located) {
            return cached.clone();
        }
        let facts = if !Path::new(located).is_dir() {
            Err("missing_directory")
        } else {
            // Git answers in a `.git` directory or a bare repository: no worktree. §FS-praktor.2
            let answer = git(
                located,
                &["rev-parse", "--is-inside-work-tree", "--show-prefix"],
            );
            match answer.as_deref().and_then(|a| a.strip_prefix("true")) {
                None => Err("not_a_checkout"),
                Some(prefix) => Ok(Facts {
                    prefix: prefix.trim_start_matches('\n').to_string(),
                    origin: git(located, &["config", "--get", "remote.origin.url"]),
                    head: git(located, &["rev-parse", "--verify", "-q", "HEAD"]),
                }),
            }
        };
        self.cache.insert(located.to_string(), facts.clone());
        facts
    }

    /// Attribute a session run in `dir`; `commit` is the source's own record. §FS-praktor.2
    pub fn resolve(
        &mut self,
        dir: &str,
        commit: Option<&str>,
    ) -> Result<Attribution, &'static str> {
        let dir = normalized(dir).ok_or("relative_directory")?;
        let facts = self.facts(&self.located(&dir))?;
        let mut parts: Vec<_> = dir.split('/').filter(|p| !p.is_empty()).collect();
        for component in facts.prefix.split('/').filter(|p| !p.is_empty()).rev() {
            // A prefix whose names the recorded directory lacks has no lexical root.
            if parts.pop() != Some(component) {
                return Err("ambiguous_root");
            }
        }
        let repository = match &self.repository {
            Some(repository) => repository.clone(),
            None => facts
                .origin
                .as_deref()
                .and_then(repository_of)
                .ok_or("no_repository")?,
        };
        let commit = commit.filter(|c| !c.trim().is_empty());
        let (revision, revision_source) = match (commit, facts.head) {
            (Some(commit), _) => (Some(commit.to_string()), RevisionSource::Recorded),
            (None, Some(head)) => (Some(head), RevisionSource::Checkout),
            (None, None) => (None, RevisionSource::Unknown),
        };
        Ok(Attribution {
            repository,
            worktree: format!("/{}", parts.join("/")),
            revision,
            revision_source,
        })
    }
}
