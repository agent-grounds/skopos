//! Named sets in preload: the samples that read at least k of a group's members.
//! §FS-analysis.6.1
mod common;

use common::*;
use skopos::classes::Classes;
use skopos::event::*;
use skopos::preload::{self, Options, Spread};
use skopos::selection::{Evidence, Revisions, Scope};
use skopos::sets::{Counted, Member, Sets};

fn at(mut event: Event, step: u64) -> Event {
    event.step = step;
    event
}

fn plan_classes() -> Classes {
    Classes::parse(&["plans/*=plans/<plan>".to_string()]).unwrap()
}

fn sets(specs: &[&str]) -> Result<Sets, anyhow::Error> {
    Sets::parse(
        &specs.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        &plan_classes(),
    )
}

fn counted(path: &str, samples: usize) -> Counted {
    Counted {
        path: path.into(),
        samples,
    }
}

fn fixture() -> Vec<Event> {
    let mut events = complete(vec![
        at(read("one", 1, "a"), 4),
        at(read("one", 2, "b"), 2),
        at(read("one", 3, "a"), 1),
        at(read("one", 4, "plans/1/plan.md"), 9),
    ]);
    events.extend(complete(vec![
        at(read("two", 1, "b"), 3),
        at(read("two", 2, "plans/2/plan.md"), 5),
    ]));
    let mut other = complete(vec![at(read("three", 1, "c"), 1)]);
    for event in &mut other {
        event.task_id = "one".into();
    }
    events.extend(other);
    events
}

fn options(sets: Sets) -> Options {
    Options {
        evidence: Evidence::Recorded,
        classes: plan_classes(),
        sets,
        early: 5,
        min_samples: 3,
        limit: Some(1),
    }
}

#[test]
fn a_set_counts_samples_reading_at_least_k_members_and_when_they_got_there() {
    let named = sets(&[
        "group=unread",
        "group=b",
        "lone=c",
        "group=plans/1/plan.md",
        "group=a",
    ])
    .unwrap();
    let report = preload::report(
        &fixture(),
        &Scope::new("demo", Revisions::Any),
        &options(named),
    )
    .unwrap();
    assert_eq!(report.samples, 3);
    assert!(
        report.files.is_empty(),
        "--min-samples and --limit select files, not sets"
    );
    let names: Vec<_> = report.sets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["group", "lone"], "in the order names first appear");
    let group = &report.sets[0];
    let members = [
        counted("a", 1),
        counted("b", 2),
        counted("plans/<plan>/plan.md", 2),
        counted("unread", 0),
    ];
    assert_eq!(
        group.members, members,
        "sorted, as counted, each with its samples"
    );
    let counts: Vec<_> = group
        .read
        .iter()
        .map(|r| (r.at_least, r.samples, r.distinct_tasks))
        .collect();
    assert_eq!(counts, [(1, 2, 2), (2, 2, 2), (3, 1, 1), (4, 0, 0)]);
    assert!(
        (group.read[0].share - 2.0 / 3.0).abs() < 1e-12,
        "of every sample"
    );
    // one reached its first member at step 1 (a, reread earlier), its second at 2 (b),
    // its third at 9; two reached b at 3 and its plan at 5.
    let spread = |min, median, max| Some(Spread { min, median, max });
    let steps: Vec<_> = group.read.iter().map(|r| r.step.as_ref()).collect();
    assert_eq!(steps[0], spread(1, 2.0, 3).as_ref());
    assert_eq!(steps[1], spread(2, 3.5, 5).as_ref());
    assert_eq!(steps[2], spread(9, 9.0, 9).as_ref());
    assert_eq!(steps[3], None);
    assert!((group.read[0].share - 2.0 / 3.0).abs() < 1e-12);
    let lone = &report.sets[1];
    assert_eq!((lone.read.len(), lone.read[0].samples), (1, 1));
    assert_eq!(lone.read[0].distinct_tasks, 1);
}

#[test]
fn malformed_sets_are_refused_and_none_reports_an_empty_list() {
    for bad in [
        &["no-equals"][..],
        &["=a"],
        &["s=/abs"],
        &["s=a/../b"],
        &["s=a", "s=a"],
        &["s=plans/1/plan.md", "s=plans/<plan>/plan.md"],
        &["s=plans/*/plan.md"],
        &["s=a?"],
        &[" =a"],
    ] {
        assert!(sets(bad).is_err(), "{bad:?} should be refused");
    }
    assert!(sets(&["s=a", "t=a"]).is_ok(), "one path in two sets");
    let report = preload::report(
        &fixture(),
        &Scope::new("demo", Revisions::Any),
        &options(Sets::default()),
    )
    .unwrap();
    assert!(report.sets.is_empty());
    let empty = preload::report(
        &[],
        &Scope::new("demo", Revisions::Any),
        &options(sets(&["s=a"]).unwrap()),
    )
    .unwrap();
    assert_eq!(
        (empty.sets[0].read[0].samples, empty.sets[0].read[0].share),
        (0, 0.0)
    );
}

#[test]
fn tasks_ties_and_one_path_in_two_sets() {
    // Two samples of task t, one of task u, and r4, which read only through the shell.
    let mut events = complete(vec![at(read("r1", 1, "a"), 2), at(read("r1", 2, "b"), 2)]);
    events.extend(complete(vec![at(read("r2", 1, "a"), 1)]));
    let mut u = complete(vec![at(read("r3", 1, "b"), 4)]);
    for event in &mut u {
        event.task_id = "u".into();
    }
    events.extend(u);
    for event in &mut events {
        if event.run_id != "r3" {
            event.task_id = "t".into();
        }
    }
    let shell = inferred(
        read("r4", 1, "a"),
        Method::ShellInference,
        Exposure::ToolReturned,
    );
    events.extend(complete(vec![shell]));
    let both = Sets::new(
        ["x=a", "x=b", "y=b"]
            .iter()
            .map(|spec| Member::parse(spec).unwrap())
            .collect(),
        &Classes::default(),
    )
    .unwrap();
    let mut options = options(both);
    for (evidence, any, tasks) in [(Evidence::Recorded, 3, 2), (Evidence::Returned, 4, 3)] {
        options.evidence = evidence;
        let report =
            preload::report(&events, &Scope::new("demo", Revisions::Any), &options).unwrap();
        assert_eq!(
            report.samples, 4,
            "a sample with no counted read still counts"
        );
        let x = &report.sets[0];
        assert_eq!((x.read[0].samples, x.read[0].distinct_tasks), (any, tasks));
        assert!((x.read[0].share - any as f64 / 4.0).abs() < 1e-12);
        assert_eq!((x.read[1].samples, x.read[1].distinct_tasks), (1, 1));
        let tie = x.read[1].step.as_ref().unwrap();
        assert_eq!(
            (tie.min, tie.max),
            (2, 2),
            "both members first read at step 2"
        );
        assert_eq!(
            report.sets[1].members,
            [counted("b", 2)],
            "b counts in y as in x"
        );
    }
}
