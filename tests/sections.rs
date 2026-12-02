//! Read ranges joined to a Grund section map. §FS-analysis.7
mod common;

use common::*;
use skopos::event::*;
use skopos::sections::{self, Options};
use skopos::selection::{Evidence, Revisions, Scope};

const MAP: &str = r#"{"id":"FS-a","section":null,"kind":"FS","path":"spec.md","line":1,"full_lines":20,"full_bytes":900}
{"id":"FS-a","section":"1","kind":"FS","path":"spec.md","line":3,"full_lines":5,"full_bytes":200}

{"id":"FS-a","section":"2","kind":"FS","path":"spec.md","line":8,"full_lines":13}
{"id":"FS-b","section":null,"kind":"FS","path":"other.md","line":1,"full_lines":4}
"#;

fn ranged(
    mut event: Event,
    requested: Option<(u64, Option<u64>)>,
    delivered: Option<(u64, u64)>,
) -> Event {
    let EventData::Read(read) = &mut event.data else {
        unreachable!()
    };
    read.requested = requested.map(|(start, end)| RequestedRange { start, end });
    read.delivered = delivered.map(|(start, end)| LineRange { start, end });
    event
}

fn fixture() -> Vec<Event> {
    let shell = |event| inferred(event, Method::ShellInference, Exposure::ToolReturned);
    let mut events = vec![
        ranged(read("one", 1, "spec.md"), Some((3, Some(5))), None),
        // The delivered range wins over the requested one.
        ranged(
            read("one", 2, "spec.md"),
            Some((1, Some(2))),
            Some((15, 30)),
        ),
        read("one", 3, "src.rs"),
    ];
    // Sealed from a session of its own, which is no sample.
    let mut seal = end(&events[2]);
    seal.session_id = "seal".into();
    events.push(seal);
    events.extend(complete(vec![
        ranged(shell(read("two", 1, "spec.md")), Some((10, None)), None),
        read("two", 2, "spec.md"),
    ]));
    let mut idle = read("idle", 1, "x");
    idle.data = EventData::Edit { path: "x".into() };
    events.extend(complete(vec![idle]));
    events.push(read("partial", 1, "spec.md"));
    skopos::validation::history(&events).unwrap();
    events
}

fn options(evidence: Evidence, min_samples: usize) -> Options {
    Options {
        evidence,
        map_revision: "revision-1".into(),
        min_samples,
        limit: None,
    }
}

fn exact() -> Scope {
    Scope::new("demo", Revisions::Exact("revision-1".into()))
}

#[test]
fn reads_overlap_the_coordinates_their_ranges_touch() {
    let map = sections::parse_map(MAP.as_bytes()).unwrap();
    let joined =
        sections::join(&fixture(), &map, &exact(), &options(Evidence::Returned, 1)).unwrap();
    assert_eq!(joined.schema, "skopos.sections.v1");
    assert_eq!((joined.samples, joined.alignment), (3, "exact"));
    assert_eq!((joined.mapped_reads, joined.unmapped_reads), (4, 1));
    assert_eq!(joined.map_coordinates, 4);
    let rows: Vec<_> = joined
        .coordinates
        .iter()
        .map(|c| (c.section.as_deref(), c.samples, c.reads, c.unranged_reads))
        .collect();
    assert_eq!(
        rows,
        [(None, 2, 4, 1), (Some("1"), 2, 2, 1), (Some("2"), 2, 3, 1)],
        "a read at 3-5 misses section 2; delivered 15-30 and open 10- miss section 1"
    );
    let declaration = &joined.coordinates[0];
    assert_eq!(declaration.full_bytes, Some(900));
    let steps = declaration.first_step.as_ref().unwrap();
    assert_eq!((steps.min, steps.median, steps.max), (1, 1.0, 1));
    assert!((declaration.share - 2.0 / 3.0).abs() < 1e-12);
    let second = &joined.coordinates[2];
    let steps = second.first_step.as_ref().unwrap();
    assert_eq!(
        (steps.min, steps.max),
        (1, 2),
        "run two's open read came first"
    );
}

#[test]
fn evidence_min_samples_and_alignment_are_explicit() {
    let map = sections::parse_map(MAP.as_bytes()).unwrap();
    let events = fixture();
    let recorded =
        sections::join(&events, &map, &exact(), &options(Evidence::Recorded, 1)).unwrap();
    let second = recorded
        .coordinates
        .iter()
        .find(|c| c.section.as_deref() == Some("2"))
        .unwrap();
    assert_eq!(
        (second.samples, second.reads),
        (2, 2),
        "the shell read is left out"
    );
    let every = sections::join(&events, &map, &exact(), &options(Evidence::Recorded, 0)).unwrap();
    let unread = every.coordinates.last().unwrap();
    assert_eq!((unread.id.as_str(), unread.samples), ("FS-b", 0));
    assert!(unread.first_step.is_none() && unread.share == 0.0);
    let limited = Options {
        limit: Some(2),
        ..options(Evidence::Recorded, 0)
    };
    let limited = sections::join(&events, &map, &exact(), &limited).unwrap();
    assert_eq!(limited.coordinates.len(), 2);
    let pooled = Scope::new("demo", Revisions::Any);
    let pooled = sections::join(&events, &map, &pooled, &options(Evidence::Recorded, 1)).unwrap();
    assert_eq!(pooled.alignment, "approximate");
    let other = Options {
        map_revision: "revision-2".into(),
        ..options(Evidence::Recorded, 1)
    };
    let other = sections::join(&events, &map, &exact(), &other).unwrap();
    assert_eq!(other.alignment, "approximate");
    let none = Scope::new("demo", Revisions::Exact("absent".into()));
    let none = sections::join(&events, &map, &none, &options(Evidence::All, 0)).unwrap();
    assert!(none.samples == 0 && none.coordinates.iter().all(|c| c.share == 0.0));
    let zero = Options {
        limit: Some(0),
        ..options(Evidence::All, 1)
    };
    assert!(sections::join(&events, &map, &exact(), &zero).is_err());
}

#[test]
fn a_bad_record_refuses_the_whole_map() {
    for (bad, message) in [
        (
            r#"{"id":"FS-a","path":"spec.md","line":1,"full_lines":2}"#,
            "section",
        ),
        (
            r#"{"id":"FS-a","section":null,"path":"spec.md","line":0,"full_lines":2}"#,
            "positive",
        ),
        (
            r#"{"id":"FS-a","section":null,"path":"spec.md","line":1,"full_lines":0}"#,
            "positive",
        ),
        (
            r#"{"id":"FS-a","section":"1","path":"spec.md","line":9,"full_lines":1}"#,
            "repeats",
        ),
        ("not json", "line 6"),
    ] {
        let error = sections::parse_map(format!("{MAP}{bad}\n").as_bytes()).unwrap_err();
        assert!(format!("{error:#}").contains(message), "{bad}: {error:#}");
    }
}
