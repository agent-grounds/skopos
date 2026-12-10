//! Which repository, run and task a praktor session is, and when it is sealed. §FS-praktor.2 §FS-praktor.4
mod common;

use common::praktor::*;
use serde_json::{Value, json};
use std::fs;

const READ: &str = "tool-read.jsonl.events.jsonl";

fn by_session<'a>(output: &'a Value, id: &str) -> &'a Value {
    let sessions = output["sessions"].as_array().unwrap();
    sessions.iter().find(|s| s["session"] == id).unwrap()
}

fn reasons(output: &Value) -> Vec<String> {
    let unattributed = output["unattributed"].as_array().unwrap();
    unattributed
        .iter()
        .map(|u| u["reason"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_header_commit_wins_and_options_name_repository_and_task() {
    let site = Site::new();
    let stream = site
        .stream(READ)
        .replacen("\"commit\":null", "\"commit\":\"0123abc\"", 1);
    let output = site.import(&stream, &["--repository", "acme/tool", "--task", "T-1"]);
    let session = &output["sessions"][0];
    assert_eq!(
        (&session["revision"], &session["revision_source"]),
        (&json!("0123abc"), &json!("recorded"))
    );
    assert_eq!(
        (&session["repository"], &session["task_id"]),
        (&json!("acme/tool"), &json!("T-1"))
    );
}

#[test]
fn the_agent_option_names_every_session_for_views_to_select() {
    let site = Site::new();
    let output = site.import(&site.stream(READ), &["--complete", "--agent", "implement"]);
    assert_eq!(output["sessions"][0]["agent_id"], "implement");
    let run = output["sessions"][0]["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    let events = site.events(&run);
    assert!(!events.is_empty() && events.iter().all(|e| e["agent_id"] == "implement"));
    let view = |command: &str, agent: &str| {
        let args = [command, "--repository", "demo/work", "--any-revision"];
        let run = site.skopos(&[&args[..], &["--agent", agent]].concat(), None);
        assert!(run.ok, "{}", run.err);
        run.out
    };
    let named = view("corpus", "implement");
    assert_eq!(
        (&named["runs"], &named["selected_agents"]),
        (&json!(1), &json!(["implement"]))
    );
    assert_eq!(view("corpus", "review")["runs"], 0);
    assert_eq!(view("graph", "review")["samples"], 0);
    let related = ["related", "notes/plan.md", "--repository", "demo/work"];
    let related = site.skopos(
        &[&related[..], &["--any-revision", "--agent", "review"]].concat(),
        None,
    );
    assert_eq!(
        related.out["selected_agents"],
        json!(["review"]),
        "{}",
        related.err
    );
    // A run keeps one agent: another name for a stored session is a conflict.
    for other in [&["--agent", "review"][..], &[]] {
        let again = site.skopos(
            &[&["import-praktor", "-"][..], other].concat(),
            Some(&site.stream(READ)),
        );
        assert!(
            !again.ok && again.err.contains("conflicting event ID"),
            "{}",
            again.err
        );
    }
}

#[test]
fn a_session_in_a_subdirectory_belongs_to_its_checkout() {
    let site = Site::new();
    fs::create_dir(format!("{}/src", site.root)).unwrap();
    let cwd = format!("\"cwd\":\"{}\"", site.root);
    let stream = site
        .stream(READ)
        .replacen(&cwd, &format!("\"cwd\":\"{}/src\"", site.root), 1);
    let output = site.import(&stream, &[]);
    assert_eq!(output["sessions"][0]["worktree"], site.root.as_str());
    let events = site.events(output["sessions"][0]["run_id"].as_str().unwrap());
    assert_eq!(
        reads(&events, "src/parse.rs").len(),
        3,
        "paths stay relative to the root"
    );
}

#[test]
fn subagents_share_the_root_task_and_a_directoryless_one_its_parent_checkout() {
    let site = Site::new();
    let output = site.import(&site.stream("tool-store.events.jsonl"), &["--complete"]);
    assert_eq!(output["sessions"].as_array().unwrap().len(), 7);
    let root = "00000000-0000-4000-8000-00000000b001";
    assert_eq!(
        by_session(&output, &format!("{root}/a4"))["task_id"],
        root,
        "a subagent's subagent"
    );
    assert_eq!(
        by_session(&output, &format!("{root}/a1"))["reasons"],
        json!(["unobserved"])
    );
    let again = site.import(&site.stream("tool-store.events.jsonl"), &["--complete"]);
    assert_eq!(
        (&again["inserted"], &again["duplicates"]),
        (&json!(0), &output["inserted"])
    );

    let logged = site.import(
        &site.stream("tool-stream.log.events.jsonl"),
        &["--complete"],
    );
    let parent = "00000000-0000-4000-8000-00000000c001";
    let subagent = by_session(&logged, &format!("{parent}/a9"));
    assert_eq!(subagent["worktree"], site.root.as_str(), "its cwd is null");
    assert_eq!(
        subagent["task_id"], "plan.fixture.work",
        "rhei names the task"
    );
    let events = site.events(parent);
    let reset = events
        .iter()
        .find(|e| e["data"]["kind"] == "context_reset")
        .unwrap();
    assert_eq!(
        reset["timestamp"], "2026-11-20T11:00:28.000Z",
        "undated: the instant before"
    );
    assert_eq!(reset["epoch"], 1);
}

#[test]
fn only_a_whole_closed_session_is_sealed_and_an_unsealed_one_grows() {
    let site = Site::new();
    let output = site.import(
        &site.stream("tool-two.streams.events.jsonl"),
        &["--complete"],
    );
    let open = &output["sessions"][0];
    assert_eq!(
        (&open["whole"], &open["sealed"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(
        output["unreadable"],
        json!(["<fixtures>/claude-code/2.1.334/tool-two.streams/a.log"])
    );
    assert_eq!(
        output["stream"],
        json!({"ended":true,"exit":2,"sessions":2,"cut":false})
    );

    let full = site.stream(READ);
    let lines: Vec<_> = full.lines().collect();
    let cut = lines[..lines.len() - 2].join("\n");
    let partial = site.import(&cut, &["--complete"]);
    assert_eq!(partial["stream"]["cut"], true);
    assert_eq!(
        (
            &partial["sessions"][0]["whole"],
            &partial["sessions"][0]["sealed"]
        ),
        (&json!(false), &json!(false))
    );
    let grown = site.import(&full, &["--complete"]);
    assert_eq!(grown["sessions"][0]["sealed"], true);
    assert_eq!(grown["duplicates"], partial["inserted"]);
    assert_eq!(
        grown["inserted"], 3,
        "the last read, the summary and the end"
    );
}

#[test]
fn an_unreadable_session_imports_nothing_and_is_named() {
    let site = Site::new();
    let output = site.import(
        &site.stream("tool-empty.jsonl.events.jsonl"),
        &["--complete"],
    );
    assert_eq!(output["inserted"], 0);
    assert_eq!(output["sessions"], json!([]));
    assert_eq!(
        output["unreadable"],
        json!(["<fixtures>/claude-code/2.1.334/tool-empty.jsonl"])
    );
    assert_eq!(output["stream"]["exit"], 2);
}

#[test]
fn a_moved_checkout_is_found_where_it_lives_now() {
    let site = Site::new();
    let gone = format!("{}/gone", site.dir.path().display());
    let stream = site
        .stream(READ)
        .replace(&site.root, &format!("{gone}/work"));
    let missing = site.import(&stream, &[]);
    assert_eq!(
        (reasons(&missing), &missing["inserted"]),
        (vec!["missing_directory".to_string()], &json!(0))
    );
    let moved = format!("{gone}={}", site.dir.path().display());
    let output = site.import(&stream, &["--moved", &moved, "--complete"]);
    let session = &output["sessions"][0];
    assert_eq!(
        session["worktree"],
        format!("{gone}/work"),
        "recorded paths keep their form"
    );
    assert_eq!(
        (&session["revision"], &session["sealed"]),
        (&json!(site.head), &json!(true))
    );
    let events = site.events(session["run_id"].as_str().unwrap());
    assert_eq!(reads(&events, "notes/plan.md").len(), 1);
    assert!(
        !site
            .skopos(&["import-praktor", "-", "--moved", "relative=/x"], Some(""))
            .ok
    );
}

#[test]
fn sessions_without_a_checkout_repository_directory_or_instant_are_reported() {
    let site = Site::new();
    let plain = site.dir.path().join("plain");
    let local = site.dir.path().join("local");
    fs::create_dir(&plain).unwrap();
    fs::create_dir(&local).unwrap();
    git(&local, &["init", "-q"]);
    let stream = site.stream(READ);
    let cwd = format!("\"cwd\":\"{}\"", site.root);
    for (cwd_value, reason) in [
        (format!("\"cwd\":\"{}\"", plain.display()), "not_a_checkout"),
        (format!("\"cwd\":\"{}\"", local.display()), "no_repository"),
        ("\"cwd\":null".to_string(), "no_directory"),
    ] {
        let output = site.import(&stream.replacen(&cwd, &cwd_value, 1), &[]);
        assert_eq!(reasons(&output), [reason]);
    }
    let named = site.import(
        &stream.replacen(&cwd, &format!("\"cwd\":\"{}\"", local.display()), 1),
        &["--repository", "acme/local"],
    );
    assert_eq!(
        named["sessions"][0]["revision_source"], "unknown",
        "a checkout with no commit"
    );

    let undated = site.stream("tool-undated.log.events.jsonl");
    let output = site.import(&undated, &["--complete"]);
    let run = output["sessions"][0]["run_id"].as_str().unwrap();
    let events = site.events(run);
    assert_eq!(
        events.len(),
        2,
        "its one call was a search: the summary and the end"
    );
    assert!(
        events
            .iter()
            .all(|e| e["timestamp"] == "2026-11-20T11:00:00Z"),
        "rhei's start"
    );
    let never = undated.replace("\"started\":\"2026-11-20T11:00:00Z\"", "\"started\":null");
    assert_eq!(reasons(&site.import(&never, &["--complete"])), ["undated"]);
}

/// Git answers in a `.git` directory and a bare repository, neither a worktree. §FS-praktor.2
#[test]
fn a_git_directory_or_a_bare_repository_is_not_a_checkout() {
    let site = Site::new();
    let bare = format!("{}.git", site.root);
    git(
        site.dir.path(),
        &["clone", "-q", "--bare", &site.root, &bare],
    );
    let stream = site.stream(READ);
    let cwd = format!("\"cwd\":\"{}\"", site.root);
    let git_dir = format!("{}/.git", site.root);
    for dir in [format!("{git_dir}/refs"), git_dir, bare] {
        let moved = stream.replacen(&cwd, &format!("\"cwd\":\"{dir}\""), 1);
        let output = site.import(&moved, &[]);
        assert_eq!(reasons(&output), ["not_a_checkout"], "{dir}");
        assert_eq!(output["sessions"], json!([]), "{dir}");
    }
}

/// A leading undated event keeps rhei's start as its session grows. §FS-praktor.3 §FS-praktor.4
#[test]
fn an_undated_first_event_keeps_its_instant_as_the_session_grows() {
    let site = Site::new();
    // The fixture's one undated call, made a read of a file in the checkout.
    let undated = site
        .stream("tool-undated.log.events.jsonl")
        .replace("\"access\":\"search\"", "\"access\":\"read\"")
        .replace(
            &format!("\"path\":\"{}\"", site.root),
            &format!("\"path\":\"{}/README.md\"", site.root),
        );
    let lines: Vec<_> = undated.lines().collect();
    let first = site.import(&undated, &[]);
    assert_eq!(first["inserted"], 1);
    let dated = lines[1]
        .replace("toolu_fx_n01", "toolu_fx_n02")
        .replace("msg_fx_n01", "msg_fx_n02")
        .replace(
            "\"returned_at\":null",
            "\"returned_at\":\"2026-11-20T11:05:01Z\"",
        );
    let grown = [lines[0], lines[1], &dated, lines[2]].join("\n");
    let output = site.import(&grown, &[]);
    assert_eq!(
        (&output["inserted"], &output["duplicates"]),
        (&json!(1), &json!(1))
    );
    let run = output["sessions"][0]["run_id"].as_str().unwrap();
    let instants: Vec<_> = site
        .events(run)
        .iter()
        .map(|e| e["timestamp"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(instants, ["2026-11-20T11:00:00Z", "2026-11-20T11:05:01Z"]);
}

#[test]
fn a_remote_url_is_reduced_to_its_owner_and_name() {
    use skopos::checkout::repository_of;
    for (url, repository) in [
        (
            "https://reader:secret@example.invalid/demo/work.git",
            Some("demo/work"),
        ),
        (
            "git@github.com:agent-grounds/rhei.git",
            Some("agent-grounds/rhei"),
        ),
        (
            "ssh://git@example.invalid:2222/group/sub/tool.git/",
            Some("sub/tool"),
        ),
        ("/srv/repositories/tool.git", Some("repositories/tool")),
        ("https://example.invalid", None),
    ] {
        assert_eq!(repository_of(url).as_deref(), repository, "{url}");
    }
}
