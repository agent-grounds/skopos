//! Groups of files read together: kept-pair filters and deterministic communities.
//! §FS-analysis.2 §FS-analysis.2.2
mod common;

use common::*;
use skopos::classes::Classes;
use skopos::communities::{self, Community};
use skopos::event::*;
use skopos::graph::{self, Edge, Options};
use skopos::selection::{Evidence, Revisions, Scope};

fn options(min_support: usize, min_tasks: usize, min_lift: f64, communities: bool) -> Options {
    Options {
        evidence: Evidence::Recorded,
        classes: Classes::default(),
        min_support,
        min_tasks,
        min_lift,
        communities,
    }
}

/// Runs reading `files` each, every run its own task unless named `task:run`.
fn runs(sessions: &[(&str, &[&str])]) -> Vec<Event> {
    let mut events = Vec::new();
    for (name, files) in sessions {
        let (task, run) = name.split_once(':').unwrap_or((name, name));
        let mut reads: Vec<_> = files
            .iter()
            .enumerate()
            .map(|(i, file)| read(run, i as u64 + 1, file))
            .collect();
        for event in &mut reads {
            event.task_id = task.to_string();
        }
        events.extend(complete(reads));
    }
    events
}

fn any() -> Scope {
    Scope::new("demo", Revisions::Any)
}

#[test]
fn pairs_are_kept_by_support_tasks_and_lift() {
    let events = runs(&[
        ("t1:r1", &["a", "b"]),
        ("t1:r2", &["a", "b"]),
        ("t2:r3", &["a", "c"]),
        ("t3:r4", &["d"]),
    ]);
    let pairs = |options: &Options| {
        let graph = graph::build(&events, &any(), options).unwrap();
        let mut pairs: Vec<_> = graph
            .edges
            .iter()
            .map(|e| format!("{}{}", e.source, e.target))
            .collect();
        pairs.sort();
        pairs
    };
    assert_eq!(pairs(&options(1, 1, 0.0, false)), ["ab", "ac", "ba", "ca"]);
    assert_eq!(
        pairs(&options(1, 2, 0.0, false)),
        Vec::<String>::new(),
        "ab is one task"
    );
    // lift(a, b) = 2 * 4 / (3 * 2) = 1.33; lift(a, c) = 1 * 4 / (3 * 1) = 1.33.
    assert_eq!(pairs(&options(1, 1, 1.34, false)), Vec::<String>::new());
    assert_eq!(pairs(&options(2, 1, 1.0, false)), ["ab", "ba"]);
    let graph = graph::build(&events, &any(), &options(1, 1, 0.0, false)).unwrap();
    assert!(graph.communities.is_none());
    assert_eq!((graph.min_tasks, graph.min_lift), (1, 0.0));
    for refused in [
        options(1, 0, 0.0, false),
        options(1, 1, -1.0, false),
        options(1, 1, f64::NAN, false),
        options(1, 1, f64::INFINITY, false),
    ] {
        assert!(graph::build(&events, &any(), &refused).is_err());
    }
}

#[test]
fn two_cliques_joined_by_one_pair_are_two_communities() {
    // a, b, c are read together, x, y, z are read together, and c with x once.
    let mut sessions: Vec<(&str, &[&str])> = vec![
        ("r1", &["a", "b", "c"]),
        ("r2", &["a", "b", "c"]),
        ("r3", &["x", "y", "z"]),
        ("r4", &["x", "y", "z"]),
        ("r5", &["c", "x"]),
        ("r6", &["lone"]),
    ];
    let graph = graph::build(&runs(&sessions), &any(), &options(1, 1, 0.0, true)).unwrap();
    let found = graph.communities.unwrap();
    assert_eq!(found.files, 6, "lone has no pair");
    let groups: Vec<_> = found.groups.iter().map(|g| g.members.join("")).collect();
    assert_eq!(groups, ["abc", "xyz"]);
    assert_eq!(
        found.groups[0],
        Community {
            members: vec!["a".into(), "b".into(), "c".into()],
            links: 3,
            support: 6
        }
    );
    // Q = 2 * (12/26 - (13/26)^2) for two halves of weight 13 with 12 inside each.
    let q = 2.0 * (12.0 / 26.0 - (13.0f64 / 26.0).powi(2));
    assert!((found.modularity - q).abs() < 1e-9, "{}", found.modularity);
    // The same reads in another order of sessions group the same way.
    sessions.reverse();
    let again = graph::build(&runs(&sessions), &any(), &options(1, 1, 0.0, true)).unwrap();
    assert_eq!(again.communities.unwrap().groups, found.groups);
}

#[test]
fn no_pairs_make_no_communities() {
    let none = communities::detect(&[]);
    assert_eq!(
        (none.files, none.groups.len(), none.modularity),
        (0, 0, 0.0)
    );
    let edge = |source: &str, target: &str| Edge {
        source: source.into(),
        target: target.into(),
        support: 2,
        distinct_tasks: 1,
        source_samples: 2,
        target_samples: 2,
        conditional_probability: 1.0,
        jaccard: 1.0,
        lift: 1.0,
        next_step_support: 0,
        next_step_probability: 0.0,
    };
    let pair = communities::detect(&[edge("a", "b"), edge("b", "a")]);
    assert_eq!(pair.groups.len(), 1);
    assert_eq!((pair.groups[0].links, pair.groups[0].support), (1, 2));
}
