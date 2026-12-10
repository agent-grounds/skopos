//! Attribute each session of a praktor stream, map it, and report the rest. §FS-praktor.2 §FS-praktor.4
//!
//! The headers of a resumed session are one run, numbered on from what the
//! stream mapped and the ledger holds for it. §FS-praktor.5

use crate::checkout::Resolver;
use crate::event::{Event, EventData};
use crate::praktor::Stream;
use crate::praktor_map::{self, Options, Run, SessionReport};
use anyhow::{Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize)]
pub struct Unattributed {
    pub session: String,
    pub path: String,
    pub reason: &'static str,
}

#[derive(Debug, Serialize)]
pub struct StreamReport {
    pub ended: bool,
    pub exit: Option<i64>,
    pub sessions: usize,
    pub cut: bool,
}

#[derive(Debug, Serialize)]
pub struct Mapped {
    #[serde(skip)]
    pub events: Vec<Event>,
    pub stream: StreamReport,
    pub sessions: Vec<SessionReport>,
    pub unreadable: Vec<String>,
    pub unattributed: Vec<Unattributed>,
}

/// Attribute and map every readable session; report the rest. §FS-praktor.2 §FS-praktor.4
pub fn map(stream: &Stream, resolver: &mut Resolver, options: &Options) -> Result<Mapped> {
    let mut mapped = Mapped {
        events: Vec::new(),
        stream: StreamReport {
            ended: stream.end.is_some(),
            exit: stream.end.as_ref().map(|end| end.exit),
            sessions: stream.sessions.len(),
            cut: stream.cut(),
        },
        sessions: Vec::new(),
        unreadable: Vec::new(),
        unattributed: Vec::new(),
    };
    let mut directories: BTreeMap<&str, &str> = BTreeMap::new();
    // The last header naming a session closes its run. §FS-praktor.5
    let mut last = BTreeMap::new();
    for (index, current) in stream.sessions.iter().enumerate() {
        if let Some(id) = current.header.session.as_deref() {
            last.insert(id, index);
        }
    }
    let mut runs: BTreeMap<&str, Run> = BTreeMap::new();
    for (index, current) in stream.sessions.iter().enumerate() {
        let header = &current.header;
        let readable =
            header.harness.is_some() && !header.coverage.reasons.iter().any(|r| r == "unreadable");
        let Some(id) = header.session.as_deref().filter(|_| readable) else {
            if let Some(id) = header.session.as_deref() {
                runs.entry(id).or_default().broken = true;
            }
            mapped.unreadable.push(header.path.clone());
            continue;
        };
        // A subagent runs where its parent does; rhei names the checkout it started.
        let directory = header
            .cwd
            .as_deref()
            .or_else(|| {
                header
                    .parent_session
                    .as_deref()
                    .and_then(|p| directories.get(p).copied())
            })
            .or_else(|| {
                header
                    .rhei
                    .as_ref()
                    .and_then(|r| r.checkout_root.as_deref())
            });
        let attributed = match directory {
            Some(directory) => {
                directories.insert(id, directory);
                resolver.resolve(directory, header.commit.as_deref())
            }
            None => Err("no_directory"),
        };
        let run = runs.entry(id).or_default();
        let mapped_session = match attributed {
            Ok(on) => praktor_map::session(current, id, &on, options, run, last[id] == index)?
                .ok_or("undated"),
            Err(reason) => Err(reason),
        };
        match mapped_session {
            Ok((events, report)) => {
                mapped.events.extend(events);
                mapped.sessions.push(report);
            }
            Err(reason) => {
                run.broken = true;
                mapped.unattributed.push(Unattributed {
                    session: id.to_string(),
                    path: header.path.clone(),
                    reason,
                });
            }
        }
    }
    // Each header reports its run's seal. §FS-praktor.5
    for report in &mut mapped.sessions {
        report.sealed = runs[report.run_id.as_str()].sealed;
    }
    Ok(mapped)
}

