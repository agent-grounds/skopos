//! A section map as grund 0.23.0 prints it, shared by the map and join tests. §FS-analysis.7

use skopos::sections::Extent;

pub const SPEC: &str = "requirements.md";

// `grund cover FILE --lines 1-N --format json` (grund 0.23.0) over a project whose
// requirements.md has a title line, blank lines, a lead, sections 1, 1.1 and 2, and a
// heading-only FS-b at line 21; src/lib.rs holds AR-x in a doc comment at lines 3-6,
// docs/architecture/x.md a stub of it, and the kind's index owns no lines of its own.
pub const MAP: &str = r#"{"path":"requirements.md","start":1,"end":21,"owners":[{"declaration":"FS-a","start":3,"end":20,"sections":[{"section":null,"start":3,"end":8},{"section":"1","start":9,"end":12},{"section":"1.1","start":13,"end":16},{"section":"2","start":17,"end":20}]},{"declaration":"FS-b","start":21,"end":21,"sections":[{"section":null,"start":21,"end":21}]}]}
{"path":"src/lib.rs","start":1,"end":7,"owners":[{"declaration":"AR-x","start":3,"end":6,"sections":[{"section":null,"start":3,"end":6}]}]}

{"path":"docs/architecture/x.md","start":1,"end":1,"owners":[{"declaration":"AR-x","start":1,"end":1,"sections":[{"section":null,"start":1,"end":1}]}]}
{"path":"docs/architecture/README.md","start":1,"end":3,"owners":[]}
"#;

pub fn extent(path: &str, start: u64, end: u64) -> Extent {
    Extent {
        path: path.into(),
        start,
        end,
    }
}
