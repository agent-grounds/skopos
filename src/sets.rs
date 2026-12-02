//! Named sets of files: how many samples read any, two, or more of a group. §FS-analysis.6.1

use crate::preload::Spread;
use crate::validation;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// The sets `--set NAME=PATH` names, in the order their names first appear.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sets(Vec<(String, BTreeSet<String>)>);

impl Sets {
    pub fn parse(specs: &[String]) -> Result<Self> {
        let mut sets: Vec<(String, BTreeSet<String>)> = Vec::new();
        for spec in specs {
            let (name, path) = spec
                .split_once('=')
                .with_context(|| format!("set member {spec:?} is not NAME=PATH"))?;
            ensure!(!name.is_empty(), "set member {spec:?} names no set");
            validation::relative_path(path).with_context(|| format!("set member {path:?}"))?;
            let at = match sets.iter().position(|(known, _)| known == name) {
                Some(at) => at,
                None => {
                    sets.push((name.into(), BTreeSet::new()));
                    sets.len() - 1
                }
            };
            ensure!(
                sets[at].1.insert(path.into()),
                "set {name:?} names {path:?} twice"
            );
        }
        Ok(Self(sets))
    }

    /// Each set's coverage over samples, given each sample's task and first step per file.
    pub fn report<'a>(
        &self,
        samples: impl Iterator<Item = (&'a str, &'a BTreeMap<String, u64>)> + Clone,
        total: usize,
    ) -> Vec<Set> {
        self.0
            .iter()
            .map(|(name, members)| {
                // Per k, the step at which each sample reached its k-th member, and its task.
                let mut reached: Vec<(Vec<u64>, BTreeSet<&str>)> =
                    vec![Default::default(); members.len()];
                for (task, first) in samples.clone() {
                    let mut steps: Vec<u64> = members
                        .iter()
                        .filter_map(|member| first.get(member).copied())
                        .collect();
                    steps.sort_unstable();
                    for (k, step) in steps.into_iter().enumerate() {
                        reached[k].0.push(step);
                        reached[k].1.insert(task);
                    }
                }
                Set {
                    name: name.clone(),
                    members: members.iter().cloned().collect(),
                    read: reached
                        .into_iter()
                        .enumerate()
                        .map(|(k, (steps, tasks))| Reached {
                            at_least: k + 1,
                            samples: steps.len(),
                            share: if total == 0 {
                                0.0
                            } else {
                                steps.len() as f64 / total as f64
                            },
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
    pub members: Vec<String>,
    /// For each k from 1 to the number of members.
    pub read: Vec<Reached>,
}

/// The samples that read at least `at_least` members of a set.
#[derive(Debug, Serialize)]
pub struct Reached {
    pub at_least: usize,
    pub samples: usize,
    pub share: f64,
    pub distinct_tasks: usize,
    /// The step at which each of them first read its k-th member; null when none did.
    pub step: Option<Spread>,
}
