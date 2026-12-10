//! Translate supported native tool results, without opening source files. §FS-pi.2

use crate::{event::*, validation::local_path};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub(crate) struct Call {
    pub name: String,
    pub arguments: Value,
    pub step: u64,
    pub model: Option<String>,
}

/// The lines a read asked for, offset 0 starting at line 1 as Pi reads it; `None`
/// when its offset or limit names no line range, a coverage gap. §FS-pi.2
fn requested(arguments: &Value) -> Option<RequestedRange> {
    let start = match arguments.get("offset") {
        Some(offset) => offset.as_u64()?.max(1),
        None => 1,
    };
    let end = match arguments.get("limit") {
        Some(limit) => Some(start.checked_add(limit.as_u64().filter(|n| *n > 0)? - 1)?),
        None => None,
    };
    Some(RequestedRange { start, end })
}

/// The path as Pi's tools resolve it: a leading `@` dropped and a Unicode space read
/// as a space; `None` for a home-relative path, whose home the session does not
/// record, or one outside `cwd`. §FS-pi.2
fn resolve(cwd: &str, raw: &str) -> Option<String> {
    let spaced: String = raw
        .chars()
        .map(|c| match c {
            '\u{a0}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}' => ' ',
            c => c,
        })
        .collect();
    let path = spaced.strip_prefix('@').unwrap_or(&spaced);
    if path == "~" || path.starts_with("~/") {
        return None;
    }
    local_path(cwd, path)
}

/// A supported result's event; `None` is a coverage gap, never a refusal. §FS-pi.2
pub(crate) fn result(call: &Call, message: &Value, cwd: &str) -> Option<EventData> {
    if message.get("toolName").and_then(Value::as_str) != Some(call.name.as_str()) {
        return None;
    }
    let path = call
        .arguments
        .get("path")
        .and_then(Value::as_str)
        .and_then(|raw| resolve(cwd, raw))?;
    if matches!(call.name.as_str(), "edit" | "write") {
        return Some(EventData::Edit { path });
    }
    if call.name != "read" {
        return None;
    }
    let content = message.get("content").and_then(Value::as_array)?;
    if content.len() != 1 || content[0].get("type").and_then(Value::as_str) != Some("text") {
        return None;
    }
    let text = content[0].get("text").and_then(Value::as_str)?;
    let requested = requested(&call.arguments)?;
    let truncated = message
        .pointer("/details/truncation/truncated")
        .and_then(Value::as_bool);
    Some(EventData::Read(Read {
        path,
        requested: Some(requested),
        delivered: None,
        grund: None,
        bytes: Some(text.len() as u64),
        output_sha256: Some(format!("{:x}", Sha256::digest(text.as_bytes()))),
        estimated_tokens: None,
        provenance: Provenance {
            method: Method::NativeTranscript,
            exposure: Exposure::ToolReturned,
            confidence: Confidence::Recorded,
        },
        truncated,
    }))
}
