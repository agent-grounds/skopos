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
    let pair = communities::detect(&[edge("a", "b", 2), edge("b", "a", 2)]);
    assert_eq!(pair.groups.len(), 1);
    assert_eq!((pair.groups[0].links, pair.groups[0].support), (1, 2));
    assert_eq!(
        communities::detect(&[edge("b", "a", 2)]).groups,
        pair.groups,
        "one direction is the pair"
    );
}

fn edge(source: &str, target: &str, support: usize) -> Edge {
    Edge {
        source: source.into(),
        target: target.into(),
        support,
        distinct_tasks: 1,
        source_samples: support,
        target_samples: support,
        conditional_probability: 1.0,
        jaccard: 1.0,
        lift: 1.0,
        next_step_support: 0,
        next_step_probability: 0.0,
    }
}

fn detect(pairs: &[(&str, &str, usize)]) -> communities::Communities {
    let edges: Vec<_> = pairs.iter().map(|(a, b, s)| edge(a, b, *s)).collect();
    communities::detect(&edges)
}

fn groups(found: &communities::Communities) -> Vec<String> {
    found.groups.iter().map(|g| g.members.join(" ")).collect()
}

/// Modularity from scratch: inner weight over total, less the squared degree share.
fn modularity(pairs: &[(&str, &str, usize)], grouping: &[&[&str]]) -> f64 {
    let total: usize = pairs.iter().map(|p| 2 * p.2).sum();
    grouping
        .iter()
        .map(|group| {
            let inside: usize = pairs
                .iter()
                .filter(|(a, b, _)| group.contains(a) && group.contains(b))
                .map(|p| 2 * p.2)
                .sum();
            let degree: usize = pairs
                .iter()
                .map(|(a, b, s)| s * (group.contains(a) as usize + group.contains(b) as usize))
                .sum();
            inside as f64 / total as f64 - (degree as f64 / total as f64).powi(2)
        })
        .sum()
}

#[test]
fn a_second_level_merges_communities() {
    // Level one makes {a, c} and {b, e}; level two joins them through c and e.
    let pairs = [("a", "c", 2), ("c", "e", 3), ("e", "b", 1)];
    let found = detect(&pairs);
    assert_eq!(groups(&found), ["a b c e"]);
    assert_eq!(found.modularity, 0.0);
}

#[test]
fn a_community_left_apart_is_split_into_its_connected_pieces() {
    // Without the split, a leaves for i in the second level and {b, c, d, f} stays one
    // group, though only b-f and c-d join its members.
    let pairs = [
        ("a", "b", 4),
        ("a", "d", 2),
        ("a", "g", 4),
        ("a", "i", 5),
        ("b", "f", 2),
        ("c", "d", 1),
        ("e", "h", 4),
        ("g", "i", 4),
        ("h", "i", 5),
    ];
    let found = detect(&pairs);
    for group in &found.groups {
        let mut reached = vec![group.members[0].as_str()];
        let mut at = 0;
        while at < reached.len() {
            let node = reached[at];
            for (a, b, _) in &pairs {
                for (from, to) in [(a, b), (b, a)] {
                    if *from == node
                        && group.members.iter().any(|m| m == to)
                        && !reached.contains(to)
                    {
                        reached.push(to);
                    }
                }
            }
            at += 1;
        }
        assert_eq!(
            reached.len(),
            group.members.len(),
            "{:?} is not connected",
            group.members
        );
    }
    let grouping: Vec<Vec<&str>> = found
        .groups
        .iter()
        .map(|g| g.members.iter().map(String::as_str).collect())
        .collect();
    let grouping: Vec<&[&str]> = grouping.iter().map(Vec::as_slice).collect();
    assert!((found.modularity - modularity(&pairs, &grouping)).abs() < 1e-12);
    assert!(found.modularity > 0.2076, "{}", found.modularity);
}

#[test]
fn an_exact_tie_goes_to_the_name_that_sorts_first() {
    // zz is linked once to each pair, whose totals are equal when it is visited.
    let tie = |left: [&'static str; 2], right: [&'static str; 2]| {
        let pairs = [
            (left[0], left[1], 3),
            (left[1], "zz", 1),
            (right[0], right[1], 3),
            (right[0], "zz", 1),
        ];
        let found = detect(&pairs);
        let q = modularity(&pairs, &[&[left[0], left[1], "zz"], &[right[0], right[1]]]);
        (groups(&found), (found.modularity - q).abs() < 1e-12)
    };
    assert_eq!(
        tie(["a", "b"], ["y", "z"]),
        (vec!["a b zz".into(), "y z".into()], true)
    );
    // The same graph with the pairs' names swapped in order goes the other way.
    assert_eq!(tie(["p", "q"], ["c", "d"]).0, ["c d zz", "p q"]);
    // Gains that are equal in exact arithmetic but not in floating point.
    let pairs = [
        ("a", "b", 39881),
        ("a", "c", 35683),
        ("b", "p0", 1208),
        ("b", "p1", 18937),
        ("b", "p2", 4928),
        ("c", "q0", 14692),
        ("c", "q1", 936),
        ("p0", "q0", 6522),
    ];
    let found = detect(&pairs);
    assert_eq!(groups(&found), ["a b p1 p2", "c p0 q0 q1"]);
}

#[test]
fn the_piece_holding_a_communitys_namesake_keeps_its_name() {
    // Renaming every piece after its first file instead groups these as [a b c f] [d e].
    let pairs = [
        ("a", "c", 4),
        ("a", "d", 3),
        ("a", "f", 4),
        ("b", "c", 1),
        ("c", "d", 4),
        ("d", "e", 4),
        ("d", "f", 1),
    ];
    assert_eq!(groups(&detect(&pairs)), ["b c d e", "a f"]);
}
