//! JSON CLI for offline ingestion and inspection. §FS-ledger.2

mod cli;

use anyhow::{Context, Result};
use clap::Parser;
use cli::{Cli, Command, Selection};
use serde_json::{Value, json};
use skopos::sets::Sets;
use skopos::{
    checkout, corpus, feedback, graph, parse_events, pi, praktor, praktor_import, praktor_map,
    preload, report, sections, splits, store, validation,
};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, BufRead, BufReader},
    path::Path,
};

fn associations(
    events: &[skopos::event::Event],
    selection: Selection,
    communities: bool,
) -> Result<graph::Graph> {
    let options = graph::Options {
        evidence: selection.evidence.into(),
        classes: selection.classes.classes(),
        min_support: selection.min_support,
        min_tasks: selection.min_tasks,
        min_lift: selection.min_lift,
        communities,
    };
    graph::build(events, &selection.scope.scope(), &options)
}

fn input(file: &str) -> Result<Box<dyn BufRead>> {
    if file == "-" {
        Ok(Box::new(BufReader::new(io::stdin())))
    } else {
        Ok(Box::new(BufReader::new(
            File::open(file).context("opening input")?,
        )))
    }
}

/// Read and map the whole stream before the ledger is opened. §FS-praktor.1 §FS-praktor.4
fn import_praktor(
    db: &Path,
    file: &str,
    complete: bool,
    task: Option<String>,
    repository: Option<String>,
    agent: Option<String>,
    moved: &[String],
) -> Result<Value> {
    let stream = praktor::parse(input(file)?)?;
    let mut resolver = checkout::Resolver::new(moved, repository)?;
    let options = praktor_map::Options {
        task,
        agent,
        complete,
    };
    let mut mapped = praktor_import::map(&stream, &mut resolver, &options)?;
    let mut unsealed = BTreeSet::new();
    let (stored, repeated) = store::import_keeping_first(db, &mapped.events, |held, incoming| {
        praktor_import::place(held, incoming, &mut unsealed)
    })?;
    mapped.unseal(&unsealed);
    let mut output = json!({"schema":"skopos.import-praktor.v1", "inserted":stored.inserted,
        "duplicates":stored.duplicates, "repeated":repeated});
    output.as_object_mut().expect("a JSON object").extend(
        serde_json::to_value(&mapped)?
            .as_object()
            .cloned()
            .unwrap_or_default(),
    );
    Ok(output)
}

fn execute(cli: Cli) -> Result<Value> {
    match cli.command {
        Command::Import { file } => {
            let events = parse_events(input(&file)?)?;
            return Ok(serde_json::to_value(store::import(&cli.db, &events)?)?);
        }
        Command::ImportPi {
            file,
            repository,
            run,
            task,
            revision,
            leaf,
            complete,
        } => {
            let task = task.unwrap_or_else(|| run.clone());
            let options = pi::Options {
                repository,
                run,
                task,
                revision,
                leaf,
                complete,
            };
            let events = pi::parse(input(&file)?, &options)?;
            return Ok(serde_json::to_value(store::import(&cli.db, &events)?)?);
        }
        Command::ImportPraktor {
            file,
            complete,
            task,
            repository,
            moved,
            agent,
        } => return import_praktor(&cli.db, &file, complete, task, repository, agent, &moved),
        _ => {}
    }
    // A set is checked against the classes before the ledger is read. §FS-analysis.6.1
    let sets = match &cli.command {
        Command::Preload { classes, sets, .. } => Sets::new(sets.clone(), &classes.classes())?,
        _ => Sets::default(),
    };
    let events = store::load(&cli.db)?;
    Ok(match cli.command {
        Command::Reads { run } => {
            report::run(&events, &run)?;
            json!({"schema":"skopos.reads.v1", "run_id":run,
                "events":events.iter().filter(|event| event.run_id == run).collect::<Vec<_>>()})
        }
        Command::Report { run } => serde_json::to_value(report::run(&events, &run)?)?,
        Command::Compare { run_a, run_b } => {
            let before = report::run(&events, &run_a)?;
            let after = report::run(&events, &run_b)?;
            let delta = i64::try_from(
                i128::from(after.totals.known_returned_bytes)
                    - i128::from(before.totals.known_returned_bytes),
            )
            .context("byte delta exceeds the supported JSON integer range")?;
            json!({"schema":"skopos.compare.v1", "before":before, "after":after,
                "known_returned_bytes_delta":delta,
                "interpretation":"Descriptive comparison; tasks, coverage, and outcomes may differ. Not billed cost."})
        }
        Command::Status => {
            let ids: BTreeSet<_> = events.iter().map(|e| e.run_id.as_str()).collect();
            let runs: Vec<_> = ids.into_iter().map(|id| {
                let profile = report::run(&events, id)?;
                Ok(json!({"run_id":id,"repository":profile.repository,"revision":profile.revision,
                    "complete":profile.complete,"asserted_outcome":profile.asserted_outcome,
                    "reads":profile.totals.reads}))
            }).collect::<Result<_>>()?;
            json!({"schema":"skopos.status.v1","events":events.len(),"runs":runs})
        }
        Command::Related { path, selection } => {
            validation::relative_path(&path)?;
            // Either spelling of a copy selects its class. §FS-analysis.8
            let path = selection.classes.classes().counter().fold(&path);
            let mut result = associations(&events, selection, false)?;
            result.edges.retain(|edge| edge.source == path);
            serde_json::to_value(result)?
        }
        Command::Graph {
            selection,
            communities,
        } => serde_json::to_value(associations(&events, selection, communities)?)?,
        Command::Corpus { scope, limit } => {
            serde_json::to_value(corpus::summarize(&events, &scope.scope(), limit)?)?
        }
        Command::Preload {
            scope,
            evidence,
            classes,
            sets: _,
            early,
            min_samples,
            limit,
        } => {
            let options = preload::Options {
                evidence: evidence.into(),
                classes: classes.classes(),
                sets,
                early,
                min_samples,
                limit,
            };
            serde_json::to_value(preload::report(&events, &scope.scope(), &options)?)?
        }
        Command::Sections {
            scope,
            map,
            map_revision,
            evidence,
            classes,
            min_samples,
            limit,
        } => {
            let options = sections::Options {
                evidence: evidence.into(),
                classes: classes.classes(),
                map_revision,
                min_samples,
                limit,
            };
            let map = sections::parse_map(input(&map)?)?;
            serde_json::to_value(sections::join(&events, &map, &scope.scope(), &options)?)?
        }
        // §FS-feedback.3: Feedback is a sidecar, never a mutation of sealed observations.
        Command::SplitCandidates {
            file,
            repository,
            revision,
            min_tasks,
            limit,
        } => splits::report(
            &events,
            &feedback::parse(input(&file)?)?,
            &repository,
            &revision,
            min_tasks,
            limit,
        )?,
        Command::Import { .. } | Command::ImportPi { .. } | Command::ImportPraktor { .. } => {
            unreachable!()
        }
    })
}

fn main() {
    if let Err(error) = execute(Cli::parse()).and_then(|value| {
        serde_json::to_writer_pretty(io::stdout().lock(), &value)?;
        println!();
        Ok(())
    }) {
        eprintln!("skopos: {error:#}");
        std::process::exit(1);
    }
}
