//! Reads joined to the lines Grund says each declaration and section owns, at one
//! revision. §FS-analysis.7

use crate::classes::{Classes, Folded};
use crate::event::*;
use crate::preload::{Spread, lineage};
use crate::selection::{Evidence, Revisions, Scope};
use crate::validation;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::BufRead;

/// One record of `grund cover FILE --lines 1-N --format json`; other fields are ignored.
#[derive(Deserialize)]
struct Record {
    path: String,
    start: u64,
    end: u64,
    owners: Vec<Owner>,
}

/// One run of lines a declaration owns; a nested declaration parts its parent's runs.
#[derive(Deserialize)]
struct Owner {
    declaration: String,
    start: u64,
    end: u64,
    sections: Vec<Run>,
}

/// The lines one section owns itself, before any section nested under it.
#[derive(Deserialize)]
struct Run {
    /// Present and null where no section owns the lines: the lead, front matter.
    #[serde(deserialize_with = "present")]
    section: Option<String>,
    start: u64,
    end: u64,
}

/// Requires the key, so a missing `section` is not read as the lead.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Option::deserialize(deserializer)
}

/// Lines `start` through `end` of one file, inclusive.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Extent {
    pub path: String,
    pub start: u64,
    pub end: u64,
}

/// A declaration, or one of its sections, and the lines it covers.
#[derive(Clone, Debug)]
pub struct Coordinate {
    pub id: String,
    pub section: Option<String>,
    pub extents: Vec<Extent>,
}

fn nested(section: &str, under: &str) -> bool {
    section == under
        || section
            .strip_prefix(under)
            .is_some_and(|rest| rest.starts_with('.'))
}

/// The files a map was taken over, and the coordinates their lines belong to.
#[derive(Clone, Debug)]
pub struct Map {
    pub files: BTreeSet<String>,
    pub coordinates: Vec<Coordinate>,
}

/// Read the whole map, refusing it on any bad record. §FS-analysis.7
pub fn parse_map(input: impl BufRead) -> Result<Map> {
    let mut files = BTreeSet::new();
    // Per declaration, the lines each of its sections owns itself, from every run of
    // the declaration in every file; under no section, the declaration's own runs.
    let mut owned: BTreeMap<String, BTreeMap<Option<String>, Vec<Extent>>> = BTreeMap::new();
    for (index, line) in input.lines().enumerate() {
        let line = line.context("reading the section map")?;
        if line.trim().is_empty() {
            continue;
        }
        let at = || format!("section map line {}", index + 1);
        let record: Record = serde_json::from_str(&line).with_context(at)?;
        validation::relative_path(&record.path).with_context(at)?;
        ensure!(
            files.insert(record.path.clone()),
            "{}: {} repeats",
            at(),
            record.path
        );
        ensure!(
            record.start == 1 && record.start <= record.end,
            "{}: lines {}-{} are not the whole file from line 1",
            at(),
            record.start,
            record.end
        );
        let within =
            |start, end, outer: (u64, u64)| start <= end && outer.0 <= start && end <= outer.1;
        for owner in &record.owners {
            ensure!(
                within(owner.start, owner.end, (record.start, record.end)),
                "{}: {} lies outside lines {}-{}",
                at(),
                owner.declaration,
                record.start,
                record.end
            );
            let extent = |start, end| Extent {
                path: record.path.clone(),
                start,
                end,
            };
            let runs = owned.entry(owner.declaration.clone()).or_default();
            runs.entry(None)
                .or_default()
                .push(extent(owner.start, owner.end));
            for run in &owner.sections {
                ensure!(
                    within(run.start, run.end, (owner.start, owner.end)),
                    "{}: a run of {} lies outside it",
                    at(),
                    owner.declaration
                );
                if let Some(section) = &run.section {
                    runs.entry(Some(section.clone()))
                        .or_default()
                        .push(extent(run.start, run.end));
                }
            }
        }
    }
    ensure!(!files.is_empty(), "the section map names no file");
    let mut coordinates = Vec::new();
    for (id, runs) in &owned {
        for section in runs.keys() {
            // A section covers its own runs and those of every section under it, in
            // whichever run of the declaration a nested declaration left them.
            let covered = runs.iter().filter(|(other, _)| match (section, other) {
                (None, None) => true,
                (Some(section), Some(other)) => nested(other, section),
                _ => false,
            });
            let mut extents: Vec<Extent> = covered.flat_map(|(_, e)| e.iter().cloned()).collect();
            extents.sort();
            let mut merged: Vec<Extent> = Vec::new();
            for extent in extents {
                match merged.last_mut() {
                    Some(last)
                        if last.path == extent.path
                            && extent.start <= last.end.saturating_add(1) =>
                    {
                        last.end = last.end.max(extent.end);
                    }
                    _ => merged.push(extent),
                }
            }
            coordinates.push(Coordinate {
                id: id.clone(),
                section: section.clone(),
                extents: merged,
            });
        }
    }
    Ok(Map { files, coordinates })
}

