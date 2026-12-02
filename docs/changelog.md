# Changelog

## Unreleased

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
