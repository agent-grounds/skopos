//! Read ranges joined to the lines Grund says each coordinate owns. §FS-analysis.7
mod common;

use common::sections::{MAP, SPEC};
use common::*;
use skopos::classes::Classes;
use skopos::event::*;
use skopos::sections::{self, Options};
use skopos::selection::{Evidence, Revisions, Scope};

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
        // Ends on the first line of section 1.
        ranged(read("one", 1, SPEC), Some((3, Some(9))), None),
        // The delivered range wins: the last line of section 1, not section 2's first.
        ranged(read("one", 2, SPEC), Some((1, Some(2))), Some((16, 16))),
        read("one", 3, "src.rs"),
    ];
    // Sealed from a session of its own, which is no sample.
    let mut seal = end(&events[2]);
    seal.session_id = "seal".into();
    events.push(seal);
    events.extend(complete(vec![
        // An open end runs to the end of the file.
        ranged(shell(read("two", 1, SPEC)), Some((20, None)), None),
        read("two", 2, "src/lib.rs"),
        // A mapped file's title, which no coordinate owns.
        ranged(read("two", 3, SPEC), Some((1, Some(2))), None),
        read("two", 4, "docs/architecture/README.md"),
    ]));
    let mut idle = read("idle", 1, "x");
    idle.data = EventData::Edit { path: "x".into() };
    events.extend(complete(vec![idle]));
    events.push(read("partial", 1, SPEC));
    skopos::validation::history(&events).unwrap();
    events
}

fn options(evidence: Evidence, min_samples: usize) -> Options {
    Options {
        evidence,
        classes: Classes::default(),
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
    assert_eq!(
        (joined.mapped_reads, joined.unmapped_reads),
        (6, 1),
        "a mapped file is one the map names, owned lines or not"
    );
    assert_eq!((joined.map_files, joined.map_coordinates), (4, 6));
    let rows: Vec<_> = joined
        .coordinates
        .iter()
        .map(|c| {
            let first = c.first_step.as_ref().unwrap();
            let name = format!(
                "{}{}",
                c.id,
                c.section
                    .as_ref()
                    .map_or(String::new(), |s| format!(".{s}"))
            );
            (name, c.samples, c.reads, c.unranged_reads, first.min)
        })
        .collect();
    let row = |name: &str, samples, reads, unranged, first| {
        (name.to_string(), samples, reads, unranged, first)
    };
    assert_eq!(
        rows,
        [
            row("FS-a", 2, 3, 0, 1),
            // Equal samples order by first range, so the stub's path sorts first.
            row("AR-x", 1, 1, 1, 2),
            row("FS-a.1", 1, 2, 0, 1),
            row("FS-a.1.1", 1, 1, 0, 2),
            row("FS-a.2", 1, 1, 0, 1),
            row("FS-b", 1, 1, 0, 1),
        ]
    );
    assert!((joined.coordinates[0].share - 2.0 / 3.0).abs() < 1e-12);
}

#[test]
fn evidence_min_samples_and_alignment_are_explicit() {
    let map = sections::parse_map(MAP.as_bytes()).unwrap();
    let events = fixture();
    let recorded =
        sections::join(&events, &map, &exact(), &options(Evidence::Recorded, 0)).unwrap();
    let samples = |id: &str, section: Option<&str>| {
        let found = recorded
            .coordinates
            .iter()
            .find(|c| c.id == id && c.section.as_deref() == section);
        found.unwrap().samples
    };
    assert_eq!(samples("FS-a", None), 1, "the shell read is left out");
    assert_eq!(
        samples("FS-b", None),
        0,
        "and with it the only read of FS-b"
    );
    let unread = recorded.coordinates.last().unwrap();
    assert_eq!(unread.samples, 0);
    assert!(unread.first_step.is_none() && unread.share == 0.0);
    assert_eq!(recorded.coordinates.len(), 6, "0 lists every coordinate");
    let limited = Options {
        limit: Some(2),
        ..options(Evidence::Returned, 0)
    };
    let limited = sections::join(&events, &map, &exact(), &limited).unwrap();
    let ids: Vec<_> = limited.coordinates.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["FS-a", "AR-x"], "sorted before the limit");
    let pooled = Scope::new("demo", Revisions::Any);
    let pooled = sections::join(&events, &map, &pooled, &options(Evidence::Recorded, 1)).unwrap();
    assert_eq!(pooled.alignment, "approximate", "pooling is never exact");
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
fn equal_samples_order_by_first_range_before_id() {
    let map = [
        r#"{"path":"a.md","start":1,"end":2,"owners":[{"declaration":"FS-z","start":1,"end":2,"sections":[{"section":null,"start":1,"end":2}]}]}"#,
        r#"{"path":"b.md","start":1,"end":4,"owners":[{"declaration":"FS-b","start":3,"end":4,"sections":[{"section":null,"start":3,"end":4}]},{"declaration":"FS-a","start":1,"end":2,"sections":[{"section":null,"start":1,"end":2}]}]}"#,
    ]
    .join("\n");
    let map = sections::parse_map(map.as_bytes()).unwrap();
    let events = complete(vec![read("one", 1, "b.md"), read("one", 2, "a.md")]);
    let joined = sections::join(&events, &map, &exact(), &options(Evidence::Recorded, 1)).unwrap();
    let ids: Vec<_> = joined.coordinates.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        ids,
        ["FS-z", "FS-a", "FS-b"],
        "path, then first line, then ID"
    );
}
