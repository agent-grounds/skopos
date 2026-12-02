//! Named sets of files: how many samples read any, two, or more of a group. §FS-analysis.6.1

use crate::classes::Classes;
use crate::preload::Spread;
use crate::validation;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// One `--set NAME=PATH`, split at the first `=`; refused before the ledger is opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    set: String,
    path: String,
}

impl Member {
    pub fn parse(spec: &str) -> Result<Self> {
        let (set, path) = spec
            .split_once('=')
            .with_context(|| format!("set member {spec:?} is not NAME=PATH"))?;
        ensure!(!set.trim().is_empty(), "set member {spec:?} names no set");
        validation::relative_path(path).with_context(|| format!("set member {path:?}"))?;
        ensure!(
            !path.contains(['*', '?']),
            "set member {path:?} must be a literal path; --class folds copies"
        );
        Ok(Self {
            set: set.into(),
            path: path.into(),
        })
    }
}

/// The sets `--set` names, in the order their names first appear, members as counted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sets(Vec<(String, BTreeSet<String>)>);

impl Sets {
    /// Group members by set, each spelled as the classes count it. Two members of one
    /// set that count as one path are refused.
    pub fn new(members: Vec<Member>, classes: &Classes) -> Result<Self> {
        let mut sets: Vec<(String, BTreeSet<String>)> = Vec::new();
        for Member { set, path } in members {
            let counted = classes.counter().fold(&path);
            let at = match sets.iter().position(|(known, _)| *known == set) {
                Some(at) => at,
                None => {
                    sets.push((set.clone(), BTreeSet::new()));
                    sets.len() - 1
                }
            };
            ensure!(
                sets[at].1.insert(counted.clone()),
                "set {set:?} names {path:?}, which counts as {counted:?}, more than once"
            );
        }
        Ok(Self(sets))
    }

    pub fn parse(specs: &[String], classes: &Classes) -> Result<Self> {
        let members = specs.iter().map(|spec| Member::parse(spec));
        Self::new(members.collect::<Result<_>>()?, classes)
    }

    /// Each set's coverage over samples, given each sample's task and first step per file.
    pub fn report<'a>(
        &self,
        samples: impl Iterator<Item = (&'a str, &'a BTreeMap<String, u64>)> + Clone,
        total: usize,
    ) -> Vec<Set> {
        let share = |n: usize| {
            if total == 0 {
                0.0
            } else {
                n as f64 / total as f64
            }
        };
        self.0
            .iter()
            .map(|(name, members)| {
                // Per k, the step at which each sample reached its k-th member, and its task.
                let mut reached: Vec<(Vec<u64>, BTreeSet<&str>)> =
                    vec![Default::default(); members.len()];
                let mut each: BTreeMap<&str, usize> = BTreeMap::new();
                for (task, first) in samples.clone() {
                    let mut steps = Vec::new();
                    for member in members {
                        if let Some(step) = first.get(member) {
                            steps.push(*step);
                            *each.entry(member).or_default() += 1;
                        }
                    }
                    steps.sort_unstable();
                    for (k, step) in steps.into_iter().enumerate() {
                        reached[k].0.push(step);
                        reached[k].1.insert(task);
                    }
                }
                Set {
                    name: name.clone(),
                    members: members
                        .iter()
                        .map(|path| Counted {
                            path: path.clone(),
                            samples: each.get(path.as_str()).copied().unwrap_or(0),
                        })
                        .collect(),
                    read: reached
                        .into_iter()
                        .enumerate()
                        .map(|(k, (steps, tasks))| Reached {
                            at_least: k + 1,
                            samples: steps.len(),
                            share: share(steps.len()),
                            distinct_tasks: tasks.len(),
                            step: Spread::of(steps),
                        })
                        .collect(),
                }
            })
            .collect()
    }
}

/// One set in preload's output.
#[derive(Debug, Serialize)]
pub struct Set {
    pub name: String,
    /// Sorted by counted path, each with the samples that read it.
    pub members: Vec<Counted>,
    /// For each k from 1 to the number of members.
    pub read: Vec<Reached>,
}

/// A member as counted, and the samples with a counted read of it.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Counted {
    pub path: String,
    pub samples: usize,
}

/// The samples that read at least `at_least` members of a set.
#[derive(Debug, Serialize)]
pub struct Reached {
    pub at_least: usize,
    pub samples: usize,
    pub share: f64,
    pub distinct_tasks: usize,
    /// The step at which each of them first read its k-th distinct member, ordered by
    /// first step; null when none did.
    pub step: Option<Spread>,
}
