//! Corpus totals are run reports summed per file and per agent. §FS-analysis.4 §FS-analysis.3
mod common;

use common::*;
use skopos::selection::{Agents, Revisions, Scope};
use skopos::{corpus, event::*, report};
use std::collections::BTreeMap;

type Sums = BTreeMap<String, BTreeMap<String, u64>>;

fn each(mut events: Vec<Event>, change: impl Fn(&mut Event)) -> Vec<Event> {
    events.iter_mut().for_each(change);
    events
}

fn summary(run: &str, sequence: u64, selected_entries: u64) -> Event {
    let mut event = read(run, sequence, "unused");
    event.data = EventData::ImportSummary(Coverage {
        selected_entries,
        recognized_reads: 1,
        unsupported_tool_results: 2,
        failed_tool_results: 0,
    });
    event
}

fn fixture() -> Vec<Event> {
    let mut unmeasured = read("two", 2, "c");
    let EventData::Read(data) = &mut unmeasured.data else {
        unreachable!()
    };
    (data.bytes, data.output_sha256) = (None, None);
    let shared = |event: &mut Event| event.task_id = "shared".into();
    let mut events = each(
        complete(vec![
            read("one", 1, "a"),
            read("one", 2, "a"),
            inferred(
                read("one", 3, "b"),
                Method::ShellInference,
                Exposure::ToolReturned,
            ),
            summary("one", 4, 5),
        ]),
        shared,
    );
    events.extend(each(
        complete(vec![read("two", 1, "a"), unmeasured, summary("two", 3, 7)]),
        shared,
    ));
    events.extend(each(complete(vec![read("review", 1, "a")]), |event| {
        event.agent_id = "reviewer".into();
        event.revision = Some("revision-2".into());
    }));
    events.extend(each(complete(vec![read("unknown", 1, "b")]), |event| {
        event.revision = None;
    }));
    events.extend(each(complete(vec![read("elsewhere", 1, "a")]), |event| {
        event.repository = "other".into();
    }));
    events.push(read("partial", 1, "a"));
    skopos::validation::history(&events).unwrap();
    events
}

fn totals(value: impl serde::Serialize) -> BTreeMap<String, u64> {
    serde_json::from_value(serde_json::to_value(value).unwrap()).unwrap()
}

fn summed_reports(events: &[Event], runs: &[&str]) -> Sums {
    let mut sums = Sums::new();
    for run in runs {
        for file in report::run(events, run).unwrap().files {
            let sum = sums.entry(file.path).or_default();
            for (field, value) in totals(&file.totals) {
                *sum.entry(field).or_default() += value;
            }
        }
    }
    sums
}

#[test]
fn exact_revision_sums_run_reports_and_excludes_partial_runs() {
    let events = fixture();
    let exact = Revisions::Exact("revision-1".into());
    let result = corpus::summarize(&events, &Scope::new("demo", exact), None).unwrap();
    assert_eq!(result.schema, "skopos.corpus.v1");
    assert_eq!(
        (result.revision.as_deref(), result.revision_selection),
        (Some("revision-1"), "exact")
    );
    assert_eq!(
        (
            result.runs,
            result.excluded_incomplete_runs,
            result.distinct_tasks
        ),
        (2, 1, 1)
    );
    assert_eq!(result.import_coverage.selected_entries, 12);
    assert_eq!(result.import_coverage.unsupported_tool_results, 4);
    let order: Vec<_> = result.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(order, ["a", "b", "c"], "reads, then known bytes, then path");
    let a = &result.files[0];
    assert_eq!((a.runs, a.distinct_tasks, a.totals.reads), (2, 1, 3));
    assert_eq!(
        a.totals.identical_reread_candidates, 1,
        "the second run's identical text is not a reread"
    );
    assert_eq!(result.files[1].totals.recorded_exposures, 0);
    assert_eq!(result.files[2].totals.missing_byte_counts, 1);
    let corpus: Sums = result
        .files
        .iter()
        .map(|file| (file.path.clone(), totals(&file.totals)))
        .collect();
    assert_eq!(corpus, summed_reports(&events, &["one", "two"]));
    assert_eq!(result.agents.len(), 1);
    assert_eq!(
        (result.agents[0].runs, result.agents[0].totals.reads),
        (2, 5)
    );
    assert_eq!(result.totals.reads, 5);
}