pub struct Options {
    pub evidence: Evidence,
    pub classes: Classes,
    pub map_revision: String,
    pub min_samples: usize,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct Joined {
    pub id: String,
    pub section: Option<String>,
    pub extents: Vec<Extent>,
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
    /// What each `--class` folded; the map is spelled as they count. §FS-analysis.8
    pub path_classes: Vec<Folded>,
    pub sample_unit: &'static str,
    pub interpretation: &'static str,
    pub map_revision: String,
    pub alignment: &'static str,
    pub samples: usize,
    pub mapped_reads: u64,
    pub unmapped_reads: u64,
    pub map_files: usize,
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

pub fn join(events: &[Event], map: &Map, scope: &Scope, options: &Options) -> Result<Sections> {
    ensure!(options.limit != Some(0), "limit must be positive");
    let completed: BTreeSet<_> = events
        .iter()
        .filter_map(|e| matches!(e.data, EventData::RunEnd { .. }).then_some(e.run_id.as_str()))
        .collect();
    // Each file's extents, with the coordinate each belongs to.
    let mut by_path: BTreeMap<&str, Vec<(usize, &Extent)>> = BTreeMap::new();
    for (index, coordinate) in map.coordinates.iter().enumerate() {
        for extent in &coordinate.extents {
            by_path
                .entry(&extent.path)
                .or_default()
                .push((index, extent));
        }
    }
    let mut tallies: Vec<Tally> = map.coordinates.iter().map(|_| Tally::default()).collect();
    let mut samples = BTreeSet::new();
    let mut revisions = BTreeSet::new();
    let (mut mapped, mut unmapped) = (0u64, 0u64);
    let mut classes = options.classes.counter();
    // A mapped read a class respelled may come from another checkout. §FS-analysis.8
    let mut respelled = false;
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
        let path = classes.fold(&read.path);
        if !map.files.contains(&path) {
            unmapped += 1;
            continue;
        }
        mapped += 1;
        respelled |= path != read.path;
        let range = covered(read);
        let overlapped: BTreeSet<usize> = by_path
            .get(path.as_str())
            .into_iter()
            .flatten()
            .filter(|(_, extent)| {
                range.is_none_or(|(start, end)| {
                    start <= extent.end && end.is_none_or(|end| end >= extent.start)
                })
            })
            .map(|(index, _)| *index)
            .collect();
        for index in overlapped {
            let tally = &mut tallies[index];
            tally.reads += 1;
            tally.unranged += u64::from(range.is_none());
            let first = tally.first.entry(key).or_insert(event.step);
            *first = (*first).min(event.step);
        }
    }
    let total = samples.len();
    let mut coordinates: Vec<_> = map
        .coordinates
        .iter()
        .zip(tallies)
        .filter(|(_, tally)| tally.first.len() >= options.min_samples)
        .map(|(coordinate, tally)| Joined {
            id: coordinate.id.clone(),
            section: coordinate.section.clone(),
            extents: coordinate.extents.clone(),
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
            .then_with(|| a.extents.first().cmp(&b.extents.first()))
            .then_with(|| a.id.cmp(&b.id))
            .then_with(|| a.section.cmp(&b.section))
    });
    coordinates.truncate(options.limit.unwrap_or(usize::MAX));
    // Line numbers hold only at the map's revision. §FS-analysis.7
    let exact = scope.revisions == Revisions::Exact(options.map_revision.clone()) && !respelled;
    Ok(Sections {
        schema: "skopos.sections.v1",
        repository: scope.repository.clone(),
        revision: scope.revisions.revision(),
        revision_selection: scope.revisions.selection(),
        revisions,
        selected_agents: scope.agents.selected(),
        evidence: options.evidence.describe(),
        path_classes: classes.report(),
        sample_unit: "run/agent/session",
        interpretation: "Reads whose line ranges overlap each Grund coordinate; coordinates \
            nest, so counts do not add up across them. A returned range is not proof the \
            model used it.",
        map_revision: options.map_revision.clone(),
        alignment: if exact { "exact" } else { "approximate" },
        samples: total,
        mapped_reads: mapped,
        unmapped_reads: unmapped,
        map_files: map.files.len(),
        map_coordinates: map.coordinates.len(),
        min_samples: options.min_samples,
        limit: options.limit,
        coordinates,
    })
}
