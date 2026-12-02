//! A git checkout and the skopos binary over praktor's fixture streams. §FS-praktor
//!
//! The fixtures record `/home/user/work`; each test puts a checkout of its own
//! there, whose origin URL carries a credential that must never be kept.

use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub const RECORDED: &str = "/home/user/work";
pub const ORIGIN: &str = "https://reader:secret@example.invalid/demo/work.git";

pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

pub struct Site {
    pub dir: tempfile::TempDir,
    pub root: String,
    pub head: String,
    pub db: PathBuf,
}

pub struct Run {
    pub ok: bool,
    pub out: Value,
    pub err: String,
}

impl Site {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("work");
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["commit", "-q", "--allow-empty", "-m", "fixture"]);
        git(&root, &["remote", "add", "origin", ORIGIN]);
        let head = git(&root, &["rev-parse", "HEAD"]);
        let db = dir.path().join("ledger.sqlite3");
        let root = root.to_str().unwrap().to_string();
        Self {
            dir,
            root,
            head,
            db,
        }
    }

    /// A fixture stream recorded in this site's checkout.
    pub fn stream(&self, name: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/praktor")
            .join(name);
        fs::read_to_string(path)
            .unwrap()
            .replace(RECORDED, &self.root)
    }

    /// Run skopos on this site's ledger, giving `stdin` when it is set.
    pub fn skopos(&self, args: &[&str], stdin: Option<&str>) -> Run {
        let mut child = Command::new(env!("CARGO_BIN_EXE_skopos"))
            .arg("--db")
            .arg(&self.db)
            .args(args)
            // A directory outside the checkout must not find a repository above the site.
            .env("GIT_CEILING_DIRECTORIES", self.dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        input.write_all(stdin.unwrap_or("").as_bytes()).unwrap();
        drop(input);
        let output = child.wait_with_output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        Run {
            ok: output.status.success(),
            out: serde_json::from_str(&text).unwrap_or(Value::Null),
            err: String::from_utf8(output.stderr).unwrap(),
        }
    }

    /// Import `stream` from stdin with `extra` options; the import must succeed.
    pub fn import(&self, stream: &str, extra: &[&str]) -> Value {
        let args: Vec<_> = ["import-praktor", "-"]
            .iter()
            .chain(extra)
            .copied()
            .collect();
        let run = self.skopos(&args, Some(stream));
        assert!(run.ok, "{}", run.err);
        run.out
    }

    /// The events stored for `run`.
    pub fn events(&self, run: &str) -> Vec<Value> {
        let reads = self.skopos(&["reads", run], None);
        assert!(reads.ok, "{}", reads.err);
        reads.out["events"].as_array().unwrap().clone()
    }
}

/// The reads among `events`, by path.
pub fn reads<'a>(events: &'a [Value], path: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter(|e| e["data"]["kind"] == "read" && e["data"]["path"] == path)
        .collect()
}
