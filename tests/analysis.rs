//! Context boundaries and hand-computed association fixtures. §FS-analysis
mod common;

use common::*;
use skopos::classes::Classes;
use skopos::selection::{Agents, Evidence, Revisions, Scope};
use skopos::{event::*, graph, report};

fn associations(evidence: Evidence, min_support: usize) -> graph::Options {
    graph::Options {
        evidence,
        classes: Classes::default(),
        min_support,
        min_tasks: 1,
        min_lift: 0.0,
        communities: false,
    }
}

fn exact() -> Scope {
    Scope::new("demo", Revisions::Exact("revision-1".into()))
}

#[test]
fn rereads_respect_edits_compaction_agents_and_ranges() {
    let first = read("run", 1, "a.rs");
    let second = read("run", 2, "a.rs");
    let mut edit = read("run", 3, "a.rs");
    edit.data = EventData::Edit {
        path: "a.rs".into(),
    };
    let after_edit = read("run", 4, "a.rs");
    let mut reset = read("run", 5, "a.rs");
    reset.epoch = 1;
    reset.data = EventData::ContextReset {};
    let mut after_reset = read("run", 6, "a.rs");
    after_reset.epoch = 1;
    let mut child = read("run", 1, "a.rs");
    child.event_id = "child".into();
    child.agent_id = "child-agent".into();
    let events = complete(vec![
        first,
        second,
        edit,
        after_edit,
        reset,
        after_reset,
        child,
    ]);
    skopos::validation::history(&events).unwrap();
    let result = report::run(&events, "run").unwrap();
    assert_eq!(result.totals.reads, 5);
    assert_eq!(result.totals.identical_reread_candidates, 1);
    assert_eq!(result.totals.identical_returned_bytes, 10);
    assert_eq!(result.totals.missing_token_estimates, 5);
    let mut ranges = vec![read("ranges", 1, "a.rs"), read("ranges", 2, "a.rs")];
    for (index, event) in ranges.iter_mut().enumerate() {
        let EventData::Read(data) = &mut event.data else {
            unreachable!()
        };
        data.delivered = Some(LineRange {
            start: index as u64 + 1,
            end: index as u64 + 1,
        });
    }
    assert_eq!(
        report::run(&ranges, "ranges")
            .unwrap()
            .totals
            .identical_reread_candidates,
        0
    );
}

#[test]
fn graph_matches_known_probabilities_and_excludes_partial_other_revisions_and_inference() {
    let mut events = complete(vec![
        read("one", 1, "a"),
        read("one", 2, "b"),
        read("one", 3, "a"),
    ]);
    events.extend(complete(vec![read("two", 1, "a"), read("two", 2, "b")]));
    events.extend(complete(vec![read("three", 1, "a")]));
    events.extend(complete(vec![read("four", 1, "c")]));
    events.push(read("partial", 1, "b"));
    let mut other = complete(vec![read("other", 1, "b")]);
    for event in &mut other {
        event.revision = Some("revision-2".into());
    }
    events.extend(other);
    let mut inferred = read("inferred", 1, "b");
    let EventData::Read(data) = &mut inferred.data else {
        unreachable!()
    };
    data.provenance.confidence = Confidence::Inferred;
    data.provenance.method = Method::ShellInference;
    events.extend(complete(vec![inferred]));
    let graph = graph::build(&events, &exact(), &associations(Evidence::Recorded, 2)).unwrap();
    assert_eq!(graph.samples, 4);
    assert_eq!(graph.distinct_tasks, 4);
    let edge = graph
        .edges
        .iter()
        .find(|e| e.source == "a" && e.target == "b")
        .unwrap();
    assert_eq!((edge.support, edge.distinct_tasks), (2, 2));
    assert_eq!((edge.source_samples, edge.target_samples), (3, 2));
    assert!((edge.conditional_probability - 2.0 / 3.0).abs() < 1e-12);
    assert!((edge.jaccard - 2.0 / 3.0).abs() < 1e-12);
    assert!((edge.lift - 4.0 / 3.0).abs() < 1e-12);
    assert_eq!(edge.next_step_support, 2);
}