#[test]
fn pooled_revisions_say_they_mix_and_limit_keeps_the_count() {
    let events = fixture();
    let result = corpus::summarize(&events, &Scope::new("demo", Revisions::Any), Some(1)).unwrap();
    assert_eq!(
        (result.revision, result.revision_selection),
        (None, "mixed")
    );
    assert_eq!(
        result.revisions.into_iter().collect::<Vec<_>>(),
        [None, Some("revision-1".into()), Some("revision-2".into())]
    );
    assert_eq!(
        (
            result.runs,
            result.excluded_incomplete_runs,
            result.distinct_tasks
        ),
        (4, 1, 3)
    );
    assert_eq!(
        (result.distinct_files, result.limit, result.files.len()),
        (3, Some(1), 1)
    );
    assert_eq!(
        (result.files[0].path.as_str(), result.files[0].runs),
        ("a", 3)
    );
    let agents: Vec<_> = result
        .agents
        .iter()
        .map(|a| (a.agent_id.as_str(), a.runs, a.totals.reads))
        .collect();
    assert_eq!(agents, [("agent", 3, 6), ("reviewer", 1, 1)]);
    let elsewhere = corpus::summarize(&events, &Scope::new("other", Revisions::Any), None).unwrap();
    assert_eq!((elsewhere.runs, elsewhere.totals.reads), (1, 1));
    let absent = corpus::summarize(&events, &Scope::new("absent", Revisions::Any), None).unwrap();
    assert_eq!(
        (absent.runs, absent.files.len(), absent.revisions.len()),
        (0, 0, 0)
    );
    assert!(corpus::summarize(&events, &Scope::new("demo", Revisions::Any), Some(0)).is_err());
}

#[test]
fn an_agent_selection_sums_only_that_agents_events() {
    let events = fixture();
    let only = |agent: &str| {
        Scope::new("demo", Revisions::Any).with_agents(Agents::new([agent.to_string()]))
    };
    let reviewer = corpus::summarize(&events, &only("reviewer"), None).unwrap();
    assert_eq!(
        reviewer.selected_agents,
        Some(["reviewer".to_string()].into())
    );
    assert_eq!(
        (
            reviewer.runs,
            reviewer.excluded_incomplete_runs,
            reviewer.totals.reads
        ),
        (1, 0, 1),
        "the other agent's partial run is not this selection's"
    );
    let agents: Vec<_> = reviewer
        .agents
        .iter()
        .map(|a| a.agent_id.as_str())
        .collect();
    assert_eq!(agents, ["reviewer"]);
    let every = corpus::summarize(&events, &Scope::new("demo", Revisions::Any), None).unwrap();
    assert_eq!(every.selected_agents, None);
    let nobody = corpus::summarize(&events, &only("nobody"), None).unwrap();
    assert_eq!((nobody.runs, nobody.files.len()), (0, 0));
    let agent = corpus::summarize(&events, &only("agent"), None).unwrap();
    assert_eq!(
        (agent.runs, agent.excluded_incomplete_runs),
        (3, 1),
        "the selected agent's partial run is still excluded"
    );
}

#[test]
fn a_run_sealed_under_another_agent_still_counts_the_selected_one() {
    let mut events = complete(vec![read("mixed", 1, "a")]);
    let end = events.last_mut().unwrap();
    (end.agent_id, end.sequence) = ("closer".into(), 1);
    skopos::validation::history(&events).unwrap();
    let only = Scope::new("demo", Revisions::Any).with_agents(Agents::new(["agent".to_string()]));
    let result = corpus::summarize(&events, &only, None).unwrap();
    assert_eq!(
        (
            result.runs,
            result.excluded_incomplete_runs,
            result.totals.reads
        ),
        (1, 0, 1)
    );
}
