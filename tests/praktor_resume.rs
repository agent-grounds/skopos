//! A resumed session: two praktor headers naming one session are one run. §FS-praktor.5
mod common;

use common::praktor::*;
use serde_json::{Value, json};

const SESSION: &str = "00000000-0000-4000-8000-0000000000aa";

/// A synthetic header of `SESSION` for one log, holding `calls` tool and
/// `context` context events.
fn header(site: &Site, log: &str, started: &str, calls: u64, context: u64) -> Value {
    json!({"v":1,"event":"header","harness":"claude-code","path":format!("<fixtures>/{log}"),
        "session":SESSION,"parent_session":null,"cwd":site.root,"model":"m","commit":null,
        "rhei":{"task":"plan.t.1","started":started,"checkout_root":site.root},
        "coverage":{"state":"complete","reasons":[],"open":false,"counts":{"lines":calls + context,
            "calls":calls,"context":context,"unpaired_calls":0,"unpaired_results":0,
            "unsupported":0,"unattributed":0,"unobserved":0,"unrecognized":0,"failed":0,
            "pending":0}}})
}

/// A recorded read of `file` in the site's checkout, undated when `at` is null.
fn read(site: &Site, id: &str, step: &str, at: Value, file: &str) -> Value {
    json!({"v":1,"event":"tool","id":format!("claude-code/tool/{id}"),"step":step,
        "called_at":at,"returned_at":at,"model":"m",
        "output":{"form":"text","scope":"subject","bytes":5,"sha256":null},
        "subjects":[{"path":format!("{}/{file}", site.root),"access":"read","requested":null,
            "delivered":null,"truncated":null,"source":"tool","confidence":"recorded"}]})
}

fn compaction(id: &str, at: &str) -> Value {
    json!({"v":1,"event":"context","id":format!("claude-code/context/{id}"),"at":at,
        "kind":"compaction","subjects":[]})
}

fn stream(lines: &[Value], sessions: u64) -> String {
    let end = json!({"v":1,"event":"end","exit":0,"sessions":sessions,"unreadable":0});
    let lines: Vec<_> = lines.iter().chain([&end]).map(Value::to_string).collect();
    lines.join("\n")
}

/// The first log: two reads in one praktor step, a compaction, a read.
fn first(site: &Site) -> Vec<Value> {
    vec![
        header(site, "first.log", "2026-01-01T00:00:00Z", 3, 1),
        read(site, "t1", "m1", json!(null), "a.rs"),
        read(site, "t2", "m1", json!("2026-01-01T00:00:10Z"), "b.rs"),
        compaction("c1", "2026-01-01T00:00:20Z"),
        read(site, "t3", "m2", json!("2026-01-01T00:00:30Z"), "a.rs"),
    ]
}

/// The resumed log: its own start, an undated read, then a dated one.
fn resumed(site: &Site) -> Vec<Value> {
    vec![
        header(site, "resumed.log", "2026-01-01T01:00:00Z", 2, 0),
        read(site, "t4", "m3", json!(null), "c.rs"),
        read(site, "t5", "m4", json!("2026-01-01T01:00:10Z"), "a.rs"),
    ]
}

/// What a run's events say, without the site's own paths and hashes.
fn shape(site: &Site) -> Vec<Value> {
    let fields = ["sequence", "step", "epoch", "timestamp"];
    let events = site.events(SESSION);
    let shape = events.iter().map(|e| {
        let mut row: Vec<_> = fields.iter().map(|f| e[f].clone()).collect();
        row.extend([e["data"]["kind"].clone(), e["data"]["path"].clone()]);
        json!(row)
    });
    shape.collect()
}

