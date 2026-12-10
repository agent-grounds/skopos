//! Run reports summed per file and per agent across a repository's runs. §FS-analysis.4

use crate::event::*;
use crate::report::{Rereads, Totals};
use crate::selection::Scope;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize)]
pub struct FileSummary {
    pub path: String,
    pub runs: usize,
    pub distinct_tasks: usize,
    pub totals: Totals,
}

#[derive(Debug, Serialize)]
pub struct AgentSummary {
    pub agent_id: String,
    pub runs: usize,
    pub totals: Totals,
}

#[derive(Debug, Serialize)]
pub struct Corpus {
    pub schema: &'static str,
    pub repository: String,
    /// Null when the selection pooled revisions. §FS-analysis.3
    pub revision: Option<String>,
    pub revision_selection: &'static str,
    pub revisions: BTreeSet<Option<String>>,
    /// Null when every agent counted. §FS-analysis.5
    pub selected_agents: Option<BTreeSet<String>>,
    pub interpretation: &'static str,
    pub runs: usize,
    pub excluded_incomplete_runs: usize,
    pub distinct_tasks: usize,
    pub totals: Totals,
    pub import_coverage: Coverage,
    pub distinct_files: usize,
    pub limit: Option<usize>,
    pub files: Vec<FileSummary>,
    pub agents: Vec<AgentSummary>,
}

#[derive(Default)]
struct Support<'a> {
    runs: BTreeSet<&'a str>,
    tasks: BTreeSet<&'a str>,
    totals: Totals,
}

fn add_coverage(sum: &mut Coverage, more: &Coverage) -> Result<()> {
    for (total, value) in [
        (&mut sum.selected_entries, more.selected_entries),
        (&mut sum.recognized_reads, more.recognized_reads),
        (
            &mut sum.unsupported_tool_results,
            more.unsupported_tool_results,
        ),
        (&mut sum.failed_tool_results, more.failed_tool_results),
    ] {
        *total = total
            .checked_add(value)
            .context("import coverage exceeds u64")?;
    }
    Ok(())
}

pub fn summarize(events: &[Event], scope: &Scope, limit: Option<usize>) -> Result<Corpus> {
    ensure!(limit != Some(0), "limit must be positive");
    let completed: BTreeSet<_> = events
        .iter()
        .filter_map(|e| matches!(e.data, EventData::RunEnd { .. }).then_some(e.run_id.as_str()))
        .collect();
    let mut incomplete = BTreeSet::new();
    let mut runs = BTreeSet::new();
    let mut tasks = BTreeSet::new();
    let mut counted_revisions = BTreeSet::new();
    let mut totals = Totals::default();
    let mut coverage = Coverage::default();
    let mut files: BTreeMap<&str, Support> = BTreeMap::new();
    let mut agents: BTreeMap<&str, Support> = BTreeMap::new();
    let mut rereads = Rereads::default();
    for event in events {
        // An unselected agent's events leave its run's completion as it is. §FS-analysis.5
        if !scope.admits(event) {
            continue;
        }
        // A partial run may return under a new ID as a changed snapshot. §FS-analysis.4
        if !completed.contains(event.run_id.as_str()) {
            incomplete.insert(event.run_id.as_str());
            continue;
        }
        runs.insert(event.run_id.as_str());
        tasks.insert(event.task_id.as_str());
        counted_revisions.insert(event.revision.clone());
        let agent = agents.entry(&event.agent_id).or_default();
        agent.runs.insert(&event.run_id);
        match &event.data {
            EventData::Read(read) => {
                // Contexts are keyed by run, so a candidate never spans runs.
                let repeated = rereads.repeated(event, read);
                totals.record(read, repeated)?;
                agent.totals.record(read, repeated)?;
                let file = files.entry(&read.path).or_default();
                file.runs.insert(&event.run_id);
                file.tasks.insert(&event.task_id);
                file.totals.record(read, repeated)?;
            }
            EventData::Edit { path } => rereads.edit(event, path),
            EventData::ImportSummary(summary) => add_coverage(&mut coverage, summary)?,
            EventData::ContextReset {} | EventData::RunEnd { .. } => {}
        }
    }
    let mut files: Vec<_> = files
        .into_iter()
        .map(|(path, support)| FileSummary {
            path: path.to_string(),
            runs: support.runs.len(),
            distinct_tasks: support.tasks.len(),
            totals: support.totals,
        })
        .collect();
    files.sort_by(|a, b| {
        b.totals
            .reads
            .cmp(&a.totals.reads)
            .then(
                b.totals
                    .known_returned_bytes
                    .cmp(&a.totals.known_returned_bytes),
            )
            .then_with(|| a.path.cmp(&b.path))
    });
    let distinct_files = files.len();
    files.truncate(limit.unwrap_or(usize::MAX));
    let mut agents: Vec<_> = agents
        .into_iter()
        .map(|(agent_id, support)| AgentSummary {
            agent_id: agent_id.to_string(),
            runs: support.runs.len(),
            totals: support.totals,
        })
        .collect();
    agents.sort_by(|a, b| {
        b.totals
            .reads
            .cmp(&a.totals.reads)
            .then_with(|| a.agent_id.cmp(&b.agent_id))
    });
    Ok(Corpus {
        schema: "skopos.corpus.v1",
        repository: scope.repository.clone(),
        revision: scope.revisions.revision(),
        revision_selection: scope.revisions.selection(),
        revisions: counted_revisions,
        selected_agents: scope.agents.selected(),
        interpretation: "Observed tool text summed over completed runs that differ in task and \
            outcome; not causal use, waste, or billed cost.",
        runs: runs.len(),
        excluded_incomplete_runs: incomplete.len(),
        distinct_tasks: tasks.len(),
        totals,
        import_coverage: coverage,
        distinct_files,
        limit,
        files,
        agents,
    })
}
