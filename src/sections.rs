//! Reads joined to a Grund section map taken at one revision. §FS-analysis.7

use crate::event::*;
use crate::preload::{Spread, lineage};
use crate::selection::{Evidence, Revisions, Scope};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::BufRead;

/// One record of `grund list --size=lines --format json`; other fields are ignored.
#[derive(Clone, Debug, Deserialize)]
pub struct Coordinate {
    pub id: String,
    /// Present and null for the declaration itself.
    #[serde(deserialize_with = "present")]
    pub section: Option<String>,
    pub path: String,
    pub line: u64,
    pub full_lines: u64,
    #[serde(default)]
    pub full_bytes: Option<u64>,
}

/// Requires the key, so a missing `section` is not read as a declaration.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Option::deserialize(deserializer)
}

impl Coordinate {
    fn last(&self) -> u64 {
        self.line + self.full_lines - 1
    }
}

/// Parse the whole map, refusing it on any bad record. §FS-analysis.7
pub fn parse_map(input: impl BufRead) -> Result<Vec<Coordinate>> {
    let mut map = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, line) in input.lines().enumerate() {
        let line = line.context("reading the section map")?;
        if line.trim().is_empty() {
            continue;
        }
        let at = || format!("section map line {}", index + 1);
        let record: Coordinate = serde_json::from_str(&line).with_context(at)?;
        ensure!(
            record.line > 0 && record.full_lines > 0,
            "{}: line and full_lines must be positive",
            at()
        );
        record
            .line
            .checked_add(record.full_lines)
            .with_context(at)?;
        if !seen.insert((record.id.clone(), record.section.clone())) {
            bail!("{}: {} {:?} repeats", at(), record.id, record.section);
        }
        map.push(record);
    }
    Ok(map)
}

pub struct Options {
    pub evidence: Evidence,
    pub map_revision: String,
    pub min_samples: usize,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct Joined {
    pub id: String,
    pub section: Option<String>,
    pub path: String,
    pub line: u64,
    pub full_lines: u64,
    pub full_bytes: Option<u64>,
    pub samples: usize,
    pub share: f64,
    pub reads: u64,
    pub unranged_reads: u64,
    /// Null for a coordinate no sample read.
    pub first_step: Option<Spread>,
}

#[derive(Debug, Serialize)]
pub struct Sections {
    pub schema: &'static str,
    pub repository: String,
    /// Null when the selection pooled revisions. §FS-analysis.3
    pub revision: Option<String>,
    pub revision_selection: &'static str,
    pub revisions: BTreeSet<Option<String>>,
    /// Null when every agent counted. §FS-analysis.5
    pub selected_agents: Option<BTreeSet<String>>,
    pub evidence: &'static str,
    pub sample_unit: &'static str,
    pub interpretation: &'static str,
    pub map_revision: String,
    pub alignment: &'static str,
    pub samples: usize,
    pub mapped_reads: u64,
    pub unmapped_reads: u64,
    pub map_coordinates: usize,
    pub min_samples: usize,
    pub limit: Option<usize>,
    pub coordinates: Vec<Joined>,
}

#[derive(Default)]
struct Tally<'a> {
    reads: u64,
    unranged: u64,
    /// First overlapping step per sample.
    first: BTreeMap<(&'a str, &'a str, &'a str), u64>,
}

/// The lines a read covers: delivered, else requested; None for the whole file.
fn covered(read: &Read) -> Option<(u64, Option<u64>)> {
    match (&read.delivered, &read.requested) {
        (Some(delivered), _) => Some((delivered.start, Some(delivered.end))),
        (None, Some(requested)) => Some((requested.start, requested.end)),
        (None, None) => None,
    }
}

pub fn join(
    events: &[Event],
    map: &[Coordinate],
    scope: &Scope,
    options: &Options,
) -> Result<Sections> {
    ensure!(options.limit != Some(0), "limit must be positive");
    let completed: BTreeSet<_> = events
        .iter()
        .filter_map(|e| matches!(e.data, EventData::RunEnd { .. }).then_some(e.run_id.as_str()))
        .collect();
    let mut by_path: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, coordinate) in map.iter().enumerate() {
        by_path.entry(&coordinate.path).or_default().push(index);
    }
    let mut tallies: Vec<Tally> = map.iter().map(|_| Tally::default()).collect();
    let mut samples = BTreeSet::new();
    let mut revisions = BTreeSet::new();
    let (mut mapped, mut unmapped) = (0u64, 0u64);
    for event in events {
        if !scope.admits(event) || !completed.contains(event.run_id.as_str()) {
            continue;
        }
        revisions.insert(event.revision.clone());
        // Every lineage is a sample, as in preload, and a run's seal is none. §FS-analysis.6
        let Some(key) = lineage(event) else {
            continue;
        };
        samples.insert(key);
        let EventData::Read(read) = &event.data else {
            continue;
        };
        if !options.evidence.admits(read) {
            continue;
        }
        let Some(indices) = by_path.get(read.path.as_str()) else {
            unmapped += 1;
            continue;
        };
        mapped += 1;
        let range = covered(read);
        for &index in indices {
            let coordinate = &map[index];
            let overlaps = range.is_none_or(|(start, end)| {
                start <= coordinate.last() && end.is_none_or(|end| end >= coordinate.line)
            });
            if !overlaps {
                continue;
            }
            let tally = &mut tallies[index];
            tally.reads += 1;
            tally.unranged += u64::from(range.is_none());
            let first = tally.first.entry(key).or_insert(event.step);
            *first = (*first).min(event.step);
        }
    }
    let total = samples.len();
    let mut coordinates: Vec<_> = map
        .iter()
        .zip(tallies)
        .filter(|(_, tally)| tally.first.len() >= options.min_samples)
        .map(|(coordinate, tally)| Joined {
            id: coordinate.id.clone(),
            section: coordinate.section.clone(),
            path: coordinate.path.clone(),
            line: coordinate.line,
            full_lines: coordinate.full_lines,
            full_bytes: coordinate.full_bytes,
            samples: tally.first.len(),
            share: if total == 0 {
                0.0
            } else {
                tally.first.len() as f64 / total as f64
            },
            reads: tally.reads,
            unranged_reads: tally.unranged,
            first_step: Spread::of(tally.first.into_values().collect()),
        })
        .collect();
    coordinates.sort_by(|a, b| {
        b.samples
            .cmp(&a.samples)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.id.cmp(&b.id))
            .then_with(|| a.section.cmp(&b.section))
    });
    coordinates.truncate(options.limit.unwrap_or(usize::MAX));
    // Line numbers hold only at the map's revision. §FS-analysis.7
    let exact = scope.revisions == Revisions::Exact(options.map_revision.clone());
    Ok(Sections {
        schema: "skopos.sections.v1",
        repository: scope.repository.clone(),
        revision: scope.revisions.revision(),
        revision_selection: scope.revisions.selection(),
        revisions,
        selected_agents: scope.agents.selected(),
        evidence: options.evidence.describe(),
        sample_unit: "run/agent/session",
        interpretation: "Reads whose line ranges overlap each Grund coordinate; coordinates \
            nest, so counts do not add up across them. A returned range is not proof the \
            model used it.",
        map_revision: options.map_revision.clone(),
        alignment: if exact { "exact" } else { "approximate" },
        samples: total,
        mapped_reads: mapped,
        unmapped_reads: unmapped,
        map_coordinates: map.len(),
        min_samples: options.min_samples,
        limit: options.limit,
        coordinates,
    })
}