#[test]
fn a_resumed_session_continues_its_run_in_one_stream_and_is_sealed_once() {
    let site = Site::new();
    let both = stream(&[first(&site), resumed(&site)].concat(), 2);
    let output = site.import(&both, &["--complete"]);
    let sessions = output["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2, "each header reports itself");
    assert!(
        sessions
            .iter()
            .all(|s| s["run_id"] == SESSION && s["sealed"] == true)
    );
    assert_eq!(
        shape(&site),
        [
            json!([1, 1, 0, "2026-01-01T00:00:00Z", "read", "a.rs"]),
            json!([2, 1, 0, "2026-01-01T00:00:10Z", "read", "b.rs"]),
            json!([3, 2, 1, "2026-01-01T00:00:20Z", "context_reset", null]),
            json!([4, 3, 1, "2026-01-01T00:00:30Z", "read", "a.rs"]),
            json!([5, 4, 1, "2026-01-01T01:00:00Z", "read", "c.rs"]),
            json!([6, 5, 1, "2026-01-01T01:00:10Z", "read", "a.rs"]),
            json!([7, 6, 1, "2026-01-01T01:00:10Z", "import_summary", null]),
            json!([8, 7, 1, "2026-01-01T01:00:10Z", "run_end", null]),
        ]
    );
    let report = site.skopos(&["report", SESSION], None).out;
    let coverage = &report["import_coverage"];
    assert_eq!(coverage.as_array().unwrap().len(), 1, "one summary");
    assert_eq!(
        (
            &coverage[0]["selected_entries"],
            &coverage[0]["recognized_reads"]
        ),
        (&json!(6), &json!(5)),
        "both headers' lines and reads"
    );
    let again = site.import(&both, &["--complete"]);
    assert_eq!(
        (&again["inserted"], &again["duplicates"]),
        (&json!(0), &json!(8))
    );
}

#[test]
fn a_header_imported_later_continues_the_stored_run_as_one_stream_would() {
    let together = Site::new();
    let both = stream(&[first(&together), resumed(&together)].concat(), 2);
    together.import(&both, &["--complete"]);

    let apart = Site::new();
    let first_only = stream(&first(&apart), 1);
    assert_eq!(apart.import(&first_only, &[])["inserted"], 4);
    let resumed_only = stream(&resumed(&apart), 1);
    assert_eq!(apart.import(&resumed_only, &[])["inserted"], 2);
    assert_eq!(
        apart.import(&resumed_only, &[])["duplicates"],
        2,
        "a reimport adds nothing"
    );
    // The resumed header alone cannot seal: the stream does not hold the run.
    let alone = apart.import(&resumed_only, &["--complete"]);
    assert_eq!(
        (&alone["inserted"], &alone["sessions"][0]["sealed"]),
        (&json!(0), &json!(false))
    );
    let both = stream(&[first(&apart), resumed(&apart)].concat(), 2);
    let sealed = apart.import(&both, &["--complete"]);
    assert_eq!(
        (&sealed["inserted"], &sealed["duplicates"]),
        (&json!(2), &json!(6)),
        "the summary and the end"
    );
    assert_eq!(shape(&apart), shape(&together));
}

#[test]
fn a_header_after_a_seal_or_under_another_agent_is_refused_by_session() {
    let site = Site::new();
    site.import(&stream(&first(&site), 1), &["--complete"]);
    let before = site.events(SESSION);
    // The later header alone, or with the sealed one, as praktor reads the account again.
    let resumed_only = stream(&resumed(&site), 1);
    let both = stream(&[first(&site), resumed(&site)].concat(), 2);
    for later in [resumed_only, both] {
        let refused = site.skopos(&["import-praktor", "-", "--complete"], Some(&later));
        assert!(
            !refused.ok
                && refused.err.contains(&format!("run {SESSION} is sealed"))
                && refused.err.contains(&format!("in session {SESSION}")),
            "{}",
            refused.err
        );
    }
    let other = site.skopos(
        &["import-praktor", "-", "--agent", "review"],
        Some(&stream(&first(&site), 1)),
    );
    assert!(
        other.err.contains("conflicting event ID") && other.err.contains(SESSION),
        "{}",
        other.err
    );
    assert_eq!(site.events(SESSION), before);

    let open = Site::new();
    open.import(&stream(&first(&open), 1), &[]);
    let refused = open.skopos(
        &["import-praktor", "-", "--agent", "review"],
        Some(&stream(&resumed(&open), 1)),
    );
    assert!(
        !refused.ok && refused.err.contains(SESSION) && refused.err.contains("agent"),
        "{}",
        refused.err
    );
}
