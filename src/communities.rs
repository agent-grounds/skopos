//! Groups of files read together: deterministic Louvain modularity over kept pairs.
//! §FS-analysis.2.2

use crate::graph::Edge;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Undirected link weights by node name, held in both directions; a node's link to itself
/// is its inner weight, counted in both directions.
type Weights = BTreeMap<String, BTreeMap<String, u64>>;

#[derive(Debug, PartialEq, Serialize)]
pub struct Community {
    /// Sorted by path.
    pub members: Vec<String>,
    /// How many kept pairs join two members.
    pub links: usize,
    /// The summed support of those pairs.
    pub support: usize,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Communities {
    /// How many files have a kept pair; only they can be in a community.
    pub files: usize,
    /// Modularity of the grouping, singletons included, over the kept pairs; 0 without any.
    pub modularity: f64,
    /// Communities of two or more files.
    pub groups: Vec<Community>,
}

/// One level: every node, visited in name order, moves to the neighboring community whose
/// modularity gain is strictly highest, ties to staying and then to the name that sorts
/// first; passes repeat until none moves. A community keeps the name of the node it
/// started from for the whole level.
fn one_level(weights: &Weights, total: u64) -> BTreeMap<&str, &str> {
    let degree: BTreeMap<&str, u64> = weights
        .iter()
        .map(|(node, row)| (node.as_str(), row.values().sum()))
        .collect();
    let mut community: BTreeMap<&str, &str> = weights
        .keys()
        .map(|node| (node.as_str(), node.as_str()))
        .collect();
    let mut tot = degree.clone();
    loop {
        let mut moved = false;
        for (node, row) in weights {
            let node = node.as_str();
            let (current, k) = (community[node], degree[node]);
            *tot.get_mut(current).expect("a community's total") -= k;
            let mut links: BTreeMap<&str, u64> = BTreeMap::new();
            for (other, weight) in row {
                if other != node {
                    *links.entry(community[other.as_str()]).or_default() += weight;
                }
            }
            // The gain of joining c, times the total weight: exact, so a tie is a tie.
            let gain = |c: &str| {
                let linked = links.get(c).copied().unwrap_or(0);
                i128::from(linked) * i128::from(total)
                    - i128::from(tot.get(c).copied().unwrap_or(0)) * i128::from(k)
            };
            let mut best = (current, gain(current));
            for &c in links.keys() {
                let g = gain(c);
                if g > best.1 {
                    best = (c, g);
                }
            }
            *tot.entry(best.0).or_default() += k;
            moved |= best.0 != current;
            community.insert(node, best.0);
        }
        if !moved {
            return community;
        }
    }
}

/// Each community split into the pieces its inner links connect. The piece that holds the
/// node a community is named after keeps the name; any other is named after its node whose
/// name sorts first. Either way a name is a member's, and names stay distinct.
fn pieces<'a>(
    weights: &'a Weights,
    community: &BTreeMap<&'a str, &'a str>,
) -> BTreeMap<&'a str, &'a str> {
    let mut piece: BTreeMap<&str, &str> = BTreeMap::new();
    for start in weights.keys() {
        let start = start.as_str();
        if piece.contains_key(start) {
            continue;
        }
        let label = community[start];
        let mut found = BTreeSet::from([start]);
        let mut stack = vec![start];
        while let Some(node) = stack.pop() {
            for other in weights[node].keys() {
                let other = other.as_str();
                if community[other] == label && found.insert(other) {
                    stack.push(other);
                }
            }
        }
        let name = if found.contains(label) { label } else { start };
        piece.extend(found.into_iter().map(|node| (node, name)));
    }
    piece
}

/// Group the files of the kept pairs; a pair may be given in either direction or both.
pub fn detect(edges: &[Edge]) -> Communities {
    let mut pairs: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for edge in edges {
        let (a, b) = (edge.source.as_str(), edge.target.as_str());
        if a != b {
            pairs.insert((a.min(b), a.max(b)), edge.support);
        }
    }
    let mut weights = Weights::new();
    for (&(a, b), &support) in &pairs {
        let support = support as u64;
        weights
            .entry(a.into())
            .or_default()
            .insert(b.into(), support);
        weights
            .entry(b.into())
            .or_default()
            .insert(a.into(), support);
    }
    let original = weights.clone();
    let total: u64 = weights.values().flat_map(|row| row.values()).sum();
    let mut members: BTreeMap<String, BTreeSet<String>> = weights
        .keys()
        .map(|node| (node.clone(), BTreeSet::from([node.clone()])))
        .collect();
    // Each level that moves anything leaves fewer nodes, since every move raises modularity
    // and splitting a community into its pieces never lowers it.
    loop {
        let community = one_level(&weights, total);
        let piece = pieces(&weights, &community);
        if piece.iter().all(|(node, name)| node == name) {
            break;
        }
        let mut grouped: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (node, name) in &piece {
            let moved = members.remove(*node).expect("a node's members");
            grouped.entry(name.to_string()).or_default().extend(moved);
        }
        let mut next = Weights::new();
        for (a, row) in &weights {
            for (b, weight) in row {
                *next
                    .entry(piece[a.as_str()].into())
                    .or_default()
                    .entry(piece[b.as_str()].into())
                    .or_default() += weight;
            }
        }
        (weights, members) = (next, grouped);
    }
    let mut modularity = 0.0;
    let mut groups = Vec::new();
    for files in members.into_values() {
        let (mut inside, mut degree) = (0u64, 0u64);
        for file in &files {
            for (other, weight) in &original[file] {
                degree += weight;
                if files.contains(other) {
                    inside += weight;
                }
            }
        }
        if total > 0 {
            let (inside, degree, total) = (inside as f64, degree as f64, total as f64);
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
