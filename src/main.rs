//! JSON CLI for offline ingestion and inspection. §FS-ledger.2

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::{Value, json};
use skopos::selection::{Agents, Evidence, Revisions, Scope};
use skopos::{
    checkout, corpus, feedback, graph, parse_events, pi, praktor, praktor_import, praktor_map,
    preload, report, splits, store, validation,
};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(
    version,
    about = "Profile observed context acquisition; experimental, offline, JSON output"
)]
struct Cli {
    #[arg(long, global = true, default_value = ".skopos/ledger.sqlite3")]
    db: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Atomically import normalized skopos.event.v1 JSONL (use - for stdin).
    Import { file: String },
    /// Import one branch of a frozen Pi v3 session (recorded tool returns only).
    ImportPi {
        file: String,
        #[arg(long)]
        repository: String,
        #[arg(long)]
        run: String,
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        leaf: Option<String>,
        #[arg(long)]
        complete: bool,
    },
    /// Import a `praktor events` v1 stream (use - for stdin); git attributes each session.
    ImportPraktor {
        file: String,
        /// Seal each whole session that praktor does not hold open.
        #[arg(long)]
        complete: bool,
        /// Task ID for every session (default: rhei's task, else the root session).
        #[arg(long)]
        task: Option<String>,
        /// Repository for every session (default: the origin remote's owner/name).
        #[arg(long)]
        repository: Option<String>,
        /// A checkout recorded under FROM now lives under TO; repeatable.
        #[arg(long, value_name = "FROM=TO")]
        moved: Vec<String>,
        /// Agent ID for every session, such as the role it played (default: the harness).
        #[arg(long)]
        agent: Option<String>,
    },
    /// Inspect recorded events and context boundaries for a run.
    Reads { run: String },
    /// Summarize files, provenance, and identical returned-text candidates.
    #[command(visible_alias = "files")]
    Report { run: String },
    /// Compare observed profiles; does not establish an optimization effect.
    Compare { run_a: String, run_b: String },
    /// List stored runs and completion states.
    Status,
    /// Show directional associations from one repository-relative path.
    Related {
        path: String,
        #[command(flatten)]
        selection: Selection,
    },
    /// Show associations for one historical revision, or pooled across revisions.
    Graph(Selection),
    /// Sum run reports per file and per agent across a repository's completed runs.
    Corpus {
        #[command(flatten)]
        scope: ScopeArgs,
        /// Keep only the first N files (default: all).
        #[arg(long)]
        limit: Option<usize>,
    },
    /// How widely and early sessions read each file: shared-prefix candidates, not savings.
    Preload {
        #[command(flatten)]
        scope: ScopeArgs,
        /// Which reads count, as for graph.
        #[arg(long, value_enum, default_value_t = EvidenceArg::Recorded)]
        evidence: EvidenceArg,
        /// A first read at or before this logical step is early.
        #[arg(long, default_value_t = 5)]
        early: u64,
        /// Leave out files fewer samples read.
        #[arg(long, default_value_t = 2)]
        min_samples: usize,
        /// Keep only the first N files (default: all).
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Join agent-reported unused spans to reads; output file/chapter split review candidates.
    SplitCandidates {
        file: String,
        #[arg(long)]
        repository: String,
        #[arg(long)]
        revision: String,
        #[arg(long, default_value_t = 2)]
        min_tasks: usize,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
}

#[derive(Args)]
struct Selection {
    #[command(flatten)]
    scope: ScopeArgs,
    /// Which reads count: recorded tool returns or model submissions; `returned` adds
    /// inferred ones; `all` counts every read, harness attachments and filesystem-only
    /// access included.
    #[arg(long, value_enum, default_value_t = EvidenceArg::Recorded)]
    evidence: EvidenceArg,
    #[arg(long, default_value_t = 2)]
    min_support: usize,
}

/// One repository, exactly one revision selection, and any agents. §FS-analysis.3 §FS-analysis.5
#[derive(Args)]
struct ScopeArgs {
    #[arg(long)]
    repository: String,
    #[command(flatten)]
    revisions: RevisionArgs,
    /// Count only this agent's events; repeatable (default: every agent).
    #[arg(long = "agent", value_name = "ID")]
    agents: Vec<String>,
}

impl ScopeArgs {
    fn scope(self) -> Scope {
        Scope::new(self.repository, self.revisions.selection())
            .with_agents(Agents::new(self.agents))
    }
}

/// Exactly one revision selection; pooling is never implicit. §FS-analysis.3
#[derive(Args)]
#[group(required = true, multiple = false)]
struct RevisionArgs {
    /// Count only runs recorded at this historical revision.
    #[arg(long)]
    revision: Option<String>,
    /// Pool runs of every revision, including unknown ones; results then mix revisions.
    #[arg(long)]
    any_revision: bool,
}

impl RevisionArgs {
    fn selection(self) -> Revisions {
        self.revision.map_or(Revisions::Any, Revisions::Exact)
    }
}

/// Recorded evidence stays the default. §FS-analysis.2.1
#[derive(Clone, Copy, ValueEnum)]
enum EvidenceArg {
    Recorded,
    Returned,
    All,
}

impl From<EvidenceArg> for Evidence {
    fn from(arg: EvidenceArg) -> Self {
        match arg {
            EvidenceArg::Recorded => Evidence::Recorded,
            EvidenceArg::Returned => Evidence::Returned,
            EvidenceArg::All => Evidence::All,
        }
    }
}

fn associations(events: &[skopos::event::Event], selection: Selection) -> Result<graph::Graph> {
    graph::build(
        events,
        &selection.scope.scope(),
        selection.evidence.into(),
        selection.min_support,
    )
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
    let mapped = praktor_import::map(&stream, &mut resolver, &options)?;
    let (stored, repeated) = store::import_keeping_first(db, &mapped.events)?;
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
            let mut result = associations(&events, selection)?;
            result.edges.retain(|edge| edge.source == path);
            serde_json::to_value(result)?
        }
        Command::Graph(selection) => serde_json::to_value(associations(&events, selection)?)?,
        Command::Corpus { scope, limit } => {
            serde_json::to_value(corpus::summarize(&events, &scope.scope(), limit)?)?
        }
        Command::Preload {
            scope,
            evidence,
            early,
            min_samples,
            limit,
        } => {
            let options = preload::Options {
                evidence: evidence.into(),
                early,
                min_samples,
                limit,
            };
            serde_json::to_value(preload::report(&events, &scope.scope(), &options)?)?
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
