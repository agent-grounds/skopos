//! How widely and how early samples read each file: what a caller weighs before
//! a shared context prefix, never a saving. §FS-analysis.6

use crate::classes::{Classes, Folded};
use crate::event::*;
use crate::selection::{Evidence, Scope};
use crate::sets::{Set, Sets};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub struct Options {
    pub evidence: Evidence,
    pub classes: Classes,
    pub sets: Sets,
    pub early: u64,
    pub min_samples: usize,
    pub limit: Option<usize>,
}

/// Minimum, median and maximum of a set of steps.
#[derive(Debug, PartialEq, Serialize)]
pub struct Spread {
    pub min: u64,
    pub median: f64,
    pub max: u64,
}

impl Spread {
    pub(crate) fn of(mut steps: Vec<u64>) -> Option<Self> {
        steps.sort_unstable();
        let (first, last) = (*steps.first()?, *steps.last()?);
        let middle = steps.len() / 2;
        let median = if steps.len() % 2 == 1 {
            steps[middle] as f64
        } else {
            (steps[middle - 1] as f64 + steps[middle] as f64) / 2.0
        };
        Some(Self {
            min: first,
            median,
            max: last,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct Candidate {
    pub path: String,
    pub samples: usize,
    pub share: f64,
    pub distinct_tasks: usize,
    pub reads: u64,
    pub first_step: Spread,
    pub early_samples: usize,
    pub early_share: f64,
    pub known_returned_bytes: u64,
    pub largest_known_read_bytes: Option<u64>,
    pub missing_byte_counts: u64,
}

#[derive(Debug, Serialize)]
pub struct Preload {
    pub schema: &'static str,
    pub repository: String,
    /// Null when the selection pooled revisions. §FS-analysis.3
    pub revision: Option<String>,
    pub revision_selection: &'static str,
    pub revisions: BTreeSet<Option<String>>,
    /// Null when every agent counted. §FS-analysis.5
    pub selected_agents: Option<BTreeSet<String>>,
    pub evidence: &'static str,
    /// What each `--class` folded; empty when none was given. §FS-analysis.8
    pub path_classes: Vec<Folded>,
    pub sample_unit: &'static str,
    pub interpretation: &'static str,
    pub samples: usize,
    pub distinct_tasks: usize,
    /// Over the samples with a read, edit or reset, `stepped_samples` of them.
    pub last_step: Option<Spread>,
    pub stepped_samples: usize,
    pub early_steps: u64,
    pub min_samples: usize,
    pub distinct_files: usize,
    pub limit: Option<usize>,
    pub files: Vec<Candidate>,
    /// Each `--set`, in the order named; empty without one. §FS-analysis.6.1
    pub sets: Vec<Set>,
}

#[derive(Default)]
struct Sample<'a> {
    task: &'a str,
    last: Option<u64>,
    first: BTreeMap<String, u64>,
}

#[derive(Default)]
struct Reads {
    reads: u64,
    known: u64,
    largest: Option<u64>,
    missing: u64,
}

/// The lineage an event makes a sample of: a run's seal, under whatever session
/// sealed it, makes none. §FS-analysis.6
pub(crate) fn lineage(event: &Event) -> Option<(&str, &str, &str)> {
    let sealed = matches!(event.data, EventData::RunEnd { .. });
    (!sealed).then_some((
        event.run_id.as_str(),
        event.agent_id.as_str(),
        event.session_id.as_str(),
    ))
}

pub fn report(events: &[Event], scope: &Scope, options: &Options) -> Result<Preload> {
    ensure!(options.early > 0, "early steps must be positive");
    ensure!(options.min_samples > 0, "minimum samples must be positive");
    ensure!(options.limit != Some(0), "limit must be positive");
    let completed: BTreeSet<_> = events
        .iter()
        .filter_map(|e| matches!(e.data, EventData::RunEnd { .. }).then_some(e.run_id.as_str()))
        .collect();
    let mut samples: BTreeMap<(&str, &str, &str), Sample> = BTreeMap::new();
    let mut reads: BTreeMap<String, Reads> = BTreeMap::new();
    let mut revisions = BTreeSet::new();
    let mut classes = options.classes.counter();
    for event in events {
        if !scope.admits(event) || !completed.contains(event.run_id.as_str()) {
            continue;
        }
        revisions.insert(event.revision.clone());
        // A lineage with no counted read is still a sample that did without. §FS-analysis.6
        let Some(key) = lineage(event) else {
            continue;
        };
        let sample = samples.entry(key).or_default();
        sample.task = &event.task_id;
        let observed = match &event.data {
            EventData::Read(read) => {
                if options.evidence.admits(read) {
                    // Copies a class folds are one file: the earlier first step. §FS-analysis.8
                    let path = classes.fold(&read.path);
                    let first = sample.first.entry(path.clone()).or_insert(event.step);
                    *first = (*first).min(event.step);
                    let file = reads.entry(path).or_default();
                    file.reads += 1;
                    match read.bytes {
                        Some(bytes) => {
                            file.known = file
                                .known
                                .checked_add(bytes)
                                .context("known returned bytes exceed u64")?;
                            file.largest = file.largest.max(Some(bytes));
                        }
                        None => file.missing += 1,
                    }
                }
                true
            }
            EventData::Edit { .. } | EventData::ContextReset {} => true,
            EventData::ImportSummary(_) | EventData::RunEnd { .. } => false,
        };
        if observed {
            sample.last = sample.last.max(Some(event.step));
        }
    }
    let mut firsts: BTreeMap<&str, (Vec<u64>, BTreeSet<&str>)> = BTreeMap::new();
    for sample in samples.values() {
        for (path, step) in &sample.first {
            let entry = firsts.entry(path.as_str()).or_default();
            entry.0.push(*step);
            entry.1.insert(sample.task);
        }
    }
    let total = samples.len();
    let sets = options
        .sets
        .report(samples.values().map(|s| (s.task, &s.first)), total);
    let distinct_files = firsts.len();
    let mut files: Vec<_> = firsts
        .into_iter()
        .filter(|(_, (steps, _))| steps.len() >= options.min_samples)
        .map(|(path, (steps, tasks))| {
            let early = steps.iter().filter(|step| **step <= options.early).count();
            let file = &reads[path];
            Candidate {
                path: path.to_string(),
                samples: steps.len(),
                share: steps.len() as f64 / total as f64,
                distinct_tasks: tasks.len(),
                reads: file.reads,
                early_samples: early,
                early_share: early as f64 / steps.len() as f64,
                first_step: Spread::of(steps).expect("a file read by a sample"),
                known_returned_bytes: file.known,
                largest_known_read_bytes: file.largest,
                missing_byte_counts: file.missing,
            }
        })
        .collect();
    files.sort_by(|a, b| {
        b.samples
            .cmp(&a.samples)
            .then_with(|| a.first_step.median.total_cmp(&b.first_step.median))
            .then_with(|| a.path.cmp(&b.path))
    });
    files.truncate(options.limit.unwrap_or(usize::MAX));
    Ok(Preload {
        schema: "skopos.preload.v1",
        repository: scope.repository.clone(),
        revision: scope.revisions.revision(),
        revision_selection: scope.revisions.selection(),
        revisions,
        selected_agents: scope.agents.selected(),
        evidence: options.evidence.describe(),
        path_classes: classes.report(),
        sample_unit: "run/agent/session",
        interpretation: "How widely and early samples read each file; candidates for a shared \
            context prefix, not savings, which depend on prices, prefix placement, churn and \
            outcomes this report does not measure. Steps are the importer's logical steps, \
            comparable only within one adapter and step unit.",
        distinct_tasks: samples
            .values()
            .map(|s| s.task)
            .collect::<BTreeSet<_>>()
            .len(),
        last_step: Spread::of(samples.values().filter_map(|s| s.last).collect()),
        stepped_samples: samples.values().filter(|s| s.last.is_some()).count(),
        samples: total,
        early_steps: options.early,
        min_samples: options.min_samples,
        distinct_files,
        limit: options.limit,
        files,
        sets,
    })
}
