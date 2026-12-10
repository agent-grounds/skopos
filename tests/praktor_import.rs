//! praktor's v1 stream: the version gate, and what each event becomes. §FS-praktor.1 §FS-praktor.3
mod common;

use common::praktor::*;
use serde_json::{Value, json};

const READ: &str = "tool-read.jsonl.events.jsonl";
const READ_SESSION: &str = "00000000-0000-4000-8000-00000000a001";

fn session(output: &Value) -> &Value {
    assert_eq!(output["sessions"].as_array().unwrap().len(), 1, "{output}");
    &output["sessions"][0]
}

#[test]
fn refuses_another_version_before_writing_anything() {
    let site = Site::new();
    let stream = site.stream(READ);
    // The header passes; a later line of version 2 refuses the whole stream.
    let second = stream
        .lines()
        .nth(1)
        .unwrap()
        .replacen("\"v\":1", "\"v\":2", 1);
    let mixed = stream.replacen(stream.lines().nth(1).unwrap(), &second, 1);
    let refused = site.skopos(&["import-praktor", "-"], Some(&mixed));
    assert!(!refused.ok);
    assert!(
        refused.err.contains("unsupported praktor event version 2"),
        "{}",
        refused.err
    );
    assert!(!site.db.exists(), "a refused stream creates no ledger");

    site.import(&site.stream("tool-bash.jsonl.events.jsonl"), &[]);
    let before = site.skopos(&["status"], None).out;
    let all_two = stream.replace("\"v\":1", "\"v\":2");
    assert!(!site.skopos(&["import-praktor", "-"], Some(&all_two)).ok);
    let missing = stream.replacen("\"v\":1,", "", 1);
    assert!(!site.skopos(&["import-praktor", "-"], Some(&missing)).ok);
    assert_eq!(
        site.skopos(&["status"], None).out,
        before,
        "nor changes one"
    );
}

#[test]
fn refuses_events_out_of_place_and_ignores_what_v1_may_add() {
    let site = Site::new();
    let stream = site.stream(READ);
    let mut lines: Vec<_> = stream.lines().collect();
    let header = lines.remove(0);
    let orphan = format!("{}\n{header}\n", lines.join("\n"));
    let refused = site.skopos(&["import-praktor", "-"], Some(&orphan));
    assert!(
        refused.err.contains("precedes every header"),
        "{}",
        refused.err
    );
    let trailing = format!("{stream}{}\n", lines[0]);
    let refused = site.skopos(&["import-praktor", "-"], Some(&trailing));
    assert!(
        refused.err.contains("follows the end line"),
        "{}",
        refused.err
    );
    let bad_access = stream.replacen("\"access\":\"read\"", "\"access\":\"peek\"", 1);
    assert!(!site.skopos(&["import-praktor", "-"], Some(&bad_access)).ok);

    let usage = json!({"v":1,"event":"usage","session":READ_SESSION,"tokens":{"input":3}});
    let added = format!("{header}\n{usage}\n{}", lines.join("\n")).replace(
        "\"event\":\"tool\",",
        "\"event\":\"tool\",\"later\":{\"field\":1},",
    );
    let output = site.import(&added, &[]);
    assert_eq!(session(&output)["observed"]["recorded_reads"], 8);
}