impl Mapped {
    /// The runs whose seal `place` withheld report none. §FS-praktor.5
    pub fn unseal(&mut self, runs: &BTreeSet<String>) {
        for report in &mut self.sessions {
            report.sealed &= !runs.contains(&report.run_id);
        }
    }
}

/// Where a run's events stand in the ledger, by insertion order.
#[derive(Default)]
struct Tail<'a> {
    sequence: u64,
    step: u64,
    epoch: u64,
    agent: Option<&'a str>,
    /// The mapped step of the run's last event, which a new event of it shares.
    shared: Option<u64>,
}

/// Number each run's new events after what `stored` holds for it, so a later header
/// of a resumed session continues the run; a stored event keeps its numbers, and
/// the store judges it a duplicate, a conflict or a copy. A run the stream does
/// not hold whole loses a seal it has not stored, named in `unsealed`. §FS-praktor.5
pub fn place(
    stored: &[Event],
    incoming: &[Event],
    unsealed: &mut BTreeSet<String>,
) -> Result<Vec<Event>> {
    let held: BTreeMap<&str, &Event> = stored.iter().map(|e| (e.event_id.as_str(), e)).collect();
    let ids: BTreeSet<&str> = incoming.iter().map(|e| e.event_id.as_str()).collect();
    let mapped: BTreeSet<&str> = incoming.iter().map(|e| e.run_id.as_str()).collect();
    let mut tails: BTreeMap<&str, Tail> = BTreeMap::new();
    let (mut partial, mut sealed) = (BTreeSet::new(), BTreeSet::new());
    for event in stored.iter().filter(|e| mapped.contains(e.run_id.as_str())) {
        let tail = tails.entry(&event.run_id).or_default();
        (tail.sequence, tail.step, tail.epoch) = (event.sequence, event.step, event.epoch);
        tail.agent = Some(&event.agent_id);
        if !ids.contains(event.event_id.as_str()) {
            partial.insert(event.run_id.as_str());
        }
        if matches!(event.data, EventData::RunEnd { .. }) {
            sealed.insert(event.run_id.as_str());
        }
    }
    let mut placed = Vec::with_capacity(incoming.len());
    for original in incoming {
        let run = original.run_id.as_str();
        let seal = matches!(
            original.data,
            EventData::ImportSummary(_) | EventData::RunEnd { .. }
        );
        if seal && partial.contains(run) {
            if !sealed.contains(run) {
                unsealed.insert(run.to_string());
            }
            continue;
        }
        let tail = tails.entry(run).or_default();
        let mut event = original.clone();
        let mapped_step = event.step;
        if let Some(stored) = held.get(event.event_id.as_str()) {
            if stored.run_id == event.run_id {
                (event.sequence, event.step, event.epoch) =
                    (stored.sequence, stored.step, stored.epoch);
                tail.shared = (stored.sequence == tail.sequence).then_some(mapped_step);
            }
            placed.push(event);
            continue;
        }
        // A sealed run refuses a later header, with its sealed ones or without. §FS-praktor.5
        ensure!(
            !sealed.contains(run),
            "run {run} is sealed: event {} follows its end",
            crate::validation::origin(&event)
        );
        // A run keeps one agent. §FS-praktor.2
        let agent = *tail.agent.get_or_insert(original.agent_id.as_str());
        ensure!(
            agent == event.agent_id,
            "session {} of run {} is stored under agent {}, not {}",
            event.session_id,
            run,
            agent,
            event.agent_id
        );
        tail.sequence += 1;
        if tail.shared != Some(mapped_step) {
            tail.step += 1;
            tail.shared = Some(mapped_step);
        }
        tail.epoch += u64::from(matches!(event.data, EventData::ContextReset {}));
        (event.sequence, event.step, event.epoch) = (tail.sequence, tail.step, tail.epoch);
        placed.push(event);
    }
    Ok(placed)
}
