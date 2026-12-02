//! Explicit revision and evidence selections for views across runs. §FS-analysis.3

use crate::event::{Exposure, Read};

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
    /// Every read, including harness-attached, inferred and filesystem-only ones.
    All,
}

impl Evidence {
    pub fn admits(self, read: &Read) -> bool {
        match self {
            Self::Recorded => {
                read.recorded_exposure() && read.provenance.exposure != Exposure::HarnessAttached
            }
            Self::All => true,
        }
    }

    /// The output's `evidence`; the recorded default keeps its earlier wording.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Recorded => "recorded tool returns or model submissions; noncausal",
            Self::All => {
                "all reads, including harness-attached, inferred and filesystem-only; noncausal"
            }
        }
    }
}