#[test]
fn siblings_never_create_pairs_and_same_batch_has_no_direction() {
    let mut child = read("one", 1, "b");
    child.event_id = "child".into();
    child.agent_id = "child".into();
    let events = complete(vec![read("one", 1, "a"), child]);
    let result = graph::build(&events, &exact(), &associations(Evidence::Recorded, 1)).unwrap();
    assert_eq!(result.samples, 2);
    assert!(result.edges.is_empty());
    let mut parallel = read("two", 2, "b");
    parallel.step = 1;
    let events = complete(vec![read("two", 1, "a"), parallel]);
    let result = graph::build(&events, &exact(), &associations(Evidence::Recorded, 1)).unwrap();
    assert_eq!(result.edges.len(), 2);
    assert!(result.edges.iter().all(|e| e.next_step_support == 0));
}

#[test]
fn an_agent_selection_counts_only_that_agents_samples() {
    let mut events = vec![read("one", 1, "a"), read("one", 2, "c")];
    for (sequence, path) in [(3, "b"), (4, "c")] {
        let mut child = read("one", sequence, path);
        child.event_id = format!("child:{sequence}");
        child.agent_id = "child".into();
        events.push(child);
    }
    // The run ends under the child agent; the parent's samples still count.
    let events = complete(events);
    skopos::validation::history(&events).unwrap();
    let only = |agent: &str| exact().with_agents(Agents::new([agent.to_string()]));
    let every = graph::build(&events, &exact(), &associations(Evidence::Recorded, 1)).unwrap();
    assert_eq!(
        (every.samples, every.edges.len(), every.selected_agents),
        (2, 4, None)
    );
    let parent = graph::build(
        &events,
        &only("agent"),
        &associations(Evidence::Recorded, 1),
    )
    .unwrap();
    let pairs: Vec<_> = parent
        .edges
        .iter()
        .map(|e| (e.source.as_str(), e.target.as_str()))
        .collect();
    assert_eq!((parent.samples, pairs), (1, vec![("a", "c"), ("c", "a")]));
    assert_eq!(parent.selected_agents, Some(["agent".to_string()].into()));
    let child = graph::build(
        &events,
        &only("child"),
        &associations(Evidence::Recorded, 1),
    )
    .unwrap();
    assert_eq!((child.samples, child.edges[0].source.as_str()), (1, "b"));
    let nobody = graph::build(
        &events,
        &only("nobody"),
        &associations(Evidence::Recorded, 1),
    )
    .unwrap();
    assert!(nobody.samples == 0 && nobody.edges.is_empty());
}

#[test]
fn empty_graph_and_overflow_are_explicit() {
    let graph = graph::build(&[], &exact(), &associations(Evidence::Recorded, 1)).unwrap();
    assert_eq!(graph.samples, 0);
    assert!(graph.edges.is_empty());
    assert!(graph::build(&[], &exact(), &associations(Evidence::Recorded, 0)).is_err());
    let mut large = read("one", 1, "a");
    let EventData::Read(data) = &mut large.data else {
        unreachable!()
    };
    data.bytes = Some(u64::MAX);
    assert!(report::run(&[large, read("one", 2, "b")], "one").is_err());
}

