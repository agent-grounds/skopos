//! Map one attributed praktor session onto `skopos.event.v1`, counting what v1
//! cannot hold. §FS-praktor.3
//!
//! An observation's ID hashes its praktor identity, never its run, so a copy of a
//! call imported under another session is recognized as one. §FS-praktor.4

use crate::checkout::{Attribution, RevisionSource};
use crate::event::{self, *};
use crate::praktor::{self, Access, Form, Item, Scope, Session, Source};
use crate::validation::local_path;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub struct Options {
    pub task: Option<String>,
    /// The caller's name for every session's agent, else the harness. §FS-praktor.2
    pub agent: Option<String>,
    pub complete: bool,
}

/// What one session's stream held, by how skopos took it. §FS-praktor.3
#[derive(Debug, Default, Serialize)]
pub struct Observed {
    pub recorded_reads: u64,
    pub inferred_reads: u64,
    pub attached_reads: u64,
    pub edits: u64,
    pub context_resets: u64,
    pub searches: u64,
    pub outside: u64,
}

#[derive(Debug, Serialize)]
pub struct SessionReport {
    pub session: String,
    pub path: String,
    pub run_id: String,
    pub task_id: String,
    pub agent_id: String,
    pub repository: String,
    pub worktree: String,
    pub revision: Option<String>,
    pub revision_source: RevisionSource,
    pub coverage: String,
    pub reasons: Vec<String>,
    pub whole: bool,
    pub sealed: bool,
    pub observed: Observed,
}

/// Where a run stands after the headers of it mapped so far: the next header of
/// a resumed session continues its numbers, epoch and observations. §FS-praktor.5
#[derive(Default)]
pub struct Run {
    sequence: u64,
    step: u64,
    epoch: u64,
    ids: BTreeSet<String>,
    coverage: event::Coverage,
    closing: Option<String>,
    /// A header of it is not whole, is held open, or did not map.
    pub broken: bool,
    pub sealed: bool,
}

struct Builder<'a> {
    id: &'a str,
    task: String,
    agent: &'a str,
    on: &'a Attribution,
    model: Option<String>,
    run: &'a mut Run,
    events: Vec<Event>,
}

impl Builder<'_> {
    fn push(&mut self, key: impl Serialize, timestamp: &str, data: EventData) {
        self.run.sequence += 1;
        let key = serde_json::to_vec(&key).expect("string tuple serialization cannot fail");
        let id = format!("praktor:{:x}", Sha256::digest(key));
        // A subject a record, or two headers of a run, name twice is one observation.
        if !self.run.ids.insert(id.clone()) {
            return;
        }
        self.events.push(Event {
            schema: SCHEMA.to_string(),
            event_id: id,
            run_id: self.id.to_string(),
            task_id: self.task.clone(),
            repository: self.on.repository.clone(),
            worktree: self.on.worktree.clone(),
            revision: self.on.revision.clone(),
            agent_id: self.agent.to_string(),
            session_id: self.id.to_string(),
            model: self.model.clone(),
            epoch: self.run.epoch,
            sequence: self.run.sequence,
            step: self.run.step,
            timestamp: timestamp.to_string(),
            data,
        });
    }
}

fn provenance(subject: &praktor::Subject) -> Result<Provenance> {
    Ok(match (subject.source, subject.confidence) {
        (Source::Tool, praktor::Confidence::Recorded) => Provenance {
            method: Method::NativeTranscript,
            exposure: Exposure::ToolReturned,
            confidence: event::Confidence::Recorded,
        },
        (Source::Shell, praktor::Confidence::Inferred) => Provenance {
            method: Method::ShellInference,
            exposure: Exposure::ToolReturned,
            confidence: event::Confidence::Inferred,
        },
        _ => bail!(
            "praktor subject {} mixes source and confidence",
            subject.path
        ),
    })
}

/// Each event's instant: an undated one takes the last before it, rhei's start
/// counting as the first, else the session's first, which growth never changes. §FS-praktor.3
fn instants(session: &Session) -> Option<(Vec<String>, Option<String>)> {
    let own: Vec<_> = session
        .items
        .iter()
        .map(|item| match item {
            Item::Tool(tool) => tool.returned_at.as_ref().or(tool.called_at.as_ref()),
            Item::Context(context) => context.at.as_ref(),
        })
        .collect();
    let started = session
        .header
        .rhei
        .as_ref()
        .and_then(|r| r.started.as_ref());
    let mut last = started.or_else(|| own.iter().flatten().next().copied());
    let mut filled = Vec::with_capacity(own.len());
    for instant in own {
        last = instant.or(last);
        filled.push(last?.clone());
    }
    Some((filled, last.cloned()))
}

