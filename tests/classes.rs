//! Path classes: copies of one file counted as one path, in every view that counts reads.
//! §FS-analysis.8
mod common;

use common::sections::{MAP, SPEC};
use common::*;
use skopos::classes::{Classes, Folded};
use skopos::event::*;
use skopos::selection::{Evidence, Revisions, Scope};
use skopos::sets::Sets;
use skopos::{graph, preload, sections};

fn classes(specs: &[&str]) -> Classes {
    Classes::parse(&specs.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
}

fn fold(classes: &Classes, path: &str) -> String {
    classes.counter().fold(path)
}

fn any() -> Scope {
    Scope::new("demo", Revisions::Any)
}

#[test]
fn a_pattern_matches_leading_components_and_the_first_class_wins() {
    let plans = classes(&[
        "panta/github-issues-*=panta/<plan>",
        "panta/*=panta/<other>",
        "rhei/repro/rhei.1??=rhei/main",
        "notes/*.md=notes/<note>.md",
    ]);
    let plan = "panta/github-issues-rhei-7-ab12/tasks/01-ticket.md";
    assert_eq!(fold(&plans, plan), "panta/<plan>/tasks/01-ticket.md");
    assert_eq!(
        fold(&plans, "panta/tool-reports/x.md"),
        "panta/<other>/x.md"
    );
    assert_eq!(
        fold(&plans, "panta/github-issues-"),
        "panta/<plan>",
        "* matches nothing"
    );
    assert_eq!(
        fold(&plans, "rhei/repro/rhei.166/src/a.rs"),
        "rhei/main/src/a.rs"
    );
    assert_eq!(
        fold(&plans, "rhei/repro/rhei.16/src/a.rs"),
        "rhei/repro/rhei.16/src/a.rs"
    );
    assert_eq!(
        fold(&plans, "notes/today.md"),
        "notes/<note>.md",
        "the whole file"
    );
    assert_eq!(
        fold(&plans, "notes/sub/today.md"),
        "notes/sub/today.md",
        "* stays in one part"
    );
    assert_eq!(
        fold(&plans, "panta"),
        "panta",
        "fewer components than the pattern"
    );
    assert_eq!(
        fold(&plans, "src/panta/x"),
        "src/panta/x",
        "leading components only"
    );
    assert_eq!(fold(&Classes::default(), plan), plan);
}

#[test]
fn malformed_classes_are_refused() {
    for spec in [
        "no-equals",
        "=name",
        "pattern=",
        "/abs/*=x",
        "a/../b=x",
        "a//b=x",
        "a/**=x",
        "a/[ab]=x",
        "a/{b,c}=x",
        "a/*=x/*",
        "a/*=x?",
        "a/*=x:y",
    ] {
        assert!(
            Classes::parse(&[spec.to_string()]).is_err(),
            "{spec} should be refused"
        );
    }
    // Everything after the first `=` is the name, which must still be a valid path.
    assert!(Classes::parse(&["a=b=c".to_string()]).is_ok());
}

/// Two tickets' copies of one plan file, and one sample reading two copies of each file.
fn plans() -> Vec<Event> {
    let mut events = complete(vec![
        read("one", 1, "panta/plan-1/plan.md"),
        read("one", 2, "checkouts/main/src/a.rs"),
        read("one", 3, "checkouts/fix/src/a.rs"),
        read("one", 4, "panta/plan-2/plan.md"),
        read("one", 5, "checkouts/fix/src/b.rs"),
    ]);
    events.extend(complete(vec![
        read("two", 1, "checkouts/main/src/b.rs"),
        read("two", 2, "panta/plan-3/plan.md"),
    ]));
    events
}

fn folded(pattern: &str, name: &str, paths: usize, reads: u64) -> Folded {
    Folded {
        pattern: pattern.into(),
        name: name.into(),
        paths,
        reads,
    }
}

fn plan_classes() -> Classes {
    classes(&[
        "panta/plan-*=panta/<plan>",
        "checkouts/*=checkouts/main",
        "unused/*=unused",
    ])
}

#[test]
fn preload_counts_a_class_once_per_sample_at_its_earliest_read() {
    let events = plans();
    let options = preload::Options {
        evidence: Evidence::Recorded,
        classes: plan_classes(),
        sets: Sets::default(),
        early: 1,
        min_samples: 1,
        limit: None,
    };
    let report = preload::report(&events, &any(), &options).unwrap();
    assert_eq!(report.samples, 2, "a class adds and removes no sample");
    let paths: Vec<_> = report.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "panta/<plan>/plan.md",
            "checkouts/main/src/b.rs",
            "checkouts/main/src/a.rs"
        ]
    );
    let plan = &report.files[0];
    assert_eq!(
        (plan.samples, plan.reads, plan.known_returned_bytes),
        (2, 3, 30)
    );
    assert_eq!((plan.first_step.min, plan.first_step.max), (1, 2));
    assert_eq!(
        plan.early_samples, 1,
        "the earlier copy's step is the first"
    );
    assert_eq!((report.files[2].samples, report.files[2].reads), (1, 2));
    assert_eq!(report.distinct_files, 3);
    assert_eq!(
        report.path_classes,
        [
            folded("panta/plan-*", "panta/<plan>", 3, 3),
            folded("checkouts/*", "checkouts/main", 4, 4),
            folded("unused/*", "unused", 0, 0),
        ],
        "every class is listed, in the order given, with the paths it folded"
    );
    let plain = preload::Options {
        classes: Classes::default(),
        ..options
    };
    let plain = preload::report(&events, &any(), &plain).unwrap();
    assert_eq!((plain.distinct_files, plain.path_classes.len()), (7, 0));
}

