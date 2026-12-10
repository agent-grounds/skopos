# FS-events: versioned observations

The `skopos.event.v1` JSONL contract records context acquisition without source
contents. Unknown fields and unsupported schemas are errors. [§GOAL-evidence](docs/goals.md#goal-evidence-trustworthy-context-observations)

## 1. Identity and scope

Every event carries a nonempty event ID, run ID, task ID, repository identity,
absolute worktree path, agent ID, session ID, timestamp, positive sequence, and
positive logical step. Revision and model may be unknown. Sequence increases
within each run/agent/session; a step identifies a possibly concurrent tool
batch and never decreases. Epoch is a nonnegative context-generation counter.
All events in a run agree on repository, worktree, revision, and task.

The first epoch may be nonzero. A `context_reset` strictly increases the epoch;
other events retain it. Each agent/session has an independent context. A model
change also separates analytical samples. IDs are caller supplied, permitting
joins to existing Rhei identifiers without reading Rhei's mutable state.

## 2. Reads and edits

A `read` carries a normalized repository-relative path, optional requested and
delivered line ranges (one-based, inclusive), optional Grund ID/section, optional
returned-text byte count, optional SHA-256 fingerprint, optional estimated
tokens, provenance, and a tri-state truncation flag. Unknown is never zero.
Paths must have no leading slash, backslash, empty, `.` or `..` components, and
must not open with a drive (`C:`) or a URI scheme (`scheme://`); any other colon
is part of a file name. Ranges must be ordered and nonempty. A requested range may have a null end for
an unbounded read; delivered ranges always have a known end. Hashes use 64
lowercase hexadecimal digits.
No content, prompt, raw tool arguments, or arbitrary metadata fields are stored.

Provenance separates method (`runtime`, `native_transcript`, `shell_inference`,
`os_trace`), exposure (`tool_returned`, `harness_attached`, `model_submitted`,
`filesystem_only`), and confidence (`recorded`, `inferred`). OS traces can only
assert inferred filesystem access; shell inference cannot assert model
submission or a harness attachment. A truncated or unknown-truncation read
cannot assert an exact delivered range. Filesystem events cannot assert returned
bytes, tokens, fingerprints, or delivered ranges.

`harness_attached` is text the harness records putting into the context without
a tool call, such as an instruction file it loaded. It is recorded, from a
native transcript or the runtime, and names no line range: the text may be part
of a file. Like a tool return it is not confirmed model submission. [§FS-praktor.3](requirements.md#3-observations)

An `edit` invalidates previous reread candidates for that path in the same
agent context. Optional Grund identity is supplied by capture, not resolved
against today's potentially changed checkout. Exposure is never called use.

## 3. Completion and coverage

`run_end` seals the run and carries a caller-asserted outcome: `unknown`,
`passed`, `failed`, or `cancelled`. EOF alone does not complete a run. Outcomes
are metadata, not an independently verified assessment of task correctness.
`import_summary` records selected native entries, recognized reads, unsupported
tool results, and failed tool results. Unsupported means unobserved, not unread.

# FS-ledger: local transactional import

SQLite stores normalized events and no raw transcripts. [§GOAL-evidence](docs/goals.md#goal-evidence-trustworthy-context-observations)

## 1. Import and persistence

Validate all input before committing it in one transaction. Malformed input,
conflicting event IDs, inconsistent run metadata, invalid ordering, and events
after a run is sealed reject the whole batch, which leaves the ledger as it was
and creates none where there was none. An identical event ID and record
is an idempotent duplicate. Duplicate sequences within an agent/session are
rejected. Input order supplies sequencing; output follows durable insertion
order. Importing a changed frozen native snapshot under the same run ID is
an error; use a new run ID. An otherwise identical partial snapshot may be
reimported with explicit completion.

The database schema is versioned. Unsupported versions fail without migration
or overwrite. Queries open existing databases read-only, and a missing database
is an actionable error. New databases default to `.skopos/ledger.sqlite3`.

## 2. CLI

`import FILE` accepts normalized JSONL; `import-pi FILE` and `import-praktor
FILE` accept the native formats below. `-` reads stdin. `reads RUN` emits
recorded events; `files RUN` and `report RUN` produce a run report; `compare A B` returns both
reports and descriptive differences. `status` lists stored runs and completion.
`related PATH` and `graph` emit the associations defined below, `corpus`
sums run reports across a repository's runs, `preload` reports how widely
and early sessions read each file, and `sections` joins reads to Grund
sections. All successful
commands emit one JSON object with a versioned `schema`. Errors go to stderr
with nonzero exit. No command changes agent behavior or contacts a network.
`split-candidates FILE` joins agent feedback to the ledger without changing it.
[§FS-feedback.3](requirements.md#3-split-candidate-report)

# FS-pi: import a frozen Pi session branch

Import Pi version-3 JSONL snapshots with tool-call/result pairing. [§GOAL-evidence](docs/goals.md#goal-evidence-trustworthy-context-observations)

## 1. Tree selection

Require one version-3 session header with an ID and absolute cwd. Select the
ancestry of `--leaf`, or the last tree entry by default. Reject duplicate entry
IDs, missing parents, or cycles. Never union abandoned branches. A referenced
parent session is not opened. A branch summary or compaction starts a new epoch;
this conservative boundary makes no claim that every earlier byte was evicted.
Session control entries can be ignored; they remain part of tree traversal.

## 2. Tool results

Pair successful `read` results with earlier assistant `toolCall` blocks and
their requested path/offset/limit. An offset of 0 starts at line 1, as Pi reads
it. Only one plain text result block is supported.
Hash and count the actual returned text, including any wrapper or footer. Never
read the current source file to reconstruct an old read. Preserve requested
ranges when bounded; leave delivered ranges unknown. Preserve native truncation
metadata when provided; otherwise truncation is unknown. Capture is recorded
`native_transcript` at `tool_returned` exposure, not confirmed model submission.

Successful paired `edit` and `write` results invalidate prior reads. Failed
results and unsupported tools, lexically external paths, unmatched results, nontext
reads, and reads whose offset or limit names no line range (an offset that is not a
nonnegative integer, a limit that is not a positive one) are counted as coverage
gaps and omitted from read associations; none refuses the session. In
particular arbitrary `bash` output and images are not parsed as file reads.
Path normalization is lexical; it does not resolve symlinks or verify which
physical file a custom tool opened. It first does what Pi's tools do to a path:
a leading `@` is dropped and a Unicode space reads as a space. A path Pi expands
from the home directory (`~` or `~/…`) is a coverage gap, as the session does not
record that directory. Tool calls from the same assistant message share a logical step, so their result
arrival order cannot invent a sequential relationship. Model identity comes
from that assistant message. Compaction resets pending tool calls.

## 3. Import attribution

Require `--repository`, `--run`, and `--revision`, supplied for the historical
snapshot. `--task` defaults to run ID. Use the session header's cwd and session
ID; use `pi` as the agent ID. `--complete` explicitly seals the snapshot with
unknown outcome. Header data, content, summaries, and raw arguments are discarded
after normalization. Store only the fields allowed by the event contract.

# FS-praktor: import a praktor event stream

Map the tool and context events of `praktor events`, version 1, onto
`skopos.event.v1`. praktor reads the harness and keeps no content; skopos owns
the mapping and the repository facts, as praktor's roadmap ruled (open
question 10). The stream carries no prompt, output or raw argument, so neither
does the ledger. [§GOAL-evidence](docs/goals.md#goal-evidence-trustworthy-context-observations) [§FS-ledger.1](requirements.md#1-import-and-persistence)

## 1. The stream

Read the whole stream before writing. Every nonblank line is a JSON object whose
`v` is 1; another `v`, a line that is not an object, or a field the mapping
reads that is missing or of the wrong type refuses the stream, and the ledger is
neither created nor changed. Each session opens with its `header`, its `tool`
and `context` events follow, and one `end` line closes the stream; an event
before any header, or a line after `end`, is malformed. As praktor's version 1
allows, unknown fields and event kinds, such as `usage`, are ignored, and a
context `kind` not known here is read as a context boundary. An unknown value of
a closed field the mapping reads, such as a subject's `access`, is malformed.

A stream with no `end` line, or whose `end` counts other headers than it holds,
was cut. A session is whole when it holds as many tool and context events as its
header's `calls` and `context` counts. Neither refuses the stream: the output
says it was cut, and only whole sessions can be sealed.

## 2. Attribution

praktor names no repository. skopos runs `git` in the session's directory: the
header's `cwd`, else a subagent's parent's directory in the same stream, else
the rhei header's `checkout_root`. It opens no file a call names. `--moved
FROM=TO`, repeatable, runs `git` under TO for a directory recorded under FROM,
for a checkout that has since moved; recorded paths keep their FROM form.

The worktree is the session's directory with git's prefix removed lexically, so
a symbolic link cannot move it. The repository is the last two path components
of the `origin` remote's URL; its host, user and any credential are dropped, and
`--repository` replaces it for every session. The revision is the header's
`commit`, the source's own record, when it has one. Otherwise it is the
checkout's `HEAD` when importing, which may postdate the session; with neither
it is unknown. The output names its source per session. A run keeps one
revision, so importing a stored session again after its checkout's `HEAD` moved
is a conflict, refused as a whole.

The run is the session ID. The task is `--task`, else the rhei header's
`task`, else the root session, the ID before its first `/`, so a subagent
shares its parent's task. The agent is `--agent`, else the harness: a caller
that knows the role a session played, such as the Rhei state that started it,
names it, and views across runs then select that role ([§FS-analysis.5](requirements.md#5-agent-selection)). A run keeps one
agent, as it keeps one revision: importing a stored session again under another
`--agent`, or without the one it was stored under, is a conflict, refused as a
whole. A session whose directory is unknown, outside a git worktree, or without
a repository imports nothing, and neither does one with no instant at all
([§FS-praktor.3](requirements.md#3-observations)); each is reported. A
repository's `.git` directory, anything in it, and a bare repository lie outside
every worktree, though git answers in them.

## 3. Observations

Each subject of a tool event is one observation keyed by its call's identity,
access, path and requested range:

1. **Reads** — A `tool` read is `native_transcript`/`tool_returned`/`recorded`; a
   `shell` read is `shell_inference`/`tool_returned`/`inferred`. The requested
   range and truncation are kept. A delivered range is kept only when the read
   is known untruncated ([§FS-events.2](requirements.md#2-reads-and-edits)). Bytes and fingerprint are kept only for a
   text digest whose scope is the subject, the one case in which praktor says
   it is that read's own output. `total_lines` is dropped.
2. **Changes** — An `edit`, `write` or `delete` is an `edit`.
3. **Attachments** — Each file of an `attachment` context event is a read with
   its own evidence, `native_transcript`/`harness_attached`/`recorded`, carrying
   the attached text's bytes and fingerprint, no range and unknown truncation.
4. **Boundaries** — Any other context event is a `context_reset`.
5. **Not stored** — A `search` names where it looked, not the text it returned,
   and v1 has no search observation, so it is counted. A path outside the
   worktree, or the worktree itself, is counted too.

A new praktor step, or a context event, takes the next logical step. An event's
timestamp is its `returned_at`, else `called_at` or `at`. An undated event takes
the last instant before it in its session, the rhei header's `started` counting
as the first; before any, it takes the session's first instant, which no event
added later changes. So an event keeps its instant as an unsealed session grows
([§FS-praktor.4](requirements.md#4-coverage-and-completion)). The model is the call's, else the header's.

## 4. Coverage and completion

`--complete` seals each whole session with unknown outcome after its
`import_summary`, unless praktor holds events back as `pending` or calls the
source `open`; EOF establishes nothing, and nothing is sealed without it. A
resumed session is sealed once, as one run ([§FS-praktor.5](requirements.md#5-resumed-sessions)). The
summary is written only when sealing, so an unsealed session imports again as
it grows. It counts praktor's `lines` as entries, the session's reads in the
worktree, as unsupported praktor's unpaired calls and results, unsupported
records, unattributed, unobserved and unrecognized commands plus the searches
and outside paths not stored, and praktor's `failed` as failed. Counts that sum
past 2^64 - 1 refuse the stream rather than wrap. praktor names no subject for a
command it cannot show ran, so a failed path never becomes a read, while a call
whose status is `error` keeps the subjects it touched.

A session praktor could not read, whose header carries the `unreadable` reason,
imports nothing; its path is reported. An observation whose key the ledger or
the stream already holds under another run is a copy: the first is kept and the
copy counted as repeated, as praktor's identity rule says. Boundaries,
summaries and completions belong to their run. Otherwise [§FS-ledger.1](requirements.md#1-import-and-persistence) holds:
reimporting a stream adds nothing, and a changed one under a sealed run is
rejected.

The output, `skopos.import-praktor.v1`, gives inserted, duplicate and repeated
counts; whether the stream ended, praktor's exit code and whether it was cut;
each imported session's run, task, agent, repository, worktree, revision and its source,
whether it was whole and sealed, and its observation counts; and the unreadable
and unattributed sessions with their paths and reasons.

## 5. Resumed sessions

A resumed session leaves a header for each log it wrote, all naming the one
session, so they are one run ([§FS-praktor.2](requirements.md#2-attribution)). Whether its headers arrive in one
stream or in separate imports, each later one continues the run: its events
take sequence and step numbers after those the stream already mapped or the
ledger already holds for the run, and its context goes on from the epoch the
run reached. An observation two of its headers both hold is one. A stored event
keeps its numbers, so reimporting a stream, or its headers grouped another way,
adds nothing. Instants stay each header's own ([§FS-praktor.3](requirements.md#3-observations)), and a run keeps
one agent, so a later header imported under another is refused.

The run is whole when every header naming it is whole and mapped and the stream
holds every event the ledger holds for it. Only a whole run is sealed, once,
after its last header, with one summary counting all of its headers; each header
reports the run's seal. A run sealed before a later header arrived refuses it,
as an event after a seal is refused ([§FS-ledger.1](requirements.md#1-import-and-persistence)), whether or not the stream
still holds the headers it was sealed with. A refusal names the session
and run it concerns, not only an event ID.

# FS-analysis: descriptive context profiles

Analysis generates review candidates, not causal optimization claims.
[§GOAL-evidence](docs/goals.md#goal-evidence-trustworthy-context-observations) [§GOAL-utility](docs/goals.md#goal-utility-useful-decisions-before-a-larger-service)

## 1. Per-run reports

Group files by path. Report total reads, recorded exposures, known returned
bytes, missing byte counts, reported token estimates, missing estimates,
truncated/unknown-truncation reads, and identical reread candidates. A candidate
requires recorded non-filesystem exposure, a fingerprint, and the same path,
delivered-range value, hash, exposure stage, model, agent/session,
and epoch. Edits invalidate matching paths. Unknown delivered range can match
another unknown range with identical returned bytes; this proves text equality,
not source-range equality or completeness. A repeated truncated result is still
identical returned text; its truncation flag remains visible. Store all reads
even when not eligible for analysis.

Expose per-file Grund references, requested/delivered ranges, and provenance
counts. Known-byte totals and estimated-token totals never claim full model
usage, billed cost, or avoidable cost. Import coverage is retained in reports.
Comparisons are descriptive; task difficulty and outcomes may differ.

## 2. Associations

Require an explicit repository filter, a revision selection ([§FS-analysis.3](requirements.md#3-revision-selection)),
and completed runs. The sample unit is one run/agent/session/model/epoch
containing a counted read; the evidence selection ([§FS-analysis.2.1](requirements.md#21-evidence-selection)) decides which
reads count. A file contributes once per sample, and so does a path class
([§FS-analysis.8](requirements.md#8-path-classes)). Samples sharing a task are not
independent experimental trials; report distinct task support too. No
association implies dependency or necessity.

For each ordered file pair, report sample support, source/target sample counts,
conditional probability, Jaccard, and lift. Require configurable minimum sample
support (default 2); `--min-tasks N` (default 1) and `--min-lift X` (default 0)
also leave out pairs read in fewer distinct tasks or with a lower lift.
`--min-tasks` must be positive and `--min-lift` a finite number, not negative. Lift is support * samples / (source count * target count);
it does not establish statistical significance. Next-step support counts samples
where target occurs in the immediately following counted-read step after source.
Same-step reads never have a direction. Next-step probability divides that support
by source sample count. Steps with no counted reads are outside this statistic.

`related PATH` selects edges whose source is PATH; `graph` returns all edges.
Sort by support descending, lift descending, then source/target path. Empty
selections return zero samples/edges, without inventing observations. Outcomes
are reported per run but are not used to infer causal effects.

### 2.1 Evidence selection

`--evidence recorded`, the default, counts recorded tool-returned or
model-submitted reads and excludes harness-attached, inferred and
filesystem-only ones. `--evidence all` opts into every read, whatever its
provenance: where agents read mostly through shell commands, recorded reads
alone leave most samples out. An inferred read may name a file whose text the
agent never received, filesystem-only access returns nothing to it, and a
harness attaches its instruction files to nearly every sample, whatever the
task. `--evidence returned` counts what a tool returned or the model was
submitted, recorded or inferred, and excludes harness-attached and
filesystem-only reads. It keeps the shell reads `all` adds and leaves out the
attachments, whose lift is near 1 and which turn a context that read nothing
else into a sample, and so grow the sample count every lift is multiplied by.
The `evidence`
field states what was counted; the default keeps its wording, and the others
say what they included. No choice changes run reports.

### 2.2 Communities

`graph --communities` groups the files of the kept pairs into communities of
files read together, so a caller can judge a group rather than each pair
([§FS-analysis.6.1](requirements.md#61-sets-of-files)). Each kept pair is one undirected link whose weight is its
support, the same in either direction; a file with no kept pair is in no
community. The grouping is Louvain modularity at resolution 1, made
deterministic and exact. Every file starts in a community of its own, named by
its path. Each file in turn, in path order, moves to the neighboring community
whose modularity gain is strictly highest, staying and then the community whose
name sorts first winning ties; every weight is a whole number, so gains are
compared exactly and a tie is a tie. Passes repeat until none moves, and a
community keeps the name it started with until they do. Each community is then
split into the pieces its links connect, so no group holds two files that no
chain of kept pairs inside it joins. The piece that holds the node a community
is named after keeps the name, and any other piece takes the name that sorts
first among its nodes' names; a node's name is always one of its files' paths. Each piece becomes one node
under its name, with its inner links as a link to itself, and levels repeat
until a level moves nothing.

The output's `communities` holds `files`, how many files have a kept pair;
`modularity`, the grouping's modularity with singletons included, 0 when no pair
is kept; and `groups`, each community of two or more files with its `members`
sorted by path, `links`, how many kept pairs join two members, and `support`,
their summed support. Groups sort by members, descending, then summed support,
descending, then members. The field is absent without `--communities`, and
`related` never reports it. Modularity is a heuristic: a group is a set of files
that these samples read together, not a dependency or a module, and another
order of visit could group them differently.

## 3. Revision selection

`graph`, `related`, `corpus`, `preload`, and `sections` require exactly one of
`--revision REV` and `--any-revision`; both or neither is an error. `--revision`
counts only runs recorded at that historical revision, never a run of unknown
revision. `--any-revision` pools completed runs of every revision, including
unknown ones, for corpora captured without a revision. One path may name
different content in different runs, so pooled associations and totals mix
revisions: the output then sets `revision` to null and `revision_selection` to
`mixed`, while an exact selection reports `exact`. Both list in `revisions` the
distinct revision values counted, null meaning unknown; an empty selection lists
none.

## 4. Corpus summaries

`corpus --repository REPO` with a revision selection sums the run reports of
[§FS-analysis.1](requirements.md#1-per-run-reports) over the selected completed runs and emits `skopos.corpus.v1`.
Partial runs are excluded and counted in `excluded_incomplete_runs`: a changed
snapshot is reimported under a new run ID and would otherwise count twice.
Report the run count, distinct tasks, corpus totals, and summed import coverage.

Each file reports the runs and distinct tasks that read it and its summed
totals: reads, recorded exposures, known and missing byte counts, token
estimates, truncation, and identical reread candidates. A candidate never spans
runs, so a file's totals equal the sum of its run-report totals; under an agent
selection ([§FS-analysis.5](requirements.md#5-agent-selection)), the selected agents' share of them, since a candidate never
spans agent contexts either. Each
`agent_id` reports the runs in which it recorded any event and the totals of its
reads. Like a run report, a summary counts reads of every provenance;
`recorded_exposures` separates the recorded ones.

Sort files by reads descending, known returned bytes descending, then path, and
agents by reads descending, then ID. An optional positive `--limit N` keeps the
first N files; `distinct_files` counts them before the limit. Summed totals
describe a workload, not an effect: runs differ in task, difficulty, and outcome.

## 5. Agent selection

`graph`, `related`, `corpus`, `preload`, and `sections` take `--agent ID`,
repeatable. Given, they count only the events of the agents named; without it,
every agent's. An agent here is a role, so one selection compares the samples of
one role across runs. A run's completion stays its own: a run sealed under one
agent still counts the selected agent's events in it, and a partial run of an
unselected agent is not counted as excluded. Import coverage sums the summaries
the selected agents recorded. The output's `selected_agents` lists the IDs
named, null when every agent counted. A selection that matches no event returns
zero samples or runs, without inventing observations. [§FS-events.3](requirements.md#3-completion-and-coverage)

## 6. Preload candidates

`preload --repository REPO`, with a revision selection, optional agents, an
evidence selection ([§FS-analysis.2.1](requirements.md#21-evidence-selection)) and optional path classes ([§FS-analysis.8](requirements.md#8-path-classes)), emits `skopos.preload.v1`: how widely and how
early the selected sessions read each file. These are the observations a caller
weighs before placing a file in a context prefix the samples would share; the
report claims no saving, since that depends on prices, on where the prefix
sits, on how often the file changes, and on task outcomes, none of which it
measures. [§GOAL-utility](docs/goals.md#goal-utility-useful-decisions-before-a-larger-service)

The sample unit is one run/agent/session of a completed run: a context lineage,
whose epochs keep the prefix a compaction leaves in place, and whose model
changes, which separate graph samples ([§FS-events.1](requirements.md#1-identity-and-scope)), still read the prefix
placed in it. Each selected lineage with a read, edit, context reset or import
summary is a sample, including one with no counted read of any file; a run's
seal makes none, under whatever session it was recorded. So the number of
samples does not depend on the evidence selection, while how many of them read
a file does: under a narrower selection a share is a lower bound, since a
session may have read the file through a shell command or an unsupported tool
([§FS-events.3](requirements.md#3-completion-and-coverage)).

In each sample, a file's first step is the lowest step of its counted reads.
A sample's last step is the highest step of any of its reads, counted or not,
edits or context resets: a lower bound on its length, since a step without an
observation leaves no event. A sample with none of these has no last step.
Steps are the importer's logical steps: one per selected Pi branch entry
([§FS-pi.1](requirements.md#1-tree-selection)), or one per praktor step, an issuing response or a whole turn
by praktor's step unit, and one per context event ([§FS-praktor.3](requirements.md#3-observations)). They
compare only within one adapter and step unit.

For each file whose counted reads come from at least `--min-samples` samples
(default 2), report those samples and their share of all samples, its distinct
tasks and counted reads, its first steps' minimum, median and maximum, and
`early_samples`, those whose first step is at most `--early N` (default 5),
with their share of the samples that read it. Report the counted reads' known
returned bytes summed, the largest of them, and how many had none. A returned
text may carry line numbers or a wrapper and may cover part of the file, so the
largest is neither the file's size nor a bound on it; the ledger holds no file
contents, and skopos opens none. For the report, give the samples, distinct
tasks, the last steps' minimum, median and maximum over the
`stepped_samples` that have one, and `distinct_files`, the files read before
the minimum and the limit. Sort by samples descending, median first step
ascending, then path; an optional positive `--limit N` keeps the first N.
`--early`, `--min-samples` and `--limit` must be positive.

### 6.1 Sets of files

`--set NAME=PATH`, repeatable and split at the first `=`, puts PATH in the set
NAME. A set answers what its files alone do not: how many samples read any of a
group, such as files read together ([§FS-analysis.2](requirements.md#2-associations)), and how many read two or more of
it, the samples a prefix holding the whole group would serve more than once. A
member is a literal repository-relative path, spelled by the path classes
([§FS-analysis.8](requirements.md#8-path-classes)) like a read, so a copy's path and its counted path name the same
member; one path may sit in several sets. An argument without `=`, a blank
name, a member that is not a relative path or holds `*` or `?`, and two members
of one set that count as one path are refused before the ledger is opened.

The output's `sets` lists the sets in the order their names first appear, each
with its name, its members as counted, sorted, each with the samples that read
it, and for each k from 1 to the number of members: the samples with a counted
read of at least k members, their share of all samples, their distinct tasks,
and the minimum, median and maximum of the step at which each of them first read
the k-th distinct member it read, members ordered by first step; null when none
did. An evidence selection that leaves reads out ([§FS-analysis.2.1](requirements.md#21-evidence-selection)) leaves them out
of a set too, so its counts are lower bounds as a file's are. `--min-samples` and `--limit` select files, not
sets, and `sets` is empty without `--set`.

## 7. Section joins

`sections --repository REPO --map FILE --map-revision REV`, with the scope,
evidence selection and path classes of `preload`, joins the reads of its samples to the lines
Grund says each declaration and section owns at revision REV. The map is NDJSON:
for each scanned file, the record `grund cover FILE --lines 1-N --format json`
prints, N the file's line count, with paths spelled from a configuration root at
the repository root, by grund's default `--path-base project`. A record names its
path and lines, and for each run of lines one declaration owns, the run's first
and last line and the runs within it that each section owns itself, under no
section where none does. A declaration covers all its runs, in every file, as
one with a stub does; a nested declaration's lines are its own, not its
parent's. A section covers its own runs and those of every section of its
declaration nested under it, whose path continues its own after a dot, in
whichever run of the declaration they lie, which matches Grund's section bodies
under `heading_depth = "must"`. A record that does not parse, a path that is not
repository-relative, a file that repeats, lines that do not start at line 1, a
run that is empty or lies outside its record or owner, or a map with no record
refuses the map as a whole. In a Grund workspace, `cover --lines` spells paths
from the member's root and IDs without its alias, so a map is taken one member
at a time with each record's path respelled from the repository root. [§RM-validation.2](docs/roadmap.md#2-ground-and-accounting-joins)

A read covers its delivered range when it has one, else its requested range,
whose open end runs to the end of the file, so a truncated read may count lines
it did not return; a read with neither covers the whole file and is `unranged`.
A read overlaps a coordinate when one of the coordinate's ranges in the read's
file intersects the read's. Samples are those of `preload`
([§FS-analysis.6](requirements.md#6-preload-candidates)). For each coordinate,
report its ranges, the samples with an overlapping counted read and their share
of all samples, the overlapping reads and how many of them were unranged, and
the first overlapping step's minimum, median and maximum, in the steps of
`preload`. Coordinates nest, so a section's reads are also its declaration's,
and counts do not add up across them. For the report, give the samples, the
counted reads of files the map names and of files it does not, the files and
coordinates in the map, the map revision, and `alignment`.

The map's line numbers hold for the revision it was taken at. `alignment` is
`exact` only when `--revision` names that revision and no path class
([§FS-analysis.8](requirements.md#8-path-classes)) respelled a mapped read; otherwise it is `approximate`, since a
run at another or an unknown revision, or a copy a class folded, may have read
lines the map has since moved. Skopos never resolves a coordinate against a live
checkout, and a Grund reference recorded at capture is evidence of its own, not
consulted here.

`--min-samples N` (default 1) leaves out coordinates fewer samples read; 0 lists
every coordinate the map names, read or not. Sort by samples descending, then
first range (path, then first line), ID and section; a positive `--limit N`
keeps the first N.

## 8. Path classes

`graph`, `related`, `preload` and `sections` take `--class PATTERN=NAME`,
repeatable, split at the first `=`, and count the paths the pattern matches
under NAME. One file can sit in many places: a plan's files under a directory
named after each ticket, or a repository's files under one checkout per branch.
Each copy is then a path of its own, read by a few samples, and none reaches a
threshold the role it plays would reach. [§GOAL-utility](docs/goals.md#goal-utility-useful-decisions-before-a-larger-service)

A pattern is one or more `/`-separated components matched, in order, against a
path's leading components; within a component `*` matches any run of characters
and `?` any one, and neither crosses a `/`. A path with fewer components than
the pattern does not match. A matching path is counted as NAME followed by its
components after the matched ones: `panta/github-issues-*=panta/<plan>` counts
`panta/github-issues-rhei-7-ab12/tasks/01-ticket.md` as
`panta/<plan>/tasks/01-ticket.md`, and a pattern with as many components as the
path names the whole file. A branch whose name holds a `/` is as many components
deep, so `rhei/fix/*=rhei/main` and `rhei/repro/*=rhei/main` fold those
checkouts, where `rhei/*=rhei/main` would count `rhei/fix/issue-1/src/a.rs` as
`rhei/main/issue-1/src/a.rs`. The first class given whose pattern matches wins,
its spelling is not matched again, and a path that none matches is counted as
it is, so a path already spelled as a class counts as one with the copies it
folds. A pattern and a name are repository-relative paths; a name holds no `*`
or `?`, and a pattern no `**`, `[`, `]`, `{` or `}`. Anything else, or an
argument without `=`, is refused before the ledger is opened.

Classes apply to counted reads, after the evidence selection, and only change
how a path is spelled: a sample that read two copies read the class once, at the
earlier first step, with the reads and bytes of both, and no sample is added or
removed. `related PATH` is spelled by the classes like a read, so a copy's path
and its counted path select the same edges. `sections` looks each counted path
up in the map, so a map's records are spelled as the classes count; a read a
class respelled may come from a copy whose lines differ from the map's, so it
makes the alignment `approximate` ([§FS-analysis.7](requirements.md#7-section-joins)). The output's `path_classes` lists
every class in the order given, with its pattern, its name, the distinct paths
it matched among the counted reads, and those reads; it is empty when no class
was given. A class does not make its copies one text: a plan's files differ per
ticket, so a class's share says how often its role was read, not that the same
text was.

# FS-feedback: agent-reported unused spans

Ask agents for the most significant lines they remember reading but not using
in a completed task. These are retrospective nominations for file and chapter
splits, not observed non-use or authorization to delete content. Keep subjective
feedback separate from acquisition events. [§GOAL-utility](docs/goals.md#goal-utility-useful-decisions-before-a-larger-service) [§GOAL-evidence](docs/goals.md#goal-evidence-trustworthy-context-observations)

## 1. End-of-task collection

Provide a reusable prompt requesting zero to five ranked, one-based inclusive
line spans. Each nomination identifies a recorded read event and path, confidence
(`low`, `medium`, `high`), reason (`unrelated_to_task`, `excess_detail`,
`duplicate_information`), and suggested action (`extract_file`, `extract_section`,
`narrow_read`). Rank 1 is the agent's highest-priority review candidate. Consider
implementation, reasoning, verification, and constraints, not just the final
answer. Abstain when uncertain about coordinates or usefulness; never fill a
quota, reread files solely to produce feedback, or nominate required conventions
merely because they were not mentioned in the answer. Record no source quotes.

One `skopos.feedback.v1` JSONL record identifies the feedback, completed run,
repository, historical revision, reporting agent/session, and timestamp. Its
`nominations` array may be empty: abstention is distinct from no feedback.
Unknown fields are rejected. Ranks must be contiguous from 1, with at most five
nominations and no duplicate path/range in one report. One report per
run/agent/session is allowed; identical duplicate records are ignored, while
conflicting IDs or repeated identities are errors.

## 2. Evidence validation

The run must already be sealed in the ledger. Repository, revision, and reporting
agent/session must match its recorded events. Every nominated event must be a
recorded non-filesystem read by that same agent/session/run, with the same path.
An exact delivered range must contain the nominated range; otherwise a known
requested range must not contradict it. Label range evidence `exact_delivered`,
`requested_only`, or `unverified`. Agent confidence never upgrades range evidence
or establishes non-use. Preserve source event, model, epoch, and Grund reference.

Reject a nomination if a recorded edit to that path in the same run precedes its
read: grouping by base revision cannot safely locate a post-edit range. Unknown
edits and capture gaps remain limitations; validation is not proof of historical
file identity. Never open the live file to reconstruct historical coordinates.

## 3. Split-candidate report

`split-candidates FILE --repository REPO --revision REV` reads feedback JSONL
(`-` for stdin), joins it to the existing ledger, and emits `skopos.splits.v1`.
Validate the whole input before reporting. This prototype keeps feedback in an
explicit sidecar supplied by the caller, not in SQLite; it does not reopen sealed
runs, contact agents, edit memory, or change any source file.

Group identical path/range nominations only within the requested repository and
revision. Do not silently merge overlapping or adjacent spans into a chapter.
Report distinct task and report support, best nominated rank, and each supporting
nomination's identity, reason, confidence, suggestion, and range evidence. Repeated
runs or sibling agents on one task count as one task. Default `--min-tasks` is 2;
`--limit` defaults to 10. Both must be positive. Sort by distinct tasks descending,
best rank ascending, then path/start/end. Report counts before the limit and
reporting-task/abstention coverage; missing feedback never means a span was used.

These rankings identify review candidates, not unused-line probabilities or
saved tokens. Use repeated nominations together with read profiles to choose
where to investigate a coherent file or chapter boundary. Validate a proposed
split with grounding, file-size gates, and held-out task outcomes before claiming
an improvement.

# FS-development: prototype verification

The repository should remain reproducible and grounded as the experiment evolves.
[§GOAL-evidence](docs/goals.md#goal-evidence-trustworthy-context-observations)

## 1. Gates

CI checks formatting, Clippy without warnings, all Rust test targets, Grund, and
Fissile's full-tree audit. Use the checked-in Cargo lockfile. Pin published Grund
0.23.0 and Fissile 0.11.3 for CI; newer local tools do not redefine the gate.
The optional `.githooks/pre-commit` checks formatting, grounding, and staged size
budgets. It does not install tools or modify sources.
