//! Section maps from grund cover, refused whole on any bad record. §FS-analysis.7
mod common;

use common::sections::{MAP, SPEC, extent};
use skopos::sections;

#[test]
fn a_section_covers_its_own_runs_and_those_nested_under_it() {
    let map = sections::parse_map(MAP.as_bytes()).unwrap();
    assert_eq!(map.files.len(), 4);
    let extents = |id: &str, section: Option<&str>| {
        let found = map
            .coordinates
            .iter()
            .find(|c| c.id == id && c.section.as_deref() == section);
        found.unwrap().extents.clone()
    };
    assert_eq!(extents("FS-a", None), [extent(SPEC, 3, 20)]);
    assert_eq!(extents("FS-a", Some("1")), [extent(SPEC, 9, 16)]);
    assert_eq!(extents("FS-a", Some("1.1")), [extent(SPEC, 13, 16)]);
    assert_eq!(
        extents("FS-b", None),
        [extent(SPEC, 21, 21)],
        "a heading alone"
    );
    assert_eq!(
        extents("AR-x", None),
        [
            extent("docs/architecture/x.md", 1, 1),
            extent("src/lib.rs", 3, 6)
        ],
        "a declaration with a stub owns lines in both files"
    );
    assert_eq!(map.coordinates.len(), 6);
    let prefix = r#"{"path":"a.md","start":1,"end":9,"owners":[{"declaration":"FS-c","start":1,"end":9,"sections":[{"section":null,"start":1,"end":1},{"section":"1","start":2,"end":5},{"section":"10","start":6,"end":9}]}]}"#;
    let map = sections::parse_map(prefix.as_bytes()).unwrap();
    let one = map
        .coordinates
        .iter()
        .find(|c| c.section.as_deref() == Some("1"));
    assert_eq!(
        one.unwrap().extents,
        [extent("a.md", 2, 5)],
        "10 is not under 1"
    );
}

// grund 0.23.0 `cover --lines` records in which one declaration owns several runs: FS-e
// nested under FS-c.4 splits FS-c in two; AR-y's front matter is parted from its heading
// by a blank line; ADR-cache's front-matter fields are sections of their own.
const RUNS: &str = r#"{"path":"requirements.md","start":1,"end":19,"owners":[{"declaration":"FS-c","start":1,"end":8,"sections":[{"section":null,"start":1,"end":4},{"section":"4","start":5,"end":8}]},{"declaration":"FS-e","start":9,"end":12,"sections":[{"section":null,"start":9,"end":12}]},{"declaration":"FS-c","start":13,"end":19,"sections":[{"section":"4.1","start":13,"end":16},{"section":"5","start":17,"end":19}]}]}
{"path":"docs/architecture/y.md","start":1,"end":7,"owners":[{"declaration":"AR-y","start":1,"end":3,"sections":[{"section":null,"start":1,"end":3}]},{"declaration":"AR-y","start":5,"end":7,"sections":[{"section":null,"start":5,"end":7}]}]}
{"path":"docs/adr/cache.md","start":1,"end":12,"owners":[{"declaration":"ADR-cache","start":1,"end":4,"sections":[{"section":"front-matter","start":1,"end":1},{"section":"front-matter.status","start":2,"end":2},{"section":"front-matter.date","start":3,"end":3},{"section":"front-matter","start":4,"end":4}]},{"declaration":"ADR-cache","start":6,"end":12,"sections":[{"section":null,"start":6,"end":9},{"section":"1","start":10,"end":12}]}]}
{"path":"q.md","start":1,"end":5,"owners":[{"declaration":"FS-q","start":1,"end":5,"sections":[{"section":null,"start":1,"end":2},{"section":"3.1","start":3,"end":5}]}]}
"#;

