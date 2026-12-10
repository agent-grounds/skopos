//! Breadth and earliness of first reads per file, never savings. §FS-analysis.6
mod common;

use common::*;
use skopos::classes::Classes;
use skopos::event::*;
use skopos::preload::{self, Options, Spread};
use skopos::selection::{Agents, Evidence, Revisions, Scope};
use skopos::sets::Sets;

fn at(mut event: Event, step: u64) -> Event {
    event.step = step;
    event
}

fn edit(run: &str, sequence: u64, path: &str) -> Event {
    let mut event = read(run, sequence, path);
    event.data = EventData::Edit { path: path.into() };
    event
}

fn fixture() -> Vec<Event> {
    let shell = |event| inferred(event, Method::ShellInference, Exposure::ToolReturned);
    let mut events = complete(vec![
        at(read("one", 1, "a"), 1),
        at(read("one", 2, "b"), 2),
        at(read("one", 3, "a"), 3),
        at(edit("one", 4, "c"), 4),
    ]);
    events.extend(complete(vec![
        at(shell(read("two", 1, "b")), 2),
        at(read("two", 2, "a"), 6),
        at(read("two", 3, "c"), 7),
    ]));
    // A context that read nothing is still a sample.
    events.extend(complete(vec![edit("idle", 1, "x")]));
    events.extend(
        complete(vec![read("review", 1, "a")])
            .into_iter()
            .map(|mut e| {
                e.agent_id = "reviewer".into();
                e
            }),
    );
    events.push(read("partial", 1, "a"));
    skopos::validation::history(&events).unwrap();
    events
}

fn options(evidence: Evidence) -> Options {
    Options {
        evidence,
        classes: Classes::default(),
        sets: Sets::default(),
        early: 5,
        min_samples: 2,
        limit: None,
    }
}

fn any() -> Scope {
    Scope::new("demo", Revisions::Any)
}

#[test]
fn every_lineage_is_a_sample_and_first_steps_are_per_sample() {
    let events = fixture();
    let result = preload::report(&events, &any(), &options(Evidence::Recorded)).unwrap();
    assert_eq!(result.schema, "skopos.preload.v1");
    assert_eq!(
        (result.samples, result.distinct_tasks, result.distinct_files),
        (4, 4, 3),
        "the idle context counts, the partial run does not"
    );
    assert_eq!(
        result.last_step,
        Some(Spread {
            min: 1,
            median: 2.5,
            max: 7
        }),
        "an edit is an observation, a completion is not"
    );
    let paths: Vec<_> = result.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["a"], "b and c are each read by one sample");
    let a = &result.files[0];
    assert_eq!((a.samples, a.distinct_tasks, a.reads), (3, 3, 4));
    assert!((a.share - 0.75).abs() < 1e-12);
    assert_eq!(
        a.first_step,
        Spread {
            min: 1,
            median: 1.0,
            max: 6
        },
        "a reread does not move a first step"
    );
    assert_eq!(a.early_samples, 2);
    assert!((a.early_share - 2.0 / 3.0).abs() < 1e-12);
    assert_eq!(
        (
            a.known_returned_bytes,
            a.largest_known_read_bytes,
            a.missing_byte_counts
        ),
        (40, Some(10), 0)
    );
}

#[test]
fn evidence_and_agents_select_what_counts() {
    let events = fixture();
    let returned = preload::report(&events, &any(), &options(Evidence::Returned)).unwrap();
    let b = returned.files.iter().find(|f| f.path == "b").unwrap();
    assert_eq!((b.samples, b.first_step.median), (2, 2.0));
    assert_eq!(returned.files[0].path, "a", "more samples rank first");
    let agent = any().with_agents(Agents::new(["agent".to_string()]));
    let parent = preload::report(&events, &agent, &options(Evidence::Recorded)).unwrap();
    assert_eq!((parent.samples, parent.files[0].samples), (3, 2));
    assert_eq!(parent.selected_agents, Some(["agent".to_string()].into()));
    let inclusive = Options {
        early: 6,
        min_samples: 1,
        ..options(Evidence::Returned)
    };
    let late = preload::report(&events, &agent, &inclusive).unwrap();
    let order: Vec<_> = late
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.early_samples))
        .collect();
    assert_eq!(
        order,
        [("b", 2), ("a", 2), ("c", 0)],
        "equal samples rank by median first step; a step equal to --early is early"
    );
    let limited = preload::report(
        &events,
        &agent,
        &Options {
            limit: Some(1),
            ..inclusive
        },
    )
    .unwrap();
    assert_eq!((limited.files.len(), limited.distinct_files), (1, 3));
    assert_eq!(limited.files[0].path, "b", "sorted before the limit");
    let exact = Scope::new("demo", Revisions::Exact("absent".into()));
    let empty = preload::report(&events, &exact, &options(Evidence::All)).unwrap();
    assert!(empty.samples == 0 && empty.files.is_empty() && empty.last_step.is_none());
}

