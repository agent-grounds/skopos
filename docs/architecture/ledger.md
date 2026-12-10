# AR-ledger: offline events and derived reports

The single Rust package keeps transport, storage, and analysis independent.
The library exposes validated events, atomic ledger ingestion, a Pi adapter,
and pure reporting functions; the CLI formats one JSON response per command.
[§FS-ledger.1](../../requirements.md#1-import-and-persistence) [§FS-ledger.2](../../requirements.md#2-cli)

## 1. Module boundaries

`event` owns the wire types, `validation` enforces their invariants, and `store`
owns SQLite transactions and schema versioning. `pi` handles native tree
selection; `pi_tools` translates supported tool results. `praktor` reads a
`praktor events` stream whole, `checkout` asks git which repository a session
ran in, `praktor_map` maps one attributed header onto its session's run, and
`praktor_import` joins them, numbers each run's new events after those the
ledger holds inside the import's transaction, and reports what was left out. `report`, `graph`, `corpus`, `preload`,
and `sections` derive separate views from the same immutable records;
`selection` holds the explicit repository, revision, agent and evidence choices
that views across runs share. `corpus` reuses the run report's reread tracking,
so its sums are the run reports' sums, or the selected agents' share of them;
`preload` and `sections` count only the reads their evidence selection admits,
so their counts are not those sums. `cli` declares the commands and their
selections, and `main` only orchestrates these components. Test native formats
using synthetic data, never real prompts or local session files. [§FS-praktor.1](../../requirements.md#1-the-stream) [§FS-praktor.2](../../requirements.md#2-attribution) [§FS-praktor.5](../../requirements.md#5-resumed-sessions) [§FS-pi.1](../../requirements.md#1-tree-selection) [§FS-pi.2](../../requirements.md#2-tool-results) [§FS-analysis.1](../../requirements.md#1-per-run-reports) [§FS-analysis.2](../../requirements.md#2-associations) [§FS-analysis.3](../../requirements.md#3-revision-selection) [§FS-analysis.4](../../requirements.md#4-corpus-summaries) [§FS-analysis.5](../../requirements.md#5-agent-selection) [§FS-analysis.6](../../requirements.md#6-preload-candidates) [§FS-analysis.7](../../requirements.md#7-section-joins)

`feedback` validates a separate agent-reported JSONL contract and its references
to recorded reads. `splits` derives review candidates without altering the event
ledger. Keeping retrospective annotations outside the acquisition event stream
preserves run sealing and distinguishes agent recollection from observation.
[§FS-feedback.2](../../requirements.md#2-evidence-validation) [§FS-feedback.3](../../requirements.md#3-split-candidate-report)