#[test]
fn graph_pairs_classes_and_never_a_class_with_itself() {
    let events = plans();
    let options = graph::Options {
        evidence: Evidence::Recorded,
        classes: plan_classes(),
        min_support: 1,
        min_tasks: 1,
        min_lift: 0.0,
        communities: false,
    };
    let graph = graph::build(&events, &any(), &options).unwrap();
    assert_eq!(graph.samples, 2);
    assert!(graph.edges.iter().all(|e| e.source != e.target));
    let pair = graph
        .edges
        .iter()
        .find(|e| e.source == "panta/<plan>/plan.md" && e.target == "checkouts/main/src/b.rs")
        .unwrap();
    assert_eq!((pair.support, pair.source_samples), (2, 2));
    assert_eq!(
        graph.path_classes[0],
        folded("panta/plan-*", "panta/<plan>", 3, 3)
    );
}

#[test]
fn sections_look_up_the_counted_path_in_the_map() {
    let events = complete(vec![
        read("one", 1, &format!("copy/{SPEC}")),
        read("one", 2, "copy/src/lib.rs"),
        read("one", 3, "elsewhere.md"),
    ]);
    let map = sections::parse_map(MAP.as_bytes()).unwrap();
    let options = sections::Options {
        evidence: Evidence::Recorded,
        classes: classes(&["copy/requirements.md=requirements.md", "copy/src=src"]),
        map_revision: "revision-1".into(),
        min_samples: 1,
        limit: None,
    };
    let joined = sections::join(&events, &map, &any(), &options).unwrap();
    assert_eq!((joined.mapped_reads, joined.unmapped_reads), (2, 1));
    for id in ["FS-a", "AR-x"] {
        assert!(
            joined
                .coordinates
                .iter()
                .any(|c| c.id == id && c.samples == 1)
        );
    }
    assert_eq!(joined.path_classes[1], folded("copy/src", "src", 1, 1));
}

