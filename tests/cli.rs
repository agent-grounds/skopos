//! End-to-end native import, persistence, inspection, and JSON errors. §FS-ledger.2 §FS-pi
mod common;

use common::*;
use serde_json::{Value, json};
use skopos::event::{Exposure, Method};
use std::{
    path::Path,
    process::{Command, Output},
};

fn invoke(db: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_skopos"))
        .arg("--db")
        .arg(db)
        .args(args)
        .output()
        .unwrap()
}

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn import_query_reimport_graph_and_compare_use_the_persistent_ledger() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.sqlite3");
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/pi-session.jsonl");
    let args = [
        "import-pi",
        fixture,
        "--repository",
        "demo",
        "--revision",
        "demo-rev",
        "--run",
        "demo",
        "--complete",
    ];
    let imported = success(invoke(&db, &args));
    assert_eq!(imported["inserted"], 9);
    let again = success(invoke(&db, &args));
    assert_eq!(again["inserted"], 0);
    assert_eq!(again["duplicates"], 9);
    let profile = success(invoke(&db, &["report", "demo"]));
    assert_eq!(profile["totals"]["reads"], 6);
    assert_eq!(profile["totals"]["identical_reread_candidates"], 1);
    assert_eq!(success(invoke(&db, &["files", "demo"])), profile);
    let graph = success(invoke(
        &db,
        &[
            "related",
            "docs/spec.md",
            "--repository",
            "demo",
            "--revision",
            "demo-rev",
        ],
    ));
    assert_eq!(graph["samples"], 2);
    assert_eq!(graph["distinct_tasks"], 1);
    assert_eq!(graph["edges"].as_array().unwrap().len(), 1);
    assert_eq!(graph["edges"][0]["target"], "src/lib.rs");
    let map = dir.path().join("map.ndjson");
    let record = r#"{"path":"docs/spec.md","start":1,"end":3,"owners":[{"declaration":"FS-a","start":1,"end":3,"sections":[{"section":null,"start":1,"end":3}]}]}"#;
    std::fs::write(&map, record).unwrap();
    let sections = [
        "sections",
        "--repository",
        "demo",
        "--revision",
        "demo-rev",
        "--map",
        map.to_str().unwrap(),
    ];
    let joined = success(invoke(
        &db,
        &[&sections[..], &["--map-revision", "demo-rev"]].concat(),
    ));
    assert_eq!(joined["schema"], "skopos.sections.v1");
    assert_eq!(joined["alignment"], "exact");
    // One lineage, whose two epochs graph counts apart.
    assert_eq!(joined["samples"], 1);
    assert_eq!(joined["coordinates"][0]["reads"], 3, "{joined}");
    assert!(
        !invoke(&db, &sections).status.success(),
        "the map revision is required"
    );
    let comparison = success(invoke(&db, &["compare", "demo", "demo"]));
    assert_eq!(comparison["known_returned_bytes_delta"], 0);
    assert_eq!(
        success(invoke(&db, &["status"]))["runs"][0]["complete"],
        true
    );
    let stored = std::fs::read(&db).unwrap();
    assert!(
        !stored
            .windows(b"SYNTHETIC_".len())
            .any(|w| w == b"SYNTHETIC_")
    );
}

#[test]
fn bad_input_fails_without_stdout_or_partial_records() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.sqlite3");
    let missing = invoke(&db, &["status"]);
    assert!(!missing.status.success());
    assert!(missing.stdout.is_empty());
    assert!(!db.exists());
    let file = dir.path().join("invalid.jsonl");
    std::fs::write(&file, "{\"content\":\"do not store me\"}\n").unwrap();
    let invalid = invoke(&db, &["import", file.to_str().unwrap()]);
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
    assert!(!db.exists());
}

