//! Attribute each session of a praktor stream, map it, and report the rest. §FS-praktor.2 §FS-praktor.4

use crate::checkout::Resolver;
use crate::event::Event;
use crate::praktor::Stream;
use crate::praktor_map::{self, Options, SessionReport};
use anyhow::Result;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Serialize)]
pub struct Unattributed {
    pub session: String,
    pub path: String,
    pub reason: &'static str,
}

#[derive(Debug, Serialize)]
pub struct StreamReport {
    pub ended: bool,
    pub exit: Option<i64>,
    pub sessions: usize,
    pub cut: bool,
}

#[derive(Debug, Serialize)]
pub struct Mapped {
    #[serde(skip)]
    pub events: Vec<Event>,
    pub stream: StreamReport,
    pub sessions: Vec<SessionReport>,
    pub unreadable: Vec<String>,
    pub unattributed: Vec<Unattributed>,
}

/// Attribute and map every readable session; report the rest. §FS-praktor.2 §FS-praktor.4
pub fn map(stream: &Stream, resolver: &mut Resolver, options: &Options) -> Result<Mapped> {
    let mut mapped = Mapped {
        events: Vec::new(),
        stream: StreamReport {
            ended: stream.end.is_some(),
            exit: stream.end.as_ref().map(|end| end.exit),
            sessions: stream.sessions.len(),
            cut: stream.cut(),
        },
        sessions: Vec::new(),
        unreadable: Vec::new(),
        unattributed: Vec::new(),
    };
    let mut directories: BTreeMap<&str, &str> = BTreeMap::new();
    for current in &stream.sessions {
        let header = &current.header;
        let readable =
            header.harness.is_some() && !header.coverage.reasons.iter().any(|r| r == "unreadable");
        let Some(id) = header.session.as_deref().filter(|_| readable) else {
            mapped.unreadable.push(header.path.clone());
            continue;
        };
        // A subagent runs where its parent does; rhei names the checkout it started.
        let directory = header
            .cwd
            .as_deref()
            .or_else(|| {
                header
                    .parent_session
                    .as_deref()
                    .and_then(|p| directories.get(p).copied())
            })
            .or_else(|| {
                header
                    .rhei
                    .as_ref()
                    .and_then(|r| r.checkout_root.as_deref())
            });
        let attributed = match directory {
            Some(directory) => {
                directories.insert(id, directory);
                resolver.resolve(directory, header.commit.as_deref())
            }
            None => Err("no_directory"),
        };
        let mapped_session = match attributed {
            Ok(on) => praktor_map::session(current, id, &on, options)?.ok_or("undated"),
            Err(reason) => Err(reason),
        };
        match mapped_session {
            Ok((events, report)) => {
                mapped.events.extend(events);
                mapped.sessions.push(report);
            }
            Err(reason) => mapped.unattributed.push(Unattributed {
                session: id.to_string(),
                path: header.path.clone(),
                reason,
            }),
        }
    }
    Ok(mapped)
}
