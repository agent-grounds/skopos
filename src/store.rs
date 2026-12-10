//! Atomic, idempotent, versioned local storage. §FS-ledger.1

use crate::{event::Event, validation};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path, time::Duration};

const VERSION: u32 = 1;

#[derive(Debug, Serialize)]
pub struct ImportResult {
    pub schema: &'static str,
    pub inserted: usize,
    pub duplicates: usize,
}

fn schema(connection: &Connection, create: bool) -> Result<()> {
    if create {
        connection.execute_batch("BEGIN IMMEDIATE;")?;
    }
    let version: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version == 0 && create {
        let tables: u64 = connection.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
            [],
            |row| row.get(0),
        )?;
        ensure!(tables == 0, "refusing an unversioned nonempty database");
        connection.execute_batch(
            "CREATE TABLE events (
               ordinal INTEGER PRIMARY KEY,
               event_id TEXT NOT NULL UNIQUE,
               run_id TEXT NOT NULL,
               agent_id TEXT NOT NULL,
               session_id TEXT NOT NULL,
               sequence INTEGER NOT NULL,
               record TEXT NOT NULL,
               UNIQUE(run_id, agent_id, session_id, sequence)
             );
             PRAGMA user_version=1;",
        )?;
    } else {
        ensure!(
            version == VERSION,
            "unsupported database schema version {version}"
        );
    }
    if create {
        connection.execute_batch("COMMIT;")?;
    }
    Ok(())
}

fn records(connection: &Connection) -> Result<Vec<Event>> {
    let mut statement = connection.prepare("SELECT record FROM events ORDER BY ordinal")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    rows.map(|row| {
        let row = row?;
        serde_json::from_str(&row).context("invalid stored event")
    })
    .collect()
}

pub fn import(path: &Path, incoming: &[Event]) -> Result<ImportResult> {
    ingest(path, incoming, false, |_, incoming| Ok(incoming.to_vec())).map(|(result, _)| result)
}

/// Like `import`, but `place` first numbers the incoming events against those
/// stored, in the same transaction (§FS-praktor.5), and an event whose ID another
/// run already holds is a copy: the first is kept and the copy counted, as
/// praktor's identities ask. Where no ledger is yet, `place` also numbers them
/// against none first, so a refused batch creates none. §FS-praktor.4 §FS-ledger.1
pub fn import_keeping_first(
    path: &Path,
    incoming: &[Event],
    place: impl FnMut(&[Event], &[Event]) -> Result<Vec<Event>>,
) -> Result<(ImportResult, usize)> {
    ingest(path, incoming, true, place)
}

/// What a batch adds to `stored`, once the history they make together is valid:
/// the new events, and the identical duplicates and the copies left out. §FS-ledger.1
struct Merged {
    added: Vec<Event>,
    duplicates: usize,
    repeated: usize,
}

fn merge(mut all: Vec<Event>, incoming: Vec<Event>, keep_first: bool) -> Result<Merged> {
    let mut known: BTreeMap<String, Event> = all
        .iter()
        .map(|event| (event.event_id.clone(), event.clone()))
        .collect();
    let mut merged = Merged {
        added: Vec::new(),
        duplicates: 0,
        repeated: 0,
    };
    for event in incoming {
        if let Some(previous) = known.get(&event.event_id) {
            if keep_first && previous.run_id != event.run_id {
                merged.repeated += 1;
                continue;
            }
            ensure!(
                previous == &event,
                "conflicting event ID {}",
                validation::origin(&event)
            );
            merged.duplicates += 1;
        } else {
            known.insert(event.event_id.clone(), event.clone());
            all.push(event.clone());
            merged.added.push(event);
        }
    }
    validation::history(&all)?;
    Ok(merged)
}

fn ingest(
    path: &Path,
    incoming: &[Event],
    keep_first: bool,
    mut place: impl FnMut(&[Event], &[Event]) -> Result<Vec<Event>>,
) -> Result<(ImportResult, usize)> {
    for event in incoming {
        validation::event(event)?;
    }
    // A batch refused where no ledger is yet leaves none behind. §FS-ledger.1
    if !path.exists() {
        merge(Vec::new(), place(&[], incoming)?, keep_first)?;
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).context("creating ledger directory")?;
    }
    let mut connection = Connection::open(path).context("opening ledger")?;
    connection.busy_timeout(Duration::from_secs(5))?;
    schema(&connection, true)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let stored = records(&tx)?;
    let incoming = place(&stored, incoming)?;
    let merged = merge(stored, incoming, keep_first)?;
    for event in &merged.added {
        tx.execute(
            "INSERT INTO events(event_id,run_id,agent_id,session_id,sequence,record)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                event.event_id,
                event.run_id,
                event.agent_id,
                event.session_id,
                event.sequence,
                serde_json::to_string(event)?
            ],
        )?;
    }
    tx.commit()?;
    let result = ImportResult {
        schema: "skopos.import.v1",
        inserted: merged.added.len(),
        duplicates: merged.duplicates,
    };
    Ok((result, merged.repeated))
}

pub fn load(path: &Path) -> Result<Vec<Event>> {
    ensure!(
        path.is_file(),
        "ledger not found at {}; run skopos import first",
        path.display()
    );
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .context("opening ledger read-only")?;
    schema(&connection, false)?;
    records(&connection)
}
