//! Empirical associations over separate context samples. §FS-analysis.2 §FS-analysis.2.2

use crate::classes::{Classes, Folded};
use crate::communities::{self, Communities};
use crate::event::*;
use crate::selection::{Evidence, Scope};
use anyhow::{Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize)]
pub struct Edge {
    pub source: String,
    pub target: String,
    pub support: usize,
    pub distinct_tasks: usize,
    pub source_samples: usize,
    pub target_samples: usize,
    pub conditional_probability: f64,
    pub jaccard: f64,
    pub lift: f64,
    pub next_step_support: usize,
    pub next_step_probability: f64,
}

#[derive(Debug, Serialize)]
pub struct Graph {
    pub schema: &'static str,
    pub repository: String,
    /// Null when the selection pooled revisions. §FS-analysis.3
    pub revision: Option<String>,
    pub revision_selection: &'static str,
    pub revisions: BTreeSet<Option<String>>,
    /// Null when every agent counted. §FS-analysis.5
    pub selected_agents: Option<BTreeSet<String>>,
    pub sample_unit: &'static str,
    pub evidence: &'static str,
    /// What each `--class` folded; empty when none was given. §FS-analysis.8
    pub path_classes: Vec<Folded>,
    pub samples: usize,
    pub distinct_tasks: usize,
    pub min_support: usize,
    pub min_tasks: usize,
    pub min_lift: f64,
    pub edges: Vec<Edge>,
    /// Only when asked for. §FS-analysis.2.2
    #[serde(skip_serializing_if = "Option::is_none")]
    pub communities: Option<Communities>,
}

#[derive(Default)]
struct Sample {
    task: String,
    files: BTreeSet<String>,
    stages: BTreeMap<u64, BTreeSet<String>>,
}

#[derive(Default)]
struct Pair {
    support: usize,
    tasks: BTreeSet<String>,
    next: usize,
}

/// Which reads count, how they are spelled, and which pairs are kept.
pub struct Options {
    pub evidence: Evidence,
    pub classes: Classes,
    pub min_support: usize,
    /// Leave out pairs read in fewer distinct tasks.
    pub min_tasks: usize,
    /// Leave out pairs whose lift is lower.
    pub min_lift: f64,
    /// Group the kept pairs' files into communities.
    pub communities: bool,
}

pub fn build(events: &[Event], scope: &Scope, options: &Options) -> Result<Graph> {
    let Options {
        evidence,
        min_support,
        min_tasks,
        min_lift,
        ..
    } = *options;
    ensure!(min_support > 0, "minimum support must be positive");
    ensure!(min_tasks > 0, "minimum tasks must be positive");
    ensure!(
        min_lift.is_finite() && min_lift >= 0.0,
        "minimum lift must be a finite number, not negative"
    );
    let mut classes = options.classes.counter();
    let completed: BTreeSet<_> = events
        .iter()
        .filter_map(|e| matches!(e.data, EventData::RunEnd { .. }).then_some(e.run_id.as_str()))
        .collect();
    let mut samples: BTreeMap<Episode, Sample> = BTreeMap::new();
    let mut counted_revisions = BTreeSet::new();
    for event in events {
        if !scope.admits(event) || !completed.contains(event.run_id.as_str()) {
            continue;
        }
        let EventData::Read(read) = &event.data else {
            continue;
        };
        if !evidence.admits(read) {
            continue;
        }
        counted_revisions.insert(event.revision.clone());
        // A class's copies are one file in a sample. §FS-analysis.8
        let path = classes.fold(&read.path);
        let sample = samples.entry(event.episode()).or_default();
        sample.task = event.task_id.clone();
        sample.files.insert(path.clone());
        sample.stages.entry(event.step).or_default().insert(path);
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut pairs: BTreeMap<(String, String), Pair> = BTreeMap::new();
    let mut tasks = BTreeSet::new();
    for sample in samples.values() {
        tasks.insert(&sample.task);
        for file in &sample.files {
            *counts.entry(file.clone()).or_default() += 1;
        }
        let stages: Vec<_> = sample.stages.values().collect();
        let mut next = BTreeSet::new();
        for adjacent in stages.windows(2) {
            for source in adjacent[0] {
                for target in adjacent[1] {
                    if source != target {
                        next.insert((source.clone(), target.clone()));
                    }
                }
            }
        }
        for source in &sample.files {
            for target in &sample.files {
                if source == target {
                    continue;
                }
                let key = (source.clone(), target.clone());
                let has_next = next.contains(&key);
                let pair = pairs.entry(key).or_default();
                pair.support += 1;
                pair.tasks.insert(sample.task.clone());
                pair.next += usize::from(has_next);
            }
        }
    }
    let mut edges = Vec::new();
    for ((source, target), pair) in pairs {
        let a = counts[&source];
        let b = counts[&target];
        let support = pair.support;
        let lift = support as f64 * samples.len() as f64 / (a as f64 * b as f64);
        if support < min_support || pair.tasks.len() < min_tasks || lift < min_lift {
            continue;
        }
        edges.push(Edge {
            source,
            target,
            support,
            distinct_tasks: pair.tasks.len(),
            source_samples: a,
            target_samples: b,
            conditional_probability: support as f64 / a as f64,
            jaccard: support as f64 / (a + b - support) as f64,
            lift,
            next_step_support: pair.next,
            next_step_probability: pair.next as f64 / a as f64,
        });
    }
    edges.sort_by(|a, b| {
        b.support
            .cmp(&a.support)
            .then_with(|| b.lift.total_cmp(&a.lift))
            .then_with(|| a.source.cmp(&b.source))
            .then_with(|| a.target.cmp(&b.target))
    });
    Ok(Graph {
        schema: "skopos.graph.v1",
        repository: scope.repository.clone(),
        revision: scope.revisions.revision(),
        revision_selection: scope.revisions.selection(),
        revisions: counted_revisions,
        selected_agents: scope.agents.selected(),
        sample_unit: "run/agent/session/model/epoch",
        evidence: evidence.describe(),
        path_classes: classes.report(),
        samples: samples.len(),
        distinct_tasks: tasks.len(),
        min_support,
        min_tasks,
        // -0 is 0.
        min_lift: min_lift + 0.0,
        communities: options.communities.then(|| communities::detect(&edges)),
        edges,
    })
}