/// One header's events and report, continuing `run`; `None` when no instant dates
/// it. The run's `last` header seals it. §FS-praktor.3 §FS-praktor.5
pub fn session(
    session: &Session,
    id: &str,
    on: &Attribution,
    options: &Options,
    run: &mut Run,
    last: bool,
) -> Result<Option<(Vec<Event>, SessionReport)>> {
    let header = &session.header;
    let Some((instants, closing)) = instants(session) else {
        return Ok(None);
    };
    let task = options
        .task
        .clone()
        .or_else(|| header.rhei.as_ref().and_then(|r| r.task.clone()))
        .unwrap_or_else(|| id.split('/').next().unwrap_or(id).to_string());
    let mut b = Builder {
        id,
        task,
        agent: options
            .agent
            .as_deref()
            .or(header.harness.as_deref())
            .unwrap_or("unknown"),
        on,
        model: header.model.clone(),
        run,
        events: Vec::new(),
    };
    let mut seen = Observed::default();
    let mut last_step: Option<&str> = None;
    for (item, at) in session.items.iter().zip(&instants) {
        match item {
            Item::Tool(tool) => {
                if last_step != Some(tool.step.as_str()) {
                    b.run.step += 1;
                    last_step = Some(&tool.step);
                }
                b.model = tool.model.clone().or_else(|| header.model.clone());
                // Only then does praktor say the digest is that one read's output. §FS-praktor.3
                let own = tool.output.form == Form::Text && tool.output.scope == Scope::Subject;
                for subject in &tool.subjects {
                    if subject.access == Access::Search {
                        seen.searches += 1;
                        continue;
                    }
                    let Some(path) = local_path(&on.worktree, &subject.path) else {
                        seen.outside += 1;
                        continue;
                    };
                    let key = (
                        "subject",
                        &tool.id,
                        subject.access,
                        &subject.path,
                        &subject.requested,
                    );
                    let data = if subject.access == Access::Read {
                        let provenance = provenance(subject)?;
                        if provenance.confidence == event::Confidence::Recorded {
                            seen.recorded_reads += 1;
                        } else {
                            seen.inferred_reads += 1;
                        }
                        let whole = subject.truncated == Some(false);
                        EventData::Read(Read {
                            path,
                            requested: subject.requested.as_ref().map(|r| RequestedRange {
                                start: r.start,
                                end: r.end,
                            }),
                            delivered: subject.delivered.as_ref().filter(|_| whole).and_then(|r| {
                                r.end.map(|end| LineRange {
                                    start: r.start,
                                    end,
                                })
                            }),
                            grund: None,
                            bytes: tool.output.bytes.filter(|_| own),
                            output_sha256: tool.output.sha256.clone().filter(|_| own),
                            estimated_tokens: None,
                            provenance,
                            truncated: subject.truncated,
                        })
                    } else {
                        seen.edits += 1;
                        EventData::Edit { path }
                    };
                    b.push(key, at, data);
                }
            }
            Item::Context(context) => {
                b.run.step += 1;
                last_step = None;
                if context.kind != "attachment" {
                    // A compaction, a clear, or a boundary of a kind not known yet.
                    b.run.epoch += 1;
                    seen.context_resets += 1;
                    b.push(
                        ("boundary", id, &context.id),
                        at,
                        EventData::ContextReset {},
                    );
                    continue;
                }
                for file in &context.subjects {
                    let Some(path) = local_path(&on.worktree, &file.path) else {
                        seen.outside += 1;
                        continue;
                    };
                    seen.attached_reads += 1;
                    let key = ("attached", &context.id, &file.path, &file.via);
                    let read = Read {
                        path,
                        requested: None,
                        delivered: None,
                        grund: None,
                        bytes: file.bytes,
                        output_sha256: file.sha256.clone(),
                        estimated_tokens: None,
                        provenance: Provenance {
                            method: Method::NativeTranscript,
                            exposure: Exposure::HarnessAttached,
                            confidence: event::Confidence::Recorded,
                        },
                        truncated: None,
                    };
                    b.push(key, at, EventData::Read(read));
                }
            }
        }
    }
    let coverage = &header.coverage;
    let counts = &coverage.counts;
    let whole = session.whole();
    // EOF proves nothing; praktor's own word that events wait keeps a run open. §FS-praktor.4
    b.run.broken |= !whole || counts.pending > 0 || coverage.open == Some(true);
    // A sum past u64 refuses the stream rather than wrap or panic. §FS-praktor.4
    let sum = |total: u64, count: u64| {
        let message = || format!("praktor's counts for session {id} exceed u64");
        total.checked_add(count).with_context(message)
    };
    let unsupported = [
        counts.unpaired_calls,
        counts.unpaired_results,
        counts.unsupported,
        counts.unattributed,
        counts.unobserved,
        counts.unrecognized,
        seen.searches,
        seen.outside,
    ];
    let reads = seen.recorded_reads + seen.inferred_reads + seen.attached_reads;
    let total = &mut b.run.coverage;
    total.selected_entries = sum(total.selected_entries, counts.lines)?;
    total.recognized_reads = sum(total.recognized_reads, reads)?;
    let before = total.unsupported_tool_results;
    total.unsupported_tool_results = unsupported.into_iter().try_fold(before, sum)?;
    total.failed_tool_results = sum(total.failed_tool_results, counts.failed)?;
    b.run.closing = closing.or(b.run.closing.take());
    // A resumed session is sealed once, after its last header, counting all of them. §FS-praktor.5
    let sealed = options.complete && last && !b.run.broken;
    if sealed {
        let Some(closing) = b.run.closing.clone() else {
            return Ok(None);
        };
        let summary = EventData::ImportSummary(b.run.coverage.clone());
        b.run.step += 1;
        b.push(("summary", id), &closing, summary);
        b.run.step += 1;
        let end = EventData::RunEnd {
            outcome: Outcome::Unknown,
        };
        b.push(("end", id), &closing, end);
        b.run.sealed = true;
    }
    let report = SessionReport {
        session: id.to_string(),
        path: header.path.clone(),
        run_id: id.to_string(),
        task_id: b.task.clone(),
        agent_id: b.agent.to_string(),
        repository: on.repository.clone(),
        worktree: on.worktree.clone(),
        revision: on.revision.clone(),
        revision_source: on.revision_source,
        coverage: coverage.state.clone(),
        reasons: coverage.reasons.clone(),
        whole,
        sealed,
        observed: seen,
    };
    Ok(Some((b.events, report)))
}
