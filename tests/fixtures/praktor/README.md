# praktor event streams

Copied unchanged from praktor's
`tests/fixtures/claude-code/2.1.334/*.events.jsonl` at commit
[`abaa748f10`](https://github.com/agent-grounds/praktor/commit/abaa748f105fd39dd80030875a84d813e6ba445e),
where each is the output of `praktor events --file <fixture> --json` for the
synthetic Claude Code transcript beside it. The sessions are made up; their
working directory is `/home/user/work`, which the tests replace with a git
checkout they create ([§FS-praktor.2](../../../requirements.md#2-attribution)). The header `path` keeps praktor's
`<fixtures>` placeholder.

Refresh them from a newer praktor only together with a change to the mapping
they test ([§FS-praktor](../../../requirements.md#fs-praktor-import-a-praktor-event-stream)).
