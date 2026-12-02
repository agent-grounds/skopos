//! The command line: its commands, and the selections views across runs share.
//! §FS-ledger.2 §FS-analysis.2.1 §FS-analysis.3 §FS-analysis.5 §FS-analysis.8

use clap::{Args, Parser, Subcommand, ValueEnum};
use skopos::classes::{Class, Classes};
use skopos::selection::{Agents, Evidence, Revisions, Scope};
use skopos::sets::Member;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    version,
    about = "Profile observed context acquisition; experimental, offline, JSON output"
)]
pub(crate) struct Cli {
    #[arg(long, global = true, default_value = ".skopos/ledger.sqlite3")]
    pub(crate) db: PathBuf,
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Subcommand)]
pub(crate) enum Command {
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
    Graph {
        #[command(flatten)]
        selection: Selection,
        /// Group the kept pairs' files into communities (deterministic Louvain modularity).
        #[arg(long)]
        communities: bool,
    },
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
        #[command(flatten)]
        classes: ClassArgs,
        /// Put PATH, spelled as --class counts it, in the set NAME; repeatable. Reports the
        /// samples that read at least k members, for every k.
        #[arg(long = "set", value_name = "NAME=PATH", value_parser = Member::parse)]
        sets: Vec<Member>,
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
    /// Join read line ranges to the lines Grund says each declaration and section owns.
    Sections {
        #[command(flatten)]
        scope: ScopeArgs,
        /// NDJSON of `grund cover FILE --lines 1-N --format json`, one record per file
        /// (use - for stdin).
        #[arg(long)]
        map: String,
        /// The revision the map was taken at; alignment is exact only there.
        #[arg(long)]
        map_revision: String,
        /// Which reads count, as for graph.
        #[arg(long, value_enum, default_value_t = EvidenceArg::Recorded)]
        evidence: EvidenceArg,
        #[command(flatten)]
        classes: ClassArgs,
        /// Leave out coordinates fewer samples read; 0 keeps every coordinate.
        #[arg(long, default_value_t = 1)]
        min_samples: usize,
        /// Keep only the first N coordinates (default: all).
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
pub(crate) struct Selection {
    #[command(flatten)]
    pub(crate) scope: ScopeArgs,
    /// Which reads count: recorded tool returns or model submissions; `returned` adds
    /// inferred ones; `all` counts every read, harness attachments and filesystem-only
    /// access included.
    #[arg(long, value_enum, default_value_t = EvidenceArg::Recorded)]
    pub(crate) evidence: EvidenceArg,
    #[command(flatten)]
    pub(crate) classes: ClassArgs,
    #[arg(long, default_value_t = 2)]
    pub(crate) min_support: usize,
    /// Leave out pairs read together in fewer distinct tasks.
    #[arg(long, default_value_t = 1)]
    pub(crate) min_tasks: usize,
    /// Leave out pairs whose lift is lower.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    pub(crate) min_lift: f64,
}

/// Paths counted as one, such as a plan's files under each ticket's directory. §FS-analysis.8
#[derive(Args)]
pub(crate) struct ClassArgs {
    /// Count every path whose leading components match PATTERN (`*` and `?` within one
    /// component) as NAME plus the rest; repeatable, the first match wins.
    #[arg(long = "class", value_name = "PATTERN=NAME", value_parser = Class::parse)]
    classes: Vec<Class>,
}

impl ClassArgs {
    pub(crate) fn classes(&self) -> Classes {
        Classes::new(self.classes.clone())
    }
}

/// One repository, exactly one revision selection, and any agents. §FS-analysis.3 §FS-analysis.5
#[derive(Args)]
pub(crate) struct ScopeArgs {
    #[arg(long)]
    repository: String,
    #[command(flatten)]
    revisions: RevisionArgs,
    /// Count only this agent's events; repeatable (default: every agent).
    #[arg(long = "agent", value_name = "ID")]
    agents: Vec<String>,
}

impl ScopeArgs {
    pub(crate) fn scope(self) -> Scope {
        Scope::new(self.repository, self.revisions.selection())
            .with_agents(Agents::new(self.agents))
    }
}

/// Exactly one revision selection; pooling is never implicit. §FS-analysis.3
#[derive(Args)]
#[group(required = true, multiple = false)]
pub(crate) struct RevisionArgs {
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
pub(crate) enum EvidenceArg {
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