#[test]
fn revision_and_evidence_selections_are_explicit_on_the_cli() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.sqlite3");
    let file = dir.path().join("events.jsonl");
    let mut events = Vec::new();
    for run in ["one", "two"] {
        let shell = inferred(
            read(run, 2, "b"),
            Method::ShellInference,
            Exposure::ToolReturned,
        );
        events.extend(complete(vec![read(run, 1, "a"), shell]));
    }
    events.iter_mut().for_each(|event| event.revision = None);
    let lines: Vec<_> = events
        .iter()
        .map(|event| serde_json::to_string(event).unwrap())
        .collect();
    std::fs::write(&file, lines.join("\n")).unwrap();
    success(invoke(&db, &["import", file.to_str().unwrap()]));
    let graph = ["graph", "--repository", "demo"];
    for args in [
        &graph[..],
        &[&graph[..], &["--revision", "r", "--any-revision"]].concat(),
    ] {
        let refused = invoke(&db, args);
        assert!(!refused.status.success());
        assert!(refused.stdout.is_empty());
    }
    let recorded = success(invoke(&db, &[&graph[..], &["--any-revision"]].concat()));
    assert_eq!(recorded["samples"], 2);
    assert_eq!(recorded["revision"], Value::Null);
    assert_eq!(recorded["revision_selection"], "mixed");
    assert_eq!(recorded["revisions"], json!([null]));
    assert!(recorded["edges"].as_array().unwrap().is_empty());
    let related = [
        "related",
        "a",
        "--repository",
        "demo",
        "--any-revision",
        "--evidence",
        "all",
    ];
    let all = success(invoke(&db, &related));
    assert!(all.get("communities").is_none());
    let grouped = [
        &graph[..],
        &["--any-revision", "--evidence", "all", "--communities"],
    ]
    .concat();
    let grouped = success(invoke(&db, &grouped));
    assert_eq!(
        grouped["communities"]["groups"][0]["members"],
        json!(["a", "b"])
    );
    let filtered = [
        &graph[..],
        &["--any-revision", "--evidence", "all", "--min-tasks", "3"],
    ]
    .concat();
    assert!(
        success(invoke(&db, &filtered))["edges"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // A negative lift reaches skopos's own refusal, and -0 is reported as 0.
    let lift = |value: &str| {
        invoke(
            &db,
            &[&graph[..], &["--any-revision", "--min-lift", value]].concat(),
        )
    };
    let negative = lift("-1");
    assert!(!negative.status.success());
    assert!(String::from_utf8_lossy(&negative.stderr).contains("minimum lift"));
    assert_eq!(success(lift("-0"))["min_lift"].to_string(), "0.0");
    let related_filtered = [&related[..], &["--min-tasks", "3"]].concat();
    assert!(
        success(invoke(&db, &related_filtered))["edges"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(all["evidence"].as_str().unwrap().contains("inferred"));
    assert_eq!(all["edges"][0]["target"], "b");
    assert_eq!(all["edges"][0]["support"], 2);
    let exact = success(invoke(&db, &[&graph[..], &["--revision", "r"]].concat()));
    assert_eq!(
        (exact["samples"].clone(), exact["revision"].clone()),
        (json!(0), json!("r"))
    );
    let corpus = [
        "corpus",
        "--repository",
        "demo",
        "--any-revision",
        "--limit",
        "1",
    ];
    let corpus = success(invoke(&db, &corpus));
    assert_eq!(corpus["schema"], "skopos.corpus.v1");
    assert_eq!(
        (corpus["runs"].clone(), corpus["distinct_files"].clone()),
        (json!(2), json!(2))
    );
    assert_eq!(corpus["files"][0]["totals"]["reads"], 2);
    assert_eq!(corpus["agents"][0]["totals"]["recorded_exposures"], 2);
    let preload_args = [
        "preload",
        "--repository",
        "demo",
        "--any-revision",
        "--evidence",
        "returned",
    ];
    let preload = success(invoke(&db, &preload_args));
    assert_eq!(preload["schema"], "skopos.preload.v1");
    assert_eq!(
        (
            preload["samples"].clone(),
            preload["files"][1]["path"].clone()
        ),
        (json!(2), json!("b"))
    );
    assert!(
        !invoke(&db, &["preload", "--repository", "demo"])
            .status
            .success()
    );
    let classed = success(invoke(
        &db,
        &[&preload_args[..], &["--class", "b=a"]].concat(),
    ));
    assert_eq!(classed["path_classes"][0]["name"], "a");
    assert_eq!(classed["distinct_files"], 1, "b is counted as a");
    let set = success(invoke(
        &db,
        &[&preload_args[..], &["--set", "s=a", "--set", "s=b"]].concat(),
    ));
    assert_eq!(set["sets"][0]["members"][1]["path"], "b");
    assert_eq!(set["sets"][0]["read"][1]["samples"], 2);
    let absent = dir.path().join("absent.sqlite3");
    for bad in [&["--set", "s"][..], &["--set", "s=a", "--set", "s=a"]] {
        let refused = invoke(&absent, &[&preload_args[..], bad].concat());
        let stderr = String::from_utf8_lossy(&refused.stderr);
        assert!(!refused.status.success() && refused.stdout.is_empty());
        assert!(
            stderr.contains("set") && !stderr.contains("ledger"),
            "{stderr}"
        );
    }
    let refused = invoke(&db, &[&preload_args[..], &["--class", "b/**=a"]].concat());
    assert!(!refused.status.success() && refused.stdout.is_empty());
    let absent = dir.path().join("absent.sqlite3");
    let early = invoke(
        &absent,
        &[&preload_args[..], &["--class", "b/**=a"]].concat(),
    );
    assert!(
        String::from_utf8_lossy(&early.stderr).contains("**"),
        "refused before the ledger"
    );
    let every = [
        "--repository",
        "demo",
        "--any-revision",
        "--evidence",
        "all",
    ];
    let class = ["--class", "a=x"];
    let classed = success(invoke(&db, &[&["graph"][..], &every, &class].concat()));
    assert_eq!(classed["path_classes"][0]["reads"], 2);
    assert_eq!(classed["edges"][0]["source"], "b");
    assert_eq!(classed["edges"][0]["target"], "x");
    for spelling in ["a", "x"] {
        let related = success(invoke(
            &db,
            &[&["related", spelling][..], &every, &class].concat(),
        ));
        assert_eq!(
            related["edges"][0]["source"], "x",
            "{spelling} selects the class"
        );
    }
}
