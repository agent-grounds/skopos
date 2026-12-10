# Skopos

An experimental, local profiler of how software agents acquire project knowledge.
Skopos imports observations, preserves their provenance, and reports the files,
ranges, rereads, and associations worth investigating. It does not yet demonstrate
that any proposed memory optimization improves task outcomes. [§GRUND-skopos](docs/grund.md#grund-skopos-project-memory-needs-empirical-feedback)

## Try the prototype

Requires Rust 1.85 or newer. SQLite is bundled; no database server or API key is
needed. From a checkout:

```bash
cargo run -- import-pi examples/pi-session.jsonl \
  --repository demo --revision demo-rev --run demo --complete
cargo run -- report demo
cargo run -- related docs/spec.md --repository demo --revision demo-rev
cargo run -- corpus --repository demo --revision demo-rev
```

The synthetic example produces six reads, one identical reread candidate, one
unsupported shell result, and two context epochs. Its two samples belong to
one task: they are not two independent trials. No synthetic source text or
prompt content enters the ledger. [§FS-pi.2](requirements.md#2-tool-results) [§FS-analysis.1](requirements.md#1-per-run-reports) [§FS-analysis.2](requirements.md#2-associations)

All commands print JSON. The default database is `.skopos/ledger.sqlite3`, ignored
by Git. Use global `--db PATH` to choose another ledger. Reimporting an identical
snapshot is safe and adds no duplicate events. [§FS-ledger.1](requirements.md#1-import-and-persistence) [§FS-ledger.2](requirements.md#2-cli)

## What is implemented

- Transactional import of the closed `skopos.event.v1` JSONL contract.
- A Pi v3 transcript adapter with explicit branch selection, tool-call/result
  pairing, conservative compaction boundaries, and coverage-gap counts.
- `import-praktor`, which reads a [praktor](https://github.com/agent-grounds/praktor)
  event stream and asks git for each session's repository and revision.
- `reads`, `report` (also `files`), `compare`, and `status` commands.
- `related` and `graph` reports: support, distinct-task support, conditional
  probability, Jaccard, lift, and next-step probability. Each names one
  `--revision` or pools runs with `--any-revision`, and counts recorded reads
  unless `--evidence returned` opts into inferred tool returns and submissions,
  or `all` into every read. `--agent ID` selects roles.
  `--min-tasks` and `--min-lift` filter pairs, and `graph --communities`
  groups the kept pairs' files into communities read together. [§FS-analysis.2.2](requirements.md#22-communities)
- A `corpus` report: run reports summed per file and per agent across a
  repository's completed runs, for every agent or those `--agent` selects.
- A `preload` report: per file, the share of sessions that read it, its first
  read's step and how often that came early, and the bytes its reads returned.
  These are candidates for a shared context prefix, not savings. Its sample is
  a whole session, where `graph` separates models and epochs.
  `--set NAME=PATH` adds, for a group of files, the sessions that read at
  least one, two or more of them. [§FS-analysis.6.1](requirements.md#61-sets-of-files)
- A `sections` report: the reads whose line ranges overlap the lines each Grund
  declaration and section owns, as `grund cover FILE --lines 1-N --format json`
  prints them, `exact` only when `--revision` names the map's revision.
- Path classes: `--class PATTERN=NAME` on `graph`, `related`, `preload` and
  `sections` counts the copies of one file in many places, such as a plan file
  under each ticket's directory, as one path. A class's share says how often
  that role was read, not that one text was. [§FS-analysis.8](requirements.md#8-path-classes)
- Separate agent/session/model/epoch samples for associations, optional
  requested/delivered ranges and Grund section references, and explicit
  provenance and missing values.
- An end-of-task feedback prompt and `split-candidates` report for agent-nominated
  unused spans, kept separate from measured reads. [§FS-feedback](requirements.md#fs-feedback-agent-reported-unused-spans)

The behavior is specified in [requirements.md](requirements.md).
[§FS-events](requirements.md#fs-events-versioned-observations) [§FS-pi](requirements.md#fs-pi-import-a-frozen-pi-session-branch) [§FS-ledger](requirements.md#fs-ledger-local-transactional-import) [§FS-analysis](requirements.md#fs-analysis-descriptive-context-profiles)

## Import a real snapshot

```bash
cargo run -- import-pi /path/to/frozen-session.jsonl \
  --repository agent-grounds/example --revision COMMIT_AT_RUN_TIME \
  --run rhei-invocation-id --task rhei-task-id --complete
cargo run -- reads rhei-invocation-id
cargo run -- compare first-run second-run
```

Supply the historical revision, not today's checkout revision. `--leaf ENTRY_ID`
selects a particular branch; otherwise the last entry's ancestry is selected.
Use a new run ID for a different snapshot. Omit `--complete` when the snapshot is
partial; EOF does not establish completion. The importer never follows a parent
session path or opens source files from the current checkout. [§FS-pi.1](requirements.md#1-tree-selection) [§FS-pi.3](requirements.md#3-import-attribution)

## Import a praktor stream

```bash
praktor events --file SESSION.jsonl --json | cargo run -- import-praktor - --complete
cargo run -- import-praktor events.jsonl --moved /old/root=/new/root
```

Each session is attributed by running git in its recorded directory: the origin
remote's owner and name, the checkout's root, and the header's `commit`, else
today's `HEAD`, which the output marks `checkout`. A stream of any version but 1
is refused before the ledger is opened. Unreadable, cut, unattributed and open
sessions are reported, and only a whole one praktor does not hold open is
sealed. The headers of a resumed session are one run, whether they come in one
stream or several; import its logs together to seal it. `--agent ID` names each session's role, such as the Rhei state that
started it, and `graph`, `related`, `corpus`, `preload` and `sections` select it
with `--agent`.
Searches are counted, not stored, and harness-attached files are a separate
evidence that only `--evidence all` counts. [§FS-praktor](requirements.md#fs-praktor-import-a-praktor-event-stream) [§FS-praktor.5](requirements.md#5-resumed-sessions) [§FS-analysis.5](requirements.md#5-agent-selection)

For other runtimes, produce normalized [event JSONL](docs/events.md) and use
`skopos import FILE` or `skopos import -`. Existing Rhei IDs can be preserved for
later accounting joins. Native Rhei accounting import is planned, not implemented.
[§FS-events.1](requirements.md#1-identity-and-scope) [§FS-ledger.2](requirements.md#2-cli)

## How to interpret results

Agents can nominate up to five spans they believe they read without using.
Collect these with the [end-of-task prompt](docs/agent-feedback.md), then join
the response sidecar to recorded reads:

```bash
cargo run -- split-candidates /path/to/feedback.jsonl \
  --repository agent-grounds/example --revision COMMIT_AT_RUN_TIME
```

The report ranks exact file/range matches by distinct-task support and agent
priority. It distinguishes known delivered spans from requested or unverified
coordinates, preserves confidence and reasons, and accepts an empty response.
Use repeated nominations to investigate file or chapter splits, not to delete
content or claim savings. No agent is contacted automatically. [§FS-feedback.3](requirements.md#3-split-candidate-report)

A native transcript establishes recorded tool output. It does **not** establish
final model submission, retention after compaction, attention, necessity, or
causal use. Pi imports therefore retain requested ranges but leave exact
delivered source ranges unknown. Auto-loaded instructions, summaries, images,
and arbitrary shell/search output are outside this adapter's read coverage.
[§FS-pi.2](requirements.md#2-tool-results) [§GRUND-skopos.1](docs/grund.md#1-evidence-before-optimization)

Identical reread candidates mean repeated returned text in the same agent
context, with edits and context resets accounted for. They may be necessary.
Reported bytes and optional token estimates are not total provider usage,
billing, or proven savings. Co-reading is neither dependency nor proof that
preloading the pair helps. Minimum support defaults to two samples; inspect
distinct task support and validate on held-out tasks. [§FS-analysis](requirements.md#fs-analysis-descriptive-context-profiles)

Both widening options are opt-in and say so in their output. `--evidence
returned` counts reads inferred from shell commands, which may name a file whose
text the agent never received. `all` also adds filesystem-only reads and the
instruction files a harness attaches to nearly every context; a context that
read nothing else then becomes a sample, which can raise every lift. The
`evidence` field records the choice.
`--any-revision` serves transcripts captured without a revision, and its output
sets `revision_selection` to `mixed`: one path may name different content in
different runs. A `corpus` summary sums run reports and so compares workloads,
not tasks. A `preload` share says how widely a file was read, not that a
preloaded copy would be used or would cost less: that depends on prices, prefix
placement and churn, which a ledger does not hold. A `sections` join uses the
map's line numbers, so runs at another or an unknown revision are `approximate`. [§FS-analysis.2.1](requirements.md#21-evidence-selection) [§FS-analysis.3](requirements.md#3-revision-selection) [§FS-analysis.4](requirements.md#4-corpus-summaries) [§FS-analysis.6](requirements.md#6-preload-candidates) [§FS-analysis.7](requirements.md#7-section-joins)

Take the map at the revision the runs read, from the repository root, over
every scanned file, stubs and indexes included:

```bash
grund cover --format json | jq -r .path | while IFS= read -r f; do
  n=$(awk 'END { print NR }' "$f"); [ "$n" -gt 0 ] || continue
  grund cover "$f" --lines "1-$n" --format json || exit 1
done > map.ndjson
skopos sections --repository REPO --revision REV --map map.ndjson --map-revision REV
```

The prototype loads the ledger into memory and computes pairwise associations;
it is intended for small evaluation corpora. It has no daemon, live capture,
automatic memory edits, or context injection. Normalized records are retained
until the local database is removed; there is no automatic retention policy.
[§GRUND-skopos.2](docs/grund.md#2-a-prototype-earns-further-scope) [§FS-ledger](requirements.md#fs-ledger-local-transactional-import)

## Development

```bash
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
grund check
fissile audit
git config core.hooksPath .githooks
```

CI pins Grund 0.23.0 and Fissile 0.11.3; these published versions are the gate.
The optional pre-commit hook runs formatting, grounding, and staged file-size
checks using locally installed tools. Work in branch worktrees. [§FS-development.1](requirements.md#1-gates)

See [architecture](docs/architecture/ledger.md) ([§AR-ledger](docs/architecture/ledger.md#ar-ledger-offline-events-and-derived-reports)), the
[validation roadmap](docs/roadmap.md) ([§RM-validation](docs/roadmap.md#rm-validation-earn-the-next-prototype-stage)), and the
[research rationale](docs/research.md). MIT licensed; the crate is not published.
