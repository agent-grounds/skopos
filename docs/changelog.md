# Changelog

## Unreleased

- `import-praktor` refuses a stream whose coverage counts sum past 2^64 - 1
  before anything is written. Summing them panicked in a debug build and
  wrapped in a release build, which stored a wrong `import_summary`.
- `import-praktor` refuses a later header of a sealed run as an event after
  its end, also when the stream still holds the headers the run was sealed
  with, as it does when praktor reads the account again. That refusal said
  `conflicting event ID`, as if a log had changed under the run.
- `import-praktor` reports a session run in a repository's `.git` directory,
  or in a bare repository, as `not_a_checkout`. Git answers there, so such a
  session was attributed to a worktree that was the `.git` directory itself,
  and files such as `config` were recorded as repository files.
- A refused `import`, `import-pi` or `import-praktor` creates no ledger where
  there was none. The schema was written before the batch was judged, so a
  first import refused for its ordering or a conflicting event ID left an
  empty ledger behind, and a query then reported no events instead of saying
  to import first.
- `import-praktor` takes the headers of a resumed session, which name one
  session, as one run, in one stream or across imports: a later header's events
  are numbered after those the run already holds, its context continues the
  run's epoch, and the run is sealed once, after its last header, with one
  summary counting all of them, and only when the stream holds all of it. A
  resumed session no longer refuses the whole stream, and a refusal names the
  session and run along with the event ID.
- `import` refuses an unknown field in a `context_reset`, as it does in every
  other event; it was dropped silently.
- `import-praktor` dates a session's undated first events by rhei's start
  before the session's first instant, so an unsealed session whose first event
  is undated imports again as it grows instead of conflicting with itself.
- `import-pi` reads a path as Pi's tools resolve it: a leading `@` is dropped
  and a Unicode space reads as a space, so `@src/a.rs` is `src/a.rs`. A path
  Pi expands from the home directory (`~/…`) is a coverage gap rather than a
  repository file named `~`.
- A colon inside a file name, as in `docs/notes:2026.md`, is part of a
  repository path: `import` accepts it, and `import-pi` and `import-praktor`
  record the read instead of counting it as a gap or outside the worktree.
  Only a path that opens with a drive (`C:`) or a URI scheme (`scheme://`) is
  still refused.
- `import-pi` reads an offset of 0 from line 1, as Pi does, and counts a read
  whose offset or limit names no line range as a coverage gap instead of
  refusing the session.
- `graph` and `related` take `--min-tasks N` and `--min-lift X`, which leave
  out pairs read in fewer distinct tasks or with a lower lift. `graph
  --communities` groups the kept pairs' files by deterministic Louvain
  modularity, with gains compared exactly and every group split into the
  pieces its kept pairs connect, and reports each group of two or more files
  with how many kept pairs join its members and their summed support, and the
  grouping's modularity.
- `preload` takes `--set NAME=PATH`, repeatable, and reports in `sets`, for
  each set and each k from 1 to its size, the samples that read at least k of
  its members, their share and distinct tasks, and the step at which each
  reached its k-th member, and each member's own samples. Members are spelled
  by `--class` like reads, and a bad set is refused before the ledger is read.
- `graph`, `related`, `preload` and `sections` take `--class PATTERN=NAME`,
  repeatable: a path whose leading components match PATTERN (`*` and `?`
  within one component) is counted as NAME followed by the rest, so the copies
  of a plan file under each ticket's directory, or of a file under each branch
  checkout, count as one path. The first match wins, classes apply to counted
  reads only, and `path_classes` reports what each class matched. `related
  PATH` folds PATH like a read, and a mapped read a class respelled makes a
  `sections` join `approximate`.
- New `sections` command (`skopos.sections.v1`): joins read line ranges to the
  lines each Grund declaration and section owns at `--map-revision`, from the
  NDJSON of `grund cover FILE --lines 1-N --format json` per scanned file. Per
  coordinate, the samples and reads whose delivered or requested range
  overlaps it, unranged reads counted as the whole file. `alignment` is
  `exact` only when `--revision` names the map's revision.
- New `preload` command (`skopos.preload.v1`): for each file, the samples that
  read it and their share of every selected session, the first read's step
  (minimum, median, maximum), how many first reads came by `--early N`, and the
  bytes its counted reads returned. It takes the scope of `corpus` and the
  evidence of `graph`; every session is a sample, including one that read
  nothing, so the evidence selection changes a file's share but not the number
  of samples. Steps compare only within one importer.
- `graph` and `related` take `--evidence returned`: every tool return or model
  submission, recorded or inferred, without the harness-attached and
  filesystem-only reads `all` adds. An attachment sits in nearly every
  context, so under `all` a context that read nothing else becomes a sample,
  which can inflate every lift.
- `import-praktor` takes `--agent ID`, which names every session's agent in
  place of the harness, such as the Rhei state that started it. `graph`,
  `related` and `corpus` take `--agent ID`, repeatable, to count only those
  agents' events, and report the choice in `selected_agents`, null for every
  agent.
- New `import-praktor FILE` (`-` for stdin, `skopos.import-praktor.v1`) imports
  a `praktor events` v1 stream: reads, edits and context boundaries, with
  repository, worktree and revision derived by running git in each session's
  directory (`--moved FROM=TO` for a checkout that has moved). Another `v`
  refuses the whole stream before anything is written; unreadable, cut, open
  and unattributed sessions are reported, and a copied call is kept once.
- A new read exposure, `harness_attached`, for a file the harness put into
  context without a tool call. `graph` and `related` leave it out of recorded
  evidence and count it under `--evidence all`; run reports and `corpus` count
  every read, as before, with its provenance.
- `graph` and `related` take `--evidence recorded|all`. The default is
  unchanged; `all` also counts inferred and filesystem-only reads, and the
  `evidence` field says which evidence was counted.
- `graph` and `related` take `--any-revision` as the explicit alternative to
  `--revision`, and exactly one is required. Pooled output has a null
  `revision`, `revision_selection: "mixed"`, and lists the `revisions` counted;
  every graph now reports `revision_selection` and `revisions`.
- New `corpus` command (`skopos.corpus.v1`): run reports summed per file and per
  `agent_id` across a repository's completed runs, with the same revision
  selection and an optional `--limit` on files.

- The CI gates moved to grund 0.23.0 and fissile 0.11.3.
- `clean.sh` at the repository root gives back the disk a checkout's builds
  took: it runs `cargo clean`, then removes every directory holding a valid
  `CACHEDIR.TAG`, such as a plan's scratch build under `panta/`. It is the clean
  verb `ephor clean` runs at the root of a branch checkout no live run holds.
- End-of-task agent feedback prompt and read-only `split-candidates` report for
  ranked unused-span nominations, distinct-task support, and range evidence.
- Initial offline prototype: normalized and Pi session import, transactional
  ledger, provenance-aware reports, and revision-scoped file associations.