#[test]
fn the_matcher_backtracks_within_a_component() {
    for (pattern, hit, miss) in [
        ("*a*b/x", "xaab/x", "xaabx/x"),
        ("a*b*c/x", "abbbc/x", "acb/x"),
        ("?/x", "é/x", "éé/x"),
        ("*/plans/*", "any/plans/p1", "any/plan/p1"),
    ] {
        let glob = classes(&[&format!("{pattern}=hit")]);
        assert_eq!(fold(&glob, hit), "hit", "{pattern} matches {hit}");
        assert_eq!(fold(&glob, miss), miss, "{pattern} misses {miss}");
    }
    // A branch with a slash in its name is one component deeper.
    let checkouts = classes(&["rhei/*=rhei/main"]);
    assert_eq!(
        fold(&checkouts, "rhei/fix/issue-1/src/a.rs"),
        "rhei/main/issue-1/src/a.rs"
    );
    // A spelling is never matched again.
    let chained = classes(&["a/*=b", "b/*=c"]);
    assert_eq!(
        (fold(&chained, "a/x/y"), fold(&chained, "b/y")),
        ("b/y".into(), "c".into())
    );
}

#[test]
fn copies_merge_their_steps_bytes_and_next_step_pairs() {
    let mut blind = read("one", 3, "copies/2/a");
    let EventData::Read(data) = &mut blind.data else {
        unreachable!()
    };
    data.bytes = None;
    let events = complete(vec![
        read("one", 1, "copies/1/a"),
        read("one", 2, "x"),
        blind,
    ]);
    let copies = || classes(&["copies/*=copies/<n>"]);
    let options = preload::Options {
        evidence: Evidence::Recorded,
        classes: copies(),
        sets: Sets::default(),
        early: 5,
        min_samples: 1,
        limit: None,
    };
    let report = preload::report(&events, &any(), &options).unwrap();
    let a = &report.files[0];
    assert_eq!(a.path, "copies/<n>/a");
    assert_eq!(
        (a.reads, a.known_returned_bytes, a.missing_byte_counts),
        (2, 10, 1)
    );
    let options = graph::Options {
        evidence: Evidence::Recorded,
        classes: copies(),
        min_support: 1,
        min_tasks: 1,
        min_lift: 0.0,
        communities: false,
    };
    let graph = graph::build(&events, &any(), &options).unwrap();
    let next: Vec<_> = graph.edges.iter().map(|e| e.next_step_support).collect();
    assert_eq!(
        (graph.edges.len(), next),
        (2, vec![1, 1]),
        "a, x, a: each way once"
    );
}

#[test]
fn a_respelled_mapped_read_makes_the_alignment_approximate() {
    let events = complete(vec![
        read("one", 3, &format!("copy/{SPEC}")),
        read("one", 4, SPEC),
        read("one", 5, "copy/absent.md"),
    ]);
    let map = sections::parse_map(MAP.as_bytes()).unwrap();
    let exact = Scope::new("demo", Revisions::Exact("revision-1".into()));
    let join = |specs: &[&str]| {
        let options = sections::Options {
            evidence: Evidence::Recorded,
            classes: classes(specs),
            map_revision: "revision-1".into(),
            min_samples: 1,
            limit: None,
        };
        sections::join(&events, &map, &exact, &options).unwrap()
    };
    let unfolded = join(&["elsewhere/*=x"]);
    assert_eq!(unfolded.alignment, "exact");
    let folded = join(&["copy/requirements.md=requirements.md", "copy/*=copy"]);
    assert_eq!(folded.alignment, "approximate");
    assert_eq!((folded.mapped_reads, folded.unmapped_reads), (2, 1));
    let spec = folded.coordinates.iter().find(|c| c.id == "FS-a").unwrap();
    assert_eq!((spec.samples, spec.reads), (1, 2));
    assert_eq!(spec.first_step.as_ref().unwrap().min, 3);
    assert_eq!(folded.path_classes[1], folded_class("copy/*", "copy", 1, 1));
}

fn folded_class(pattern: &str, name: &str, paths: usize, reads: u64) -> Folded {
    folded(pattern, name, paths, reads)
}
