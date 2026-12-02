//! Explicit revision, agent and evidence selections for views across runs.
//! §FS-analysis.3 §FS-analysis.5

use crate::event::{Event, Exposure, Read};
use std::collections::BTreeSet;

/// The runs a view across runs counts: one repository, a revision selection,
/// and the agents selected. §FS-analysis.3 §FS-analysis.5
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub repository: String,
    pub revisions: Revisions,
    pub agents: Agents,
}

impl Scope {
    /// Every agent's events in one repository under a revision selection.
    pub fn new(repository: impl Into<String>, revisions: Revisions) -> Self {
        Self {
            repository: repository.into(),
            revisions,
            agents: Agents::default(),
        }
    }

    pub fn with_agents(mut self, agents: Agents) -> Self {
        self.agents = agents;
        self
    }

    /// Whether the event's repository, revision and agent are selected.
    pub fn admits(&self, event: &Event) -> bool {
        event.repository == self.repository
            && self.revisions.admits(event.revision.as_deref())
            && self.agents.admits(&event.agent_id)
    }
}

/// The agents a view counts; naming none counts every agent. §FS-analysis.5
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Agents(BTreeSet<String>);

impl Agents {
    pub fn new(ids: impl IntoIterator<Item = String>) -> Self {
        Self(ids.into_iter().collect())
    }

    pub fn admits(&self, agent: &str) -> bool {
        self.0.is_empty() || self.0.contains(agent)
    }

    /// The output's `selected_agents`: the IDs named, or null for every agent.
    pub fn selected(&self) -> Option<BTreeSet<String>> {
        (!self.0.is_empty()).then(|| self.0.clone())
    }
}

/// Which revisions a view counts; pooling is never implicit. §FS-analysis.3
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Revisions {
    /// Only runs recorded at this revision; unknown revisions never match.
    Exact(String),
    /// Every revision, including unknown ones; the result mixes revisions.
    Any,
}

impl Revisions {
    pub fn admits(&self, revision: Option<&str>) -> bool {
        match self {
            Self::Exact(selected) => revision == Some(selected.as_str()),
            Self::Any => true,
        }
    }

    /// The output's `revision`: the one selected, or null when pooled.
    pub fn revision(&self) -> Option<String> {
        match self {
            Self::Exact(selected) => Some(selected.clone()),
            Self::Any => None,
        }
    }

    /// The output's `revision_selection`, which says when revisions mix.
    pub fn selection(&self) -> &'static str {
        match self {
            Self::Exact(_) => "exact",
            Self::Any => "mixed",
        }
    }
}

/// Which reads count as acquisition evidence in an association. §FS-analysis.2.1
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Evidence {
    /// Recorded tool returns or model submissions only.
    #[default]
    Recorded,
    /// Tool returns or model submissions, recorded or inferred; no attachments.
    Returned,
    /// Every read, including harness-attached, inferred and filesystem-only ones.
    All,
}

impl Evidence {
    pub fn admits(self, read: &Read) -> bool {
        match self {
            Self::Recorded => {
                read.recorded_exposure() && read.provenance.exposure != Exposure::HarnessAttached
            }
            // Shell reads count; instruction files the harness attaches do not.
            Self::Returned => matches!(
                read.provenance.exposure,
                Exposure::ToolReturned | Exposure::ModelSubmitted
            ),
            Self::All => true,
        }
    }

    /// The output's `evidence`; the recorded default keeps its earlier wording.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Recorded => "recorded tool returns or model submissions; noncausal",
            Self::Returned => {
                "tool returns or model submissions, recorded or inferred; excludes \
                 harness-attached and filesystem-only; noncausal"
            }
            Self::All => {
                "all reads, including harness-attached, inferred and filesystem-only; noncausal"
            }
        }
    }
}