#[test]
fn a_section_gathers_its_runs_from_every_run_of_its_declaration() {
    let map = sections::parse_map(RUNS.as_bytes()).unwrap();
    let extents = |id: &str, section: Option<&str>| {
        let found = map
            .coordinates
            .iter()
            .find(|c| c.id == id && c.section.as_deref() == section);
        found
            .unwrap_or_else(|| panic!("{id} {section:?}"))
            .extents
            .clone()
    };
    let req = "requirements.md";
    assert_eq!(
        extents("FS-c", None),
        [extent(req, 1, 8), extent(req, 13, 19)]
    );
    assert_eq!(
        extents("FS-c", Some("4")),
        [extent(req, 5, 8), extent(req, 13, 16)],
        "4.1 lies past FS-e, which keeps its own lines"
    );
    assert_eq!(extents("FS-e", None), [extent(req, 9, 12)]);
    let y = "docs/architecture/y.md";
    assert_eq!(
        extents("AR-y", None),
        [extent(y, 1, 3), extent(y, 5, 7)],
        "runs apart stay apart"
    );
    let adr = "docs/adr/cache.md";
    assert_eq!(
        extents("ADR-cache", Some("front-matter")),
        [extent(adr, 1, 4)]
    );
    assert_eq!(
        extents("ADR-cache", Some("front-matter.status")),
        [extent(adr, 2, 2)]
    );
    assert_eq!(extents("ADR-cache", Some("1")), [extent(adr, 10, 12)]);
    assert_eq!(extents("FS-q", Some("3.1")), [extent("q.md", 3, 5)]);
    let named: Vec<_> = map
        .coordinates
        .iter()
        .map(|c| {
            format!(
                "{}{}",
                c.id,
                c.section
                    .as_ref()
                    .map_or(String::new(), |s| format!(".{s}"))
            )
        })
        .collect();
    assert_eq!(
        named,
        [
            "ADR-cache",
            "ADR-cache.1",
            "ADR-cache.front-matter",
            "ADR-cache.front-matter.date",
            "ADR-cache.front-matter.status",
            "AR-y",
            "FS-c",
            "FS-c.4",
            "FS-c.4.1",
            "FS-c.5",
            "FS-e",
            "FS-q",
            "FS-q.3.1",
        ],
        "no section is made up from a path's prefix"
    );
}

#[test]
fn a_bad_record_refuses_the_whole_map() {
    let record = |path: &str, range: &str, owner: &str, run: &str| {
        format!(
            r#"{{"path":"{path}","start":{range},"owners":[{{"declaration":"FS-z","start":{owner},"sections":[{run}]}}]}}"#
        )
    };
    let good_run = r#"{"section":null,"start":2,"end":3}"#;
    for (bad, message) in [
        (
            record(
                "z.md",
                r#"1,"end":4"#,
                r#"2,"end":3"#,
                r#"{"start":2,"end":3}"#,
            ),
            "section",
        ),
        (
            record("../z.md", r#"1,"end":4"#, r#"2,"end":3"#, good_run),
            "relative",
        ),
        (
            record("/z.md", r#"1,"end":4"#, r#"2,"end":3"#, good_run),
            "relative",
        ),
        (
            record("requirements.md", r#"1,"end":4"#, r#"2,"end":3"#, good_run),
            "repeats",
        ),
        (
            record("z.md", r#"0,"end":4"#, r#"2,"end":3"#, good_run),
            "whole file",
        ),
        (
            record("z.md", r#"2,"end":4"#, r#"2,"end":3"#, good_run),
            "whole file",
        ),
        (
            record("z.md", r#"1,"end":0"#, r#"2,"end":3"#, good_run),
            "whole file",
        ),
        (
            record("z.md", r#"1,"end":2"#, r#"2,"end":3"#, good_run),
            "outside",
        ),
        (
            record(
                "z.md",
                r#"1,"end":4"#,
                r#"2,"end":3"#,
                r#"{"section":null,"start":1,"end":3}"#,
            ),
            "outside",
        ),
        ("not json".to_string(), "line 6"),
    ] {
        let error = sections::parse_map(format!("{MAP}{bad}\n").as_bytes()).unwrap_err();
        assert!(format!("{error:#}").contains(message), "{bad}: {error:#}");
    }
    let empty = sections::parse_map("\n".as_bytes()).unwrap_err();
    assert!(format!("{empty:#}").contains("no file"));
}