#[test]
fn reads_keep_ranges_and_digests_only_where_praktor_vouches_for_them() {
    let site = Site::new();
    let output = site.import(&site.stream(READ), &["--complete"]);
    let session = session(&output);
    assert_eq!(session["repository"], "demo/work");
    assert_eq!(session["worktree"], site.root.as_str());
    assert_eq!(
        (&session["revision"], &session["revision_source"]),
        (&json!(site.head), &json!("checkout"))
    );
    assert_eq!(session["task_id"], READ_SESSION);
    assert!(session["sealed"].as_bool().unwrap());
    let text = output.to_string();
    assert!(
        !text.contains("secret") && !text.contains("example.invalid"),
        "{text}"
    );

    let events = site.events(READ_SESSION);
    assert!(events.iter().all(|e| e["agent_id"] == "claude-code"));
    let plan = reads(&events, "notes/plan.md");
    assert_eq!(plan[0]["data"]["requested"], json!({"start":1,"end":50}));
    assert_eq!(plan[0]["data"]["delivered"], json!({"start":1,"end":12}));
    assert_eq!(plan[0]["data"]["bytes"], 37);
    assert_eq!(
        plan[0]["data"]["provenance"],
        json!({"method":"native_transcript","exposure":"tool_returned","confidence":"recorded"})
    );
    // Truncated, or truncation unknown: no exact delivered range.
    assert_eq!(
        reads(&events, "data/huge.csv")[0]["data"]["delivered"],
        Value::Null
    );
    assert_eq!(
        reads(&events, "src/lex.rs")[0]["data"]["delivered"],
        Value::Null
    );
    // A mixed output's digest is not that read's text.
    let logo = reads(&events, "img/logo.png");
    assert_eq!(
        (&logo[0]["data"]["bytes"], &logo[0]["data"]["output_sha256"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(reads(&events, "src/parse.rs").len(), 3);

    let report = site.skopos(&["report", READ_SESSION], None).out;
    assert_eq!(report["totals"]["reads"], 8);
    assert_eq!(report["import_coverage"][0]["failed_tool_results"], 1);
    assert_eq!(report["import_coverage"][0]["selected_entries"], 21);
}

/// A colon inside a file name keeps a path in the worktree. §FS-events.2 §FS-praktor.3
#[test]
fn a_colon_in_a_file_name_is_a_read_in_the_worktree() {
    let site = Site::new();
    let stream = site
        .stream(READ)
        .replace("/notes/plan.md", "/notes/plan:v2.md");
    let output = site.import(&stream, &["--complete"]);
    let observed = &session(&output)["observed"];
    assert_eq!(
        (&observed["recorded_reads"], &observed["outside"]),
        (&json!(8), &json!(0))
    );
    let events = site.events(READ_SESSION);
    assert_eq!(reads(&events, "notes/plan:v2.md").len(), 1);
}

#[test]
fn a_file_imports_what_stdin_did_and_a_reimport_adds_nothing() {
    let site = Site::new();
    let first = site.import(&site.stream(READ), &["--complete"]);
    let path = site.dir.path().join("stream.jsonl");
    std::fs::write(&path, site.stream(READ)).unwrap();
    let again = site.skopos(
        &["import-praktor", path.to_str().unwrap(), "--complete"],
        None,
    );
    assert!(again.ok, "{}", again.err);
    assert_eq!(again.out["inserted"], 0);
    assert_eq!(again.out["duplicates"], first["inserted"]);
    assert_eq!(again.out["sessions"], first["sessions"]);
}

#[test]
fn shell_reads_are_inferred_changes_are_edits_and_searches_are_counted() {
    let site = Site::new();
    let output = site.import(
        &site.stream("tool-bash.jsonl.events.jsonl"),
        &["--complete"],
    );
    let session = session(&output);
    assert_eq!(
        session["observed"],
        json!({"recorded_reads":0,"inferred_reads":9,"attached_reads":0,"edits":11,
            "context_resets":0,"searches":3,"outside":0})
    );
    assert_eq!(session["reasons"], json!(["unobserved"]));
    let run = session["run_id"].as_str().unwrap();
    let events = site.events(run);
    let plan = reads(&events, "notes/plan.md");
    assert_eq!(plan.len(), 3);
    assert_eq!(plan[0]["data"]["provenance"]["method"], "shell_inference");
    assert_eq!(plan[0]["data"]["provenance"]["confidence"], "inferred");
    // A command that exited 1 still ran: its subjects stay; praktor kept no failed path.
    assert_eq!(reads(&events, "src/missing.rs").len(), 1);
    let edits: Vec<_> = events
        .iter()
        .filter(|e| e["data"]["kind"] == "edit")
        .collect();
    assert!(edits.iter().any(|e| e["data"]["path"] == "drafts/old.txt"));
    let coverage = &site.skopos(&["report", run], None).out["import_coverage"][0];
    // 8 unobserved + 10 unrecognized + 3 searches; 3 commands not shown to have run.
    assert_eq!(coverage["unsupported_tool_results"], 21);
    assert_eq!(coverage["failed_tool_results"], 3);
}

#[test]
fn attachments_are_their_own_evidence_and_boundaries_open_an_epoch() {
    let site = Site::new();
    let output = site.import(
        &site.stream("tool-compaction.jsonl.events.jsonl"),
        &["--complete"],
    );
    let session = session(&output);
    // ~/.claude/CLAUDE.md and the skill lie outside the checkout; the Grep searched its root.
    assert_eq!(
        session["observed"],
        json!({"recorded_reads":1,"inferred_reads":1,"attached_reads":4,"edits":0,
            "context_resets":1,"searches":1,"outside":2})
    );
    let events = site.events(session["run_id"].as_str().unwrap());
    let attached = reads(&events, "CLAUDE.md");
    assert_eq!(attached.len(), 1);
    assert_eq!(
        attached[0]["data"]["provenance"]["exposure"],
        "harness_attached"
    );
    assert_eq!(attached[0]["data"]["bytes"], 24);
    assert_eq!(attached[0]["data"]["truncated"], Value::Null);
    let module = reads(&events, "src/mod.rs");
    let epochs: Vec<_> = module
        .iter()
        .map(|e| e["epoch"].as_u64().unwrap())
        .collect();
    assert_eq!(
        epochs,
        [0, 0, 1],
        "file, Read, then edited_text_file after the compaction"
    );

    let report = site
        .skopos(&["files", session["run_id"].as_str().unwrap()], None)
        .out;
    assert_eq!(report["totals"]["reads"], 6);
}

#[test]
fn recorded_evidence_leaves_harness_attachments_out() {
    let site = Site::new();
    let stream = site.stream("tool-compaction.jsonl.events.jsonl");
    site.import(&stream, &["--complete"]);
    // Another session that loaded the same files: new attachments, the same calls.
    let other = stream
        .replace(
            "00000000-0000-4000-8000-00000000a003",
            "00000000-0000-4000-8000-00000000a009",
        )
        .replace("claude-code/context/", "claude-code/context/other-");
    let output = site.import(&other, &["--complete"]);
    assert_eq!(
        output["repeated"], 2,
        "its calls are copies, kept under the first run"
    );
    let related = |evidence: &str| {
        let args = [
            "related",
            "CLAUDE.md",
            "--repository",
            "demo/work",
            "--any-revision",
        ];
        let run = site.skopos(
            &[&args[..], &["--min-support", "1", "--evidence", evidence]].concat(),
            None,
        );
        assert!(run.ok, "{}", run.err);
        run.out
    };
    assert_eq!(related("recorded")["edges"], json!([]));
    let returned = related("returned");
    assert_eq!(returned["edges"], json!([]), "attachments are not returned");
    let all = related("all");
    assert!(
        returned["samples"].as_u64() < all["samples"].as_u64(),
        "a context of attachments alone is a sample only under all: {returned} {all}"
    );
    let edge = all["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["target"] == "src/mod.rs")
        .unwrap();
    assert_eq!(edge["support"], 2, "{all}");
}

/// Counts praktor states that sum past u64 refuse the stream, never wrap. §FS-praktor.4
#[test]
fn counts_that_sum_past_u64_refuse_the_stream() {
    let site = Site::new();
    let huge = site
        .stream(READ)
        .replacen(
            "\"unsupported\":0",
            &format!("\"unsupported\":{}", u64::MAX),
            1,
        )
        .replacen("\"unpaired_calls\":0", "\"unpaired_calls\":1", 1);
    let refused = site.skopos(&["import-praktor", "-", "--complete"], Some(&huge));
    assert!(
        !refused.ok && refused.err.contains("exceed u64") && refused.err.contains(READ_SESSION),
        "{}",
        refused.err
    );
    assert!(!site.db.exists());
}
