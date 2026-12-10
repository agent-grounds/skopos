//! Transaction and evidence-contract regressions. §FS-ledger.1 §FS-events
mod common;

use common::*;
use skopos::{event::*, parse_events, store};
use std::io::Cursor;

#[test]
fn atomic_import_idempotency_conflicts_and_sealing() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.sqlite3");
    let first = read("run", 1, "a.rs");
    assert_eq!(
        store::import(&db, &[first.clone(), first.clone()])
            .unwrap()
            .inserted,
        1
    );
    assert_eq!(
        store::import(&db, std::slice::from_ref(&first))
            .unwrap()
            .duplicates,
        1
    );
    let second = read("run", 2, "b.rs");
    let mut conflict = first.clone();
    conflict.task_id = "changed".to_string();
    assert!(store::import(&db, &[second.clone(), conflict]).is_err());
    assert_eq!(store::load(&db).unwrap().len(), 1);
    let batch = vec![second.clone(), end(&second)];
    assert_eq!(store::import(&db, &batch).unwrap().inserted, 2);
    assert_eq!(store::import(&db, &batch).unwrap().duplicates, 2);
    assert!(store::import(&db, &[read("run", 4, "c.rs")]).is_err());
    assert_eq!(store::load(&db).unwrap().len(), 3);
}

#[test]
fn inconsistent_metadata_sequences_and_epochs_roll_back() {
    for change in 0..4 {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.sqlite3");
        let first = read("run", 1, "a.rs");
        let mut second = read("run", 2, "b.rs");
        match change {
            0 => second.sequence = 1,
            1 => second.revision = Some("different".into()),
            2 => second.epoch = 1,
            _ => second.task_id = "different".into(),
        }
        assert!(store::import(&db, &[first.clone(), second.clone()]).is_err());
        assert!(!db.exists(), "a refused first batch creates no ledger");
        store::import(&db, &[read("other", 1, "a.rs")]).unwrap();
        assert!(store::import(&db, &[first, second]).is_err());
        assert_eq!(store::load(&db).unwrap().len(), 1);
    }
}

/// A batch refused where there is no ledger creates none, nor its directory, so
/// a query still says to import first. §FS-ledger.1
#[test]
fn a_refused_first_import_creates_no_ledger() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join(".skopos").join("ledger.sqlite3");
    let mut conflict = read("run", 1, "b.rs");
    conflict.step = 7;
    for batch in [
        vec![read("run", 2, "a.rs"), read("run", 1, "b.rs")],
        vec![read("run", 1, "a.rs"), conflict],
        vec![end(&read("run", 1, "a.rs")), read("run", 3, "b.rs")],
    ] {
        assert!(store::import(&db, &batch).is_err());
        assert!(!db.parent().unwrap().exists());
        let missing = store::load(&db).unwrap_err().to_string();
        assert!(missing.contains("ledger not found"), "{missing}");
    }
}

#[test]
fn reject_unknown_fields_and_false_evidence() {
    let event = read("run", 1, "a.rs");
    for field in ["content", "raw_prompt", "unknown_future_field"] {
        let mut value = serde_json::to_value(&event).unwrap();
        value["data"][field] = serde_json::json!("must not enter ledger");
        assert!(parse_events(Cursor::new(serde_json::to_vec(&value).unwrap())).is_err());
    }
    // Every data variant refuses an extra field, a payload-free reset too. §FS-events
    for data in [
        r#"{"kind":"context_reset","prompt":"must not enter ledger"}"#,
        r#"{"kind":"run_end","outcome":"passed","notes":"x"}"#,
        r#"{"kind":"edit","path":"a.rs","diff":"x"}"#,
    ] {
        let mut value = serde_json::to_value(&event).unwrap();
        value["data"] = serde_json::from_str(data).unwrap();
        let line = serde_json::to_vec(&value).unwrap();
        assert!(parse_events(Cursor::new(line)).is_err(), "{data}");
    }
    let mut reset = serde_json::to_value(&event).unwrap();
    reset["data"] = serde_json::json!({"kind":"context_reset"});
    let parsed = parse_events(Cursor::new(serde_json::to_vec(&reset).unwrap())).unwrap();
    assert_eq!(serde_json::to_value(&parsed[0]).unwrap(), reset);
    for path in [
        "../secret",
        "/tmp/file",
        "src/../a",
        "a//b",
        "a\\b",
        "C:/x",
        "c:x",
        "https://example.invalid/x",
        "",
    ] {
        assert!(skopos::validation::event(&read("run", 1, path)).is_err());
    }
    let mut invalid = event.clone();
    let EventData::Read(ref mut data) = invalid.data else {
        unreachable!()
    };
    data.provenance.method = Method::OsTrace;
    assert!(skopos::validation::event(&invalid).is_err());
    let mut invalid = event;
    let EventData::Read(ref mut data) = invalid.data else {
        unreachable!()
    };
    data.truncated = Some(true);
    data.delivered = Some(LineRange { start: 1, end: 10 });
    assert!(skopos::validation::event(&invalid).is_err());
}

/// Only a drive or a URI scheme makes a colon foreign to a repository path. §FS-events.2
#[test]
fn a_colon_inside_a_file_name_is_a_repository_path() {
    for path in ["docs/notes:2026.md", "notes:2026.md", "ab:c", "a/C:/x"] {
        let checked = skopos::validation::event(&read("run", 1, path));
        assert!(checked.is_ok(), "{path}: {checked:?}");
    }
    let refused = skopos::validation::event(&read("run", 1, "https://example.invalid/x"));
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("drive path or URI")
    );
}

#[test]
fn queries_do_not_create_databases_and_future_schemas_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.sqlite3");
    assert!(store::load(&db).is_err());
    assert!(!db.exists());
    let connection = rusqlite::Connection::open(&db).unwrap();
    connection.pragma_update(None, "user_version", 99).unwrap();
    assert!(store::import(&db, &[read("run", 1, "a.rs")]).is_err());
    let version: u32 = connection
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 99);
}

#[test]
fn concurrent_first_imports_do_not_lose_events() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.sqlite3");
    let threads: Vec<_> = (0..4)
        .map(|i| {
            let db = db.clone();
            std::thread::spawn(move || store::import(&db, &[read(&format!("run-{i}"), 1, "a.rs")]))
        })
        .collect();
    for thread in threads {
        assert_eq!(thread.join().unwrap().unwrap().inserted, 1);
    }
    assert_eq!(store::load(&db).unwrap().len(), 4);
}
