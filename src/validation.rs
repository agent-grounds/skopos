//! Reject overclaims and inconsistent event histories. §FS-events §FS-ledger.1

use crate::event::*;
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// A drive (`C:`) or a URI scheme (`scheme://`) opens no repository path; any
/// other colon is part of a file name. §FS-events.2
fn foreign(path: &str) -> bool {
    let first = path.split('/').next().unwrap_or_default();
    let drive = matches!(first.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    let uri = path.split_once("://").is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    drive || uri
}

pub fn relative_path(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty() && !path.contains('\\'),
        "path must be repository-relative POSIX text"
    );
    ensure!(!foreign(path), "path must not be a drive path or URI");
    ensure!(
        !path.chars().any(char::is_control)
            && path.split('/').all(|part| !matches!(part, "" | "." | "..")),
        "path must be normalized and repository-relative"
    );
    Ok(())
}

/// Absolute path components after a lexical `.`/`..` walk; `None` if relative or above `/`.
pub(crate) fn lexical_absolute(path: &str) -> Option<Vec<&str>> {
    if !path.starts_with('/') || path.contains('\\') {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts)
}

/// `path`, joined to `cwd` when relative, as a path relative to `cwd`; `None` when
/// it lies outside `cwd` or is `cwd` itself. Lexical: no symlink is resolved. §FS-pi.2
pub(crate) fn local_path(cwd: &str, path: &str) -> Option<String> {
    // A URI's `//` would collapse in the lexical walk below.
    if foreign(path) {
        return None;
    }
    let absolute = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("{cwd}/{path}")
    };
    let root = lexical_absolute(cwd)?;
    let target = lexical_absolute(&absolute)?;
    if !target.starts_with(&root) {
        return None;
    }
    let relative = target[root.len()..].join("/");
    relative_path(&relative).ok()?;
    Some(relative)
}

fn nonempty(value: &str, name: &str) -> Result<()> {
    ensure!(!value.trim().is_empty(), "{name} must not be empty");
    ensure!(
        !value.chars().any(char::is_control),
        "{name} contains control characters"
    );
    Ok(())
}

pub fn event(event: &Event) -> Result<()> {
    ensure!(
        event.schema == SCHEMA,
        "unsupported event schema: {}",
        event.schema
    );
    for (name, value) in [
        ("event_id", &event.event_id),
        ("run_id", &event.run_id),
        ("task_id", &event.task_id),
        ("repository", &event.repository),
        ("worktree", &event.worktree),
        ("agent_id", &event.agent_id),
        ("session_id", &event.session_id),
        ("timestamp", &event.timestamp),
    ] {
        nonempty(value, name)?;
    }
    ensure!(
        Path::new(&event.worktree).is_absolute(),
        "worktree must be absolute"
    );
    for value in [&event.revision, &event.model].into_iter().flatten() {
        nonempty(value, "revision/model")?;
    }
    ensure!(
        event.sequence > 0 && event.sequence <= i64::MAX as u64,
        "invalid sequence"
    );
    ensure!(event.step > 0, "step must be positive");
    match &event.data {
        EventData::Read(read) => validate_read(read)?,
        EventData::Edit { path } => relative_path(path)?,
        _ => {}
    }
    Ok(())
}

fn validate_read(read: &Read) -> Result<()> {
    relative_path(&read.path)?;
    if let Some(range) = &read.requested {
        ensure!(
            range.start > 0 && range.end.is_none_or(|end| end >= range.start),
            "invalid requested line range"
        );
    }
    if let Some(range) = &read.delivered {
        ensure!(
            range.start > 0 && range.end >= range.start,
            "invalid inclusive line range"
        );
    }
    if let Some(ground) = &read.grund {
        nonempty(&ground.id, "grund.id")?;
        if let Some(section) = &ground.section {
            nonempty(section, "grund.section")?;
        }
    }
    if let Some(hash) = &read.output_sha256 {
        ensure!(
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
            "output_sha256 must contain 64 lowercase hexadecimal digits"
        );
    }
    ensure!(
        read.delivered.is_none() || read.truncated == Some(false),
        "an exact delivered range requires known untruncated output"
    );
    let p = &read.provenance;
    if p.method == Method::OsTrace {
        ensure!(
            p.exposure == Exposure::FilesystemOnly && p.confidence == Confidence::Inferred,
            "OS access cannot establish model-context exposure"
        );
    }
    if p.method == Method::ShellInference {
        ensure!(
            p.confidence == Confidence::Inferred && p.exposure != Exposure::ModelSubmitted,
            "shell inference cannot establish model submission"
        );
    }
    if p.exposure == Exposure::HarnessAttached {
        ensure!(
            matches!(p.method, Method::NativeTranscript | Method::Runtime)
                && p.confidence == Confidence::Recorded,
            "a harness attachment is recorded by a transcript or the runtime"
        );
        ensure!(
            read.requested.is_none() && read.delivered.is_none(),
            "a harness attachment names no line range"
        );
    }
    if p.exposure == Exposure::FilesystemOnly {
        ensure!(
            read.bytes.is_none()
                && read.estimated_tokens.is_none()
                && read.output_sha256.is_none()
                && read.delivered.is_none(),
            "filesystem-only access cannot measure returned content"
        );
    }
    Ok(())
}

/// An event ID with the run and session it belongs to, for a refusal to name. §FS-praktor.5
pub(crate) fn origin(event: &Event) -> String {
    let (id, run, session) = (&event.event_id, &event.run_id, &event.session_id);
    format!("{id} in session {session} of run {run}")
}

/// Validate insertion order after exact duplicates have been removed. §FS-ledger.1
pub fn history(events: &[Event]) -> Result<()> {
    let mut ids = BTreeSet::new();
    let mut runs: BTreeMap<&str, &Event> = BTreeMap::new();
    let mut sessions: BTreeMap<(&str, &str, &str), &Event> = BTreeMap::new();
    let mut sealed = BTreeSet::new();
    for current in events {
        event(current).with_context(|| format!("event {}", origin(current)))?;
        ensure!(
            ids.insert(&current.event_id),
            "duplicate event ID {}",
            origin(current)
        );
        ensure!(
            !sealed.contains(&current.run_id),
            "run {} is sealed: event {} follows its end",
            current.run_id,
            origin(current)
        );
        if let Some(first) = runs.get(current.run_id.as_str()) {
            ensure!(
                first.repository == current.repository
                    && first.worktree == current.worktree
                    && first.revision == current.revision
                    && first.task_id == current.task_id,
                "inconsistent metadata for run {} at event {}",
                current.run_id,
                origin(current)
            );
        } else {
            runs.insert(&current.run_id, current);
        }
        let key = (
            current.run_id.as_str(),
            current.agent_id.as_str(),
            current.session_id.as_str(),
        );
        if let Some(previous) = sessions.insert(key, current) {
            ensure!(
                current.sequence > previous.sequence && current.step >= previous.step,
                "sequence/step does not advance in {}",
                origin(current)
            );
            let valid_epoch = if matches!(current.data, EventData::ContextReset {}) {
                current.epoch > previous.epoch
            } else {
                current.epoch == previous.epoch
            };
            ensure!(
                valid_epoch,
                "epoch changes require context_reset: {}",
                origin(current)
            );
        }
        if matches!(current.data, EventData::RunEnd { .. }) {
            sealed.insert(&current.run_id);
        }
    }
    Ok(())
}