#[test]
fn zero_parameters_are_refused() {
    let events = fixture();
    for refused in [
        Options {
            early: 0,
            ..options(Evidence::Recorded)
        },
        Options {
            min_samples: 0,
            ..options(Evidence::Recorded)
        },
        Options {
            limit: Some(0),
            ..options(Evidence::Recorded)
        },
    ] {
        assert!(preload::report(&events, &any(), &refused).is_err());
    }
}

fn session(mut event: Event, session: &str) -> Event {
    event.event_id = format!("{}:{session}:{}", event.run_id, event.sequence);
    event.session_id = session.into();
    event
}

fn sized(mut event: Event, bytes: Option<u64>) -> Event {
    let EventData::Read(read) = &mut event.data else {
        unreachable!()
    };
    read.bytes = bytes;
    event
}

fn lineages() -> Vec<Event> {
    let shared = |mut event: Event| {
        event.task_id = "shared".into();
        event
    };
    let mut reset = read("multi", 2, "a");
    reset.data = EventData::ContextReset {};
    let mut after = vec![
        sized(read("multi", 3, "a"), None),
        sized(read("multi", 4, "b"), Some(5)),
    ];
    after[1].model = Some("other".into());
    let mut first = vec![sized(read("multi", 1, "a"), Some(30)), reset];
    first.extend(after);
    first[1..].iter_mut().for_each(|event| event.epoch = 1);
    let mut events: Vec<_> = first.into_iter().map(|e| session(e, "s1")).collect();
    let shell = |sequence, path, step| {
        let event = read("multi", sequence, path);
        let mut event = session(
            inferred(event, Method::ShellInference, Exposure::ToolReturned),
            "s2",
        );
        event.step = step;
        event
    };
    let mut second = session(sized(read("multi", 1, "a"), Some(50)), "s2");
    second.step = 2;
    events.extend([second, shell(2, "a", 8), shell(3, "z", 9)]);
    let mut summary = session(read("multi", 1, "unused"), "s3");
    summary.data = EventData::ImportSummary(Coverage::default());
    events.push(summary);
    // The run is sealed from a session of its own, which reads nothing.
    let mut seal = session(end(&events[0]), "seal");
    seal.step = 10;
    events.push(seal);
    events.extend(complete(vec![read("again", 1, "b")]));
    let events: Vec<_> = events.into_iter().map(shared).collect();
    skopos::validation::history(&events).unwrap();
    events
}

#[test]
fn lineages_are_samples_and_a_seal_is_not() {
    let events = lineages();
    let result = preload::report(&events, &any(), &options(Evidence::Recorded)).unwrap();
    assert_eq!(
        (
            result.samples,
            result.distinct_tasks,
            result.stepped_samples
        ),
        (4, 1, 3),
        "s1 through a reset and a model change, s2, the summary-only s3, and again"
    );
    assert_eq!(
        result.last_step,
        Some(Spread {
            min: 1,
            median: 4.0,
            max: 9
        }),
        "an uncounted read still lengthens its sample; a summary does not"
    );
    assert_eq!(result.revisions, [Some("revision-1".to_string())].into());
    let rows: Vec<_> = result
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.samples, f.reads, f.first_step.median))
        .collect();
    assert_eq!(rows, [("a", 2, 3, 1.5), ("b", 2, 2, 2.5)]);
    assert_eq!(
        result.distinct_files, 2,
        "the shell read of z is not counted"
    );
    let a = &result.files[0];
    assert_eq!(
        (
            a.known_returned_bytes,
            a.largest_known_read_bytes,
            a.missing_byte_counts
        ),
        (80, Some(50), 1)
    );
    let returned = Options {
        min_samples: 1,
        ..options(Evidence::Returned)
    };
    let returned = preload::report(&events, &any(), &returned).unwrap();
    assert_eq!(returned.samples, 4, "evidence changes shares, not samples");
    assert_eq!(
        returned.files[0].reads, 4,
        "the shell read of a counts here only"
    );
    let z = returned.files.iter().find(|f| f.path == "z").unwrap();
    assert_eq!((z.samples, z.reads, z.first_step.min), (1, 1, 9));
}
