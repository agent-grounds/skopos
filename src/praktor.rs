//! Read a `praktor events` v1 stream whole: gate on `v`, group sessions, find its end. §FS-praktor.1
//!
//! Only the fields the mapping reads are declared. Unknown fields and event kinds
//! are ignored, as praktor's version 1 allows; closed values it reads are enums.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::BufRead;

#[derive(Debug, Deserialize)]
pub struct Header {
    pub harness: Option<String>,
    pub path: String,
    pub session: Option<String>,
    pub parent_session: Option<String>,
    pub cwd: Option<String>,
    pub model: Option<String>,
    pub commit: Option<String>,
    pub rhei: Option<Rhei>,
    pub coverage: Coverage,
}

#[derive(Debug, Deserialize)]
pub struct Rhei {
    pub task: Option<String>,
    pub started: Option<String>,
    pub checkout_root: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Coverage {
    pub state: String,
    pub reasons: Vec<String>,
    pub open: Option<bool>,
    pub counts: Counts,
}

/// The counts the mapping reads; praktor always writes every key. §FS-praktor.4
#[derive(Debug, Deserialize)]
pub struct Counts {
    pub lines: u64,
    pub calls: u64,
    pub context: u64,
    pub unpaired_calls: u64,
    pub unpaired_results: u64,
    pub unsupported: u64,
    pub unattributed: u64,
    pub unobserved: u64,
    pub unrecognized: u64,
    pub failed: u64,
    pub pending: u64,
}

#[derive(Debug, Deserialize)]
pub struct Tool {
    pub id: String,
    pub step: String,
    pub called_at: Option<String>,
    pub returned_at: Option<String>,
    pub model: Option<String>,
    pub output: Output,
    pub subjects: Vec<Subject>,
}

#[derive(Debug, Deserialize)]
pub struct Output {
    pub form: Form,
    pub scope: Scope,
    pub bytes: Option<u64>,
    pub sha256: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Text,
    Mixed,
    Unrecorded,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Subject,
    Call,
}

#[derive(Debug, Deserialize)]
pub struct Subject {
    pub path: String,
    pub access: Access,
    pub requested: Option<Range>,
    pub delivered: Option<Range>,
    pub truncated: Option<bool>,
    pub source: Source,
    pub confidence: Confidence,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Read,
    Search,
    Edit,
    Write,
    Delete,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Tool,
    Shell,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Recorded,
    Inferred,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Range {
    pub start: u64,
    pub end: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct ContextEvent {
    pub id: String,
    pub at: Option<String>,
    /// An open set: only `attachment` is not a boundary here. §FS-praktor.3
    pub kind: String,
    pub subjects: Vec<Attached>,
}

#[derive(Debug, Deserialize)]
pub struct Attached {
    pub path: String,
    pub via: String,
    pub bytes: Option<u64>,
    pub sha256: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct End {
    pub exit: i64,
    pub sessions: u64,
}

#[derive(Debug)]
pub enum Item {
    Tool(Tool),
    Context(ContextEvent),
}

#[derive(Debug)]
pub struct Session {
    pub header: Header,
    pub items: Vec<Item>,
}

impl Session {
    /// Every event its header counts arrived, so a cut stream did not take any. §FS-praktor.1
    pub fn whole(&self) -> bool {
        let tools = self
            .items
            .iter()
            .filter(|item| matches!(item, Item::Tool(_)))
            .count() as u64;
        let counts = &self.header.coverage.counts;
        tools == counts.calls && self.items.len() as u64 - tools == counts.context
    }
}

#[derive(Debug)]
pub struct Stream {
    pub sessions: Vec<Session>,
    pub end: Option<End>,
}

impl Stream {
    /// No `end` line, or one counting other headers than arrived. §FS-praktor.1
    pub fn cut(&self) -> bool {
        self.end
            .as_ref()
            .is_none_or(|end| end.sessions != self.sessions.len() as u64)
    }
}

fn typed<T: serde::de::DeserializeOwned>(value: Value, line: usize) -> Result<T> {
    serde_json::from_value(value).with_context(|| format!("invalid praktor event at line {line}"))
}

/// Refuse the whole stream on any version but 1, before anything is written. §FS-praktor.1
pub fn parse(reader: impl BufRead) -> Result<Stream> {
    let mut stream = Stream {
        sessions: Vec::new(),
        end: None,
    };
    for (index, line) in reader.lines().enumerate() {
        let number = index + 1;
        let line = line.with_context(|| format!("reading praktor line {number}"))?;
        if line.trim().is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(&line)
            .with_context(|| format!("praktor line {number} is not JSON"))?;
        ensure!(value.is_object(), "praktor line {number} is not an object");
        match value.get("v") {
            Some(Value::Number(v)) if v.as_u64() == Some(1) => {}
            Some(v) => bail!("unsupported praktor event version {v} at line {number}"),
            None => bail!("praktor line {number} carries no version"),
        }
        ensure!(
            stream.end.is_none(),
            "praktor line {number} follows the end line"
        );
        let kind = value
            .get("event")
            .and_then(Value::as_str)
            .with_context(|| format!("praktor line {number} names no event"))?
            .to_string();
        let item = match kind.as_str() {
            "header" => {
                let header = typed(value, number)?;
                stream.sessions.push(Session {
                    header,
                    items: Vec::new(),
                });
                continue;
            }
            "end" => {
                stream.end = Some(typed(value, number)?);
                continue;
            }
            "tool" => Item::Tool(typed(value, number)?),
            "context" => Item::Context(typed(value, number)?),
            _ => continue,
        };
        stream
            .sessions
            .last_mut()
            .with_context(|| format!("praktor line {number} precedes every header"))?
            .items
            .push(item);
    }
    Ok(stream)
}
