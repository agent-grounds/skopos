//! Groups of files read together: deterministic Louvain modularity over kept pairs.
//! §FS-analysis.2.2

use crate::graph::Edge;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Undirected link weights, by node label; a label is a member's path.
type Weights = BTreeMap<String, BTreeMap<String, f64>>;

/// A move must raise modularity by more than this, so float noise never moves a file.
const EPSILON: f64 = 1e-12;

#[derive(Debug, PartialEq, Serialize)]
pub struct Community {
    /// Sorted by path.
    pub members: Vec<String>,
    /// Kept pairs among the members, each counted once.
    pub links: usize,
    /// The summed support of those pairs.
    pub support: usize,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Communities {
    /// Files with at least one kept pair; only they can be in a community.
    pub files: usize,
    /// Modularity of the grouping, singletons included, over the kept pairs.
    pub modularity: f64,
    /// Communities of two or more files.
    pub groups: Vec<Community>,
}

/// One level: every node visited in label order moves to the neighboring community that
/// raises modularity most, ties to staying and then to the earliest label.
fn one_level(weights: &Weights, total: f64) -> BTreeMap<&str, String> {
    let degree: BTreeMap<&str, f64> = weights
        .iter()
        .map(|(node, row)| (node.as_str(), row.values().sum()))
        .collect();
    let mut community: BTreeMap<&str, String> = weights
        .keys()
        .map(|node| (node.as_str(), node.clone()))
        .collect();
    let mut tot: BTreeMap<String, f64> = degree.iter().map(|(n, d)| (n.to_string(), *d)).collect();
    loop {
        let mut moved = false;
        for (node, row) in weights {
            let node = node.as_str();
            let (current, k) = (community[node].clone(), degree[node]);
            *tot.get_mut(&current).expect("a community's total") -= k;
            let mut links: BTreeMap<&str, f64> = BTreeMap::new();
            for (other, weight) in row {
                if other != node {
                    *links.entry(community[other.as_str()].as_str()).or_default() += weight;
                }
            }
            let gain = |c: &str| {
                links.get(c).copied().unwrap_or(0.0)
                    - tot.get(c).copied().unwrap_or(0.0) * k / total
            };
            let mut best = (current.clone(), gain(&current));
            for c in links.keys() {
                let g = gain(c);
                if g > best.1 + EPSILON {
                    best = (c.to_string(), g);
                }
            }
            *tot.entry(best.0.clone()).or_default() += k;
            moved |= best.0 != current;
            community.insert(node, best.0);
        }
        if !moved {
            return community;
        }
    }
}

/// Group the files of the kept pairs; `edges` holds each pair in both directions.
pub fn detect(edges: &[Edge]) -> Communities {
    let mut weights = Weights::new();
    let mut pairs: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for edge in edges.iter().filter(|e| e.source < e.target) {
        let support = edge.support as f64;
        let (a, b) = (edge.source.clone(), edge.target.clone());
        weights
            .entry(a.clone())
            .or_default()
            .insert(b.clone(), support);
        weights.entry(b).or_default().insert(a, support);
        pairs.insert((&edge.source, &edge.target), edge.support);
    }
    let original = weights.clone();
    let total: f64 = weights.values().flat_map(|row| row.values()).sum();
    let mut members: BTreeMap<String, BTreeSet<String>> = weights
        .keys()
        .map(|node| (node.clone(), BTreeSet::from([node.clone()])))
        .collect();
    // Every node has a link of support 1 or more, so total is positive unless there are none.
    loop {
        let community = one_level(&weights, total);
        let labels: BTreeSet<&String> = community.values().collect();
        if labels.len() == weights.len() {
            break;
        }
        let mut grouped: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (node, label) in &community {
            let moved = members.remove(*node).expect("a node's members");
            grouped.entry(label.clone()).or_default().extend(moved);
        }
        let mut next = Weights::new();
        for (a, row) in &weights {
            for (b, weight) in row {
                let (ca, cb) = (&community[a.as_str()], &community[b.as_str()]);
                *next
                    .entry(ca.clone())
                    .or_default()
                    .entry(cb.clone())
                    .or_default() += weight;
            }
        }
        (weights, members) = (next, grouped);
    }
    let mut modularity = 0.0;
    let mut groups = Vec::new();
    for files in members.into_values() {
        let (mut inside, mut degree) = (0.0, 0.0);
        for file in &files {
            for (other, weight) in &original[file] {
                degree += weight;
                if files.contains(other) {
                    inside += weight;
                }
            }
        }
        if total > 0.0 {
            modularity += inside / total - (degree / total).powi(2);
        }
        if files.len() < 2 {
            continue;
        }
        let inner: Vec<usize> = pairs
            .iter()
            .filter(|((a, b), _)| files.contains(*a) && files.contains(*b))
            .map(|(_, support)| *support)
            .collect();
        groups.push(Community {
            members: files.into_iter().collect(),
            links: inner.len(),
            support: inner.iter().sum(),
        });
    }
    groups.sort_by(|a, b| {
        b.members
            .len()
            .cmp(&a.members.len())
            .then_with(|| b.support.cmp(&a.support))
            .then_with(|| a.members.cmp(&b.members))
    });
    Communities {
        files: original.len(),
        modularity,
        groups,
    }
}