#[test]
fn returned_evidence_counts_shell_reads_but_not_attachments() {
    let attached = |mut event: Event| {
        let EventData::Read(data) = &mut event.data else {
            unreachable!()
        };
        data.provenance.exposure = Exposure::HarnessAttached;
        event
    };
    let shell = |event| inferred(event, Method::ShellInference, Exposure::ToolReturned);
    let mut events = complete(vec![
        attached(read("one", 1, "rules.md")),
        read("one", 2, "a"),
        shell(read("one", 3, "b")),
    ]);
    events.extend(complete(vec![
        attached(read("two", 1, "rules.md")),
        shell(read("two", 2, "a")),
        shell(read("two", 3, "b")),
    ]));
    // A context that read nothing but its instructions.
    events.extend(complete(vec![attached(read("idle", 1, "rules.md"))]));
    events.extend(complete(vec![
        attached(read("other", 1, "rules.md")),
        read("other", 2, "c"),
    ]));
    skopos::validation::history(&events).unwrap();
    let lift = |graph: &graph::Graph| {
        let edge = graph
            .edges
            .iter()
            .find(|e| e.source == "a" && e.target == "b");
        edge.map(|e| (e.support, e.lift))
    };
    let returned = graph::build(&events, &exact(), &associations(Evidence::Returned, 1)).unwrap();
    assert_eq!(returned.samples, 3, "the idle context is not a sample");
    assert!(returned.edges.iter().all(|e| e.source != "rules.md"));
    assert_eq!(lift(&returned), Some((2, 1.5)));
    assert!(returned.evidence.contains("recorded or inferred"));
    let all = graph::build(&events, &exact(), &associations(Evidence::All, 1)).unwrap();
    assert_eq!((all.samples, lift(&all)), (4, Some((2, 2.0))));
    let recorded = graph::build(&events, &exact(), &associations(Evidence::Recorded, 1)).unwrap();
    assert_eq!((recorded.samples, lift(&recorded)), (2, None));
}

#[test]
fn inferred_evidence_and_pooled_revisions_are_explicit_opt_ins() {
    let mut events = complete(vec![read("one", 1, "a"), read("one", 2, "b")]);
    events.extend(complete(vec![
        inferred(
            read("shell", 1, "a"),
            Method::ShellInference,
            Exposure::ToolReturned,
        ),
        inferred(
            read("shell", 2, "b"),
            Method::ShellInference,
            Exposure::ToolReturned,
        ),
    ]));
    events.extend(complete(vec![
        inferred(
            read("trace", 1, "a"),
            Method::OsTrace,
            Exposure::FilesystemOnly,
        ),
        read("trace", 2, "b"),
    ]));
    let mut unknown = complete(vec![read("unknown", 1, "a"), read("unknown", 2, "b")]);
    unknown.iter_mut().for_each(|event| event.revision = None);
    let mut later = complete(vec![read("later", 1, "a"), read("later", 2, "b")]);
    later
        .iter_mut()
        .for_each(|event| event.revision = Some("revision-2".into()));
    events.extend(unknown.into_iter().chain(later));
    skopos::validation::history(&events).unwrap();

    let recorded = graph::build(&events, &exact(), &associations(Evidence::Recorded, 1)).unwrap();
    assert_eq!(recorded.samples, 2);
    assert_eq!(
        recorded.evidence,
        "recorded tool returns or model submissions; noncausal"
    );
    assert_eq!(recorded.revision.as_deref(), Some("revision-1"));
    assert_eq!(recorded.revision_selection, "exact");

    let returned = graph::build(&events, &exact(), &associations(Evidence::Returned, 1)).unwrap();
    let edge = returned
        .edges
        .iter()
        .find(|e| e.source == "a" && e.target == "b");
    assert_eq!(
        (returned.samples, edge.map(|e| e.support)),
        (3, Some(2)),
        "a shell read counts, filesystem-only access does not"
    );

    let all = graph::build(&events, &exact(), &associations(Evidence::All, 1)).unwrap();
    assert_eq!(all.samples, 3);
    assert!(all.evidence.contains("inferred and filesystem-only"));
    let edge = all
        .edges
        .iter()
        .find(|e| e.source == "a" && e.target == "b")
        .unwrap();
    assert_eq!((edge.support, edge.next_step_support), (3, 3));

    let pooled = graph::build(
        &events,
        &Scope::new("demo", Revisions::Any),
        &associations(Evidence::Recorded, 1),
    )
    .unwrap();
    assert_eq!(pooled.samples, 4);
    assert_eq!(
        (pooled.revision, pooled.revision_selection),
        (None, "mixed")
    );
    assert_eq!(
        pooled.revisions.into_iter().collect::<Vec<_>>(),
        [None, Some("revision-1".into()), Some("revision-2".into())]
    );

    let absent = Revisions::Exact("absent".into());
    let empty = graph::build(
        &events,
        &Scope::new("demo", absent),
        &associations(Evidence::All, 1),
    )
    .unwrap();
    assert_eq!(empty.samples, 0);
    assert!(empty.revisions.is_empty() && empty.edges.is_empty());
}
